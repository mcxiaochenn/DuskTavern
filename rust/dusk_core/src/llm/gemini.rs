//! Google Gemini REST API native SSE streaming adapter
//! (`/v1beta/models/{model}:streamGenerateContent?alt=sse`).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §6.2 and `docs/plans/v0.1-mvp-plan.md` Task V1-6:
//! - Authenticates strictly via the `x-goog-api-key` HTTP header (never in the URL query string)
//!   and rejects any `base_url` that embeds credentials in userinfo or query parameters.
//! - Consolidates all `System` prompt blocks into `systemInstruction`.
//! - Maps `PromptRole::Assistant` to `"model"` and merges consecutive same-role turns.
//! - Streams `candidates[0].content.parts`, separating `thought: true` parts into
//!   [`LlmStreamChunk::ReasoningDelta`] and regular text parts into
//!   [`LlmStreamChunk::ContentDelta`], and reports final `usageMetadata` before `Done`.

use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::{Client, Url};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::debug;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::engine::prompt_build::{AssembledMessage, PromptRole};
use crate::llm::claude::SYNTHETIC_USER_TURN;
use crate::llm::openai::{DEFAULT_CHUNK_TIMEOUT, DEFAULT_CONNECT_TIMEOUT};
use crate::llm::provider::{
    cancelled_error, map_http_status_error, map_reqwest_error, sanitize_secret_text, LlmProvider,
    LlmRequest, LlmStreamChunk, LlmStreamFuture, SecretApiKey,
};
use crate::llm::stream::SseParser;
use crate::llm::{
    build_http_client, build_secret_header_value, handle_unexpected_json_response,
    is_json_content_type, map_inline_error_value, parse_base_http_url, read_bounded_error_body,
    send_chunk, validate_common_request, MAX_ERROR_BODY_READ_TIMEOUT,
};

/// Lightweight synthetic `user` turn appended when a Gemini conversation ends with `model`
/// (e.g., continuing directly after a character greeting), satisfying Gemini's user-last invariant.
pub const SYNTHETIC_CONTINUE_TURN: &str = "[Continue]";

/// Tunable configuration for [`GeminiProvider`].
#[derive(Debug, Clone)]
pub struct GeminiClientConfig {
    pub connect_timeout: Duration,
    pub chunk_timeout: Duration,
    /// Disables system proxy lookup (useful for deterministic localhost tests).
    pub no_proxy: bool,
}

impl Default for GeminiClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            chunk_timeout: DEFAULT_CHUNK_TIMEOUT,
            no_proxy: false,
        }
    }
}

/// Native Google Gemini REST SSE streaming client.
#[derive(Debug, Clone)]
pub struct GeminiProvider {
    client: Client,
    config: GeminiClientConfig,
}

impl GeminiProvider {
    /// Creates a provider with default timeouts and rustls-webpki TLS.
    pub fn new() -> Result<Self, DuskError> {
        Self::with_config(GeminiClientConfig::default())
    }

    /// Creates a provider with explicit [`GeminiClientConfig`].
    pub fn with_config(config: GeminiClientConfig) -> Result<Self, DuskError> {
        let client = build_http_client(config.connect_timeout, config.no_proxy)?;
        Ok(Self { client, config })
    }

