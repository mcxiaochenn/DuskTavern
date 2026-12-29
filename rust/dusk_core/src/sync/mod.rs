//! Multi-device incremental synchronization module.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5–§6 and `docs/plans/v0.3-execution-plan.md` TASK 6–8:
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
//! - [`state`]: Atomic local sync baseline (`local/sync_state.json`) and CAS-less
//!   `ImmutableManifestLog` snapshot/manifest aggregation.
//! - [`conflict`]: Non-destructive three-way entity merger and strict 4-step chat/group-chat merger.
//! - [`gc`]: Device acknowledgement records and wall-clock-free safe tombstone GC.
//! - [`planner`]: End-to-end three-way incremental sync executor with CAS retries and cancellation.

pub mod backend;
pub mod conflict;
pub mod envelope;
pub mod gc;
pub(crate) mod http_util;
pub mod planner;
pub mod probe;
pub mod s3;
pub mod state;
pub mod webdav;

pub use backend::{
    normalize_remote_path, normalize_remote_prefix, BoxFuture, PutCondition, RemoteObjectMeta,
    SyncBackend, SyncBackendError, SyncConcurrencyMode,
};
pub use conflict::{
    compare_versions, compute_chat_summary, format_conflict_filename,
    format_corrupted_jsonl_filename, merge_chat_bundle, merge_entity_three_way,
    merge_group_chat_bundle, merge_messages_jsonl, resolve_active_leaf_msg_id,
    write_conflict_archive, ConflictArchiveRecord, EntityVersion, MergedChatBundle,
    MergedGroupChatBundle, MergedMessagesResult, MessagesSide, ThreeWayMergeInput,
    ThreeWayMergeOutcome, MERGE_PREVIEW_MAX_CHARS,
};
pub use envelope::{
    decode_payload, encode_payload, ensure_plaintext_vault_compatible, ENVELOPE_MAGIC_V1,
};
pub use gc::{
    can_physically_gc_tombstone, device_ack_object_path, revoke_sync_device, save_local_device_ack,
    DeviceAckRecord, GcPolicy, TombstoneRecord, DEFAULT_DEVICE_INACTIVE_TTL_DAYS,
    DEFAULT_TOMBSTONE_RETENTION_DAYS, DEVICE_ACK_DIR_PREFIX,
};
pub use planner::{run_sync, SyncOptions, SyncProgressEvent, SyncRunSummary};
pub use probe::{is_strong_etag, probe_backend_capabilities, BackendCapabilityReport};
pub use s3::{
    build_canonical_query_string, format_amz_timestamps, sign_aws_v4, S3Backend, S3Config,
    SigV4Output, X_AMZ_CONTENT_SHA256, X_AMZ_DATE,
};
pub use state::{
    commit_entry_baseline, compute_backend_fingerprint, load_sync_state, manifest_object_path,
    merge_device_manifests, remove_entry_baseline, save_sync_state_atomic, snapshot_object_path,
    sync_state_path, DeviceDeltaManifest, DeviceManifestEntry, SyncBaselineEntry, SyncState,
    MANIFEST_DIR_PREFIX, MANIFEST_SCHEMA_VERSION, SNAPSHOT_DIR_PREFIX, SYNC_STATE_FILE_NAME,
    SYNC_STATE_SCHEMA_VERSION,
};
pub use webdav::{WebDavAuthScheme, WebDavBackend, WebDavConfig};
