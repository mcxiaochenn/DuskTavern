//! FFI-facing long-term memory management, mount binding, outbox, and extraction APIs.
//!
//! Security & architecture invariants (`AGENTS.md` §3 & §5):
//! - Secrets (`MemoryBackendSecretDto`) are stored strictly in Rust's zeroized in-memory session
//!   and NEVER written to `vault/` or audit logs.
//! - Character & chat mount updates strictly enforce `validate_memory_mounts` (`1 R/W + N R/O`).
//! - Remote backend writes fail-safe to `local/memory_outbox.jsonl` (outside `local/index.db`).

use std::collections::{BTreeMap, HashMap};

use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use crate::api::lifecycle::{global_state, CoreRuntime, CoreState};
use crate::api::types::{
    ChatMemoryMountsDto, CoreFactDto, ExtractChatMemoryRequestDto, ListMemoryEntriesRequestDto,
    MemoryBackendHealthDto, MemoryBackendKindDto, MemoryBackendProfileDto, MemoryBackendSecretDto,
    MemoryBankDetailDto, MemoryBankSummaryDto, MemoryEntryKindDto, MemoryEntryPageDto,
    MemoryEpisodeDto, MemoryExtractionResultDto, MemoryHeaderPairDto, MemoryMountDto,
    MemoryOutboxFlushReportDto, MemoryOutboxStatusDto, MutateMemoryEntryKindDto,
    MutateMemoryEntryRequestDto, SaveMemoryBackendRequestDto, SaveMemoryBankRequestDto,
};
use crate::domain::{
    new_uuid_v7, resolve_effective_mounts, rfc3339_ms, validate_memory_mounts, ChatMessage,
    CoreFact, DuskError, DuskErrorCode, EntityMeta, MemoryBackendKind, MemoryBackendProfile,
    MemoryBackendProfileData, MemoryBankMeta, MemoryBankMetaData, MemoryEpisode, MemoryMount,
    BUILTIN_LOCAL_VAULT_BACKEND_ID, CURRENT_SCHEMA_VERSION, DEFAULT_MEMORY_TIMEOUT_MS,
};
use crate::llm::SecretApiKey;
use crate::memory::{
    find_primary_writable_bank_id, remove_core_cache, run_bank_memory_extraction,
    AuxLlmCredentials, EntryFilter, EntryKind, EntryMutation, MemoryRuntime,
};
use crate::storage::AuditRecordInput;

/// Injects backend API keys / bearer tokens from OS secure storage into Rust's in-memory session.
///
/// Secrets are zeroized on drop and NEVER written to `vault/` or logs.
pub async fn sync_memory_backend_secrets(
    secrets: Vec<MemoryBackendSecretDto>,
) -> Result<(), DuskError> {
    sync_memory_backend_secrets_in(global_state(), secrets)
}

/// Lists all memory backends, always prepending the built-in zero-config local vault backend.
pub async fn list_memory_backends() -> Result<Vec<MemoryBackendProfileDto>, DuskError> {
    list_memory_backends_in(global_state())
}

/// Creates or updates a non-secret remote memory backend configuration in `vault/memory_backends/`.
pub async fn upsert_memory_backend(
    req: SaveMemoryBackendRequestDto,
) -> Result<MemoryBackendProfileDto, DuskError> {
    upsert_memory_backend_in(global_state(), req)
}

/// Soft-deletes a remote memory backend (rejects deleting `builtin_local_vault` or backends in use).
pub async fn delete_memory_backend(backend_id: String) -> Result<(), DuskError> {
    delete_memory_backend_in(global_state(), &backend_id)
}

/// Tests connectivity of a memory backend and automatically flushes its pending outbox if healthy.
pub async fn test_memory_backend(
    backend_id: String,
    api_key_override: Option<String>,
) -> Result<MemoryBackendHealthDto, DuskError> {
    test_memory_backend_in(global_state(), &backend_id, api_key_override).await
}

/// Lists active memory banks, optionally filtered by `backend_id`.
pub async fn list_memory_banks(
    backend_id: Option<String>,
) -> Result<Vec<MemoryBankSummaryDto>, DuskError> {
    list_memory_banks_in(global_state(), backend_id)
}

/// Loads full metadata and capabilities for a single memory bank.
pub async fn get_memory_bank(bank_id: String) -> Result<MemoryBankDetailDto, DuskError> {
    get_memory_bank_in(global_state(), &bank_id)
}

