//! Abstract asynchronous storage backend trait and path helpers for multi-device sync.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5.1–§5.2.
//! Uses explicit `BoxFuture` returns so [`SyncBackend`] is dyn-compatible (`&dyn SyncBackend`)
//! without introducing an `async-trait` dependency.

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::domain::common::{DuskError, DuskErrorCode};

/// Boxed, `Send` future returned by object-safe [`SyncBackend`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Metadata returned for a remote sync object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteObjectMeta {
    /// Canonical relative path (e.g. `"vault/characters/0195a3b0.json"`).
    pub path: String,
    /// Server-provided entity tag (`ETag`), if any (may be strong or weak).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
}

/// Verified concurrency mode selected after probing a remote backend's CAS capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncConcurrencyMode {
    /// Strong ETags + `If-None-Match: *` + `If-Match` all verified on live server.
    NativeCas,
    /// Backend lacks reliable conditional writes; uses immutable per-device manifests.
    #[default]
    ImmutableManifestLog,
    /// Backend permits reading/listing but rejects writes (read-only client).
    SingleWriterReadOnly,
}

/// Precondition header attached to a [`SyncBackend::put`] request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutCondition {
    /// Unconditional write (used only during capability probing or immutable manifest uploads).
    Unconditional,
    /// Create-only semantics (`If-None-Match: *`).
    IfNoneMatchAny,
    /// Optimistic compare-and-swap update (`If-Match: <etag>`).
    IfMatch(String),
}

/// Structured backend transport error normalized into [`DuskError`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SyncBackendError {
    /// HTTP 412 Precondition Failed / 409 Conflict.
    #[error("sync precondition failed: {detail}")]
    PreconditionFailed { detail: String },
    /// HTTP 404 Not Found.
    #[error("remote object not found: {path}")]
    NotFound { path: String },
    /// HTTP 401 / 403 authentication or authorization failure.
    #[error("sync authentication failed: {detail}")]
    AuthFailed { detail: String },
    /// HTTP 429 / 503 rate limiting or transient unavailability.
    #[error("sync rate limited: {detail}")]
    RateLimited {
        detail: String,
        retry_after_secs: Option<u64>,
    },
    /// Server rejected conditional headers (e.g., OSS HTTP 400 / 501).
    #[error("sync backend does not support conditional request: {detail}")]
    UnsupportedCondition { detail: String },
    /// Server allows reads/lists but denies writes.
    #[error("sync backend is read-only: {detail}")]
    ReadOnly { detail: String },
    /// Network timeout or connectivity issue.
    #[error("sync network error: {detail}")]
    Network { detail: String, retryable: bool },
    /// Invalid or unsafe remote path.
    #[error("invalid remote sync path: {detail}")]
    InvalidPath { detail: String },
    /// Unexpected HTTP/XML protocol response.
    #[error("sync protocol error: {detail}")]
    Protocol { detail: String },
}

impl From<SyncBackendError> for DuskError {
    fn from(err: SyncBackendError) -> Self {
        match err {
            SyncBackendError::PreconditionFailed { detail } => DuskError::new(
                DuskErrorCode::SyncConflict,
                "error.sync.precondition_failed",
                detail,
                true,
            ),
            SyncBackendError::NotFound { path } => DuskError::new(
                DuskErrorCode::NotFound,
                "error.sync.not_found",
                format!("remote object not found: {path}"),
                false,
            ),
            SyncBackendError::AuthFailed { detail } => DuskError::new(
                DuskErrorCode::AuthFailed,
                "error.sync.auth_failed",
                detail,
                false,
            ),
            SyncBackendError::RateLimited {
                detail,
                retry_after_secs,
            } => {
                let full_detail = match retry_after_secs {
                    Some(secs) => format!("{detail} (retry after {secs}s)"),
                    None => detail,
                };
                DuskError::new(
                    DuskErrorCode::RateLimited,
                    "error.sync.rate_limited",
                    full_detail,
                    true,
                )
            }
            SyncBackendError::UnsupportedCondition { detail } => DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.sync.unsupported_condition",
                detail,
                false,
            ),
            SyncBackendError::ReadOnly { detail } => DuskError::new(
                DuskErrorCode::AuthFailed,
                "error.sync.read_only",
                detail,
                false,
            ),
            SyncBackendError::Network { detail, retryable } => DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.sync.network",
                detail,
                retryable,
            ),
            SyncBackendError::InvalidPath { detail } => DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.sync.invalid_path",
                detail,
                false,
            ),
            SyncBackendError::Protocol { detail } => DuskError::new(
                DuskErrorCode::ProviderError,
                "error.sync.protocol",
                detail,
                false,
            ),
        }
    }
}

/// Unified asynchronous interface implemented by WebDAV, S3, and in-memory test backends.
pub trait SyncBackend: Send + Sync {
    /// Lists all object entries under `prefix` (recursive relative to `prefix`).
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>>;

    /// Fetches metadata for a single remote object, returning `Ok(None)` when absent.
    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>>;

    /// Downloads raw object bytes for `path`.
    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>>;

    /// Uploads `bytes` to `path` with the requested optimistic concurrency precondition.
    fn put(
        &self,
        path: &str,
        bytes: Vec<u8>,
        condition: PutCondition,
    ) -> BoxFuture<'_, Result<RemoteObjectMeta, DuskError>>;

    /// Deletes `path`, optionally guarded by `If-Match: <expected_etag>`.
    fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> BoxFuture<'_, Result<(), DuskError>>;
}

fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn validate_and_join_remote_segments(raw: &str, allow_empty: bool) -> Result<String, DuskError> {
    if raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err(SyncBackendError::InvalidPath {
            detail: format!("remote path '{raw}' contains backslash or control character"),
        }
        .into());
    }
    let trimmed = raw.trim_matches('/');
    if has_windows_drive_prefix(trimmed) {
        return Err(SyncBackendError::InvalidPath {
            detail: format!("remote path '{raw}' must not contain a drive prefix"),
        }
        .into());
    }

    let mut segments = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return Err(SyncBackendError::InvalidPath {
                detail: format!("remote path '{raw}' contains disallowed segment '{seg}'"),
            }
            .into());
        }
        segments.push(seg);
    }

    if segments.is_empty() && !allow_empty {
        return Err(SyncBackendError::InvalidPath {
            detail: format!("remote object path '{raw}' must not be empty"),
        }
        .into());
    }

    Ok(segments.join("/"))
}

/// Normalizes a remote object path, stripping redundant `/` and rejecting `..`, `.`, `\`,
/// control characters, drive prefixes, and empty paths.
pub fn normalize_remote_path(raw: &str) -> Result<String, DuskError> {
    validate_and_join_remote_segments(raw, false)
}

/// Normalizes a remote listing prefix (identical safety rules to [`normalize_remote_path`],
/// except an empty prefix is permitted to list the vault root).
pub fn normalize_remote_prefix(raw: &str) -> Result<String, DuskError> {
    validate_and_join_remote_segments(raw, true)
}