    async fn execute_stream(
        &self,
        req: &LlmRequest,
        cancel: CancellationToken,
        tx: mpsc::Sender<LlmStreamChunk>,
    ) -> Result<(), DuskError> {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        validate_common_request(req)?;
        let endpoint = normalize_gemini_stream_url(&req.base_url, &req.model_id)?;
        let payload = build_gemini_request_body(req);
        let headers = build_gemini_headers(&req.api_key)?;

        debug!(
            model_id = %req.model_id.trim(),
            message_count = req.messages.len(),
            "starting Google Gemini SSE stream"
        );

        let send_fut = self
            .client
            .post(endpoint)
            .headers(headers)
            .json(&payload)
            .send();

        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(cancelled_error());
            }
            timed = tokio::time::timeout(self.config.chunk_timeout, send_fut) => {
                match timed {
                    Ok(res) => res.map_err(|err| map_reqwest_error(&err, &req.api_key))?,
                    Err(_) => {
                        return Err(DuskError::new(
                            DuskErrorCode::NetworkTimeout,
                            "error.llm.timeout",
                            "timed out waiting for upstream response headers",
                            true,
                        ));
                    }
                }
            }
        };

        let status = response.status();
        let err_read_budget = self.config.chunk_timeout.min(MAX_ERROR_BODY_READ_TIMEOUT);

        if !status.is_success() {
            let err_body = read_bounded_error_body(response, &cancel, err_read_budget).await?;
            return Err(map_http_status_error(
                status.as_u16(),
                &err_body,
                &req.api_key,
            ));
        }

        if is_json_content_type(response.headers()) {
            let body = read_bounded_error_body(response, &cancel, err_read_budget).await?;
            return Err(handle_unexpected_json_response(&body, &req.api_key));
        }

        let mut byte_stream = response.bytes_stream();
        let mut sse_parser = SseParser::new();
        let mut state = GeminiStreamState::default();
        let mut done_emitted = false;

        loop {
            let next_chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    drop(byte_stream);
                    return Err(cancelled_error());
                }
                timed = tokio::time::timeout(self.config.chunk_timeout, byte_stream.next()) => {
                    match timed {
                        Ok(item) => item,
                        Err(_) => {
                            drop(byte_stream);
                            return Err(DuskError::new(
                                DuskErrorCode::NetworkTimeout,
                                "error.llm.stream_idle_timeout",
                                "timed out waiting for next SSE chunk from upstream",
                                true,
                            ));
                        }
                    }
                }
            };

            let Some(chunk_res) = next_chunk else {
                break;
            };

            let bytes = chunk_res.map_err(|err| map_reqwest_error(&err, &req.api_key))?;
            let events = sse_parser.push_bytes(&bytes)?;

            for ev in events {
                if handle_gemini_sse_event(
                    ev.event.as_deref(),
                    &ev.data,
                    &req.api_key,
                    &mut state,
                    &tx,
                    &cancel,
                )
                .await?
                {
                    done_emitted = true;
                    break;
                }
            }

            if done_emitted {
                break;
            }
        }

        if !done_emitted {
            let trailing_events = sse_parser.finish()?;
            for ev in trailing_events {
                if handle_gemini_sse_event(
                    ev.event.as_deref(),
                    &ev.data,
                    &req.api_key,
                    &mut state,
                    &tx,
                    &cancel,
                )
                .await?
                {
                    done_emitted = true;
                    break;
                }
            }
        }

        if !done_emitted {
            flush_gemini_usage(&mut state, &tx, &cancel).await?;
            send_chunk(&tx, LlmStreamChunk::Done, &cancel).await?;
        }

        Ok(())
    }
}

impl LlmProvider for GeminiProvider {
    fn stream_chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        cancel: CancellationToken,
        tx: mpsc::Sender<LlmStreamChunk>,
    ) -> LlmStreamFuture<'a> {
        Box::pin(self.execute_stream(req, cancel, tx))
    }
}

