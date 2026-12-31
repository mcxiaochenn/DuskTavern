//! Anthropic Claude Messages API native SSE streaming adapter (`/v1/messages`).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §6.2 and `docs/plans/v0.1-mvp-plan.md` Task V1-6:
//! - Sends `x-api-key` (marked sensitive, built directly from borrowed secret without extra
//!   heap copies) and `anthropic-version: 2023-06-01`.
//! - Consolidates all `System` prompt blocks into the top-level `system` field.
//! - Merges consecutive same-role messages and guarantees the first non-system turn has
//!   `role: "user"` (prepending [`SYNTHETIC_USER_TURN`] if the conversation begins with an
//!   assistant greeting or contains only system blocks).
//! - Streams `content_block_delta` (`thinking_delta` + `text_delta`), `content_block_start`
//!   non-empty initial text/thinking, `message_start`/`message_delta` usage, `message_stop`,
//!   and inline `error` events into unified [`LlmStreamChunk`] events.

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

/// Default Anthropic Messages API version header value.
pub const DEFAULT_ANTHROPIC_VERSION: &str = "2023-06-01";

/// Lightweight synthetic `user` turn inserted when a conversation begins with `assistant`
/// or has no non-system messages, satisfying Claude's strict user-first turn invariant.
pub const SYNTHETIC_USER_TURN: &str = "[Start roleplay]";

/// Tunable configuration for [`ClaudeProvider`].
#[derive(Debug, Clone)]
pub struct ClaudeClientConfig {
    pub connect_timeout: Duration,
    pub chunk_timeout: Duration,
    pub anthropic_version: String,
    /// Disables system proxy lookup (useful for deterministic localhost tests).
    pub no_proxy: bool,
}

impl Default for ClaudeClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            chunk_timeout: DEFAULT_CHUNK_TIMEOUT,
            anthropic_version: DEFAULT_ANTHROPIC_VERSION.to_owned(),
            no_proxy: false,
        }
    }
}

/// Native Anthropic Claude Messages SSE streaming client.
#[derive(Debug, Clone)]
pub struct ClaudeProvider {
    client: Client,
    config: ClaudeClientConfig,
}

impl ClaudeProvider {
    /// Creates a provider with default timeouts, `anthropic-version: 2023-06-01`, and rustls TLS.
    pub fn new() -> Result<Self, DuskError> {
        Self::with_config(ClaudeClientConfig::default())
    }

    /// Creates a provider with explicit [`ClaudeClientConfig`].
    pub fn with_config(config: ClaudeClientConfig) -> Result<Self, DuskError> {
        let ver = config.anthropic_version.trim();
        if ver.is_empty() || HeaderValue::from_str(ver).is_err() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.llm.invalid_anthropic_version",
                "anthropic_version must be a valid non-empty HTTP header value",
                false,
            ));
        }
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
        let endpoint = normalize_claude_messages_url(&req.base_url)?;
        let payload = build_claude_request_body(req);
        let headers = build_claude_headers(&req.api_key, &self.config.anthropic_version)?;

        debug!(
            model_id = %req.model_id.trim(),
            message_count = req.messages.len(),
            "starting Anthropic Claude SSE stream"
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
        let mut state = ClaudeStreamState::default();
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
                if handle_claude_sse_event(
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
                if handle_claude_sse_event(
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
            flush_pending_usage(&mut state, &tx, &cancel).await?;
            send_chunk(&tx, LlmStreamChunk::Done, &cancel).await?;
        }

        Ok(())
    }
}

impl LlmProvider for ClaudeProvider {
    fn stream_chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        cancel: CancellationToken,
        tx: mpsc::Sender<LlmStreamChunk>,
    ) -> LlmStreamFuture<'a> {
        Box::pin(self.execute_stream(req, cancel, tx))
    }
}

/// Normalizes an Anthropic Claude `base_url` into the exact `/v1/messages` endpoint URL.
///
/// Rejects empty strings, non-HTTP(S) schemes, missing hosts, and embedded userinfo credentials.
/// Strips any URL fragment.
///
/// Examples:
/// - `https://api.anthropic.com` -> `https://api.anthropic.com/v1/messages`
/// - `https://api.anthropic.com/v1/` -> `https://api.anthropic.com/v1/messages`
/// - `https://api.anthropic.com/v1/messages` -> unchanged
/// - `https://proxy.example.com/anthropic` -> `https://proxy.example.com/anthropic/v1/messages`
pub fn normalize_claude_messages_url(raw_base_url: &str) -> Result<Url, DuskError> {
    let mut url = parse_base_http_url(raw_base_url)?;
    let clean_path = url.path().trim_end_matches('/');

    let new_path = if clean_path.ends_with("/messages") {
        clean_path.to_owned()
    } else if has_trailing_version_segment(clean_path) {
        format!("{clean_path}/messages")
    } else if clean_path.is_empty() {
        "/v1/messages".to_owned()
    } else {
        format!("{clean_path}/v1/messages")
    };

    url.set_path(&new_path);
    url.set_fragment(None);
    Ok(url)
}

