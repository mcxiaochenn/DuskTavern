//! FFI APIs for multi-device sync, live CAS probing, device management, and Conflict Center.
//!
//! Security & sync invariants (`AGENTS.md` §3 & §5):
//! - Secrets passed over FFI are immediately wrapped in [`Zeroizing`] and never persisted to
//!   `vault/`, `local/`, or logs.
//! - Sync streaming errors are emitted as [`SyncProgressEventDto`] (`kind == Error`) and
//!   `start_sync` always returns `Ok(())` for FRB v2.11.1 `StreamSink` safety.
//! - Conflict resolution bumps revision + local HLC + canonical `content_hash` so winning edits
//!   or duplicated copies propagate cleanly across all devices without silent data loss.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::api::lifecycle::{global_state, CoreState};
use crate::api::types::{
    BackendCapabilityDto, ConflictDetailDto, ConflictResolutionDto, ConflictSummaryDto,
    SyncDeviceDto, SyncEndpointDto, SyncProgressEventDto, SyncProgressKindDto, SyncProtocolDto,
    SyncRunRequestDto, WebDavAuthSchemeDto,
};
use crate::domain::{
    derive_device_short, new_uuid_v7, rfc3339_ms, Character, ChatMeta, DuskError, DuskErrorCode,
    GroupChatMeta, Hlc, Persona, Preset, Timestamp, WorldInfo,
};
use crate::frb_generated::StreamSink;
use crate::storage::audit_log::sanitize_endpoint_host;
use crate::storage::vault::{parse_conflict_filename, DIR_CONFLICTS, DIR_META, DIR_META_DEVICES};
use crate::storage::AuditRecordInput;
use crate::sync::gc::DEVICE_ACK_DIR_PREFIX;
use crate::sync::{
    decode_payload, probe_backend_capabilities, revoke_sync_device as revoke_sync_device_core,
    run_sync, DeviceAckRecord, S3Backend, S3Config, SyncBackend, SyncOptions, SyncProgressEvent,
    WebDavAuthScheme, WebDavBackend, WebDavConfig,
};

/// Probes a remote sync endpoint's live CAS capability and returns the recommended mode.
pub async fn probe_sync_backend(
    config: SyncEndpointDto,
    secret: String,
) -> Result<BackendCapabilityDto, DuskError> {
    let secret = Zeroizing::new(secret);
    let runtime = global_state().runtime()?;
    let backend = build_sync_backend(&config, secret)?;
    let device_short = derive_device_short(&runtime.device_id);
    let host_label = sanitize_endpoint_host(&config.endpoint);
    let res = probe_backend_capabilities(backend.as_ref(), &device_short).await;
    match &res {
        Ok(report) => runtime.record_audit(AuditRecordInput {
            category: "sync".to_owned(),
            action: "probe".to_owned(),
            target_id: Some(host_label),
            summary: format!("探测同步服务能力（模式：{:?}）", report.recommended_mode),
            changed_fields: Vec::new(),
            outcome: "success".to_owned(),
            error_code: None,
        }),
        Err(err) => runtime.record_audit(AuditRecordInput {
            category: "sync".to_owned(),
            action: "probe".to_owned(),
            target_id: Some(host_label),
            summary: "探测同步服务能力失败".to_owned(),
            changed_fields: Vec::new(),
            outcome: "error".to_owned(),
            error_code: Some(format!("{:?}", err.code)),
        }),
    }
    res.map(Into::into)
}

/// Runs a full three-way incremental sync pass, streaming live progress frames over `sink`.
///
/// Always returns `Ok(())`; operational errors are emitted as a terminal
/// [`SyncProgressEventDto`] with `kind == Error`. Supports cooperative cancellation via
/// `cancel_job(job_id)`.
pub async fn start_sync(
    req: SyncRunRequestDto,
    sink: StreamSink<SyncProgressEventDto>,
) -> Result<(), DuskError> {
    let secret = Zeroizing::new(req.secret);
    let _ = run_sync_in(
        global_state(),
        req.endpoint,
        secret,
        req.device_name,
        req.concurrency_mode.map(Into::into),
        req.max_cas_retries,
        |ev| sink.add(ev).is_ok(),
    )
    .await;
    Ok(())
}

