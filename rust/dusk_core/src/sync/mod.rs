//! Multi-device incremental synchronization module.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5–§6 and `docs/plans/v0.3-execution-plan.md` TASK 6–7:
//! - [`backend`]: Object-safe async [`SyncBackend`] trait (no `async-trait` dependency),
//!   [`RemoteObjectMeta`], [`PutCondition`], [`SyncConcurrencyMode`], [`SyncBackendError`], and
//!   strict remote path normalization helpers.
//! - [`envelope`]: Plaintext `envelope_version: 0` pass-through codec and hard v0.4 E2EE block gate.
//! - [`probe`]: Mandatory 4-step live CAS capability probe with guaranteed cleanup and explicit
//!   degradation detection.
//! - [`webdav`]: Cross-platform WebDAV client with shallow `PROPFIND Depth: 1`, namespace-tolerant
//!   XML parsing, Nutstore concurrency limiting, and `429`/`503` backoff retries.
//! - [`s3`]: Cross-platform S3-compatible client with pure-Rust AWS SigV4 signing,
//!   `ListObjectsV2` pagination, and OSS-style conditional write downgrade detection.

pub mod backend;
pub mod envelope;
pub(crate) mod http_util;
pub mod probe;
pub mod s3;
pub mod webdav;

pub use backend::{
    normalize_remote_path, normalize_remote_prefix, BoxFuture, PutCondition, RemoteObjectMeta,
    SyncBackend, SyncBackendError, SyncConcurrencyMode,
};
pub use envelope::{
    decode_payload, encode_payload, ensure_plaintext_vault_compatible, ENVELOPE_MAGIC_V1,
};
pub use probe::{is_strong_etag, probe_backend_capabilities, BackendCapabilityReport};
pub use s3::{
    build_canonical_query_string, format_amz_timestamps, sign_aws_v4, S3Backend, S3Config,
    SigV4Output, X_AMZ_CONTENT_SHA256, X_AMZ_DATE,
};
pub use webdav::{WebDavAuthScheme, WebDavBackend, WebDavConfig};