fn has_trailing_version_segment(clean_path: &str) -> bool {
    let Some(last_seg) = clean_path.rsplit('/').next() else {
        return false;
    };
    let Some(digits) = last_seg
        .strip_prefix('v')
        .or_else(|| last_seg.strip_prefix('V'))
    else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn build_claude_headers(
    api_key: &SecretApiKey,
    anthropic_version: &str,
) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));

    let version_val = HeaderValue::from_str(anthropic_version.trim()).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_anthropic_version",
            "anthropic_version contains invalid HTTP header characters",
            false,
        )
    })?;
    headers.insert(HeaderName::from_static("anthropic-version"), version_val);

    if !api_key.is_empty() {
        let key_val = build_secret_header_value(api_key.expose_secret())?;
        headers.insert(HeaderName::from_static("x-api-key"), key_val);
    }

    Ok(headers)
}

fn normalize_claude_messages(messages: &[AssembledMessage]) -> (Option<String>, Vec<Value>) {
    let mut system_parts: Vec<&str> = Vec::new();
    let mut turns: Vec<(&'static str, String)> = Vec::new();

    for msg in messages {
        if msg.content.trim().is_empty() {
            continue;
        }
        match msg.role {
            PromptRole::System => system_parts.push(msg.content.as_str()),
            PromptRole::User => push_or_merge_turn(&mut turns, "user", &msg.content),
            PromptRole::Assistant => push_or_merge_turn(&mut turns, "assistant", &msg.content),
        }
    }

    // Claude requires non-empty `messages` starting with a `user` turn.
    if turns.first().is_none_or(|(role, _)| *role != "user") {
        turns.insert(0, ("user", SYNTHETIC_USER_TURN.to_owned()));
    }

    // Anthropic rejects a final `assistant` turn (prefill/continuation) ending in whitespace.
    if let Some((last_role, last_content)) = turns.last_mut() {
        if *last_role == "assistant" {
            let trimmed_len = last_content.trim_end().len();
            last_content.truncate(trimmed_len);
        }
    }

    let system = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };

    let normalized_messages = turns
        .into_iter()
        .map(|(role, content)| {
            json!({
                "role": role,
                "content": content,
            })
        })
        .collect();

    (system, normalized_messages)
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

fn build_claude_request_body(req: &LlmRequest) -> Value {
    let (system, messages) = normalize_claude_messages(&req.messages);

    let mut body = Map::new();
    body.insert(
        "model".to_owned(),
        Value::String(req.model_id.trim().to_owned()),
    );
    body.insert(
        "max_tokens".to_owned(),
        Value::from(req.max_response_tokens),
    );
    body.insert("stream".to_owned(), Value::Bool(true));

    if let Some(sys_text) = system {
        body.insert("system".to_owned(), Value::String(sys_text));
    }
    body.insert("messages".to_owned(), Value::Array(messages));

    // Forward only standard Anthropic Messages API sampling parameters.
    // Modern Claude 4.x models reject requests that specify both `temperature` and `top_p`,
    // so prefer finite `temperature` and fall back to finite `top_p` only when omitted.
    if let Some(temp) = req.sampling.temperature.filter(|v| v.is_finite()) {
        body.insert("temperature".to_owned(), json!(temp));
    } else if let Some(top_p) = req.sampling.top_p.filter(|v| v.is_finite()) {
        body.insert("top_p".to_owned(), json!(top_p));
    }
    if let Some(top_k) = req.sampling.top_k.filter(|&v| v > 0) {
        body.insert("top_k".to_owned(), Value::from(top_k));
    }
    let stops: Vec<&str> = req
        .sampling
        .stop_sequences
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if !stops.is_empty() {
        body.insert("stop_sequences".to_owned(), json!(stops));
    }

    if let Some(ref reasoning) = req.reasoning {
        crate::llm::reasoning::apply_claude_reasoning(
            &mut body,
            req.max_response_tokens,
            reasoning,
        );
    }

    // Anthropic Messages API rejects assistant prefill when extended thinking is active.
    // When `thinking` is enabled and the normalized conversation ends with `assistant`,
    // append a lightweight synthetic `user` continuation turn to keep the request valid.
    let thinking_enabled = body
        .get("thinking")
        .and_then(|v| v.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|t| t != "disabled");
    if thinking_enabled {
        if let Some(Value::Array(msgs)) = body.get_mut("messages") {
            let ends_with_assistant = msgs
                .last()
                .and_then(|m| m.get("role"))
                .and_then(Value::as_str)
                == Some("assistant");
            if ends_with_assistant {
                msgs.push(json!({
                    "role": "user",
                    "content": crate::llm::gemini::SYNTHETIC_CONTINUE_TURN,
                }));
            }
        }
    }

    Value::Object(body)
}

#[derive(Debug, Default)]
struct ClaudeStreamState {
    prompt_tokens: Option<u32>,
    latest_output_tokens: Option<u32>,
    cached_prompt_tokens: Option<u32>,
    usage_emitted: bool,
}

fn extract_claude_input_tokens(usage: &Map<String, Value>) -> Option<u32> {
    let base = usage.get("input_tokens").and_then(Value::as_u64);
    let cache_create = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64);
    let cache_read = usage.get("cache_read_input_tokens").and_then(Value::as_u64);

    if base.is_none() && cache_create.is_none() && cache_read.is_none() {
        return None;
    }

    let total = base
        .unwrap_or(0)
        .saturating_add(cache_create.unwrap_or(0))
        .saturating_add(cache_read.unwrap_or(0));
    u32::try_from(total).ok()
}