/// Lists known local and (optionally) remote synced device acknowledgement records.
pub async fn list_sync_devices(
    config: Option<SyncEndpointDto>,
    secret: Option<String>,
) -> Result<Vec<SyncDeviceDto>, DuskError> {
    let secret = secret.map(Zeroizing::new);
    list_sync_devices_in(global_state(), config, secret).await
}

/// Revokes a lost/offline device remotely and locally, returning the incremented `gc_epoch`.
pub async fn revoke_sync_device(
    config: SyncEndpointDto,
    secret: String,
    device_id: String,
) -> Result<u64, DuskError> {
    let secret = Zeroizing::new(secret);
    let runtime = global_state().runtime()?;
    let backend = build_sync_backend(&config, secret)?;
    let now = Timestamp::now();
    let res = revoke_sync_device_core(&runtime.storage, backend.as_ref(), &device_id, now).await;
    match &res {
        Ok(meta) => runtime.record_audit(AuditRecordInput {
            category: "sync".to_owned(),
            action: "revoke_device".to_owned(),
            target_id: Some(device_id),
            summary: format!("移除同步设备（新代次：{}）", meta.gc_epoch),
            changed_fields: vec!["gc_epoch".to_owned(), "revoked".to_owned()],
            outcome: "success".to_owned(),
            error_code: None,
        }),
        Err(err) => runtime.record_audit(AuditRecordInput {
            category: "sync".to_owned(),
            action: "revoke_device".to_owned(),
            target_id: Some(device_id),
            summary: "移除同步设备失败".to_owned(),
            changed_fields: Vec::new(),
            outcome: "error".to_owned(),
            error_code: Some(format!("{:?}", err.code)),
        }),
    }
    res.map(|meta| meta.gc_epoch)
}

/// Lists unresolved conflict archive summaries from `local/index.db`.
pub async fn list_conflicts() -> Result<Vec<ConflictSummaryDto>, DuskError> {
    list_conflicts_in(global_state())
}

/// Loads side-by-side detail comparing the current effective vault file against an archived
/// conflict copy inside `vault/conflicts/<file_name>`.
pub async fn get_conflict_detail(file_name: String) -> Result<ConflictDetailDto, DuskError> {
    get_conflict_detail_in(global_state(), &file_name)
}

/// Resolves an archived conflict (`KeepCurrent`, `AcceptIncoming`, or `DuplicateAsNew`),
/// removes the conflict archive, and updates `local/index.db`.
pub async fn resolve_conflict(
    file_name: String,
    resolution: ConflictResolutionDto,
) -> Result<(), DuskError> {
    resolve_conflict_in(global_state(), &file_name, resolution)
}

// ============================================================================
// Internal Implementations (testable with isolated CoreState / mock backends)
// ============================================================================

fn build_sync_backend(
    config: &SyncEndpointDto,
    secret: Zeroizing<String>,
) -> Result<Box<dyn SyncBackend>, DuskError> {
    match config.protocol {
        SyncProtocolDto::WebDav => {
            let auth_scheme = match config.auth_scheme {
                WebDavAuthSchemeDto::Basic => WebDavAuthScheme::Basic,
                WebDavAuthSchemeDto::Bearer => WebDavAuthScheme::Bearer,
            };
            let wd_cfg = WebDavConfig {
                base_url: config.endpoint.clone(),
                root_prefix: config.root_prefix.clone(),
                username: config.username_or_access_key_id.clone(),
                auth_scheme,
                max_concurrency: config
                    .max_concurrency
                    .map_or(2, |v| usize::try_from(v).unwrap_or(2).clamp(1, 8)),
                timeout_secs: config.timeout_secs.unwrap_or(30),
            };
            let backend = WebDavBackend::new(wd_cfg, secret)?;
            Ok(Box::new(backend))
        }
        SyncProtocolDto::S3 => {
            let bucket = config.bucket.clone().unwrap_or_default();
            if bucket.trim().is_empty() {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.missing_bucket",
                    "S3 bucket name must not be empty",
                    false,
                ));
            }
            let s3_cfg = S3Config {
                endpoint: config.endpoint.clone(),
                region: config
                    .region
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "auto".to_owned()),
                bucket,
                root_prefix: config.root_prefix.clone(),
                access_key_id: config.username_or_access_key_id.clone(),
                path_style: config.path_style,
                timeout_secs: config.timeout_secs.unwrap_or(30),
            };
            let backend = S3Backend::new(s3_cfg, secret)?;
            Ok(Box::new(backend))
        }
    }
}

