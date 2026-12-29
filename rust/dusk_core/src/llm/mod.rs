//! LLM HTTP & SSE streaming clients with cooperative cancellation and secret redaction.
//!
//! Aligned with `docs/ARCHITECTURE.md` §4–§5, `docs/ST_COMPAT_SPEC.md` §6.2,
//! and Milestone v0.1 Tasks V1-5 (OpenAI-compatible) & V1-6 (Anthropic Claude & Google Gemini).

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use reqwest::{redirect::Policy, Client, Url};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::domain::common::{DuskError, DuskErrorCode};

pub mod claude;
pub mod discovery;
pub mod gemini;
pub mod github_avatar;
pub mod hitokoto;
pub mod openai;
pub mod provider;
pub mod reasoning;
pub mod stream;

pub use claude::{
    normalize_claude_messages_url, ClaudeClientConfig, ClaudeProvider, DEFAULT_ANTHROPIC_VERSION,
    SYNTHETIC_USER_TURN,
};
pub use discovery::{
    list_provider_models, list_provider_models_with_config, normalize_claude_models_url,
    normalize_gemini_generate_url, normalize_gemini_models_url, normalize_openai_models_url,
    verify_provider_connection, verify_provider_connection_with_config, DiscoveryClientConfig,
    ListModelsResult, ProviderModelInfo, ProviderProbeRequest, ProviderVerifyMode,
    ProviderVerifyResult,
};
pub use gemini::{
    normalize_gemini_stream_url, GeminiClientConfig, GeminiProvider, SYNTHETIC_CONTINUE_TURN,
};
pub use github_avatar::{avatars_cache_dir, fetch_github_avatar};
pub use hitokoto::{fetch_hitokoto, fetch_hitokoto_from_url, HitokotoQuote, DEFAULT_HITOKOTO_URL};
pub use openai::{
    normalize_openai_chat_completions_url, OpenAiClientConfig, OpenAiCompatibleProvider,
};
pub use provider::{
    cancelled_error, map_http_status_error, map_reqwest_error, sanitize_secret_text, LlmProvider,
    LlmProviderKind, LlmRequest, LlmStreamChunk, LlmStreamFuture, SecretApiKey,
};
pub use reasoning::{
    apply_claude_reasoning, apply_gemini_reasoning, apply_openai_reasoning,
    default_budget_for_effort, resolve_dialect, resolve_reasoning, ReasoningOverride,
    ResolvedReasoning,
};
pub use stream::{
    SplitSegment, SseEvent, SseParser, ThinkTagSplitter, MAX_SSE_EVENT_BYTES, MAX_SSE_LINE_BYTES,
};

/// Maximum bytes read from an error or unexpected JSON response body to avoid OOM.
pub(crate) const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// Hard upper bound on total time spent draining a non-streaming error response body.
pub(crate) const MAX_ERROR_BODY_READ_TIMEOUT: Duration = Duration::from_secs(5);

fn shared_openai_provider() -> Result<OpenAiCompatibleProvider, DuskError> {
    static SHARED: OnceLock<Mutex<Option<OpenAiCompatibleProvider>>> = OnceLock::new();
    let cache = SHARED.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().map_err(|_| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.client_cache_poisoned",
            "internal HTTP client cache mutex poisoned",
            false,
        )
    })?;
    if let Some(provider) = guard.as_ref() {
        return Ok(provider.clone());
    }
    let created = OpenAiCompatibleProvider::new()?;
    *guard = Some(created.clone());
    Ok(created)
}

fn shared_claude_provider() -> Result<ClaudeProvider, DuskError> {
    static SHARED: OnceLock<Mutex<Option<ClaudeProvider>>> = OnceLock::new();
    let cache = SHARED.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().map_err(|_| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.client_cache_poisoned",
            "internal HTTP client cache mutex poisoned",
            false,
        )
    })?;
    if let Some(provider) = guard.as_ref() {
        return Ok(provider.clone());
    }
    let created = ClaudeProvider::new()?;
    *guard = Some(created.clone());
    Ok(created)
}

fn shared_gemini_provider() -> Result<GeminiProvider, DuskError> {
    static SHARED: OnceLock<Mutex<Option<GeminiProvider>>> = OnceLock::new();
    let cache = SHARED.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().map_err(|_| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.client_cache_poisoned",
            "internal HTTP client cache mutex poisoned",
            false,
        )
    })?;
    if let Some(provider) = guard.as_ref() {
        return Ok(provider.clone());
    }
    let created = GeminiProvider::new()?;
    *guard = Some(created.clone());
    Ok(created)
}

