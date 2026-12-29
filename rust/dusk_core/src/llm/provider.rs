//! Unified LLM provider trait, request/chunk contracts, secret key wrapper, and error redaction.
//!
//! Security invariants (`AGENTS.md` §3 & `docs/ARCHITECTURE.md` §4.4 / §5):
//! - [`SecretApiKey`] zeroizes its buffer on drop and redacts itself in `Debug` output.
//! - All HTTP/transport errors pass through [`sanitize_secret_text`] so API keys,
//!   `Authorization` / `x-api-key` / `x-goog-api-key` / `Cookie` headers, URL userinfo,
//!   and credential query parameters can never leak into logs or [`DuskError::detail`].

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::domain::preset::SamplingParams;
use crate::engine::prompt_build::AssembledMessage;
use crate::llm::reasoning::ResolvedReasoning;

/// Maximum sanitized detail snippet retained from upstream error payloads.
const MAX_ERROR_DETAIL_BYTES: usize = 512;

/// In-memory API key wrapper that wipes its buffer on drop and never prints plaintext in `Debug`.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretApiKey(String);

impl SecretApiKey {
    /// Wraps a raw API key string for transient in-memory request use.
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Returns the raw secret slice for constructing outbound auth headers or redacting errors.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Returns `true` when the key is empty or whitespace-only (e.g., local unauthenticated hosts).
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for SecretApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretApiKey([REDACTED])")
    }
}

/// Supported LLM wire protocol families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProviderKind {
    OpenAiCompatible,
    Gemini,
    Claude,
}

/// Provider-agnostic streaming chat completion request.
#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub provider: LlmProviderKind,
    pub base_url: String,
    pub api_key: SecretApiKey,
    pub model_id: String,
    pub messages: Vec<AssembledMessage>,
    pub sampling: SamplingParams,
    pub max_response_tokens: u32,
    pub reasoning: Option<ResolvedReasoning>,
}

/// Unified incremental event emitted by every [`LlmProvider`] implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmStreamChunk {
    ReasoningDelta(String),
    ContentDelta(String),
    Usage {
        prompt_tokens: u32,
        completion_tokens: u32,
        cached_prompt_tokens: Option<u32>,
        reasoning_tokens: Option<u32>,
    },
    Done,
}

/// Boxed `Send` future returned by [`LlmProvider::stream_chat`] (object-safe without extra crates).
pub type LlmStreamFuture<'a> = Pin<Box<dyn Future<Output = Result<(), DuskError>> + Send + 'a>>;

/// Core streaming adapter trait shared by OpenAI-compatible, Gemini, and Claude providers.
pub trait LlmProvider: Send + Sync {
    fn stream_chat<'a>(
        &'a self,
        req: &'a LlmRequest,
        cancel: CancellationToken,
        tx: mpsc::Sender<LlmStreamChunk>,
    ) -> LlmStreamFuture<'a>;
}

/// Constructs the canonical cooperative-cancellation [`DuskError`].
pub fn cancelled_error() -> DuskError {
    DuskError::new(
        DuskErrorCode::Cancelled,
        "error.llm.cancelled",
        "LLM generation stream cancelled",
        false,
    )
}

/// Redacts `api_key`, auth headers (`Authorization`, `x-api-key`, `x-goog-api-key`, `Cookie`),
/// `Bearer` tokens, URL userinfo credentials, and credential query parameters from `text`,
/// truncating safely at a UTF-8 boundary.
pub fn sanitize_secret_text(text: &str, api_key: &SecretApiKey) -> String {
    let mut sanitized = text.to_owned();

    let raw = api_key.expose_secret();
    let trimmed = raw.trim();
    if !trimmed.is_empty() {
        sanitized = sanitized.replace(raw, "[REDACTED]");
        if trimmed != raw {
            sanitized = sanitized.replace(trimmed, "[REDACTED]");
        }
    }

    sanitized = redact_url_userinfo(&sanitized);
    sanitized = redact_bearer_tokens(&sanitized);
    sanitized = redact_header_values(&sanitized, "authorization:");
    sanitized = redact_header_values(&sanitized, "x-api-key:");
    sanitized = redact_header_values(&sanitized, "x-goog-api-key:");
    sanitized = redact_header_values(&sanitized, "set-cookie:");
    sanitized = redact_header_values(&sanitized, "cookie:");
    sanitized = redact_query_keys(&sanitized);

    truncate_utf8(&sanitized, MAX_ERROR_DETAIL_BYTES)
}

