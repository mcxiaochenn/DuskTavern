//! OpenAI-compatible Chat Completions SSE streaming client (`/v1/chat/completions`).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §6.2 and `docs/plans/v0.1-mvp-plan.md` Task V1-5:
//! - Uses `reqwest` with `rustls-tls-webpki-roots` (Android arm64 ready without OpenSSL).
//! - Normalizes user-supplied `base_url` values without duplicating `/v1`, rejecting embedded
//!   userinfo credentials.
//! - Streams `delta.reasoning_content` (and `delta.reasoning`) plus inline `<think>...</think>`
//!   tag splitting into unified [`LlmStreamChunk`] events.
//! - Enforces cooperative [`CancellationToken`] termination and timeouts across connect,
//!   response-header, error-body, and streaming phases, immediately dropping the TCP stream.

use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Url};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use zeroize::Zeroize;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::engine::prompt_build::PromptRole;
use crate::llm::provider::{
    cancelled_error, map_http_status_error, map_reqwest_error, sanitize_secret_text, LlmProvider,
    LlmRequest, LlmStreamChunk, LlmStreamFuture, SecretApiKey,
};
use crate::llm::stream::{SplitSegment, SseParser, ThinkTagSplitter};

/// Default TCP/TLS connect timeout.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Default idle timeout waiting for response headers or the next SSE chunk.
pub const DEFAULT_CHUNK_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum bytes read from an error or unexpected JSON response body to avoid OOM.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// Hard upper bound on total time spent draining a non-streaming error response body.
const MAX_ERROR_BODY_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Tunable configuration for [`OpenAiCompatibleProvider`].
#[derive(Debug, Clone)]
pub struct OpenAiClientConfig {
    pub connect_timeout: Duration,
    pub chunk_timeout: Duration,
    /// Sends `"stream_options": {"include_usage": true}` per OpenAI SSE specification.
    pub include_stream_usage: bool,
    /// Disables system proxy lookup (useful for deterministic localhost tests).
    pub no_proxy: bool,
}

impl Default for OpenAiClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            chunk_timeout: DEFAULT_CHUNK_TIMEOUT,
            include_stream_usage: true,
            no_proxy: false,
        }
    }
}

/// OpenAI Chat Completions compatible streaming client.
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleProvider {
    client: Client,
    config: OpenAiClientConfig,
}

impl OpenAiCompatibleProvider {
    /// Creates a provider with default timeouts and rustls-webpki TLS.
    pub fn new() -> Result<Self, DuskError> {
        Self::with_config(OpenAiClientConfig::default())
    }

    /// Creates a provider with explicit [`OpenAiClientConfig`].
    pub fn with_config(config: OpenAiClientConfig) -> Result<Self, DuskError> {
        let mut builder = Client::builder().connect_timeout(config.connect_timeout);
        if config.no_proxy {
            builder = builder.no_proxy();
        }
        let client = builder.build().map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.llm.client_init_failed",
                format!("failed to build HTTP client: {err}"),
                false,
            )
        })?;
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

        validate_request(req)?;
        let endpoint = normalize_openai_chat_completions_url(&req.base_url)?;
        let payload = build_request_body(req, self.config.include_stream_usage);
        let headers = build_request_headers(&req.api_key)?;

        debug!(
            model_id = %req.model_id.trim(),
            message_count = req.messages.len(),
            "starting OpenAI-compatible SSE stream"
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

        // Guard against OpenAI-compatible relays that return HTTP 200 with a bare
        // `application/json` error payload instead of an `text/event-stream` SSE body.
        if is_json_content_type(response.headers()) {
            let body = read_bounded_error_body(response, &cancel, err_read_budget).await?;
            return Err(handle_unexpected_json_response(&body, &req.api_key));
        }

        let mut byte_stream = response.bytes_stream();
        let mut sse_parser = SseParser::new();
        let mut think_splitter = ThinkTagSplitter::new();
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
                if handle_sse_data(
                    ev.event.as_deref(),
                    &ev.data,
                    &req.api_key,
                    &mut think_splitter,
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
                if handle_sse_data(
                    ev.event.as_deref(),
                    &ev.data,
                    &req.api_key,
                    &mut think_splitter,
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
            flush_splitter(&mut think_splitter, &tx, &cancel).await?;
            send_chunk(&tx, LlmStreamChunk::Done, &cancel).await?;
        }

        Ok(())
    }
}