/// Normalizes a Google Gemini `base_url` and `model_id` into the exact
/// `/v1beta/models/{model}:streamGenerateContent?alt=sse` endpoint URL.
///
/// Security invariants:
/// - Never embeds an API key in the URL query string.
/// - Rejects `base_url` values with embedded userinfo or credential query parameters
///   (`key`, `api_key`, `apikey`, `access_token`, `token`).
/// - Rejects `model_id` values containing path traversal or URL delimiter characters.
///
/// Examples:
/// - `https://generativelanguage.googleapis.com` + `gemini-2.5-pro`
///   -> `https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse`
/// - `https://generativelanguage.googleapis.com/v1beta/` + `models/gemini-2.5-flash`
///   -> `https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse`
/// - `https://generativelanguage.googleapis.com/v1` + `gemini-2.5-pro`
///   -> `https://generativelanguage.googleapis.com/v1/models/gemini-2.5-pro:streamGenerateContent?alt=sse`
pub fn normalize_gemini_stream_url(raw_base_url: &str, model_id: &str) -> Result<Url, DuskError> {
    let mut url = parse_base_http_url(raw_base_url)?;

    for (key, _) in url.query_pairs() {
        let lower = key.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "key" | "api_key" | "api-key" | "apikey" | "x-goog-api-key" | "access_token" | "token"
        ) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.llm.invalid_base_url",
                "Gemini API key must be passed via x-goog-api-key header, not URL query parameters",
                false,
            ));
        }
    }

    let clean_model = sanitize_gemini_model_id(model_id)?;
    let clean_path = url.path().trim_end_matches('/');

    let new_path = if clean_path.ends_with(":streamGenerateContent") {
        clean_path.to_owned()
    } else if clean_path.ends_with("/models") {
        format!("{clean_path}/{clean_model}:streamGenerateContent")
    } else if has_gemini_version_segment(clean_path) {
        format!("{clean_path}/models/{clean_model}:streamGenerateContent")
    } else if clean_path.is_empty() {
        format!("/v1beta/models/{clean_model}:streamGenerateContent")
    } else {
        format!("{clean_path}/v1beta/models/{clean_model}:streamGenerateContent")
    };

    let preserved_pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("alt"))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    url.set_path(&new_path);
    url.set_fragment(None);
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        for (k, v) in preserved_pairs {
            query.append_pair(&k, &v);
        }
        query.append_pair("alt", "sse");
    }

    Ok(url)
}

fn sanitize_gemini_model_id(raw_model_id: &str) -> Result<&str, DuskError> {
    let trimmed = raw_model_id.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed);
    let valid = !stripped.is_empty()
        && !stripped.starts_with('.')
        && !stripped.contains("..")
        && stripped
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));

    if !valid {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_model_id",
            "Gemini model_id contains invalid URL path characters",
            false,
        ));
    }

    Ok(stripped)
}

fn has_gemini_version_segment(clean_path: &str) -> bool {
    let Some(last_seg) = clean_path.rsplit('/').next() else {
        return false;
    };
    let lower = last_seg.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix('v') else {
        return false;
    };
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return false;
    }
    let suffix = &rest[digits_len..];
    if suffix.is_empty() {
        return true;
    }
    for stage in ["alpha", "beta"] {
        if let Some(stage_num) = suffix.strip_prefix(stage) {
            return stage_num.bytes().all(|b| b.is_ascii_digit());
        }
    }
    false
}

fn build_gemini_headers(api_key: &SecretApiKey) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));

    if !api_key.is_empty() {
        let key_val = build_secret_header_value(api_key.expose_secret())?;
        headers.insert(HeaderName::from_static("x-goog-api-key"), key_val);
    }

    Ok(headers)
}