async fn run_sync_in<F>(
    state: &CoreState,
    endpoint: SyncEndpointDto,
    secret: Zeroizing<String>,
    device_name: String,
    concurrency_mode: Option<crate::sync::SyncConcurrencyMode>,
    max_cas_retries: Option<u32>,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(SyncProgressEventDto) -> bool,
{
    let (job_id, cancel_token, _guard) = match state.register_job() {
        Ok(triple) => triple,
        Err(err) => {
            let _ = emit(make_error_event(String::new(), err.clone()));
            return Err(err);
        }
    };

    // Publish the job id before any blocking work (backend construction + capability probe) so a
    // client that cancels right after starting can locate and cancel the job instead of waiting
    // for the first progress frame.
    if !emit(map_progress_event(&job_id, SyncProgressEvent::Scanning)) {
        cancel_token.cancel();
    }

    let backend = match build_sync_backend(&endpoint, secret) {
        Ok(b) => b,
        Err(err) => {
            let _ = emit(make_error_event(job_id, err.clone()));
            return Err(err);
        }
    };

    let host_label = sanitize_endpoint_host(&endpoint.endpoint);
    run_sync_with_backend_in(
        state,
        backend.as_ref(),
        &host_label,
        job_id,
        device_name,
        concurrency_mode,
        max_cas_retries,
        cancel_token,
        emit,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[flutter_rust_bridge::frb(ignore)]
pub(crate) async fn run_sync_with_backend_in<F>(
    state: &CoreState,
    backend: &dyn SyncBackend,
    host_label: &str,
    job_id: String,
    device_name: String,
    concurrency_mode: Option<crate::sync::SyncConcurrencyMode>,
    max_cas_retries: Option<u32>,
    cancel_token: CancellationToken,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(SyncProgressEventDto) -> bool,
{
    let runtime = match state.runtime() {
        Ok(rt) => rt,
        Err(err) => {
            let _ = emit(make_error_event(job_id, err.clone()));
            return Err(err);
        }
    };

    runtime.record_audit(AuditRecordInput {
        category: "sync".to_owned(),
        action: "start".to_owned(),
        target_id: Some(host_label.to_owned()),
        summary: "开始多端增量同步".to_owned(),
        changed_fields: Vec::new(),
        outcome: "started".to_owned(),
        error_code: None,
    });

    let effective_mode = match concurrency_mode {
        Some(mode) => mode,
        None => {
            let device_short = derive_device_short(&runtime.device_id);
            match probe_backend_capabilities(backend, &device_short).await {
                Ok(report) => report.recommended_mode,
                Err(err) => {
                    runtime.record_audit(AuditRecordInput {
                        category: "sync".to_owned(),
                        action: "error".to_owned(),
                        target_id: Some(host_label.to_owned()),
                        summary: "同步前能力探测失败".to_owned(),
                        changed_fields: Vec::new(),
                        outcome: "error".to_owned(),
                        error_code: Some(format!("{:?}", err.code)),
                    });
                    let _ = emit(make_error_event(job_id, err.clone()));
                    return Err(err);
                }
            }
        }
    };

    let mut options = SyncOptions::new(
        runtime.device_id.clone(),
        if device_name.trim().is_empty() {
            runtime.device_id.clone()
        } else {
            device_name.trim().to_owned()
        },
        effective_mode,
    );
    if let Some(retries) = max_cas_retries {
        options.max_cas_retries = usize::try_from(retries).unwrap_or(3).min(10);
    }

    let (tx, mut rx) = mpsc::channel::<SyncProgressEvent>(64);
    let forward_job_id = job_id.clone();
    let cancel_for_sync = cancel_token.clone();
    let sync_fut = run_sync(
        &runtime.storage,
        backend,
        options,
        cancel_for_sync,
        Some(tx),
    );
    tokio::pin!(sync_fut);

    let mut rx_closed = false;
    let mut terminal_emitted = false;
    let result = loop {
        tokio::select! {
            res = &mut sync_fut => {
                while let Ok(ev) = rx.try_recv() {
                    if matches!(
                        ev,
                        SyncProgressEvent::Finished(_)
                            | SyncProgressEvent::Cancelled
                            | SyncProgressEvent::Error(_)
                    ) {
                        terminal_emitted = true;
                    }
                    if !emit(map_progress_event(&forward_job_id, ev)) {
                        cancel_token.cancel();
                    }
                }
                break res;
            }
            maybe_ev = rx.recv(), if !rx_closed => {
                match maybe_ev {
                    Some(ev) => {
                        if matches!(
                            ev,
                            SyncProgressEvent::Finished(_)
                                | SyncProgressEvent::Cancelled
                                | SyncProgressEvent::Error(_)
                        ) {
                            terminal_emitted = true;
                        }
                        if !emit(map_progress_event(&forward_job_id, ev)) {
                            cancel_token.cancel();
                        }
                    }
                    None => rx_closed = true,
                }
            }
        }
    };

    match &result {
        Ok(summary) => {
            let _ = runtime.reseed_hlc_from_storage();
            runtime.record_audit(AuditRecordInput {
                category: "sync".to_owned(),
                action: "finish".to_owned(),
                target_id: Some(host_label.to_owned()),
                summary: format!(
                    "同步完成（拉取 {}，上传 {}，合并对话 {}，冲突 {}）",
                    summary.pulled_entities,
                    summary.pushed_entities,
                    summary.merged_chats,
                    summary.conflicts_created
                ),
                changed_fields: Vec::new(),
                outcome: "success".to_owned(),
                error_code: None,
            });
            Ok(())
        }
        Err(err) if err.code == DuskErrorCode::Cancelled => {
            runtime.record_audit(AuditRecordInput {
                category: "sync".to_owned(),
                action: "cancel".to_owned(),
                target_id: Some(host_label.to_owned()),
                summary: "同步已取消".to_owned(),
                changed_fields: Vec::new(),
                outcome: "cancelled".to_owned(),
                error_code: Some("Cancelled".to_owned()),
            });
            if !terminal_emitted {
                let _ = emit(SyncProgressEventDto {
                    kind: SyncProgressKindDto::Cancelled,
                    job_id,
                    done: 0,
                    total: 0,
                    path: None,
                    conflict_file: None,
                    summary: None,
                    error: Some(err.clone()),
                });
            }
            Err(err.clone())
        }
        Err(err) => {
            runtime.record_audit(AuditRecordInput {
                category: "sync".to_owned(),
                action: "error".to_owned(),
                target_id: Some(host_label.to_owned()),
                summary: "同步失败".to_owned(),
                changed_fields: Vec::new(),
                outcome: "error".to_owned(),
                error_code: Some(format!("{:?}", err.code)),
            });
            if !terminal_emitted {
                let _ = emit(make_error_event(job_id, err.clone()));
            }
            Err(err.clone())
        }
    }
}

fn make_error_event(job_id: String, err: DuskError) -> SyncProgressEventDto {
    SyncProgressEventDto {
        kind: SyncProgressKindDto::Error,
        job_id,
        done: 0,
        total: 0,
        path: None,
        conflict_file: None,
        summary: None,
        error: Some(err),
    }
}

fn map_progress_event(job_id: &str, ev: SyncProgressEvent) -> SyncProgressEventDto {
    match ev {
        SyncProgressEvent::Scanning => SyncProgressEventDto {
            kind: SyncProgressKindDto::Scanning,
            job_id: job_id.to_owned(),
            done: 0,
            total: 0,
            path: None,
            conflict_file: None,
            summary: None,
            error: None,
        },
        SyncProgressEvent::Pulling { done, total, path } => SyncProgressEventDto {
            kind: SyncProgressKindDto::Pulling,
            job_id: job_id.to_owned(),
            done: u32::try_from(done).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
            path: Some(path),
            conflict_file: None,
            summary: None,
            error: None,
        },
        SyncProgressEvent::Pushing { done, total, path } => SyncProgressEventDto {
            kind: SyncProgressKindDto::Pushing,
            job_id: job_id.to_owned(),
            done: u32::try_from(done).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
            path: Some(path),
            conflict_file: None,
            summary: None,
            error: None,
        },
        SyncProgressEvent::ConflictDetected {
            path,
            conflict_file,
        } => SyncProgressEventDto {
            kind: SyncProgressKindDto::ConflictDetected,
            job_id: job_id.to_owned(),
            done: 0,
            total: 0,
            path: Some(path),
            conflict_file: Some(conflict_file),
            summary: None,
            error: None,
        },
        SyncProgressEvent::Reindexing => SyncProgressEventDto {
            kind: SyncProgressKindDto::Reindexing,
            job_id: job_id.to_owned(),
            done: 0,
            total: 0,
            path: None,
            conflict_file: None,
            summary: None,
            error: None,
        },
        SyncProgressEvent::Finished(summary) => SyncProgressEventDto {
            kind: SyncProgressKindDto::Finished,
            job_id: job_id.to_owned(),
            done: 1,
            total: 1,
            path: None,
            conflict_file: None,
            summary: Some(summary.into()),
            error: None,
        },
        SyncProgressEvent::Cancelled => SyncProgressEventDto {
            kind: SyncProgressKindDto::Cancelled,
            job_id: job_id.to_owned(),
            done: 0,
            total: 0,
            path: None,
            conflict_file: None,
            summary: None,
            error: None,
        },
        SyncProgressEvent::Error(err) => make_error_event(job_id.to_owned(), err),
    }
}

pub(crate) async fn list_sync_devices_in(
    state: &CoreState,
    config: Option<SyncEndpointDto>,
    secret: Option<Zeroizing<String>>,
) -> Result<Vec<SyncDeviceDto>, DuskError> {
    let runtime = state.runtime()?;
    let mut by_id: BTreeMap<String, DeviceAckRecord> = BTreeMap::new();

    // 1. Local device ack files under `vault/meta/devices/`.
    let local_devices_dir = runtime
        .storage
        .vault_root()
        .join(DIR_META)
        .join(DIR_META_DEVICES);
    if let Ok(rd) = fs::read_dir(&local_devices_dir) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            if let Ok(bytes) = fs::read(entry.path()) {
                if let Ok(record) = serde_json::from_slice::<DeviceAckRecord>(&bytes) {
                    merge_device_record(&mut by_id, record);
                }
            }
        }
    }

    // 2. Optional remote device ack records.
    if let (Some(cfg), Some(sec)) = (config, secret) {
        let backend = build_sync_backend(&cfg, sec)?;
        let remote_objs = backend.list(DEVICE_ACK_DIR_PREFIX).await?;
        for obj in remote_objs {
            if !obj.path.ends_with(".json") {
                continue;
            }
            let raw = match backend.get(&obj.path).await {
                Ok(b) => b,
                Err(_) => continue,
            };
            let decoded = match decode_payload(0, &raw) {
                Ok(b) => b,
                Err(_) => continue,
            };
            if let Ok(record) = serde_json::from_slice::<DeviceAckRecord>(&decoded) {
                merge_device_record(&mut by_id, record);
            }
        }
    }

    let mut out: Vec<SyncDeviceDto> = by_id
        .into_values()
        .map(|r| SyncDeviceDto {
            is_local: r.device_id == runtime.device_id,
            device_id: r.device_id,
            device_name: r.device_name,
            gc_epoch: r.gc_epoch,
            last_seen_at: rfc3339_ms::format_rfc3339_ms(r.last_seen_at),
            revoked: r.revoked,
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_local
            .cmp(&a.is_local)
            .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
            .then_with(|| a.device_id.cmp(&b.device_id))
    });
    Ok(out)
}

fn merge_device_record(map: &mut BTreeMap<String, DeviceAckRecord>, incoming: DeviceAckRecord) {
    match map.get(&incoming.device_id) {
        None => {
            map.insert(incoming.device_id.clone(), incoming);
        }
        Some(existing) => {
            let take_incoming = (incoming.revoked && !existing.revoked)
                || (incoming.revoked == existing.revoked
                    && incoming.last_seen_at > existing.last_seen_at);
            if take_incoming {
                map.insert(incoming.device_id.clone(), incoming);
            }
        }
    }
}

pub(crate) fn list_conflicts_in(state: &CoreState) -> Result<Vec<ConflictSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_conflicts_index()?;
    Ok(rows
        .into_iter()
        .map(|r| ConflictSummaryDto {
            file_name: r.file_name,
            entity_type: r.entity_type,
            entity_id: r.entity_id,
            rel_path: r.rel_path,
            detected_at: r.detected_at,
        })
        .collect())
}

fn validate_conflict_file_name(file_name: &str) -> Result<(), DuskError> {
    let trimmed = file_name.trim();
    if trimmed.is_empty()
        || trimmed != file_name
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.contains("..")
        || !(trimmed.ends_with(".json") || trimmed.ends_with(".jsonl"))
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_conflict_file",
            format!("invalid conflict archive filename '{file_name}'"),
            false,
        ));
    }
    Ok(())
}