impl LlmProvider for OpenAiCompatibleProvider {
    fn stream_chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        cancel: CancellationToken,
        tx: mpsc::Sender<LlmStreamChunk>,
    ) -> LlmStreamFuture<'a> {
        Box::pin(self.execute_stream(req, cancel, tx))
    }
}

/// Normalizes an OpenAI-compatible `base_url` into the exact `/chat/completions` endpoint URL.
///
/// Rejects empty strings, non-HTTP(S) schemes, missing hosts, and embedded userinfo credentials.
/// Strips any URL fragment.
///
/// Examples:
/// - `https://api.openai.com` -> `https://api.openai.com/v1/chat/completions`
/// - `https://api.openai.com/v1/` -> `https://api.openai.com/v1/chat/completions`
/// - `https://api.openai.com/v1/chat/completions` -> unchanged
/// - `https://open.bigmodel.cn/api/paas/v4` -> `https://open.bigmodel.cn/api/paas/v4/chat/completions`
pub fn normalize_openai_chat_completions_url(raw_base_url: &str) -> Result<Url, DuskError> {
    let trimmed = raw_base_url.trim();
    if trimmed.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url must not be empty",
            false,
        ));
    }

    let mut url = Url::parse(trimmed).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url is not a valid HTTP/HTTPS URL",
            false,
        )
    })?;

    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url must use http:// or https:// with a valid host",
            false,
        ));
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url must not contain embedded userinfo credentials",
            false,
        ));
    }

    let clean_path = url.path().trim_end_matches('/');
    let new_path = if clean_path.ends_with("/chat/completions") {
        clean_path.to_owned()
    } else if has_trailing_version_segment(clean_path) {
        format!("{clean_path}/chat/completions")
    } else if clean_path.is_empty() {
        "/v1/chat/completions".to_owned()
    } else {
        format!("{clean_path}/v1/chat/completions")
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

fn validate_request(req: &LlmRequest) -> Result<(), DuskError> {
    if req.model_id.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.empty_model_id",
            "model_id must not be empty",
            false,
        ));
    }
    if req.messages.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.empty_messages",
            "messages must contain at least one prompt message",
            false,
        ));
    }
    if req.max_response_tokens == 0 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_max_tokens",
            "max_response_tokens must be greater than 0",
            false,
        ));
    }
    Ok(())
}

fn build_request_headers(api_key: &SecretApiKey) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));

    if !api_key.is_empty() {
        let mut bearer = format!("Bearer {}", api_key.expose_secret().trim());
        let header_res = HeaderValue::from_str(&bearer);
        bearer.zeroize();

        let mut auth_val = header_res.map_err(|_| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.llm.invalid_api_key",
                "API key contains invalid HTTP header characters",
                false,
            )
        })?;
        auth_val.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth_val);
    }

    Ok(headers)
}

