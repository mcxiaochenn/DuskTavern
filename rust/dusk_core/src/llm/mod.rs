//! LLM HTTP & SSE streaming clients with cooperative cancellation and secret redaction.
//!
//! Aligned with `docs/ARCHITECTURE.md` §4–§5, `docs/ST_COMPAT_SPEC.md` §6.2,
//! and Milestone v0.1 Task V1-5 (OpenAI-compatible SSE; Gemini/Claude follow in Task V1-6).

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

/// Unified streaming dispatch entry point across configured LLM providers.
///
/// OpenAI-compatible streaming is implemented in Task V1-5; native Gemini and Claude
/// adapters will be wired into this dispatcher in Task V1-6.
pub async fn stream_llm(
    req: LlmRequest,
    cancel: CancellationToken,
    tx: mpsc::Sender<LlmStreamChunk>,
) -> Result<(), DuskError> {
    match req.provider {
        LlmProviderKind::OpenAiCompatible => {
            let provider = OpenAiCompatibleProvider::new()?;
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