fn current_entity_path(vault_root: &Path, entity_type: &str, entity_id: &str) -> Option<PathBuf> {
    match entity_type {
        "character" => Some(
            vault_root
                .join("characters")
                .join(format!("{entity_id}.json")),
        ),
        "persona" => Some(
            vault_root
                .join("personas")
                .join(format!("{entity_id}.json")),
        ),
        "world_info" => Some(
            vault_root
                .join("world_info")
                .join(format!("{entity_id}.json")),
        ),
        "preset" => Some(vault_root.join("presets").join(format!("{entity_id}.json"))),
        "chat" | "chatmeta" => Some(vault_root.join("chats").join(entity_id).join("meta.json")),
        "group_chat" | "groupmeta" => Some(
            vault_root
                .join("group_chats")
                .join(entity_id)
                .join("meta.json"),
        ),
        _ => None,
    }
}

fn extract_display_fields(raw_json: &str) -> (Option<String>, Option<String>, Option<String>) {
    let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
        return (None, None, None);
    };
    let name = val
        .get("data")
        .and_then(|d| d.get("name").or_else(|| d.get("title")))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let updated_at = val
        .get("updated_at")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let device_short = val
        .get("hlc")
        .and_then(Value::as_str)
        .and_then(|s| Hlc::parse(s).ok())
        .map(|h| h.device_short().to_owned());
    (name, updated_at, device_short)
}

