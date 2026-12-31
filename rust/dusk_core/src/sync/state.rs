//! Atomic local sync baseline state (`local/sync_state.json`) and CAS-less immutable manifest log.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.2, §5.2–§5.3 and TASK 8:
//! - [`SyncState`] NEVER stores passwords, tokens, or API keys.
//! - Every baseline mutation is written atomically (`tmp -> sync_all -> rename`) only after remote
//!   confirmation (2xx) or local persistence succeeds.
//! - When a backend lacks reliable native CAS (`SyncConcurrencyMode::ImmutableManifestLog`),
//!   devices append immutable delta manifests at
//!   `vault/meta/manifests/<device_id>/<seq:010>_<hlc>.json` pointing to content-addressed
//!   snapshots at `vault/meta/snapshots/<sha256[0..2]>/<sha256>.bin`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::{DuskError, DuskErrorCode, Hlc, CONTENT_HASH_PREFIX};
use crate::storage::vault::{atomic_write_json, validate_safe_id};
use crate::sync::backend::{normalize_remote_path, SyncConcurrencyMode};

/// Current schema version for `local/sync_state.json`.
pub const SYNC_STATE_SCHEMA_VERSION: u32 = 1;

/// File name under `local/`.
pub const SYNC_STATE_FILE_NAME: &str = "sync_state.json";

/// Current schema version for per-device immutable delta manifests.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Remote directory prefix for immutable per-device delta manifests.
pub const MANIFEST_DIR_PREFIX: &str = "vault/meta/manifests";

/// Remote directory prefix for immutable content-addressed snapshots.
pub const SNAPSHOT_DIR_PREFIX: &str = "vault/meta/snapshots";

fn default_sync_state_schema_version() -> u32 {
    SYNC_STATE_SCHEMA_VERSION
}

fn default_manifest_schema_version() -> u32 {
    MANIFEST_SCHEMA_VERSION
}

fn default_gc_epoch() -> u64 {
    1
}

/// Last-synced baseline metadata for a single vault-relative object path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBaselineEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_etag: Option<String>,
    pub base_content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_hlc: Option<String>,
    pub last_synced_at: String,
    /// Snapshot hashes already absorbed in `ImmutableManifestLog` mode to guarantee idempotent
    /// convergence without re-merging stale peer heads or generating duplicate manifests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub absorbed_snapshot_hashes: Vec<String>,
}

/// Local non-synced synchronization baseline persisted at `local/sync_state.json`.
///
/// Security invariant: this structure contains **no credentials or secrets**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    #[serde(default = "default_sync_state_schema_version")]
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_vault_id: Option<String>,
    #[serde(default)]
    pub backend_fingerprint: String,
    #[serde(default)]
    pub concurrency_mode: SyncConcurrencyMode,
    #[serde(default = "default_gc_epoch")]
    pub local_gc_epoch: u64,
    #[serde(default)]
    pub local_device_seq: u64,
    #[serde(default)]
    pub entries: BTreeMap<String, SyncBaselineEntry>,
}

impl Default for SyncState {
    fn default() -> Self {
        Self {
            schema_version: SYNC_STATE_SCHEMA_VERSION,
            remote_vault_id: None,
            backend_fingerprint: String::new(),
            concurrency_mode: SyncConcurrencyMode::ImmutableManifestLog,
            local_gc_epoch: 1,
            local_device_seq: 0,
            entries: BTreeMap::new(),
        }
    }
}

impl SyncState {
    /// Increments and returns the monotonic local device operation sequence number.
    pub fn next_device_seq(&mut self) -> u64 {
        self.local_device_seq = self.local_device_seq.saturating_add(1);
        self.local_device_seq
    }
}

/// Computes a non-secret deterministic backend fingerprint from protocol location metadata only.
///
/// Never pass passwords, access keys, secret keys, or tokens into this function.
pub fn compute_backend_fingerprint(
    scheme: &str,
    normalized_endpoint: &str,
    bucket_or_root: &str,
    root_prefix: &str,
) -> String {
    let mut hasher = Sha256::new();
    for part in [scheme, normalized_endpoint, bucket_or_root, root_prefix] {
        let trimmed = part.trim().trim_matches('/');
        hasher.update((trimmed.len() as u64).to_be_bytes());
        hasher.update(trimmed.as_bytes());
    }
    format!("{CONTENT_HASH_PREFIX}{}", hex::encode(hasher.finalize()))
}

