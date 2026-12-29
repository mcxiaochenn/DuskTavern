//! Device acknowledgement records and wall-clock-free safe tombstone garbage collection.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.2, §5.3 and TASK 9:
//! - Physical deletion of a tombstone NEVER relies solely on wall-clock age or `ack_hlc > tombstone.hlc`.
//! - Both conditions MUST hold simultaneously:
//!   1. `now - tombstone.deleted_at >= retention_days` (default 30 days).
//!   2. Every active device (`!revoked && now - last_seen_at <= device_inactive_ttl_days`, where
//!      `device_inactive_ttl_days >= retention_days`, default 90 days) has recorded
//!      `applied_generations[origin_device_id] >= tombstone.tombstone_seq`.
//! - Revoking an offline/lost device atomically sets `revoked = true` and increments
//!   `vault/meta/vault.json`'s `gc_epoch += 1` so the device triggers a full reconcile upon
//!   reconnect and can never resurrect garbage-collected entities.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::domain::{rfc3339_ms, DuskError, DuskErrorCode, Timestamp};
use crate::storage::vault::{
    atomic_write_json, validate_safe_id, VaultMeta, DIR_META, DIR_META_DEVICES, FILE_VAULT_META,
};
use crate::storage::StorageEngine;
use crate::sync::backend::{PutCondition, SyncBackend};
use crate::sync::envelope::{decode_payload, ensure_plaintext_vault_compatible};

/// Remote prefix storing per-device acknowledgement records.
pub const DEVICE_ACK_DIR_PREFIX: &str = "vault/meta/devices";

/// Default tombstone retention window before physical deletion is eligible.
pub const DEFAULT_TOMBSTONE_RETENTION_DAYS: u64 = 30;

/// Default inactivity threshold after which a silent device stops blocking GC.
pub const DEFAULT_DEVICE_INACTIVE_TTL_DAYS: u64 = 90;

const MS_PER_DAY: i64 = 86_400_000;
const MAX_REVOKE_RETRIES: usize = 3;

/// Per-device sync acknowledgement record stored at `vault/meta/devices/<device_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceAckRecord {
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    pub gc_epoch: u64,
    /// Maps `origin_device_id -> highest applied monotonic operation sequence`.
    #[serde(default)]
    pub applied_generations: BTreeMap<String, u64>,
    #[serde(with = "rfc3339_ms")]
    pub last_seen_at: Timestamp,
    #[serde(default)]
    pub revoked: bool,
}

/// Tombstone metadata evaluated for safe physical garbage collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TombstoneRecord {
    pub rel_path: String,
    pub origin_device_id: String,
    pub tombstone_seq: u64,
    pub deleted_at: Timestamp,
}

/// Retention and device liveness policy controlling physical tombstone GC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcPolicy {
    pub retention_days: u64,
    /// Hard-enforced to be `>= retention_days` when evaluated.
    pub device_inactive_ttl_days: u64,
}

impl Default for GcPolicy {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_TOMBSTONE_RETENTION_DAYS,
            device_inactive_ttl_days: DEFAULT_DEVICE_INACTIVE_TTL_DAYS,
        }
    }
}

/// Returns the canonical remote path `vault/meta/devices/<device_id>.json`.
pub fn device_ack_object_path(device_id: &str) -> Result<String, DuskError> {
    validate_safe_id(device_id, "device_id")?;
    Ok(format!("{DEVICE_ACK_DIR_PREFIX}/{device_id}.json"))
}

/// Atomically persists a [`DeviceAckRecord`] under local `vault/meta/devices/<device_id>.json`.
pub fn save_local_device_ack(vault_root: &Path, record: &DeviceAckRecord) -> Result<(), DuskError> {
    validate_safe_id(&record.device_id, "device_id")?;
    let path = vault_root
        .join(DIR_META)
        .join(DIR_META_DEVICES)
        .join(format!("{}.json", record.device_id));
    atomic_write_json(&path, record, "vault/meta/devices")
}

/// Pure predicate deciding whether a tombstone may be physically deleted.
///
/// Strictly enforces **both** preconditions without ever comparing wall clocks to HLCs:
/// 1. `now - deleted_at >= retention_days` (future `deleted_at` always returns `false`).
/// 2. At least one active device exists, AND every active device (`!revoked &&
///    now - last_seen_at <= max(device_inactive_ttl_days, retention_days)`) has
///    `applied_generations.get(origin_device_id) >= Some(&tombstone_seq)`.
pub fn can_physically_gc_tombstone(
    tombstone: &TombstoneRecord,
    devices: &[DeviceAckRecord],
    policy: GcPolicy,
    now: Timestamp,
) -> bool {
    let now_ms = now.as_millisecond();
    let deleted_ms = tombstone.deleted_at.as_millisecond();
    if now_ms < deleted_ms {
        return false;
    }

    let retention_ms = i64::try_from(policy.retention_days)
        .unwrap_or(i64::MAX / MS_PER_DAY)
        .saturating_mul(MS_PER_DAY);
    if now_ms.saturating_sub(deleted_ms) < retention_ms {
        return false;
    }

    let effective_ttl_days = policy.device_inactive_ttl_days.max(policy.retention_days);
    let ttl_ms = i64::try_from(effective_ttl_days)
        .unwrap_or(i64::MAX / MS_PER_DAY)
        .saturating_mul(MS_PER_DAY);

    let mut active_count = 0usize;
    for dev in devices {
        if dev.revoked {
            continue;
        }
        let last_seen_ms = dev.last_seen_at.as_millisecond();
        // Treat future-dated devices as active so clock skew never prematurely drops them.
        let is_active = last_seen_ms > now_ms || now_ms.saturating_sub(last_seen_ms) <= ttl_ms;
        if !is_active {
            continue;
        }
        active_count += 1;

        let acked = dev
            .applied_generations
            .get(&tombstone.origin_device_id)
            .copied()
            .unwrap_or(0);
        if acked < tombstone.tombstone_seq {
            return false;
        }
    }

    active_count > 0
}