fn normalize_gemini_contents(messages: &[AssembledMessage]) -> (Option<Value>, Vec<Value>) {
    let mut system_parts: Vec<&str> = Vec::new();
    let mut turns: Vec<(&'static str, String)> = Vec::new();

    for msg in messages {
        if msg.content.trim().is_empty() {
            continue;
        }
        match msg.role {
            PromptRole::System => system_parts.push(msg.content.as_str()),
            PromptRole::User => push_or_merge_turn(&mut turns, "user", &msg.content),
            PromptRole::Assistant => push_or_merge_turn(&mut turns, "model", &msg.content),
        }
    }

    // Google Gemini requires `contents` to start and end with a `user` turn.
    if turns.first().is_none_or(|(role, _)| *role != "user") {
        turns.insert(0, ("user", SYNTHETIC_USER_TURN.to_owned()));
    }
    if turns.last().is_some_and(|(role, _)| *role != "user") {
        turns.push(("user", SYNTHETIC_CONTINUE_TURN.to_owned()));
    }

    let system_instruction = if system_parts.is_empty() {
        None
    } else {
        Some(json!({
            "parts": [{ "text": system_parts.join("\n\n") }]
        }))
    };

    let contents = turns
        .into_iter()
        .map(|(role, text)| {
            json!({
                "role": role,
                "parts": [{ "text": text }]
            })
        })
        .collect();

    (system_instruction, contents)
}

fn push_or_merge_turn(turns: &mut Vec<(&'static str, String)>, role: &'static str, content: &str) {
    if let Some((last_role, last_content)) = turns.last_mut() {
        if *last_role == role {
            last_content.push_str("\n\n");
            last_content.push_str(content);
            return;
        }
    }
    turns.push((role, content.to_owned()));
}

fn build_gemini_request_body(req: &LlmRequest) -> Value {
    let (system_instruction, contents) = normalize_gemini_contents(&req.messages);

    let mut generation_config = Map::new();
    generation_config.insert(
        "maxOutputTokens".to_owned(),
        Value::from(req.max_response_tokens),
    );
    if let Some(temp) = req.sampling.temperature.filter(|v| v.is_finite()) {
        generation_config.insert("temperature".to_owned(), json!(temp));
    }
    if let Some(top_p) = req.sampling.top_p.filter(|v| v.is_finite()) {
        generation_config.insert("topP".to_owned(), json!(top_p));
    }
    if let Some(top_k) = req.sampling.top_k.filter(|&v| v > 0) {
        generation_config.insert("topK".to_owned(), Value::from(top_k));
    }
    let stops: Vec<&str> = req
        .sampling
        .stop_sequences
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if !stops.is_empty() {
        generation_config.insert("stopSequences".to_owned(), json!(stops));
    }
    if let Some(ref reasoning) = req.reasoning {
        crate::llm::reasoning::apply_gemini_reasoning(
            &mut generation_config,
            &req.model_id,
            reasoning,
        );
    }

    let mut body = Map::new();
    if let Some(sys) = system_instruction {
        body.insert("systemInstruction".to_owned(), sys);
    }
    body.insert("contents".to_owned(), Value::Array(contents));
    body.insert(
        "generationConfig".to_owned(),
        Value::Object(generation_config),
    );

    Value::Object(body)
}

#[derive(Debug, Default)]
struct GeminiStreamState {
    prompt_tokens: Option<u32>,
    latest_candidates_tokens: Option<u32>,
    cached_prompt_tokens: Option<u32>,
    reasoning_tokens: Option<u32>,
    emitted_any_output: bool,
    usage_emitted: bool,
}

async fn flush_gemini_usage(
    state: &mut GeminiStreamState,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<(), DuskError> {
    if state.usage_emitted {
        return Ok(());
    }
    let total_completion =
        if state.latest_candidates_tokens.is_some() || state.reasoning_tokens.is_some() {
            Some(
                state
                    .latest_candidates_tokens
                    .unwrap_or(0)
                    .saturating_add(state.reasoning_tokens.unwrap_or(0)),
            )
        } else {
            None
        };
    if state.prompt_tokens.is_some() || total_completion.is_some() {
        state.usage_emitted = true;
        send_chunk(
            tx,
            LlmStreamChunk::Usage {
                prompt_tokens: state.prompt_tokens.unwrap_or(0),
                completion_tokens: total_completion.unwrap_or(0),
                cached_prompt_tokens: state.cached_prompt_tokens,
                reasoning_tokens: state.reasoning_tokens,
            },
            cancel,
        )
        .await?;
    }
    Ok(())
}

/// Processes one Gemini SSE `data:` JSON frame. Returns `Ok(true)` if an explicit `[DONE]`
/// sentinel was encountered from a proxy relay.
async fn handle_gemini_sse_event(
    event_name: Option<&str>,
    raw_data: &str,
    api_key: &SecretApiKey,
    state: &mut GeminiStreamState,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<bool, DuskError> {
    let is_error_event = event_name.is_some_and(|e| e.eq_ignore_ascii_case("error"));
    let data = raw_data.trim();
    if data.is_empty() {
        if is_error_event {
            return Err(map_http_status_error(
                502,
                "upstream Gemini SSE error event",
                api_key,
            ));
        }
        return Ok(false);
    }

    if data == "[DONE]" {
        flush_gemini_usage(state, tx, cancel).await?;
        send_chunk(tx, LlmStreamChunk::Done, cancel).await?;
        return Ok(true);
    }

    let parsed: Value = match serde_json::from_str(data) {
        Ok(val) => val,
        Err(err) => {
            if is_error_event {
                return Err(map_http_status_error(502, data, api_key));
            }
            let detail =
                sanitize_secret_text(&format!("malformed Gemini SSE JSON: {err}"), api_key);
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.llm.invalid_sse_json",
                detail,
                false,
            ));
        }
    };

    if let Some(error_obj) = parsed.get("error").filter(|v| !v.is_null()) {
        return Err(map_inline_error_value(error_obj, api_key));
    }

    if is_error_event {
        return Err(map_inline_error_value(&parsed, api_key));
    }

    if let Some(usage) = parsed.get("usageMetadata").and_then(Value::as_object) {
        if let Some(prompt) = usage
            .get("promptTokenCount")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        {
            state.prompt_tokens = Some(prompt);
        }

        if let Some(cached) = usage
            .get("cachedContentTokenCount")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        {
            state.cached_prompt_tokens = Some(cached);
        }

        if let Some(candidates) = usage
            .get("candidatesTokenCount")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        {
            state.latest_candidates_tokens = Some(candidates);
        }
        if let Some(thoughts) = usage
            .get("thoughtsTokenCount")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        {
            state.reasoning_tokens = Some(thoughts);
        }
    }

    let mut emitted_in_frame = false;
    let first_candidate = parsed
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());

    if let Some(candidate) = first_candidate {
        if let Some(parts) = candidate
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(text) = part
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let is_thought = part
                        .get("thought")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let chunk = if is_thought {
                        LlmStreamChunk::ReasoningDelta(text.to_owned())
                    } else {
                        LlmStreamChunk::ContentDelta(text.to_owned())
                    };
                    send_chunk(tx, chunk, cancel).await?;
                    emitted_in_frame = true;
                    state.emitted_any_output = true;
                }
            }
        }
    }

    if !emitted_in_frame {
        if let Some(block_reason) = parsed
            .get("promptFeedback")
            .and_then(|pf| pf.get("blockReason"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("BLOCK_REASON_UNSPECIFIED"))
        {
            let detail =
                sanitize_secret_text(&format!("Gemini blocked prompt: {block_reason}"), api_key);
            return Err(DuskError::new(
                DuskErrorCode::ProviderError,
                "error.llm.content_blocked",
                detail,
                false,
            ));
        }

        if !state.emitted_any_output {
            if let Some(finish_reason) = first_candidate
                .and_then(|c| c.get("finishReason"))
                .and_then(Value::as_str)
                .filter(|r| is_gemini_blocked_finish_reason(r))
            {
                let detail = sanitize_secret_text(
                    &format!("Gemini candidate blocked: {finish_reason}"),
                    api_key,
                );
                return Err(DuskError::new(
                    DuskErrorCode::ProviderError,
                    "error.llm.content_blocked",
                    detail,
                    false,
                ));
            }
        }
    }

    Ok(false)
}

fn is_gemini_blocked_finish_reason(reason: &str) -> bool {
    matches!(
        reason.to_ascii_uppercase().as_str(),
        "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" | "IMAGE_SAFETY"
    )
}