async fn flush_pending_usage(
    state: &mut ClaudeStreamState,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<(), DuskError> {
    if state.usage_emitted {
        return Ok(());
    }
    if state.prompt_tokens.is_some() || state.latest_output_tokens.is_some() {
        state.usage_emitted = true;
        send_chunk(
            tx,
            LlmStreamChunk::Usage {
                prompt_tokens: state.prompt_tokens.unwrap_or(0),
                completion_tokens: state.latest_output_tokens.unwrap_or(0),
                cached_prompt_tokens: state.cached_prompt_tokens,
                reasoning_tokens: None,
            },
            cancel,
        )
        .await?;
    }
    Ok(())
}

/// Processes one Claude SSE event frame. Returns `Ok(true)` when `message_stop` was received.
async fn handle_claude_sse_event(
    event_name: Option<&str>,
    raw_data: &str,
    api_key: &SecretApiKey,
    state: &mut ClaudeStreamState,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<bool, DuskError> {
    let is_error_event = event_name.is_some_and(|e| e.eq_ignore_ascii_case("error"));
    let data = raw_data.trim();
    if data.is_empty() {
        if is_error_event {
            return Err(map_http_status_error(
                502,
                "upstream Claude SSE error event",
                api_key,
            ));
        }
        return Ok(false);
    }

    let parsed: Value = match serde_json::from_str(data) {
        Ok(val) => val,
        Err(err) => {
            if is_error_event {
                return Err(map_http_status_error(502, data, api_key));
            }
            let detail =
                sanitize_secret_text(&format!("malformed Claude SSE JSON: {err}"), api_key);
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

    let event_type = parsed.get("type").and_then(Value::as_str).or(event_name);

    if is_error_event || event_type == Some("error") {
        return Err(map_inline_error_value(&parsed, api_key));
    }

    match event_type {
        Some("ping") | Some("content_block_stop") => {}
        Some("message_start") => {
            if let Some(usage) = parsed
                .get("message")
                .and_then(|m| m.get("usage"))
                .and_then(Value::as_object)
            {
                if let Some(input) = extract_claude_input_tokens(usage) {
                    state.prompt_tokens = Some(input);
                }
                if let Some(cached) = usage
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                {
                    state.cached_prompt_tokens = Some(cached);
                }
                if let Some(out) = usage
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                {
                    state.latest_output_tokens = Some(out);
                }
            }
        }
        Some("content_block_start") => {
            if let Some(block) = parsed.get("content_block").and_then(Value::as_object) {
                match block.get("type").and_then(Value::as_str) {
                    Some("thinking") => {
                        if let Some(thinking) = block
                            .get("thinking")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            send_chunk(
                                tx,
                                LlmStreamChunk::ReasoningDelta(thinking.to_owned()),
                                cancel,
                            )
                            .await?;
                        }
                    }
                    Some("text") => {
                        if let Some(text) = block
                            .get("text")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            send_chunk(tx, LlmStreamChunk::ContentDelta(text.to_owned()), cancel)
                                .await?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Some("content_block_delta") => {
            if let Some(delta) = parsed.get("delta").and_then(Value::as_object) {
                match delta.get("type").and_then(Value::as_str) {
                    Some("thinking_delta") => {
                        if let Some(thinking) = delta
                            .get("thinking")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            send_chunk(
                                tx,
                                LlmStreamChunk::ReasoningDelta(thinking.to_owned()),
                                cancel,
                            )
                            .await?;
                        }
                    }
                    Some("text_delta") => {
                        if let Some(text) = delta
                            .get("text")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            send_chunk(tx, LlmStreamChunk::ContentDelta(text.to_owned()), cancel)
                                .await?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Some("message_delta") => {
            if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
                if let Some(input) = extract_claude_input_tokens(usage) {
                    if input > 0 || state.prompt_tokens.is_none() {
                        state.prompt_tokens = Some(input);
                    }
                }
                if let Some(cached) = usage
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                {
                    if cached > 0 || state.cached_prompt_tokens.is_none() {
                        state.cached_prompt_tokens = Some(cached);
                    }
                }
                if let Some(out) = usage
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                {
                    state.latest_output_tokens = Some(out);
                }
            }
        }
        Some("message_stop") => {
            flush_pending_usage(state, tx, cancel).await?;
            send_chunk(tx, LlmStreamChunk::Done, cancel).await?;
            return Ok(true);
        }
        _ => {}
    }

    Ok(false)
}