/// Creates or updates a memory bank (`vault/memory_banks/<id>/meta.json`).
pub async fn upsert_memory_bank(
    req: SaveMemoryBankRequestDto,
) -> Result<MemoryBankDetailDto, DuskError> {
    upsert_memory_bank_in(global_state(), req)
}

/// Soft-deletes a memory bank and cleans its local Core cache & pending outbox entries.
pub async fn delete_memory_bank(bank_id: String) -> Result<(), DuskError> {
    delete_memory_bank_in(global_state(), &bank_id)
}

/// Lists & searches Core facts and Episodes for a memory bank (transparently across local/remote).
pub async fn list_memory_entries(
    req: ListMemoryEntriesRequestDto,
) -> Result<MemoryEntryPageDto, DuskError> {
    list_memory_entries_in(global_state(), req).await
}

/// Applies a manual user edit or deletion to a Core fact or Episode inside a memory bank.
pub async fn mutate_memory_entry(req: MutateMemoryEntryRequestDto) -> Result<(), DuskError> {
    mutate_memory_entry_in(global_state(), req).await
}

/// Exports all active Core facts and Episodes of a memory bank as portable UTF-8 JSONL.
pub async fn export_memory_bank_jsonl(bank_id: String) -> Result<String, DuskError> {
    export_memory_bank_jsonl_in(global_state(), &bank_id).await
}

/// Reads the default memory bank mounts configured on a character card.
pub async fn get_character_memory_mounts(
    character_id: String,
) -> Result<Vec<MemoryMountDto>, DuskError> {
    get_character_memory_mounts_in(global_state(), &character_id)
}

/// Updates the default memory bank mounts on a character card, enforcing `1 R/W + N R/O`.
pub async fn set_character_memory_mounts(
    character_id: String,
    mounts: Vec<MemoryMountDto>,
) -> Result<Vec<MemoryMountDto>, DuskError> {
    set_character_memory_mounts_in(global_state(), &character_id, mounts)
}

/// Reads the effective and character-default memory mounts for a single or group chat.
pub async fn get_chat_memory_mounts(
    chat_id: String,
    is_group: bool,
) -> Result<ChatMemoryMountsDto, DuskError> {
    get_chat_memory_mounts_in(global_state(), &chat_id, is_group)
}

/// Sets or clears (`None`) the session-level memory mount override, enforcing `1 R/W + N R/O`.
pub async fn set_chat_memory_mounts(
    chat_id: String,
    is_group: bool,
    mounts_override: Option<Vec<MemoryMountDto>>,
) -> Result<ChatMemoryMountsDto, DuskError> {
    set_chat_memory_mounts_in(global_state(), &chat_id, is_group, mounts_override)
}

/// Queries the number of pending offline writes in `local/memory_outbox.jsonl`.
pub async fn get_memory_outbox_status(
    backend_id: Option<String>,
) -> Result<MemoryOutboxStatusDto, DuskError> {
    get_memory_outbox_status_in(global_state(), backend_id)
}

/// Attempts to deliver pending offline writes from `local/memory_outbox.jsonl`.
pub async fn flush_memory_outbox(
    backend_id: Option<String>,
) -> Result<MemoryOutboxFlushReportDto, DuskError> {
    flush_memory_outbox_in(global_state(), backend_id).await
}

/// Triggers Lag-Window (or manual `force_ignore_lag = true`) memory extraction for a chat's
/// primary enabled `ReadWrite` memory bank.
pub async fn extract_chat_memory(
    req: ExtractChatMemoryRequestDto,
) -> Result<MemoryExtractionResultDto, DuskError> {
    extract_chat_memory_in(global_state(), req).await
}

// ============================================================================
// Internal Implementations
// ============================================================================

pub(crate) fn sync_memory_backend_secrets_in(
    state: &CoreState,
    secrets: Vec<MemoryBackendSecretDto>,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut map = HashMap::with_capacity(secrets.len());
    for mut item in secrets {
        let id = item.backend_id.trim().to_owned();
        let raw_key = std::mem::take(&mut item.api_key);
        if !id.is_empty() && !raw_key.trim().is_empty() {
            map.insert(id, SecretApiKey::new(raw_key));
        }
    }
    runtime.memory.set_backend_secrets(map)
}

