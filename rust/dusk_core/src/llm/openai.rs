//! OpenAI-compatible Chat Completions SSE streaming client (`/v1/chat/completions`).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §6.2 and `docs/plans/v0.1-mvp-plan.md` Task V1-5:
//! - Uses `reqwest` with `rustls-tls-webpki-roots` (Android arm64 ready without OpenSSL).
//! - Normalizes user-supplied `base_url` values without duplicating `/v1`.
//! - Streams `delta.reasoning_content` (and `delta.reasoning`) plus inline `<think>...</think>`
//!   tag splitting into unified [`LlmStreamChunk`] events.
//! - Enforces cooperative [`CancellationToken`] termination across connect, header, error-body,
//!   and streaming phases, immediately dropping the underlying TCP stream on cancel.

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

/// Default idle read timeout between consecutive SSE chunks.
pub const DEFAULT_CHUNK_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum bytes read from a non-2xx HTTP error response body to avoid OOM.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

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
            model_id = %req.model_id,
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
            res = send_fut => {
                res.map_err(|err| map_reqwest_error(&err, &req.api_key))?
            }
        };

        let status = response.status();
        if !status.is_success() {
            let err_body =
                read_bounded_error_body(response, &cancel, self.config.chunk_timeout, &req.api_key)
                    .await?;
            return Err(map_http_status_error(
                status.as_u16(),
                &err_body,
                &req.api_key,
            ));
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
    Ok(url)
}

fn has_trailing_version_segment(clean_path: &str) -> bool {
    let Some(last_seg) = clean_path.rsplit('/').next() else {
        return false;
    };
    let Some(digits) = last_seg.strip_prefix('v').or_else(|| last_seg.strip_prefix('V')) else {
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
    body.insert("model".to_owned(), Value::String(req.model_id.clone()));
    body.insert("messages".to_owned(), Value::Array(messages));
    body.insert("stream".to_owned(), Value::Bool(true));
    body.insert(
        "max_tokens".to_owned(),
        Value::from(req.max_response_tokens),
    );

    if include_stream_usage {
        body.insert("stream_options".to_owned(), json!({ "include_usage": true }));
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
    if !req.sampling.stop_sequences.is_empty() {
        body.insert("stop".to_owned(), json!(req.sampling.stop_sequences));
    }

    Value::Object(body)
}

async fn read_bounded_error_body(
    response: reqwest::Response,
    cancel: &CancellationToken,
    chunk_timeout: Duration,
    api_key: &SecretApiKey,
) -> Result<String, DuskError> {
    let mut stream = response.bytes_stream();
    let mut collected = Vec::new();

    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                drop(stream);
                return Err(cancelled_error());
            }
            timed = tokio::time::timeout(chunk_timeout, stream.next()) => {
                match timed {
                    Ok(item) => item,
                    Err(_) => break,
                }
            }
        };

        let Some(chunk_res) = next else {
            break;
        };

        let chunk = match chunk_res {
            Ok(c) => c,
            Err(err) => return Err(map_reqwest_error(&err, api_key)),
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

/// Processes one SSE `data` payload. Returns `Ok(true)` when `[DONE]` was received.
async fn handle_sse_data(
    raw_data: &str,
    api_key: &SecretApiKey,
    think_splitter: &mut ThinkTagSplitter,
    tx: &mpsc::Sender<LlmStreamChunk>,
    cancel: &CancellationToken,
) -> Result<bool, DuskError> {
    let data = raw_data.trim();
    if data.is_empty() {
        return Ok(false);
    }

    if data == "[DONE]" {
        flush_splitter(think_splitter, tx, cancel).await?;
        send_chunk(tx, LlmStreamChunk::Done, cancel).await?;
        return Ok(true);
    }

    let parsed: Value = serde_json::from_str(data).map_err(|err| {
        let detail = sanitize_secret_text(&format!("malformed OpenAI SSE JSON: {err}"), api_key);
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.llm.invalid_sse_json",
            detail,
            false,
        )
    })?;

    if let Some(error_obj) = parsed.get("error").filter(|v| !v.is_null()) {
        let status_hint = error_obj
            .get("code")
            .and_then(Value::as_u64)
            .and_then(|c| u16::try_from(c).ok())
            .or_else(|| {
                error_obj
                    .get("status")
                    .and_then(Value::as_u64)
                    .and_then(|c| u16::try_from(c).ok())
            })
            .unwrap_or(502);
        let msg = error_obj
            .get("message")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| error_obj.to_string());
        return Err(map_http_status_error(status_hint, &msg, api_key));
    }

    if let Some(usage) = parsed.get("usage").and_then(Value::as_object) {
        let prompt_tokens = usage
            .get("prompt_tokens")
            .or_else(|| usage.get("input_tokens"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let completion_tokens = usage
            .get("completion_tokens")
            .or_else(|| usage.get("output_tokens"))
            .and_then(Value::as_u64)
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
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            send_chunk(
                tx,
                LlmStreamChunk::ReasoningDelta(reasoning.to_owned()),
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