/// Maps a non-2xx HTTP status code and response body to a sanitized structured [`DuskError`].
pub fn map_http_status_error(status: u16, body: &str, api_key: &SecretApiKey) -> DuskError {
    let snippet = sanitize_secret_text(body.trim(), api_key);
    let detail = if snippet.is_empty() {
        format!("upstream HTTP {status}")
    } else {
        format!("upstream HTTP {status}: {snippet}")
    };

    match status {
        401 | 403 => DuskError::new(
            DuskErrorCode::AuthFailed,
            "error.llm.auth_failed",
            detail,
            false,
        ),
        429 => DuskError::new(
            DuskErrorCode::RateLimited,
            "error.llm.rate_limited",
            detail,
            true,
        ),
        408 | 504 => DuskError::new(
            DuskErrorCode::NetworkTimeout,
            "error.llm.timeout",
            detail,
            true,
        ),
        500..=599 => DuskError::new(
            DuskErrorCode::ProviderError,
            "error.llm.provider_server_error",
            detail,
            true,
        ),
        _ => DuskError::new(
            DuskErrorCode::ProviderError,
            "error.llm.provider_client_error",
            detail,
            false,
        ),
    }
}

/// Maps a [`reqwest::Error`] into a sanitized [`DuskError`] without leaking URL queries or keys.
pub fn map_reqwest_error(err: &reqwest::Error, api_key: &SecretApiKey) -> DuskError {
    let raw = err.to_string();
    let detail = sanitize_secret_text(&raw, api_key);

    if err.is_timeout() {
        DuskError::new(
            DuskErrorCode::NetworkTimeout,
            "error.llm.timeout",
            detail,
            true,
        )
    } else if err.is_connect() {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.llm.network_unreachable",
            detail,
            true,
        )
    } else {
        DuskError::new(
            DuskErrorCode::ProviderError,
            "error.llm.transport_error",
            detail,
            true,
        )
    }
}

fn redact_url_userinfo(input: &str) -> String {
    if !input.contains("://") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let Some(rel) = input[cursor..].find("://") else {
            out.push_str(&input[cursor..]);
            break;
        };
        let authority_start = cursor + rel + 3;
        out.push_str(&input[cursor..authority_start]);

        let authority_end = input[authority_start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')'))
            .map_or(input.len(), |offset| authority_start + offset);
        let authority = &input[authority_start..authority_end];

        if let Some(at_pos) = authority.rfind('@') {
            out.push_str("[REDACTED]@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(authority);
        }
        cursor = authority_end;
    }

    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer";
    if !lower.contains(needle) {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(needle) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let match_start = cursor + rel;
        let after_word = match_start + needle.len();
        let left_boundary_ok =
            match_start == 0 || !input.as_bytes()[match_start - 1].is_ascii_alphanumeric();

        // Require at least one horizontal whitespace (` ` or `\t`) after `bearer`.
        let ws_len = input[after_word..]
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();

        if !left_boundary_ok || ws_len == 0 {
            out.push_str(&input[cursor..after_word]);
            cursor = after_word;
            continue;
        }

        let token_start = after_word + ws_len;
        out.push_str(&input[cursor..token_start]);

        let token_end = input[token_start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | '}'))
            .map_or(input.len(), |offset| token_start + offset);

        if token_end > token_start {
            out.push_str("[REDACTED]");
        }
        cursor = token_end;
    }
    out
}

fn redact_header_values(input: &str, header_prefix_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains(header_prefix_lower) {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(header_prefix_lower) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let match_start = cursor + rel;
        let val_start = match_start + header_prefix_lower.len();
        let left_boundary_ok = match_start == 0
            || !matches!(
                input.as_bytes()[match_start - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_'
            );
        if !left_boundary_ok {
            out.push_str(&input[cursor..val_start]);
            cursor = val_start;
            continue;
        }

        out.push_str(&input[cursor..val_start]);
        let line_end = input[val_start..]
            .find(['\r', '\n'])
            .map_or(input.len(), |offset| val_start + offset);
        out.push_str(" [REDACTED]");
        cursor = line_end;
    }
    out
}

fn redact_query_keys(input: &str) -> String {
    let mut out = input.to_owned();
    for param in [
        "access_token=",
        "api_key=",
        "api-key=",
        "apikey=",
        "token=",
        "key=",
    ] {
        let cur_lower = out.to_ascii_lowercase();
        if !cur_lower.contains(param) {
            continue;
        }
        let mut rebuilt = String::with_capacity(out.len());
        let mut cursor = 0usize;
        while cursor < out.len() {
            let Some(rel) = cur_lower[cursor..].find(param) else {
                rebuilt.push_str(&out[cursor..]);
                break;
            };
            let start = cursor + rel;
            let preceded_by_sep = start == 0
                || matches!(
                    out.as_bytes()[start - 1],
                    b'?' | b'&' | b';' | b' ' | b'(' | b'"' | b'\''
                );
            let val_start = start + param.len();
            if !preceded_by_sep {
                rebuilt.push_str(&out[cursor..val_start]);
                cursor = val_start;
                continue;
            }
            rebuilt.push_str(&out[cursor..val_start]);
            let val_end = out[val_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, '&' | '#' | '"' | '\'' | ')'))
                .map_or(out.len(), |offset| val_start + offset);
            if val_end > val_start {
                rebuilt.push_str("[REDACTED]");
            }
            cursor = val_end;
        }
        out = rebuilt;
    }
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    let mut truncated = input[..end].to_owned();
    truncated.push_str("...[truncated]");
    truncated
}