fn backend_entity_to_dto(
    runtime: &CoreRuntime,
    entity: &MemoryBackendProfile,
) -> MemoryBackendProfileDto {
    let is_builtin = entity.meta.id == BUILTIN_LOCAL_VAULT_BACKEND_ID;
    let caps = MemoryRuntime::capabilities_for_kind(entity.data.kind);
    let pending = if is_builtin {
        0
    } else {
        runtime
            .memory
            .outbox()
            .count_pending(Some(&entity.meta.id))
            .unwrap_or(0)
    };
    let extra_headers = entity
        .data
        .extra_headers
        .iter()
        .map(|(k, v)| MemoryHeaderPairDto {
            key: k.clone(),
            value: v.clone(),
        })
        .collect();
    MemoryBackendProfileDto {
        id: entity.meta.id.clone(),
        name: entity.data.name.clone(),
        kind: entity.data.kind.into(),
        base_url: entity.data.base_url.clone(),
        timeout_ms: entity.data.timeout_ms,
        extra_headers,
        enabled: entity.data.enabled,
        is_builtin,
        capabilities: caps.into(),
        pending_outbox_count: pending,
    }
}

pub(crate) fn list_memory_backends_in(
    state: &CoreState,
) -> Result<Vec<MemoryBackendProfileDto>, DuskError> {
    let runtime = state.runtime()?;
    let mut out = vec![backend_entity_to_dto(
        &runtime,
        &MemoryBackendProfile::builtin_local_vault(),
    )];
    let rows = runtime.storage.list_memory_backends_index(false)?;
    for row in rows {
        if row.id == BUILTIN_LOCAL_VAULT_BACKEND_ID {
            continue;
        }
        if let Ok(entity) = runtime.storage.load_memory_backend(&row.id) {
            if !entity.meta.deleted {
                out.push(backend_entity_to_dto(&runtime, &entity));
            }
        }
    }
    Ok(out)
}

pub(crate) fn upsert_memory_backend_in(
    state: &CoreState,
    req: SaveMemoryBackendRequestDto,
) -> Result<MemoryBackendProfileDto, DuskError> {
    let runtime = state.runtime()?;
    let requested_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if requested_id.as_deref() == Some(BUILTIN_LOCAL_VAULT_BACKEND_ID)
        || req.kind == MemoryBackendKindDto::LocalVault
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.builtin_readonly",
            "builtin_local_vault cannot be modified or duplicated",
            false,
        ));
    }

    let mut headers_map = BTreeMap::new();
    for pair in req.extra_headers {
        let k = pair.key.trim().to_owned();
        if !k.is_empty() {
            headers_map.insert(k, pair.value.trim().to_owned());
        }
    }
    let data = MemoryBackendProfileData {
        name: req.name.trim().to_owned(),
        kind: req.kind.into(),
        base_url: req
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        timeout_ms: req.timeout_ms.unwrap_or(DEFAULT_MEMORY_TIMEOUT_MS),
        extra_headers: headers_map,
        enabled: req.enabled,
    };
    data.validate()?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let (entity, action) = match requested_id {
        Some(id) => match runtime.storage.load_memory_backend(&id) {
            Ok(mut prev) => {
                prev.data = data;
                prev.meta.deleted = false;
                prev.meta.deleted_at = None;
                let hash = prev.compute_content_hash()?;
                prev.meta.bump_revision(hlc, now, hash);
                (prev, "update")
            }
            Err(err) if err.code == DuskErrorCode::NotFound => {
                let mut created = MemoryBackendProfile {
                    meta: EntityMeta::new(id, hlc, now, String::new()),
                    data,
                };
                created.refresh_content_hash()?;
                (created, "create")
            }
            Err(err) => return Err(err),
        },
        None => {
            let mut created = MemoryBackendProfile {
                meta: EntityMeta::new(new_uuid_v7(), hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            (created, "create")
        }
    };

    runtime.storage.save_memory_backend(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "memory_backend".to_owned(),
        action: action.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("Saved memory backend '{}'", entity.data.name),
        changed_fields: vec![
            "name".to_owned(),
            "kind".to_owned(),
            "timeout_ms".to_owned(),
        ],
        outcome: "ok".to_owned(),
        error_code: None,
    });
    Ok(backend_entity_to_dto(&runtime, &entity))
}