/// Unified streaming dispatch entry point across all configured v0.1 LLM providers.
///
/// Reuses per-protocol HTTP/TLS connection pools across requests.
pub async fn stream_llm(
    req: LlmRequest,
    cancel: CancellationToken,
    tx: mpsc::Sender<LlmStreamChunk>,
) -> Result<(), DuskError> {
    match req.provider {
        LlmProviderKind::OpenAiCompatible => {
            let provider = shared_openai_provider()?;
            provider.stream_chat(&req, cancel, tx).await
        }
        LlmProviderKind::Claude => {
            let provider = shared_claude_provider()?;
            provider.stream_chat(&req, cancel, tx).await
        }
        LlmProviderKind::Gemini => {
            let provider = shared_gemini_provider()?;
            provider.stream_chat(&req, cancel, tx).await
        }
    }
}

pub(crate) fn build_http_client(
    connect_timeout: Duration,
    no_proxy: bool,
) -> Result<Client, DuskError> {
    // Disable automatic redirects so auth headers (`Authorization`, `x-api-key`, `x-goog-api-key`)
    // can never be forwarded to a cross-origin or downgraded HTTP redirect target.
    let mut builder = Client::builder()
        .connect_timeout(connect_timeout)
        .redirect(Policy::none());
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.client_init_failed",
            format!("failed to build HTTP client: {err}"),
            false,
        )
    })
}

pub(crate) fn validate_common_request(req: &LlmRequest) -> Result<(), DuskError> {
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

pub(crate) fn parse_base_http_url(raw_base_url: &str) -> Result<Url, DuskError> {
    let trimmed = raw_base_url.trim();
    if trimmed.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url must not be empty",
            false,
        ));
    }

    let url = Url::parse(trimmed).map_err(|_| {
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

    Ok(url)
}

pub(crate) fn build_secret_header_value(raw_secret: &str) -> Result<HeaderValue, DuskError> {
    let mut val = HeaderValue::from_str(raw_secret.trim()).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_api_key",
            "API key contains invalid HTTP header characters",
            false,
        )
    })?;
    val.set_sensitive(true);
    Ok(val)
}

pub(crate) fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(val) = headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let lower = val.to_ascii_lowercase();
    lower.contains("application/json") && !lower.contains("text/event-stream")
}

/// Reads up to [`MAX_ERROR_BODY_BYTES`] from a non-streaming response body within a total deadline.
/// On timeout or mid-body read error, returns whatever snippet was already collected so callers
/// preserve the original HTTP status code instead of masking it with a generic transport error.
pub(crate) async fn read_bounded_error_body(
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

pub(crate) fn handle_unexpected_json_response(body: &str, api_key: &SecretApiKey) -> DuskError {
    if let Ok(parsed) = serde_json::from_str::<Value>(body) {
        if let Some(error_obj) = parsed.get("error").filter(|v| !v.is_null()) {
            return map_inline_error_value(error_obj, api_key);
        }
        if let Some(error_obj) = parsed
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("error"))
            .filter(|v| !v.is_null())
        {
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

pub(crate) fn map_inline_error_value(error_val: &Value, api_key: &SecretApiKey) -> DuskError {
    let numeric_status = error_val
        .get("code")
        .and_then(Value::as_u64)
        .or_else(|| error_val.get("status").and_then(Value::as_u64))
        .and_then(|c| u16::try_from(c).ok())
        .filter(|&c| (400..=599).contains(&c));

    let code_str = error_val.get("code").and_then(Value::as_str).unwrap_or("");
    let status_str = error_val
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let type_str = error_val.get("type").and_then(Value::as_str).unwrap_or("");
    let msg = error_val
        .get("message")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| error_val.to_string());

    let status_hint = numeric_status
        .unwrap_or_else(|| infer_status_from_error_labels(code_str, status_str, type_str));
    map_http_status_error(status_hint, &msg, api_key)
}

fn infer_status_from_error_labels(code: &str, status: &str, err_type: &str) -> u16 {
    let combined = format!("{code} {status} {err_type}").to_ascii_lowercase();
    if combined.contains("invalid_api_key")
        || combined.contains("authentication")
        || combined.contains("unauthenticated")
        || combined.contains("unauthorized")
        || combined.contains("permission")
    {
        401
    } else if combined.contains("rate_limit")
        || combined.contains("quota")
        || combined.contains("too_many_requests")
        || combined.contains("resource_exhausted")
    {
        429
    } else if combined.contains("timeout") || combined.contains("deadline_exceeded") {
        504
    } else if combined.contains("invalid_request")
        || combined.contains("invalid_argument")
        || combined.contains("bad_request")
        || combined.contains("not_found")
        || combined.contains("request_too_large")
    {
        400
    } else if combined.contains("overloaded")
        || combined.contains("unavailable")
        || combined.contains("internal")
        || combined.contains("api_error")
    {
        503
    } else {
        502
    }
}

pub(crate) async fn send_chunk(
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