/// Revokes a lost/offline sync device and atomically increments `vault/meta/vault.json`
/// `gc_epoch += 1` on both remote and local storage so the device triggers a full reconcile
/// upon reconnection and cannot resurrect garbage-collected tombstones.
pub async fn revoke_sync_device(
    storage: &StorageEngine,
    backend: &dyn SyncBackend,
    target_device_id: &str,
    now: Timestamp,
) -> Result<VaultMeta, DuskError> {
    validate_safe_id(target_device_id, "target_device_id")?;
    let ack_path = device_ack_object_path(target_device_id)?;
    let vault_meta_rel = format!("vault/{DIR_META}/{FILE_VAULT_META}");

    // Step 1: Bump remote vault.json gc_epoch first (optimistic CAS retry loop).
    let mut updated_meta = None;
    for attempt in 0..=MAX_REVOKE_RETRIES {
        let remote_head = backend.head(&vault_meta_rel).await?;
        let (mut meta, condition) = match remote_head {
            Some(head) => {
                let raw = backend.get(&vault_meta_rel).await?;
                let decoded = decode_payload(0, &raw)?;
                let parsed: VaultMeta = serde_json::from_slice(&decoded).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::FormatCorrupted,
                        "error.sync.invalid_vault_meta",
                        format!("failed to parse remote vault.json: {err}"),
                        false,
                    )
                })?;
                ensure_plaintext_vault_compatible(&parsed)?;
                let cond = match head.etag {
                    Some(etag) if !etag.trim().is_empty() => PutCondition::IfMatch(etag),
                    _ => PutCondition::Unconditional,
                };
                (parsed, cond)
            }
            None => (storage.vault_meta()?, PutCondition::IfNoneMatchAny),
        };

        meta.gc_epoch = meta.gc_epoch.saturating_add(1);
        let bytes = serde_json::to_vec_pretty(&meta).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("failed to serialize updated vault.json: {err}"),
                false,
            )
        })?;

        match backend.put(&vault_meta_rel, bytes, condition).await {
            Ok(_) => {
                storage.save_vault_meta(&meta)?;
                updated_meta = Some(meta);
                break;
            }
            Err(err) if err.code == DuskErrorCode::SyncConflict && attempt < MAX_REVOKE_RETRIES => {
                continue;
            }
            Err(err) => return Err(err),
        }
    }

    let final_meta = updated_meta.ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::SyncConflict,
            "error.sync.revoke_conflict",
            "exceeded retry limit updating remote vault gc_epoch",
            true,
        )
    })?;

    // Step 2: Mark target device record as revoked on remote and local vault.
    for attempt in 0..=MAX_REVOKE_RETRIES {
        let existing_head = backend.head(&ack_path).await?;
        let (mut record, condition) = match existing_head {
            Some(head) => {
                let raw = backend.get(&ack_path).await?;
                let decoded = decode_payload(0, &raw)?;
                let parsed: DeviceAckRecord = serde_json::from_slice(&decoded).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::FormatCorrupted,
                        "error.sync.invalid_device_ack",
                        format!("failed to parse device ack '{target_device_id}': {err}"),
                        false,
                    )
                })?;
                let cond = match head.etag {
                    Some(etag) if !etag.trim().is_empty() => PutCondition::IfMatch(etag),
                    _ => PutCondition::Unconditional,
                };
                (parsed, cond)
            }
            None => (
                DeviceAckRecord {
                    device_id: target_device_id.to_owned(),
                    device_name: target_device_id.to_owned(),
                    gc_epoch: final_meta.gc_epoch,
                    applied_generations: BTreeMap::new(),
                    last_seen_at: now,
                    revoked: true,
                },
                PutCondition::IfNoneMatchAny,
            ),
        };

        record.revoked = true;
        record.last_seen_at = now;
        let bytes = serde_json::to_vec_pretty(&record).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!("failed to serialize revoked device ack: {err}"),
                false,
            )
        })?;

        match backend.put(&ack_path, bytes, condition).await {
            Ok(_) => {
                save_local_device_ack(storage.vault_root(), &record)?;
                break;
            }
            Err(err) if err.code == DuskErrorCode::SyncConflict && attempt < MAX_REVOKE_RETRIES => {
                continue;
            }
            Err(err) => return Err(err),
        }
    }

    Ok(final_meta)
}