pub(crate) fn delete_memory_backend_in(
    state: &CoreState,
    backend_id: &str,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    if backend_id == BUILTIN_LOCAL_VAULT_BACKEND_ID {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.builtin_readonly",
            "builtin_local_vault cannot be deleted",
            false,
        ));
    }
    let attached_banks = runtime
        .storage
        .list_memory_banks_index(Some(backend_id), false)?;
    if !attached_banks.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.backend_in_use",
            "cannot delete memory backend while active memory banks still reference it",
            false,
        ));
    }
    let mut entity = runtime.storage.load_memory_backend(backend_id)?;
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_memory_backend(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "memory_backend".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id),
        summary: format!("Deleted memory backend '{}'", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "ok".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) async fn test_memory_backend_in(
    state: &CoreState,
    backend_id: &str,
    api_key_override: Option<String>,
) -> Result<MemoryBackendHealthDto, DuskError> {
    let runtime = state.runtime()?;
    let secret = api_key_override
        .filter(|s| !s.trim().is_empty())
        .map(SecretApiKey::new);
    let (status, flush) = runtime
        .memory
        .health_check_and_flush(backend_id, secret)
        .await?;
    Ok(MemoryBackendHealthDto {
        healthy: status.healthy,
        latency_ms: status.latency_ms,
        message: status.message,
        server_version: status.server_version,
        outbox_flushed: flush.flushed,
        outbox_failed: flush.failed,
        outbox_remaining: flush.remaining,
    })
}

pub(crate) fn list_memory_banks_in(
    state: &CoreState,
    backend_id: Option<String>,
) -> Result<Vec<MemoryBankSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let filter_bid = backend_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let rows = runtime.storage.list_memory_banks_index(filter_bid, false)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let meta = match runtime.storage.load_memory_bank_meta(&row.id) {
            Ok(m) if !m.meta.deleted => m,
            _ => continue,
        };
        let (backend_name, backend_kind) = match runtime
            .memory
            .resolve_backend_profile(&meta.data.backend_id)
        {
            Ok(p) => (p.data.name, p.data.kind),
            Err(_) => ("未知后端".to_owned(), MemoryBackendKind::LocalVault),
        };
        out.push(MemoryBankSummaryDto {
            id: meta.meta.id,
            name: meta.data.name,
            description: meta.data.description,
            backend_id: meta.data.backend_id,
            backend_name,
            backend_kind: backend_kind.into(),
            namespace: meta.data.namespace,
            extraction_mode: meta.data.extraction_mode.into(),
            core_count: row.core_count,
            episode_count: row.episode_count,
            token_budget: meta.data.token_budget,
            updated_hlc: row.updated_hlc,
        });
    }
    Ok(out)
}

fn bank_meta_to_detail(
    runtime: &CoreRuntime,
    meta: MemoryBankMeta,
) -> Result<MemoryBankDetailDto, DuskError> {
    let kind = runtime
        .memory
        .resolve_backend_profile(&meta.data.backend_id)
        .map(|p| p.data.kind)
        .unwrap_or(MemoryBackendKind::LocalVault);
    let caps = MemoryRuntime::capabilities_for_kind(kind);
    let (core_count, episode_count) = runtime
        .storage
        .list_memory_banks_index(None, true)?
        .into_iter()
        .find(|r| r.id == meta.meta.id)
        .map(|r| (r.core_count, r.episode_count))
        .unwrap_or((0, 0));

    Ok(MemoryBankDetailDto {
        id: meta.meta.id,
        name: meta.data.name,
        description: meta.data.description,
        backend_id: meta.data.backend_id,
        namespace: meta.data.namespace,
        extraction_mode: meta.data.extraction_mode.into(),
        aux_provider_profile_id: meta.data.aux_provider_profile_id,
        aux_model_id: meta.data.aux_model_id,
        token_budget: meta.data.token_budget,
        lag_turns: meta.data.lag_turns,
        auto_extract_every_n_turns: meta.data.auto_extract_every_n_turns,
        capabilities: caps.into(),
        core_count,
        episode_count,
    })
}

pub(crate) fn get_memory_bank_in(
    state: &CoreState,
    bank_id: &str,
) -> Result<MemoryBankDetailDto, DuskError> {
    let runtime = state.runtime()?;
    let meta = runtime.storage.load_memory_bank_meta(bank_id)?;
    if meta.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.bank_not_found",
            format!("memory bank '{bank_id}' has been deleted"),
            false,
        ));
    }
    bank_meta_to_detail(&runtime, meta)
}