fn build_request_body(req: &LlmRequest, include_stream_usage: bool) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|msg| {
            let role = match msg.role {
                PromptRole::System => "system",
                PromptRole::User => "user",
                PromptRole::Assistant => "assistant",
            };
            json!({
                "role": role,
                "content": msg.content,
            })
        })
        .collect();

    let mut body = Map::new();
    body.insert(
        "model".to_owned(),
        Value::String(req.model_id.trim().to_owned()),
    );
    body.insert("messages".to_owned(), Value::Array(messages));
    body.insert("stream".to_owned(), Value::Bool(true));
    body.insert(
        "max_tokens".to_owned(),
        Value::from(req.max_response_tokens),
    );

    if include_stream_usage {
        body.insert(
            "stream_options".to_owned(),
            json!({ "include_usage": true }),
        );
    }

    // Forward only standard OpenAI Chat Completions sampling fields (finite values only).
    if let Some(temp) = req.sampling.temperature.filter(|v| v.is_finite()) {
        body.insert("temperature".to_owned(), json!(temp));
    }
    if let Some(top_p) = req.sampling.top_p.filter(|v| v.is_finite()) {
        body.insert("top_p".to_owned(), json!(top_p));
    }
    if let Some(fp) = req.sampling.frequency_penalty.filter(|v| v.is_finite()) {
        body.insert("frequency_penalty".to_owned(), json!(fp));
    }
    if let Some(pp) = req.sampling.presence_penalty.filter(|v| v.is_finite()) {
        body.insert("presence_penalty".to_owned(), json!(pp));
    }
    let stops: Vec<&str> = req
        .sampling
        .stop_sequences
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if !stops.is_empty() {
        body.insert("stop".to_owned(), json!(stops));
    }

    Value::Object(body)
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(val) = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let lower = val.to_ascii_lowercase();
    lower.contains("application/json") && !lower.contains("text/event-stream")
}

/// Reads up to `MAX_ERROR_BODY_BYTES` from a non-streaming response body within a total deadline.
/// On timeout or mid-body read error, returns whatever snippet was already collected so callers
/// preserve the original HTTP status code instead of masking it with a generic transport error.
async fn read_bounded_error_body(
    response: reqwest::Response,
    cancel: &CancellationToken,
    total_timeout: Duration,
) -> Result<String, DuskError> {
    let mut stream = response.bytes_stream();
    let mut collected = Vec::new();
    let deadline = tokio::time::Instant::now() + total_timeout;

    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                drop(stream);
                return Err(cancelled_error());
            }
            timed = tokio::time::timeout_at(deadline, stream.next()) => {
                match timed {
                    Ok(item) => item,
                    Err(_) => break,
                }
            }
        };

        let Some(chunk_res) = next else {
            break;
        };

        let Ok(chunk) = chunk_res else {
            break;
        };

        let remaining = MAX_ERROR_BODY_BYTES.saturating_sub(collected.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        collected.extend_from_slice(&chunk[..take]);
        if collected.len() >= MAX_ERROR_BODY_BYTES {
            break;
        }
    }

    Ok(String::from_utf8_lossy(&collected).into_owned())
}

fn handle_unexpected_json_response(body: &str, api_key: &SecretApiKey) -> DuskError {
    if let Ok(parsed) = serde_json::from_str::<Value>(body) {
        if let Some(error_obj) = parsed.get("error").filter(|v| !v.is_null()) {
            return map_inline_error_value(error_obj, api_key);
        }
    }
    let snippet = sanitize_secret_text(body.trim(), api_key);
    let detail = if snippet.is_empty() {
        "upstream returned application/json instead of text/event-stream".to_owned()
    } else {
        format!("upstream returned application/json instead of text/event-stream: {snippet}")
    };
    DuskError::new(
        DuskErrorCode::FormatUnsupported,
        "error.llm.unexpected_content_type",
        detail,
        false,
    )
}

fn map_inline_error_value(error_val: &Value, api_key: &SecretApiKey) -> DuskError {
    let numeric_status = error_val
        .get("code")
        .and_then(Value::as_u64)
        .or_else(|| error_val.get("status").and_then(Value::as_u64))
        .and_then(|c| u16::try_from(c).ok())
        .filter(|&c| (400..=599).contains(&c));

    let code_str = error_val.get("code").and_then(Value::as_str).unwrap_or("");
    let type_str = error_val.get("type").and_then(Value::as_str).unwrap_or("");
    let msg = error_val
        .get("message")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| error_val.to_string());

    let status_hint =
        numeric_status.unwrap_or_else(|| infer_status_from_error_labels(code_str, type_str));
    map_http_status_error(status_hint, &msg, api_key)
}