/// Returns the absolute path to `local/sync_state.json`.
pub fn sync_state_path(local_root: &Path) -> PathBuf {
    local_root.join(SYNC_STATE_FILE_NAME)
}

/// Loads `local/sync_state.json`, returning a default empty state when absent.
pub fn load_sync_state(local_root: &Path) -> Result<SyncState, DuskError> {
    let path = sync_state_path(local_root);
    let raw = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(SyncState::default()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.sync.state_read_failed",
                format!("failed to read local/sync_state.json: {err}"),
                false,
            ));
        }
    };

    let state: SyncState = serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.sync.state_corrupted",
            format!("failed to parse local/sync_state.json: {err}"),
            false,
        )
    })?;

    if state.schema_version == 0 {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.sync.state_invalid_version",
            "local/sync_state.json schema_version must be >= 1",
            false,
        ));
    }
    if state.schema_version > SYNC_STATE_SCHEMA_VERSION {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.sync.state_unsupported_version",
            format!(
                "local/sync_state.json schema_version {} exceeds supported version {}",
                state.schema_version, SYNC_STATE_SCHEMA_VERSION
            ),
            false,
        ));
    }

    Ok(state)
}

/// Atomically persists `local/sync_state.json` via temp file + `sync_all()` + rename.
pub fn save_sync_state_atomic(local_root: &Path, state: &SyncState) -> Result<(), DuskError> {
    let path = sync_state_path(local_root);
    atomic_write_json(&path, state, "local/sync_state.json")
}

/// Atomically commits a single path's baseline entry into `local/sync_state.json`.
///
/// Leaves other entries and the in-memory `state` untouched if disk persistence fails.
pub fn commit_entry_baseline(
    local_root: &Path,
    state: &mut SyncState,
    rel_path: &str,
    entry: SyncBaselineEntry,
) -> Result<(), DuskError> {
    let normalized = normalize_remote_path(rel_path)?;
    let mut staged = state.clone();
    staged.entries.insert(normalized.clone(), entry.clone());
    save_sync_state_atomic(local_root, &staged)?;
    state.entries.insert(normalized, entry);
    Ok(())
}

/// Atomically removes a single path's baseline entry from `local/sync_state.json`.
pub fn remove_entry_baseline(
    local_root: &Path,
    state: &mut SyncState,
    rel_path: &str,
) -> Result<(), DuskError> {
    let normalized = normalize_remote_path(rel_path)?;
    if !state.entries.contains_key(&normalized) {
        return Ok(());
    }
    let mut staged = state.clone();
    staged.entries.remove(&normalized);
    save_sync_state_atomic(local_root, &staged)?;
    state.entries.remove(&normalized);
    Ok(())
}

/// One immutable snapshot pointer recorded inside a per-device delta manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceManifestEntry {
    pub rel_path: String,
    pub snapshot_object_path: String,
    pub content_hash: String,
    pub hlc: String,
    #[serde(default)]
    pub deleted: bool,
}

/// Append-only per-device manifest used when remote storage lacks native CAS support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceDeltaManifest {
    #[serde(default = "default_manifest_schema_version")]
    pub schema_version: u32,
    pub device_id: String,
    pub seq: u64,
    pub hlc: String,
    #[serde(default)]
    pub entries: Vec<DeviceManifestEntry>,
}

/// Builds the canonical immutable manifest path:
/// `vault/meta/manifests/<device_id>/<seq:010>_<hlc>.json`.
pub fn manifest_object_path(device_id: &str, seq: u64, hlc: &str) -> Result<String, DuskError> {
    validate_safe_id(device_id, "device_id")?;
    let parsed_hlc = Hlc::parse(hlc)?;
    Ok(format!(
        "{MANIFEST_DIR_PREFIX}/{device_id}/{seq:010}_{}.json",
        parsed_hlc.to_canonical_string()
    ))
}

/// Builds the canonical content-addressed snapshot path:
/// `vault/meta/snapshots/<sha256[0..2]>/<sha256>.bin`.
pub fn snapshot_object_path(content_hash: &str) -> Result<String, DuskError> {
    let digest = content_hash
        .strip_prefix(CONTENT_HASH_PREFIX)
        .unwrap_or(content_hash);
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_snapshot_hash",
            format!("snapshot content_hash '{content_hash}' must be 64 lowercase hex chars"),
            false,
        ));
    }
    Ok(format!(
        "{SNAPSHOT_DIR_PREFIX}/{}/{digest}.bin",
        &digest[..2]
    ))
}