pub(crate) fn upsert_memory_bank_in(
    state: &CoreState,
    req: SaveMemoryBankRequestDto,
) -> Result<MemoryBankDetailDto, DuskError> {
    let runtime = state.runtime()?;
    // Verify target backend exists and is active.
    let backend = runtime.memory.resolve_backend_profile(&req.backend_id)?;
    let extraction_mode = match backend.data.kind {
        MemoryBackendKind::LocalVault => crate::domain::ExtractionMode::ClientSide,
        MemoryBackendKind::Mem0 | MemoryBackendKind::Zep => {
            crate::domain::ExtractionMode::ServerSide
        }
        MemoryBackendKind::HttpCustom => req.extraction_mode.into(),
    };
    let data = MemoryBankMetaData {
        name: req.name.trim().to_owned(),
        description: req.description.trim().to_owned(),
        backend_id: backend.meta.id,
        namespace: req.namespace.trim().to_owned(),
        extraction_mode,
        aux_provider_profile_id: req
            .aux_provider_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        aux_model_id: req
            .aux_model_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        token_budget: req.token_budget,
        lag_turns: req.lag_turns,
        auto_extract_every_n_turns: req.auto_extract_every_n_turns,
    };
    data.validate()?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let requested_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let (entity, action) = match requested_id {
        Some(id) => match runtime.storage.load_memory_bank_meta(&id) {
            Ok(mut prev) => {
                prev.data = data;
                prev.meta.deleted = false;
                prev.meta.deleted_at = None;
                let hash = prev.compute_content_hash()?;
                prev.meta.bump_revision(hlc, now, hash);
                (prev, "update")
            }
            Err(err) if err.code == DuskErrorCode::NotFound => {
                let mut created = MemoryBankMeta {
                    meta: EntityMeta::new(id, hlc, now, String::new()),
                    data,
                };
                created.refresh_content_hash()?;
                (created, "create")
            }
            Err(err) => return Err(err),
        },
        None => {
            let mut created = MemoryBankMeta {
                meta: EntityMeta::new(new_uuid_v7(), hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            (created, "create")
        }
    };

    runtime.storage.save_memory_bank_meta(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "memory_bank".to_owned(),
        action: action.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("Saved memory bank '{}'", entity.data.name),
        changed_fields: vec!["name".to_owned(), "backend_id".to_owned()],
        outcome: "ok".to_owned(),
        error_code: None,
    });
    bank_meta_to_detail(&runtime, entity)
}

pub(crate) fn delete_memory_bank_in(state: &CoreState, bank_id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut entity = runtime.storage.load_memory_bank_meta(bank_id)?;
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_memory_bank_meta(&entity)?;
    let _ = remove_core_cache(runtime.memory.local_root(), bank_id);
    let _ = runtime.memory.outbox().remove_for_bank(bank_id);
    runtime.record_audit(AuditRecordInput {
        category: "memory_bank".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id),
        summary: format!("Deleted memory bank '{}'", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "ok".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) async fn list_memory_entries_in(
    state: &CoreState,
    req: ListMemoryEntriesRequestDto,
) -> Result<MemoryEntryPageDto, DuskError> {
    let runtime = state.runtime()?;
    let bank = runtime.storage.load_memory_bank_meta(&req.bank_id)?;
    if bank.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.bank_not_found",
            format!("memory bank '{}' has been deleted", req.bank_id),
            false,
        ));
    }
    let profile = runtime
        .memory
        .resolve_backend_profile(&bank.data.backend_id)?;
    let driver = runtime.memory.build_driver(&profile, None)?;
    let filter = EntryFilter {
        kind: req.kind.map(|k| match k {
            MemoryEntryKindDto::Core => EntryKind::Core,
            MemoryEntryKindDto::Episode => EntryKind::Episode,
        }),
        query: req.query,
        limit: (req.limit as usize).clamp(1, 200),
        offset: req.offset as usize,
    };
    let page = driver.list_entries(&bank, filter).await?;
    Ok(MemoryEntryPageDto {
        core_facts: page.core_facts.into_iter().map(Into::into).collect(),
        episodes: page.episodes.into_iter().map(Into::into).collect(),
        total_core: u32::try_from(page.total_core).unwrap_or(u32::MAX),
        total_episodes: u32::try_from(page.total_episodes).unwrap_or(u32::MAX),
    })
}