fn infer_status_from_error_labels(code: &str, err_type: &str) -> u16 {
    let combined = format!("{code} {err_type}").to_ascii_lowercase();
    if combined.contains("invalid_api_key")
        || combined.contains("authentication")
        || combined.contains("unauthorized")
        || combined.contains("permission")
    {
        401
    } else if combined.contains("rate_limit")
        || combined.contains("quota")
        || combined.contains("too_many_requests")
    {
        429
    } else if combined.contains("timeout") {
        504
    } else if combined.contains("invalid_request") || combined.contains("bad_request") {
        400
    } else {
        502
    }
}

/// Processes one SSE event's `data` payload. Returns `Ok(true)` when `[DONE]` was received.
async fn handle_sse_data(
    event_name: Option<&str>,
    raw_data: &str,
    api_key: &SecretApiKey,
    think_splitter: &mut ThinkTagSplitter,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<bool, DuskError> {
    let is_error_event = event_name.is_some_and(|e| e.eq_ignore_ascii_case("error"));
    let data = raw_data.trim();
    if data.is_empty() {
        if is_error_event {
            return Err(map_http_status_error(
                502,
                "upstream SSE error event",
                api_key,
            ));
        }
        return Ok(false);
    }

    if data == "[DONE]" {
        flush_splitter(think_splitter, tx, cancel).await?;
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
                sanitize_secret_text(&format!("malformed OpenAI SSE JSON: {err}"), api_key);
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

    if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
        let prompt_tokens = usage
            .get("prompt_tokens")
            .and_then(Value::as_u64)
            .or_else(|| usage.get("input_tokens").and_then(Value::as_u64))
            .and_then(|v| u32::try_from(v).ok());
        let completion_tokens = usage
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .or_else(|| usage.get("output_tokens").and_then(Value::as_u64))
            .and_then(|v| u32::try_from(v).ok());

        if let (Some(p), Some(c)) = (prompt_tokens, completion_tokens) {
            send_chunk(
                tx,
                LlmStreamChunk::Usage {
                    prompt_tokens: p,
                    completion_tokens: c,
                },
                cancel,
            )
            .await?;
        }
    }

    if let Some(delta) = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("delta"))
        .and_then(Value::as_object)
    {
        let reasoning = delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                delta
                    .get("reasoning")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            });

        if let Some(reasoning_text) = reasoning {
            send_chunk(
                tx,
                LlmStreamChunk::ReasoningDelta(reasoning_text.to_owned()),
                cancel,
            )
            .await?;
        }

        if let Some(content) = delta
            .get("content")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            for seg in think_splitter.push(content) {
                emit_segment(seg, tx, cancel).await?;
            }
        }
    }

    Ok(false)
}

async fn flush_splitter(
    think_splitter: &mut ThinkTagSplitter,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<(), DuskError> {
    for seg in think_splitter.finish() {
        emit_segment(seg, tx, cancel).await?;
    }
    Ok(())
}

async fn emit_segment(
    seg: SplitSegment,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<(), DuskError> {
    let chunk = match seg {
        SplitSegment::Reasoning(text) => LlmStreamChunk::ReasoningDelta(text),
        SplitSegment::Content(text) => LlmStreamChunk::ContentDelta(text),
    };
    send_chunk(tx, chunk, cancel).await
}

async fn send_chunk(
    tx: &mpsc::Sender<LlmStreamChunk>,
    chunk: LlmStreamChunk,
    cancel: &CancellationToken,
) -> Result<(), DuskError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(cancelled_error()),
        res = tx.send(chunk) => res.map_err(|_| cancelled_error()),
    }
}