fn compare_manifest_order(
    a_seq: u64,
    a_entry_hlc: &str,
    a_manifest_hlc: &str,
    b_seq: u64,
    b_entry_hlc: &str,
    b_manifest_hlc: &str,
) -> Ordering {
    let cmp_hlc = |x: &str, y: &str| match (Hlc::parse(x), Hlc::parse(y)) {
        (Ok(xh), Ok(yh)) => xh.cmp(&yh),
        _ => x.cmp(y),
    };
    a_seq
        .cmp(&b_seq)
        .then_with(|| cmp_hlc(a_entry_hlc, b_entry_hlc))
        .then_with(|| cmp_hlc(a_manifest_hlc, b_manifest_hlc))
}

fn compare_hlc_desc_then_hash(a: &DeviceManifestEntry, b: &DeviceManifestEntry) -> Ordering {
    let hlc_cmp = match (Hlc::parse(&b.hlc), Hlc::parse(&a.hlc)) {
        (Ok(bh), Ok(ah)) => bh.cmp(&ah),
        _ => b.hlc.cmp(&a.hlc),
    };
    hlc_cmp
        .then_with(|| a.content_hash.cmp(&b.content_hash))
        .then_with(|| b.deleted.cmp(&a.deleted))
}

/// Pure function aggregating immutable per-device manifests into latest candidate heads per path.
///
/// Rules:
/// 1. Within each `device_id`, only the latest entry (highest `(seq, hlc)`) for a given `rel_path`
///    survives.
/// 2. Across different devices, identical `(content_hash, deleted)` states deduplicate cleanly
///    (retaining the newest HLC).
/// 3. Divergent `(content_hash, deleted)` states from different devices are ALL preserved for
///    three-way merging — never silently overwritten.
pub fn merge_device_manifests(
    manifests: &[DeviceDeltaManifest],
) -> BTreeMap<String, Vec<DeviceManifestEntry>> {
    // Key: (rel_path, device_id) -> (seq, manifest_hlc, entry)
    let mut latest_per_device: BTreeMap<(String, String), (u64, String, DeviceManifestEntry)> =
        BTreeMap::new();

    for manifest in manifests {
        if manifest.schema_version == 0 || manifest.schema_version > MANIFEST_SCHEMA_VERSION {
            continue;
        }
        if validate_safe_id(&manifest.device_id, "device_id").is_err() {
            continue;
        }
        for entry in &manifest.entries {
            let Ok(rel_path) = normalize_remote_path(&entry.rel_path) else {
                continue;
            };
            let Ok(snapshot_path) = normalize_remote_path(&entry.snapshot_object_path) else {
                continue;
            };
            let mut normalized = entry.clone();
            normalized.rel_path = rel_path.clone();
            normalized.snapshot_object_path = snapshot_path;
            let key = (rel_path, manifest.device_id.clone());
            match latest_per_device.get(&key) {
                None => {
                    latest_per_device.insert(key, (manifest.seq, manifest.hlc.clone(), normalized));
                }
                Some((prev_seq, prev_m_hlc, prev_entry)) => {
                    if compare_manifest_order(
                        manifest.seq,
                        &normalized.hlc,
                        &manifest.hlc,
                        *prev_seq,
                        &prev_entry.hlc,
                        prev_m_hlc,
                    )
                    .is_gt()
                    {
                        latest_per_device
                            .insert(key, (manifest.seq, manifest.hlc.clone(), normalized));
                    }
                }
            }
        }
    }

    // Group surviving per-device heads by rel_path, deduplicating identical (content_hash, deleted).
    let mut grouped: BTreeMap<String, Vec<DeviceManifestEntry>> = BTreeMap::new();
    for ((rel_path, _device_id), (_seq, _m_hlc, entry)) in latest_per_device {
        let bucket = grouped.entry(rel_path).or_default();
        if let Some(existing) = bucket
            .iter_mut()
            .find(|e| e.content_hash == entry.content_hash && e.deleted == entry.deleted)
        {
            let incoming_newer = match (Hlc::parse(&entry.hlc), Hlc::parse(&existing.hlc)) {
                (Ok(eh), Ok(xh)) => eh > xh,
                _ => entry.hlc > existing.hlc,
            };
            if incoming_newer {
                *existing = entry;
            }
        } else {
            bucket.push(entry);
        }
    }

    for candidates in grouped.values_mut() {
        candidates.sort_by(compare_hlc_desc_then_hash);
    }

    grouped
}