pub(crate) async fn mutate_memory_entry_in(
    state: &CoreState,
    req: MutateMemoryEntryRequestDto,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let bank = runtime.storage.load_memory_bank_meta(&req.bank_id)?;
    if bank.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.bank_not_found",
            format!("memory bank '{}' has been deleted", req.bank_id),
            false,
        ));
    }
    let profile = runtime
        .memory
        .resolve_backend_profile(&bank.data.backend_id)?;
    let driver = runtime.memory.build_driver(&profile, None)?;
    let now = rfc3339_ms::truncate_to_millis(Timestamp::now());

    let op = match req.kind {
        MutateMemoryEntryKindDto::UpsertCore => EntryMutation::UpsertCore(CoreFact {
            id: req.entry_id.unwrap_or_default(),
            key: req.key.unwrap_or_default(),
            content: req.content.unwrap_or_default(),
            category: req.category.unwrap_or_else(|| "general".to_owned()),
            updated_at: now,
            deleted: false,
        }),
        MutateMemoryEntryKindDto::DeleteCore => EntryMutation::DeleteCore {
            id: req.entry_id.unwrap_or_default(),
        },
        MutateMemoryEntryKindDto::UpsertEpisode => EntryMutation::UpsertEpisode(MemoryEpisode {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: req.entry_id.unwrap_or_default(),
            rev: 1,
            hlc: String::new(),
            created_at: now,
            updated_at: now,
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
            content: req.content.unwrap_or_default(),
            tags: req.tags,
            importance: req.importance.unwrap_or(5).clamp(1, 10),
            source_chat_id: None,
            source_msg_id: None,
        }),
        MutateMemoryEntryKindDto::DeleteEpisode => EntryMutation::DeleteEpisode {
            id: req.entry_id.unwrap_or_default(),
        },
    };
    driver.mutate_entry(&bank, op).await
}

pub(crate) async fn export_memory_bank_jsonl_in(
    state: &CoreState,
    bank_id: &str,
) -> Result<String, DuskError> {
    let runtime = state.runtime()?;
    let bank = runtime.storage.load_memory_bank_meta(bank_id)?;
    if bank.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.bank_not_found",
            format!("memory bank '{bank_id}' has been deleted"),
            false,
        ));
    }
    let profile = runtime
        .memory
        .resolve_backend_profile(&bank.data.backend_id)?;
    let driver = runtime.memory.build_driver(&profile, None)?;
    let page = driver
        .list_entries(
            &bank,
            EntryFilter {
                kind: None,
                query: None,
                limit: 10_000,
                offset: 0,
            },
        )
        .await?;

    let mut lines = Vec::with_capacity(page.core_facts.len() + page.episodes.len());
    for fact in page.core_facts {
        let dto: CoreFactDto = fact.into();
        let line = serde_json::to_string(&serde_json::json!({
            "type": "core",
            "id": dto.id,
            "key": dto.key,
            "content": dto.content,
            "category": dto.category,
            "updated_at": dto.updated_at,
        }))
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.export_failed",
                format!("failed to serialize core fact for export: {err}"),
                false,
            )
        })?;
        lines.push(line);
    }
    for ep in page.episodes {
        let dto: MemoryEpisodeDto = ep.into();
        let line = serde_json::to_string(&serde_json::json!({
            "type": "episode",
            "id": dto.id,
            "content": dto.content,
            "tags": dto.tags,
            "importance": dto.importance,
            "source_chat_id": dto.source_chat_id,
            "source_msg_id": dto.source_msg_id,
            "created_at": dto.created_at,
            "updated_at": dto.updated_at,
        }))
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.export_failed",
                format!("failed to serialize episode for export: {err}"),
                false,
            )
        })?;
        lines.push(line);
    }
    if lines.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!("{}\n", lines.join("\n")))
    }
}

pub(crate) fn get_character_memory_mounts_in(
    state: &CoreState,
    character_id: &str,
) -> Result<Vec<MemoryMountDto>, DuskError> {
    let runtime = state.runtime()?;
    let ch = runtime.storage.load_character(character_id)?;
    if ch.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{character_id}' has been deleted"),
            false,
        ));
    }
    Ok(ch
        .data
        .default_memory_mounts
        .into_iter()
        .map(Into::into)
        .collect())
}

pub(crate) fn set_character_memory_mounts_in(
    state: &CoreState,
    character_id: &str,
    mounts: Vec<MemoryMountDto>,
) -> Result<Vec<MemoryMountDto>, DuskError> {
    let runtime = state.runtime()?;
    let domain_mounts: Vec<MemoryMount> = mounts.into_iter().map(Into::into).collect();
    validate_memory_mounts(&domain_mounts)?;

    let mut ch = runtime.storage.load_character(character_id)?;
    if ch.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{character_id}' has been deleted"),
            false,
        ));
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    ch.data.default_memory_mounts = domain_mounts;
    let hash = ch.compute_content_hash()?;
    ch.meta.bump_revision(hlc, now, hash);
    runtime.storage.save_character(&ch)?;
    Ok(ch
        .data
        .default_memory_mounts
        .into_iter()
        .map(Into::into)
        .collect())
}

