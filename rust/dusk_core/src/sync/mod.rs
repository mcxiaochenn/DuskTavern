//! Multi-device incremental synchronization module.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5–§6 and `docs/plans/v0.3-execution-plan.md` TASK 6:
//! - [`backend`]: Object-safe async [`SyncBackend`] trait (no `async-trait` dependency),
//!   [`RemoteObjectMeta`], [`PutCondition`], [`SyncConcurrencyMode`], [`SyncBackendError`], and
//!   strict remote path normalization helpers.
//! - [`envelope`]: Plaintext `envelope_version: 0` pass-through codec and hard v0.4 E2EE block gate.
//! - [`probe`]: Mandatory 4-step live CAS capability probe with guaranteed cleanup and explicit
//!   degradation detection.

pub mod backend;
pub mod envelope;
pub mod probe;

pub use backend::{
    normalize_remote_path, normalize_remote_prefix, BoxFuture, PutCondition, RemoteObjectMeta,
    SyncBackend, SyncBackendError, SyncConcurrencyMode,
};
pub use envelope::{
    decode_payload, encode_payload, ensure_plaintext_vault_compatible, ENVELOPE_MAGIC_V1,
};
pub use probe::{is_strong_etag, probe_backend_capabilities, BackendCapabilityReport};
