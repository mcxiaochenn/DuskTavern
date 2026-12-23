//! LLM HTTP & SSE streaming clients with cooperative cancellation and secret redaction.
//!
//! Aligned with `docs/ARCHITECTURE.md` §4–§5, `docs/ST_COMPAT_SPEC.md` §6.2,
//! and Milestone v0.1 Task V1-5 (OpenAI-compatible SSE; Gemini/Claude follow in Task V1-6).

use std::sync::{Mutex, OnceLock};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::domain::common::{DuskError, DuskErrorCode};

pub mod openai;
pub mod provider;
pub mod stream;

pub use openai::{
    normalize_openai_chat_completions_url, OpenAiClientConfig, OpenAiCompatibleProvider,
};
pub use provider::{
    cancelled_error, map_http_status_error, map_reqwest_error, sanitize_secret_text, LlmProvider,
    LlmProviderKind, LlmRequest, LlmStreamChunk, LlmStreamFuture, SecretApiKey,
};
pub use stream::{
    SplitSegment, SseEvent, SseParser, ThinkTagSplitter, MAX_SSE_EVENT_BYTES, MAX_SSE_LINE_BYTES,
};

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

/// Unified streaming dispatch entry point across configured LLM providers.
///
/// Reuses a shared HTTP/TLS connection pool for OpenAI-compatible requests.
/// Native Gemini and Claude adapters will be wired into this dispatcher in Task V1-6.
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
        LlmProviderKind::Gemini | LlmProviderKind::Claude => Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.llm.provider_not_implemented",
            format!(
                "provider {:?} native SSE adapter is scheduled for Task V1-6",
                req.provider
            ),
            false,
        )),
    }
}