pub(crate) fn get_chat_memory_mounts_in(
    state: &CoreState,
    chat_id: &str,
    is_group: bool,
) -> Result<ChatMemoryMountsDto, DuskError> {
    let runtime = state.runtime()?;
    if is_group {
        let meta = runtime.storage.load_group_chat_meta(chat_id)?;
        if meta.meta.deleted {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.not_found",
                format!("group chat '{chat_id}' has been deleted"),
                false,
            ));
        }
        let is_overridden = meta.data.memory_mounts_override.is_some();
        let effective = meta
            .data
            .memory_mounts_override
            .unwrap_or_default()
            .into_iter()
            .map(Into::into)
            .collect();
        Ok(ChatMemoryMountsDto {
            is_overridden,
            effective_mounts: effective,
            character_default_mounts: Vec::new(),
        })
    } else {
        let meta = runtime.storage.load_chat_meta(chat_id)?;
        if meta.meta.deleted {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.not_found",
                format!("chat '{chat_id}' has been deleted"),
                false,
            ));
        }
        let char_defaults = runtime
            .storage
            .load_character(&meta.data.character_id)
            .ok()
            .filter(|c| !c.meta.deleted)
            .map(|c| c.data.default_memory_mounts)
            .unwrap_or_default();
        let is_overridden = meta.data.memory_mounts_override.is_some();
        let effective =
            resolve_effective_mounts(meta.data.memory_mounts_override.as_deref(), &char_defaults)
                .iter()
                .cloned()
                .map(Into::into)
                .collect();
        Ok(ChatMemoryMountsDto {
            is_overridden,
            effective_mounts: effective,
            character_default_mounts: char_defaults.into_iter().map(Into::into).collect(),
        })
    }
}

pub(crate) fn set_chat_memory_mounts_in(
    state: &CoreState,
    chat_id: &str,
    is_group: bool,
    mounts_override: Option<Vec<MemoryMountDto>>,
) -> Result<ChatMemoryMountsDto, DuskError> {
    let runtime = state.runtime()?;
    let domain_override: Option<Vec<MemoryMount>> = match mounts_override {
        Some(list) => {
            let converted: Vec<MemoryMount> = list.into_iter().map(Into::into).collect();
            validate_memory_mounts(&converted)?;
            Some(converted)
        }
        None => None,
    };

    let (hlc, now) = runtime.next_hlc_and_now()?;
    if is_group {
        let mut meta = runtime.storage.load_group_chat_meta(chat_id)?;
        if meta.meta.deleted {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.not_found",
                format!("group chat '{chat_id}' has been deleted"),
                false,
            ));
        }
        meta.data.memory_mounts_override = domain_override;
        let hash = meta.compute_content_hash()?;
        meta.meta.bump_revision(hlc, now, hash);
        runtime.storage.save_group_chat_meta(&meta)?;
    } else {
        let mut meta = runtime.storage.load_chat_meta(chat_id)?;
        if meta.meta.deleted {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.not_found",
                format!("chat '{chat_id}' has been deleted"),
                false,
            ));
        }
        meta.data.memory_mounts_override = domain_override;
        let hash = meta.compute_content_hash()?;
        meta.meta.bump_revision(hlc, now, hash);
        runtime.storage.save_chat_meta(&meta)?;
    }
    get_chat_memory_mounts_in(state, chat_id, is_group)
}

pub(crate) fn get_memory_outbox_status_in(
    state: &CoreState,
    backend_id: Option<String>,
) -> Result<MemoryOutboxStatusDto, DuskError> {
    let runtime = state.runtime()?;
    let filter_bid = backend_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let pending_count = runtime.memory.outbox().count_pending(filter_bid)?;
    Ok(MemoryOutboxStatusDto { pending_count })
}

pub(crate) async fn flush_memory_outbox_in(
    state: &CoreState,
    backend_id: Option<String>,
) -> Result<MemoryOutboxFlushReportDto, DuskError> {
    let runtime = state.runtime()?;
    let filter_bid = backend_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let report = runtime.memory.flush_outbox(filter_bid, None).await?;
    Ok(MemoryOutboxFlushReportDto {
        flushed: report.flushed,
        failed: report.failed,
        remaining: report.remaining,
    })
}