fn format_pretty_if_json(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw.to_owned()),
        Err(_) => raw.to_owned(),
    }
}

fn read_regular_conflict_bytes(vault_root: &Path, file_name: &str) -> Result<Vec<u8>, DuskError> {
    let conflict_path = vault_root.join(DIR_CONFLICTS).join(file_name);
    let meta = fs::symlink_metadata(&conflict_path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.sync.conflict_not_found",
                format!("conflict archive '{file_name}' not found"),
                false,
            )
        } else {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.sync.read_conflict_failed",
                format!("failed to inspect conflict archive '{file_name}': {err}"),
                false,
            )
        }
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_conflict_file",
            format!("conflict archive '{file_name}' must be a regular file"),
            false,
        ));
    }
    fs::read(&conflict_path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.sync.read_conflict_failed",
            format!("failed to read conflict archive '{file_name}': {err}"),
            false,
        )
    })
}

pub(crate) fn get_conflict_detail_in(
    state: &CoreState,
    file_name: &str,
) -> Result<ConflictDetailDto, DuskError> {
    validate_conflict_file_name(file_name)?;
    let runtime = state.runtime()?;
    let vault_root = runtime.storage.vault_root();
    let incoming_bytes = read_regular_conflict_bytes(vault_root, file_name)?;
    let incoming_raw = String::from_utf8(incoming_bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.sync.corrupted_conflict_payload",
            format!("conflict archive '{file_name}' is not valid UTF-8: {err}"),
            false,
        )
    })?;

    let (entity_type, entity_id) = parse_conflict_filename(file_name);
    let current_raw = current_entity_path(vault_root, &entity_type, &entity_id)
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_else(|| "{}".to_owned());

    let (current_name, current_updated_at, _) = extract_display_fields(&current_raw);
    let (incoming_name, incoming_updated_at, incoming_device_short) =
        extract_display_fields(&incoming_raw);
    let detected_at = runtime
        .storage
        .list_conflicts_index()?
        .into_iter()
        .find(|r| r.file_name == file_name)
        .map(|r| r.detected_at)
        .unwrap_or_default();

    Ok(ConflictDetailDto {
        file_name: file_name.to_owned(),
        entity_type,
        entity_id,
        current_json: format_pretty_if_json(&current_raw),
        incoming_json: format_pretty_if_json(&incoming_raw),
        current_name,
        incoming_name,
        current_updated_at,
        incoming_updated_at,
        incoming_device_short,
        detected_at,
    })
}

pub(crate) fn resolve_conflict_in(
    state: &CoreState,
    file_name: &str,
    resolution: ConflictResolutionDto,
) -> Result<(), DuskError> {
    validate_conflict_file_name(file_name)?;
    let runtime = state.runtime()?;
    let vault_root = runtime.storage.vault_root();
    let incoming_bytes = read_regular_conflict_bytes(vault_root, file_name)?;

    let (entity_type, entity_id) = parse_conflict_filename(file_name);
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let now_ms = rfc3339_ms::truncate_to_millis(now);

    match resolution {
        ConflictResolutionDto::KeepCurrent => {
            runtime.storage.delete_conflict_file_and_index(file_name)?;
        }
        ConflictResolutionDto::AcceptIncoming => {
            apply_incoming_entity(
                &runtime.storage,
                &entity_type,
                &entity_id,
                &incoming_bytes,
                &hlc,
                now_ms,
                false,
            )?;
            runtime.storage.delete_conflict_file_and_index(file_name)?;
        }
        ConflictResolutionDto::DuplicateAsNew => {
            apply_incoming_entity(
                &runtime.storage,
                &entity_type,
                &entity_id,
                &incoming_bytes,
                &hlc,
                now_ms,
                true,
            )?;
            runtime.storage.delete_conflict_file_and_index(file_name)?;
        }
    }

    runtime.record_audit(AuditRecordInput {
        category: "sync".to_owned(),
        action: "resolve_conflict".to_owned(),
        target_id: Some(format!("{entity_type}:{entity_id}")),
        summary: format!("处理同步冲突（方式：{resolution:?}）"),
        changed_fields: vec!["conflict".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

fn apply_incoming_entity(
    storage: &crate::storage::StorageEngine,
    entity_type: &str,
    entity_id: &str,
    incoming_bytes: &[u8],
    hlc: &str,
    now: Timestamp,
    duplicate_as_new: bool,
) -> Result<(), DuskError> {
    let parse_err = |err: serde_json::Error| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.sync.corrupted_conflict_payload",
            format!("failed to parse conflict archive for '{entity_type}:{entity_id}': {err}"),
            false,
        )
    };

    match entity_type {
        "character" => {
            let mut inc: Character = serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                inc.meta.id = new_uuid_v7();
                inc.meta.rev = 1;
                inc.meta.created_at = now;
                inc.meta.deleted = false;
                inc.meta.deleted_at = None;
                inc.data.name = format!("{} (冲突副本)", inc.data.name);
            } else {
                let prev_rev = storage
                    .load_character(entity_id)
                    .map(|c| c.meta.rev)
                    .unwrap_or(0);
                inc.meta.id = entity_id.to_owned();
                inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            }
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_character(&inc)
        }
        "persona" => {
            let mut inc: Persona = serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                inc.meta.id = new_uuid_v7();
                inc.meta.rev = 1;
                inc.meta.created_at = now;
                inc.meta.deleted = false;
                inc.meta.deleted_at = None;
                inc.data.is_default = false;
                inc.data.name = format!("{} (冲突副本)", inc.data.name);
            } else {
                let prev_rev = storage
                    .load_persona(entity_id)
                    .map(|c| c.meta.rev)
                    .unwrap_or(0);
                inc.meta.id = entity_id.to_owned();
                inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            }
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_persona(&inc)
        }
        "world_info" => {
            let mut inc: WorldInfo = serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                inc.meta.id = new_uuid_v7();
                inc.meta.rev = 1;
                inc.meta.created_at = now;
                inc.meta.deleted = false;
                inc.meta.deleted_at = None;
                inc.data.name = format!("{} (冲突副本)", inc.data.name);
            } else {
                let prev_rev = storage
                    .load_world_info(entity_id)
                    .map(|c| c.meta.rev)
                    .unwrap_or(0);
                inc.meta.id = entity_id.to_owned();
                inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            }
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_world_info(&inc)
        }
        "preset" => {
            let mut inc: Preset = serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                inc.meta.id = new_uuid_v7();
                inc.meta.rev = 1;
                inc.meta.created_at = now;
                inc.meta.deleted = false;
                inc.meta.deleted_at = None;
                inc.data.name = format!("{} (冲突副本)", inc.data.name);
            } else {
                let prev_rev = storage
                    .load_preset(entity_id)
                    .map(|c| c.meta.rev)
                    .unwrap_or(0);
                inc.meta.id = entity_id.to_owned();
                inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            }
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_preset(&inc)
        }
        "chat" | "chatmeta" => {
            let mut inc: ChatMeta = serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.duplicate_unsupported_for_chat",
                    "duplicating a chat meta conflict as a new chat is not supported",
                    false,
                ));
            }
            let prev_rev = storage
                .load_chat_meta(entity_id)
                .map(|c| c.meta.rev)
                .unwrap_or(0);
            inc.meta.id = entity_id.to_owned();
            inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_chat_meta(&inc)
        }
        "group_chat" | "groupmeta" => {
            let mut inc: GroupChatMeta =
                serde_json::from_slice(incoming_bytes).map_err(parse_err)?;
            if duplicate_as_new {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.duplicate_unsupported_for_chat",
                    "duplicating a group chat meta conflict as a new chat is not supported",
                    false,
                ));
            }
            let prev_rev = storage
                .load_group_chat_meta(entity_id)
                .map(|c| c.meta.rev)
                .unwrap_or(0);
            inc.meta.id = entity_id.to_owned();
            inc.meta.rev = prev_rev.max(inc.meta.rev).saturating_add(1);
            inc.meta.hlc = hlc.to_owned();
            inc.meta.updated_at = now;
            inc.refresh_content_hash()?;
            storage.save_group_chat_meta(&inc)
        }
        other => Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.sync.unsupported_conflict_type",
            format!("conflict type '{other}' only supports KeepCurrent resolution"),
            false,
        )),
    }
}