fn collect_active_branch(all_messages: &[ChatMessage], leaf_id: Option<&str>) -> Vec<ChatMessage> {
    let Some(mut cursor) = leaf_id.map(str::to_owned).or_else(|| {
        all_messages
            .iter()
            .filter(|m| !m.deleted)
            .max_by(|a, b| a.hlc.cmp(&b.hlc))
            .map(|m| m.id.clone())
    }) else {
        return Vec::new();
    };
    let by_id: HashMap<&str, &ChatMessage> =
        all_messages.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut visited = std::collections::HashSet::new();
    let mut rev_path = Vec::new();
    while visited.insert(cursor.clone()) {
        let Some(msg) = by_id.get(cursor.as_str()) else {
            break;
        };
        rev_path.push((*msg).clone());
        match &msg.parent_id {
            Some(pid) => cursor = pid.clone(),
            None => break,
        }
    }
    rev_path.reverse();
    rev_path
}

pub(crate) async fn extract_chat_memory_in(
    state: &CoreState,
    mut req: ExtractChatMemoryRequestDto,
) -> Result<MemoryExtractionResultDto, DuskError> {
    let runtime = state.runtime()?;
    let mounts_dto = get_chat_memory_mounts_in(state, &req.chat_id, req.is_group)?;
    let mounts: Vec<MemoryMount> = mounts_dto
        .effective_mounts
        .into_iter()
        .map(Into::into)
        .collect();
    let Some(primary_bank_id) = find_primary_writable_bank_id(&mounts).map(str::to_owned) else {
        return Ok(MemoryExtractionResultDto {
            bank_id: String::new(),
            extracted_messages: 0,
            core_upserted: 0,
            core_deleted: 0,
            episodes_added: 0,
            messages_ingested: 0,
            queued_to_outbox: false,
            skipped_reason: Some("no_writable_bank".to_owned()),
        });
    };

    let bank = runtime.storage.load_memory_bank_meta(&primary_bank_id)?;
    if bank.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.bank_not_found",
            format!("memory bank '{primary_bank_id}' has been deleted"),
            false,
        ));
    }

    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;
    let (character_id, char_name, user_name, active_branch) = if req.is_group {
        let meta = runtime.storage.load_group_chat_meta(&req.chat_id)?;
        let msgs = runtime.storage.load_group_chat_messages(&req.chat_id)?;
        let leaf = view_state
            .as_ref()
            .and_then(|v| v.active_leaf_msg_id.as_deref())
            .or(meta.data.active_leaf_msg_id.as_deref());
        let branch = collect_active_branch(&msgs, leaf);
        let user_n = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|pid| runtime.storage.load_persona(pid).ok())
            .filter(|p| !p.meta.deleted)
            .map(|p| p.data.name)
            .unwrap_or_else(|| "User".to_owned());
        (String::new(), meta.data.title, user_n, branch)
    } else {
        let meta = runtime.storage.load_chat_meta(&req.chat_id)?;
        let msgs = runtime.storage.load_chat_messages(&req.chat_id)?;
        let leaf = view_state
            .as_ref()
            .and_then(|v| v.active_leaf_msg_id.as_deref())
            .or(meta.data.active_leaf_msg_id.as_deref());
        let branch = collect_active_branch(&msgs, leaf);
        let char_n = runtime
            .storage
            .load_character(&meta.data.character_id)
            .ok()
            .filter(|c| !c.meta.deleted)
            .map(|c| c.data.name)
            .unwrap_or_else(|| "Character".to_owned());
        let user_n = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|pid| runtime.storage.load_persona(pid).ok())
            .filter(|p| !p.meta.deleted)
            .map(|p| p.data.name)
            .unwrap_or_else(|| "User".to_owned());
        (meta.data.character_id, char_n, user_n, branch)
    };

    let aux_llm = match (
        req.provider,
        req.base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        req.model_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        (Some(provider), Some(base_url), Some(model_id)) => {
            let key = req.api_key.take().unwrap_or_default();
            Some(AuxLlmCredentials {
                provider: provider.into(),
                base_url: base_url.to_owned(),
                api_key: SecretApiKey::new(key),
                model_id: model_id.to_owned(),
            })
        }
        _ => None,
    };

    let outcome = run_bank_memory_extraction(
        &runtime.memory,
        &bank,
        &req.chat_id,
        &character_id,
        &char_name,
        &user_name,
        &active_branch,
        req.force_ignore_lag,
        aux_llm,
        CancellationToken::new(),
    )
    .await?;

    Ok(MemoryExtractionResultDto {
        bank_id: outcome.bank_id,
        extracted_messages: outcome.extracted_messages,
        core_upserted: outcome.apply.core_upserted,
        core_deleted: outcome.apply.core_deleted,
        episodes_added: outcome.apply.episodes_added,
        messages_ingested: outcome.apply.messages_ingested,
        queued_to_outbox: outcome.queued_to_outbox,
        skipped_reason: outcome.skipped_reason,
    })
}
