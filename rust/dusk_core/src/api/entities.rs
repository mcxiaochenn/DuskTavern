//! FFI business APIs for Characters, Personas, World Info, Presets, Blobs, and local index rebuild.
//!
//! Aligned with `docs/plans/v0.1-mvp-plan.md` Task V1-7 §4 and `AGENTS.md` §3 & §5:
//! - Entity details are always read from authoritative `vault/` files.
//! - Binary blobs are stored deduplicated under `vault/blobs/` with SHA-256 verification.
//! - Deletions are non-destructive soft-delete tombstones with canonical `content_hash`.
//! - Zero `.unwrap()` / `.expect()` / `panic!` in non-test library code.

use std::collections::HashMap;
use std::time::Instant;

use serde_json::{Map, Value};
use tracing::warn;

use crate::api::lifecycle::{global_state, CoreState};
use crate::api::types::{
    CharacterDetailDto, CharacterSummaryDto, DisplayRegexBatchRequestDto,
    DisplayRegexBatchResultDto, DisplayRegexOutputItemDto, ExportCharxResultDto,
    ExportPngResultDto, ImportCharacterResultDto, ImportPresetResultDto, PersonaDto, PresetDto,
    RebuildStatsDto, RegexPlacementDto, RegexScriptDto, RegexTestResultDto, SamplingParamsDto,
    WorldInfoDto, WorldInfoEntryDto, WorldInfoSummaryDto,
};
use crate::domain::{
    new_uuid_v7, rfc3339_ms, Character, CharacterData, DuskError, DuskErrorCode, EntityMeta,
    Persona, PersonaData, Preset, PresetData, RegexScript, WorldInfo, WorldInfoData,
    WorldInfoEntry,
};
use crate::engine::{
    apply_regex_scripts, collect_ordered_scripts, RegexExecutionTrack, RegexLimits,
};
use crate::formats::{
    export_character_to_charx, export_character_to_png,
    export_external_preset_json as export_external_preset_json_core, import_character_from_bytes,
    import_external_preset_json as import_external_preset_json_core, png_chunk, PngExportOptions,
    DUSK_INTERNAL_EXT_PREFIX,
};
use crate::storage::blobs::validate_blob_rel_path;
use crate::storage::AuditRecordInput;

const MAX_UPLOAD_AVATAR_BYTES: usize = 16 * 1024 * 1024;

/// Lists active character summaries from `local/index.db`, with optional search query and tag filter.
pub async fn list_characters(
    query: Option<String>,
    tag: Option<String>,
) -> Result<Vec<CharacterSummaryDto>, DuskError> {
    list_characters_in(global_state(), query, tag)
}

/// Loads full character details directly from `vault/characters/<id>.json`.
pub async fn get_character(id: String) -> Result<CharacterDetailDto, DuskError> {
    get_character_in(global_state(), &id)
}

/// Creates or updates a character entity in `vault/characters/<id>.json` and updates `local/index.db`.
pub async fn upsert_character(dto: CharacterDetailDto) -> Result<CharacterDetailDto, DuskError> {
    upsert_character_in(global_state(), dto)
}

/// Imports a character card from raw `.png`, `.json`, or `.charx` bytes, persisting blobs,
/// extracted embedded World Info, and the character entity into `vault/`.
pub async fn import_character_bytes(
    filename: String,
    bytes: Vec<u8>,
) -> Result<ImportCharacterResultDto, DuskError> {
    tokio::task::spawn_blocking(move || {
        import_character_bytes_in(global_state(), &filename, &bytes)
    })
    .await
    .map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.core.blocking_task_failed",
            format!("import_character_bytes task failed: {err}"),
            false,
        )
    })?
}

/// Exports a character card to PNG bytes (`ccv3` + optional strict V2 `chara` backfill).
pub async fn export_character_png(
    id: String,
    write_v2_backfill: bool,
) -> Result<ExportPngResultDto, DuskError> {
    tokio::task::spawn_blocking(move || {
        export_character_png_in(global_state(), &id, write_v2_backfill)
    })
    .await
    .map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.core.blocking_task_failed",
            format!("export_character_png task failed: {err}"),
            false,
        )
    })?
}

/// Exports a character card (with all stored multi-assets and bound lorebook) as a `.charx` archive.
pub async fn export_character_charx(id: String) -> Result<ExportCharxResultDto, DuskError> {
    tokio::task::spawn_blocking(move || export_character_charx_in(global_state(), &id))
        .await
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.core.blocking_task_failed",
                format!("export_character_charx task failed: {err}"),
                false,
            )
        })?
}

/// Imports an external OpenAI-style community preset JSON document (scrubbing any secret keys).
pub async fn import_external_preset_json(
    json_str: String,
    fallback_name: Option<String>,
) -> Result<ImportPresetResultDto, DuskError> {
    import_external_preset_json_in(global_state(), &json_str, fallback_name.as_deref())
}

/// Exports a stored preset as an external OpenAI-style community preset JSON string.
pub async fn export_external_preset_json(preset_id: String) -> Result<String, DuskError> {
    export_external_preset_json_in(global_state(), &preset_id)
}

/// Executes a single regex script inside the sandbox with hard safety limits.
pub async fn test_regex_script(
    script: RegexScriptDto,
    sample_text: String,
    placement: RegexPlacementDto,
    depth: u32,
) -> Result<RegexTestResultDto, DuskError> {
    test_regex_script_impl(script, &sample_text, placement, depth)
}

/// Applies `display_only` regex projection in batch for UI rendering without persisting changes.
pub async fn apply_display_regex_batch(
    req: DisplayRegexBatchRequestDto,
) -> Result<DisplayRegexBatchResultDto, DuskError> {
    apply_display_regex_batch_in(global_state(), req)
}

/// Soft-deletes a character entity (idempotent tombstone with canonical `content_hash`).
pub async fn delete_character(id: String) -> Result<(), DuskError> {
    delete_character_in(global_state(), &id)
}

/// Loads and SHA-256 verifies immutable bytes from `vault/blobs/<xx>/<sha256>.<ext>`.
pub async fn get_blob_bytes(rel_path: String) -> Result<Vec<u8>, DuskError> {
    let runtime = global_state().runtime()?;
    runtime.storage.get_blob(&rel_path)
}

/// Validates and stores an uploaded image asset (PNG/JPG/WebP/GIF, max 16 MiB) in `vault/blobs/`.
///
/// Returns the canonical relative blob path `"blobs/xx/<sha256>.<ext>"`.
pub async fn put_blob_bytes(bytes: Vec<u8>, ext: String) -> Result<String, DuskError> {
    tokio::task::spawn_blocking(move || put_blob_bytes_in(global_state(), &bytes, &ext))
        .await
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.core.blocking_task_failed",
                format!("put_blob_bytes task failed: {err}"),
                false,
            )
        })?
}

/// Lists all active User Personas loaded from `vault/personas/`, default persona first.
pub async fn list_personas() -> Result<Vec<PersonaDto>, DuskError> {
    list_personas_in(global_state())
}

/// Creates or updates a User Persona entity (enforcing at most one active `is_default`).
pub async fn upsert_persona(dto: PersonaDto) -> Result<PersonaDto, DuskError> {
    upsert_persona_in(global_state(), dto)
}

/// Soft-deletes a User Persona entity.
pub async fn delete_persona(id: String) -> Result<(), DuskError> {
    delete_persona_in(global_state(), &id)
}

/// Lists active World Info summaries from `local/index.db`.
pub async fn list_world_infos() -> Result<Vec<WorldInfoSummaryDto>, DuskError> {
    list_world_infos_in(global_state())
}

/// Loads a full World Info book directly from `vault/world_info/<id>.json`.
pub async fn get_world_info(id: String) -> Result<WorldInfoDto, DuskError> {
    get_world_info_in(global_state(), &id)
}

/// Creates or updates a World Info book in `vault/world_info/<id>.json`.
pub async fn upsert_world_info(dto: WorldInfoDto) -> Result<WorldInfoDto, DuskError> {
    upsert_world_info_in(global_state(), dto)
}

/// Soft-deletes a World Info book.
pub async fn delete_world_info(id: String) -> Result<(), DuskError> {
    delete_world_info_in(global_state(), &id)
}

/// Lists all active Presets loaded from `vault/presets/`.
pub async fn list_presets() -> Result<Vec<PresetDto>, DuskError> {
    list_presets_in(global_state())
}

/// Creates or updates a Preset entity in `vault/presets/<id>.json`.
pub async fn upsert_preset(dto: PresetDto) -> Result<PresetDto, DuskError> {
    upsert_preset_in(global_state(), dto)
}

/// Soft-deletes a Preset entity.
pub async fn delete_preset(id: String) -> Result<(), DuskError> {
    delete_preset_in(global_state(), &id)
}

/// Triggers a full lossless rebuild of `local/index.db` from `vault/`.
pub async fn rebuild_local_index() -> Result<RebuildStatsDto, DuskError> {
    tokio::task::spawn_blocking(|| rebuild_local_index_in(global_state()))
        .await
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.core.blocking_task_failed",
                format!("rebuild_local_index task failed: {err}"),
                false,
            )
        })?
}

// ============================================================================
// Internal Implementations (testable with isolated CoreState)
// ============================================================================

pub(crate) fn list_characters_in(
    state: &CoreState,
    query: Option<String>,
    tag: Option<String>,
) -> Result<Vec<CharacterSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_characters_index(false)?;

    let query_lower = query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let tag_lower = tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let filtered = rows
        .into_iter()
        .filter(|row| {
            if let Some(ref target_tag) = tag_lower {
                if !row.tags.iter().any(|t| t.to_lowercase() == *target_tag) {
                    return false;
                }
            }
            if let Some(ref q) = query_lower {
                let name_matches = row.name.to_lowercase().contains(q);
                let tag_matches = row.tags.iter().any(|t| t.to_lowercase().contains(q));
                if !name_matches && !tag_matches {
                    return false;
                }
            }
            true
        })
        .map(|row| CharacterSummaryDto {
            id: row.id,
            name: row.name,
            avatar_blob: row.avatar_blob,
            tags: row.tags,
            updated_hlc: row.updated_hlc,
        })
        .collect();

    Ok(filtered)
}

pub(crate) fn get_character_in(
    state: &CoreState,
    id: &str,
) -> Result<CharacterDetailDto, DuskError> {
    let runtime = state.runtime()?;
    let entity = runtime.storage.load_character(id)?;
    if entity.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{id}' has been deleted"),
            false,
        ));
    }
    character_to_dto(&entity)
}

pub(crate) fn upsert_character_in(
    state: &CoreState,
    dto: CharacterDetailDto,
) -> Result<CharacterDetailDto, DuskError> {
    if dto.name.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_name",
            "character name must not be empty",
            false,
        ));
    }

    let runtime = state.runtime()?;
    let avatar_blob = normalize_and_validate_blob_path(dto.avatar_blob)?;
    let mut validated_assets = Vec::with_capacity(dto.assets.len());
    for mut asset in dto.assets {
        let trimmed_path = asset.blob_path.trim().to_owned();
        validate_blob_rel_path(&trimmed_path)?;
        asset.blob_path = trimmed_path;
        validated_assets.push(asset.into());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let trimmed_id = dto.id.trim();

    let existing = if trimmed_id.is_empty() {
        None
    } else {
        match runtime.storage.load_character(trimmed_id) {
            Ok(found) => Some(found),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        }
    };

    let mut extensions = if dto.extensions_json.trim().is_empty() {
        existing
            .as_ref()
            .map(|e| e.data.extensions.clone())
            .unwrap_or_default()
    } else {
        parse_extensions_json(&dto.extensions_json)?
    };

    // Preserve internal round-trip staging keys (e.g. V3 metadata) from existing entity
    // if the UI form omitted them during edits.
    if let Some(prev) = &existing {
        for (k, v) in &prev.data.extensions {
            if k.starts_with(DUSK_INTERNAL_EXT_PREFIX) && !extensions.contains_key(k) {
                extensions.insert(k.clone(), v.clone());
            }
        }
    }

    let regex_scripts = dto_to_regex_scripts(dto.regex_scripts)?;

    let source_spec = if dto.source_spec.trim().is_empty() {
        "chara_card_v3".to_owned()
    } else {
        dto.source_spec
    };

    let data = CharacterData {
        name: dto.name,
        nickname: dto.nickname,
        avatar_blob,
        description: dto.description,
        personality: dto.personality,
        scenario: dto.scenario,
        first_mes: dto.first_mes,
        mes_example: dto.mes_example,
        system_prompt: dto.system_prompt,
        post_history_instructions: dto.post_history_instructions,
        alternate_greetings: dto.alternate_greetings,
        group_only_greetings: dto.group_only_greetings,
        creator: dto.creator,
        character_version: dto.character_version,
        creator_notes: dto.creator_notes,
        tags: dto.tags,
        source_spec,
        bound_world_info_ids: dto.bound_world_info_ids,
        default_memory_mounts: existing
            .as_ref()
            .map(|prev| prev.data.default_memory_mounts.clone())
            .unwrap_or_default(),
        assets: validated_assets,
        regex_scripts,
        extensions,
    };

    let is_update = existing.is_some();
    let changed_fields = match &existing {
        Some(prev) => diff_character_fields(&prev.data, &data),
        None => vec!["name".to_owned()],
    };
    let entity = match existing {
        Some(mut prev) => {
            prev.meta.deleted = false;
            prev.meta.deleted_at = None;
            prev.data = data;
            let hash = prev.compute_content_hash()?;
            prev.meta.bump_revision(hlc, now, hash);
            prev
        }
        None => {
            let id = if trimmed_id.is_empty() {
                new_uuid_v7()
            } else {
                trimmed_id.to_owned()
            };
            let mut created = Character {
                meta: EntityMeta::new(id, hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            created
        }
    };

    runtime.storage.save_character(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "character".to_owned(),
        action: if is_update { "update" } else { "create" }.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: if is_update {
            format!(
                "更新角色「{}」（rev={}）",
                entity.data.name, entity.meta.rev
            )
        } else {
            format!("新建角色「{}」", entity.data.name)
        },
        changed_fields,
        outcome: "success".to_owned(),
        error_code: None,
    });
    character_to_dto(&entity)
}

pub(crate) fn put_blob_bytes_in(
    state: &CoreState,
    bytes: &[u8],
    ext: &str,
) -> Result<String, DuskError> {
    if bytes.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.blob.empty",
            "uploaded image bytes must not be empty",
            false,
        ));
    }
    if bytes.len() > MAX_UPLOAD_AVATAR_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.blob.too_large",
            "uploaded image exceeds 16 MiB limit",
            false,
        ));
    }
    let normalized_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let safe_ext = match normalized_ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => normalized_ext.as_str(),
        _ => {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.blob.unsupported_image_ext",
                "only png/jpg/jpeg/webp/gif images are supported",
                false,
            ));
        }
    };

    let runtime = state.runtime()?;
    let rel_path = runtime.storage.put_blob(bytes, safe_ext)?;
    runtime.record_audit(AuditRecordInput {
        category: "asset".to_owned(),
        action: "upload_blob".to_owned(),
        target_id: Some(rel_path.clone()),
        summary: format!("保存本地图片资源（.{safe_ext}，{} 字节）", bytes.len()),
        changed_fields: vec!["blob".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(rel_path)
}

pub(crate) fn import_character_bytes_in(
    state: &CoreState,
    filename: &str,
    bytes: &[u8],
) -> Result<ImportCharacterResultDto, DuskError> {
    let runtime = state.runtime()?;
    let mut bundle = import_character_from_bytes(filename, bytes)?;

    // 1. Persist every extracted binary asset into content-addressed `vault/blobs/`.
    for blob in &bundle.raw_blobs {
        let stored_path = runtime.storage.put_blob(&blob.bytes, &blob.ext)?;
        if stored_path != blob.blob_path {
            // Reconcile avatar / asset path if extension normalization differed.
            if bundle.character.avatar_blob.as_deref() == Some(blob.blob_path.as_str()) {
                bundle.character.avatar_blob = Some(stored_path.clone());
            }
            for asset in &mut bundle.character.assets {
                if asset.blob_path == blob.blob_path {
                    asset.blob_path = stored_path.clone();
                }
            }
        }
    }

    // 2. Persist embedded `character_book` as an independent WorldInfo entity and bind it.
    let mut embedded_world_info_id = None;
    if let Some(mut wi_data) = bundle.embedded_world_info.take() {
        if wi_data.name.trim().is_empty() {
            let base = bundle.character.name.trim();
            wi_data.name = if base.is_empty() {
                "Embedded World Info".to_owned()
            } else {
                format!("{base} Lorebook")
            };
        }
        for entry in &mut wi_data.entries {
            if entry.uid.trim().is_empty() {
                entry.uid = new_uuid_v7();
            }
        }

        let (wi_hlc, wi_now) = runtime.next_hlc_and_now()?;
        let wi_id = new_uuid_v7();
        let mut wi_entity = WorldInfo {
            meta: EntityMeta::new(wi_id.clone(), wi_hlc, wi_now, String::new()),
            data: wi_data,
        };
        wi_entity.refresh_content_hash()?;
        runtime.storage.save_world_info(&wi_entity)?;

        if !bundle.character.bound_world_info_ids.contains(&wi_id) {
            bundle.character.bound_world_info_ids.push(wi_id.clone());
        }
        embedded_world_info_id = Some(wi_id);
    }

    // 3. Persist the imported Character entity.
    let (char_hlc, char_now) = runtime.next_hlc_and_now()?;
    let char_id = new_uuid_v7();
    let mut char_entity = Character {
        meta: EntityMeta::new(char_id, char_hlc, char_now, String::new()),
        data: bundle.character,
    };
    char_entity.refresh_content_hash()?;
    runtime.storage.save_character(&char_entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "character".to_owned(),
        action: "import".to_owned(),
        target_id: Some(char_entity.meta.id.clone()),
        summary: format!(
            "导入角色「{}」（{}）",
            char_entity.data.name,
            if embedded_world_info_id.is_some() {
                "含内嵌世界书"
            } else {
                "独立角色卡"
            }
        ),
        changed_fields: vec!["character".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(ImportCharacterResultDto {
        character: character_to_dto(&char_entity)?,
        embedded_world_info_id,
        warnings: bundle.warnings,
    })
}

pub(crate) fn export_character_png_in(
    state: &CoreState,
    id: &str,
    write_v2_backfill: bool,
) -> Result<ExportPngResultDto, DuskError> {
    let runtime = state.runtime()?;
    let character = runtime.storage.load_character(id)?;
    if character.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{id}' has been deleted"),
            false,
        ));
    }

    let mut extra_warnings = Vec::new();
    let avatar_png = match character.data.avatar_blob.as_deref() {
        Some(rel_path) => match runtime.storage.get_blob(rel_path) {
            Ok(bytes) if bytes.starts_with(&png_chunk::PNG_SIGNATURE) => bytes,
            Ok(_) => {
                extra_warnings.push(
                    "Stored avatar is not a PNG image; exported card uses a placeholder PNG canvas."
                        .to_owned(),
                );
                build_placeholder_png()?
            }
            Err(_) => {
                extra_warnings.push(
                    "Stored avatar blob could not be read; exported card uses a placeholder PNG canvas."
                        .to_owned(),
                );
                build_placeholder_png()?
            }
        },
        None => {
            extra_warnings.push(
                "Character has no PNG avatar; exported card uses a placeholder PNG canvas."
                    .to_owned(),
            );
            build_placeholder_png()?
        }
    };

    let mut embedded_wi: Option<WorldInfoData> = None;
    let mut active_bound_wi_count: usize = 0;
    for wi_id in &character.data.bound_world_info_ids {
        match runtime.storage.load_world_info(wi_id) {
            Ok(book) if !book.meta.deleted => {
                active_bound_wi_count += 1;
                if embedded_wi.is_none() {
                    embedded_wi = Some(book.data);
                }
            }
            Ok(_) => {}
            Err(err) if err.code == DuskErrorCode::NotFound => {}
            Err(err) => {
                warn!(
                    world_info_id = %wi_id,
                    error = %err,
                    "failed to load bound world info during PNG export"
                );
            }
        }
    }
    if active_bound_wi_count > 1 {
        extra_warnings.push(format!(
            "Character binds {active_bound_wi_count} World Info books; PNG character_book only embeds the first book."
        ));
    }

    let mut result = export_character_to_png(
        &character.data,
        embedded_wi.as_ref(),
        &avatar_png,
        PngExportOptions {
            write_v2_backfill_chunk: write_v2_backfill,
        },
    )?;
    extra_warnings.append(&mut result.warnings);
    runtime.record_audit(AuditRecordInput {
        category: "character".to_owned(),
        action: "export".to_owned(),
        target_id: Some(character.meta.id.clone()),
        summary: format!(
            "导出角色「{}」PNG（{}）",
            character.data.name,
            if result.wrote_v2_backfill {
                "含旧版兼容"
            } else {
                "仅新版格式"
            }
        ),
        changed_fields: Vec::new(),
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(ExportPngResultDto {
        png_bytes: result.png_bytes,
        warnings: extra_warnings,
        wrote_v2_backfill: result.wrote_v2_backfill,
    })
}

pub(crate) fn delete_character_in(state: &CoreState, id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut entity = runtime.storage.load_character(id)?;
    if entity.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_character(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "character".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("删除角色「{}」", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn list_personas_in(state: &CoreState) -> Result<Vec<PersonaDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_personas_index(false)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match runtime.storage.load_persona(&row.id) {
            Ok(entity) if !entity.meta.deleted => out.push(persona_to_dto(&entity)),
            Ok(_) => {}
            Err(err) if err.code == DuskErrorCode::NotFound => {}
            Err(err) => {
                warn!(persona_id = %row.id, error = %err, "skipping unreadable persona in vault");
            }
        }
    }
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    Ok(out)
}

pub(crate) fn upsert_persona_in(
    state: &CoreState,
    dto: PersonaDto,
) -> Result<PersonaDto, DuskError> {
    if dto.name.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_name",
            "persona name must not be empty",
            false,
        ));
    }

    let runtime = state.runtime()?;
    let avatar_blob = normalize_and_validate_blob_path(dto.avatar_blob)?;
    let _default_guard = runtime.persona_default_lock.lock().map_err(|_| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.core.lock_poisoned",
            "internal persona default mutex poisoned",
            false,
        )
    })?;

    let trimmed_id = dto.id.trim();
    let existing = if trimmed_id.is_empty() {
        None
    } else {
        match runtime.storage.load_persona(trimmed_id) {
            Ok(found) => Some(found),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        }
    };

    let target_id = match &existing {
        Some(prev) => prev.meta.id.clone(),
        None if !trimmed_id.is_empty() => trimmed_id.to_owned(),
        None => new_uuid_v7(),
    };

    // Enforce single active default persona when `is_default == true`.
    if dto.is_default {
        for row in runtime.storage.list_personas_index(false)? {
            if row.id != target_id && row.is_default {
                match runtime.storage.load_persona(&row.id) {
                    Ok(mut other) if !other.meta.deleted && other.data.is_default => {
                        let (hlc, now) = runtime.next_hlc_and_now()?;
                        other.data.is_default = false;
                        let hash = other.compute_content_hash()?;
                        other.meta.bump_revision(hlc, now, hash);
                        runtime.storage.save_persona(&other)?;
                    }
                    Ok(_) => {}
                    Err(err) if err.code == DuskErrorCode::NotFound => {}
                    Err(err) => {
                        warn!(
                            persona_id = %row.id,
                            error = %err,
                            "failed to clear previous default persona"
                        );
                    }
                }
            }
        }
    }

    let data = PersonaData {
        name: dto.name,
        avatar_blob,
        description: dto.description,
        injection_position: dto.injection_position.into(),
        injection_depth: dto.injection_depth,
        is_default: dto.is_default,
    };

    let is_update = existing.is_some();
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let entity = match existing {
        Some(mut prev) => {
            prev.meta.deleted = false;
            prev.meta.deleted_at = None;
            prev.data = data;
            let hash = prev.compute_content_hash()?;
            prev.meta.bump_revision(hlc, now, hash);
            prev
        }
        None => {
            let mut created = Persona {
                meta: EntityMeta::new(target_id, hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            created
        }
    };

    runtime.storage.save_persona(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "persona".to_owned(),
        action: if is_update { "update" } else { "create" }.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: if is_update {
            format!("更新人设「{}」", entity.data.name)
        } else {
            format!("新建人设「{}」", entity.data.name)
        },
        changed_fields: vec!["persona".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(persona_to_dto(&entity))
}

pub(crate) fn delete_persona_in(state: &CoreState, id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut entity = runtime.storage.load_persona(id)?;
    if entity.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_persona(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "persona".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("删除人设「{}」", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn list_world_infos_in(
    state: &CoreState,
) -> Result<Vec<WorldInfoSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_world_infos_index(false)?;
    Ok(rows
        .into_iter()
        .map(|row| WorldInfoSummaryDto {
            id: row.id,
            name: row.name,
            entry_count: u32::try_from(row.entry_count).unwrap_or(u32::MAX),
            updated_hlc: row.updated_hlc,
        })
        .collect())
}

pub(crate) fn get_world_info_in(state: &CoreState, id: &str) -> Result<WorldInfoDto, DuskError> {
    let runtime = state.runtime()?;
    let entity = runtime.storage.load_world_info(id)?;
    if entity.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("world_info '{id}' has been deleted"),
            false,
        ));
    }
    world_info_to_dto(&entity)
}

pub(crate) fn upsert_world_info_in(
    state: &CoreState,
    dto: WorldInfoDto,
) -> Result<WorldInfoDto, DuskError> {
    if dto.name.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_name",
            "world info name must not be empty",
            false,
        ));
    }

    let runtime = state.runtime()?;
    let trimmed_id = dto.id.trim();
    let existing = if trimmed_id.is_empty() {
        None
    } else {
        match runtime.storage.load_world_info(trimmed_id) {
            Ok(found) => Some(found),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        }
    };

    let book_extensions = if dto.extensions_json.trim().is_empty() {
        existing
            .as_ref()
            .map(|e| e.data.extensions.clone())
            .unwrap_or_default()
    } else {
        parse_extensions_json(&dto.extensions_json)?
    };

    let prev_entry_exts: HashMap<&str, &Map<String, Value>> = existing
        .as_ref()
        .map(|e| {
            e.data
                .entries
                .iter()
                .map(|entry| (entry.uid.as_str(), &entry.extensions))
                .collect()
        })
        .unwrap_or_default();

    let mut entries = Vec::with_capacity(dto.entries.len());
    for entry_dto in dto.entries {
        let uid = if entry_dto.uid.trim().is_empty() {
            new_uuid_v7()
        } else {
            entry_dto.uid
        };
        let entry_ext = if entry_dto.extensions_json.trim().is_empty() {
            prev_entry_exts
                .get(uid.as_str())
                .map(|m| (*m).clone())
                .unwrap_or_default()
        } else {
            parse_extensions_json(&entry_dto.extensions_json)?
        };
        entries.push(WorldInfoEntry {
            uid,
            comment: entry_dto.comment,
            enabled: entry_dto.enabled,
            constant: entry_dto.constant,
            keys: entry_dto.keys,
            secondary_keys: entry_dto.secondary_keys,
            selective_logic: entry_dto.selective_logic.into(),
            use_regex: entry_dto.use_regex,
            case_sensitive: entry_dto.case_sensitive,
            match_whole_words: entry_dto.match_whole_words,
            content: entry_dto.content,
            position: entry_dto.position.into(),
            depth: entry_dto.depth,
            role: entry_dto.role.into(),
            order: entry_dto.order,
            priority: entry_dto.priority,
            probability: entry_dto.probability.min(100),
            exclude_recursion: entry_dto.exclude_recursion,
            prevent_recursion: entry_dto.prevent_recursion,
            sticky: entry_dto.sticky,
            cooldown: entry_dto.cooldown,
            delay: entry_dto.delay,
            extensions: entry_ext,
        });
    }

    let data = WorldInfoData {
        name: dto.name,
        description: dto.description,
        scan_depth: dto.scan_depth,
        token_budget: dto.token_budget,
        recursive_scanning: dto.recursive_scanning,
        max_recursion_steps: dto.max_recursion_steps,
        entries,
        extensions: book_extensions,
    };

    let is_update = existing.is_some();
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let entity = match existing {
        Some(mut prev) => {
            prev.meta.deleted = false;
            prev.meta.deleted_at = None;
            prev.data = data;
            let hash = prev.compute_content_hash()?;
            prev.meta.bump_revision(hlc, now, hash);
            prev
        }
        None => {
            let id = if trimmed_id.is_empty() {
                new_uuid_v7()
            } else {
                trimmed_id.to_owned()
            };
            let mut created = WorldInfo {
                meta: EntityMeta::new(id, hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            created
        }
    };

    runtime.storage.save_world_info(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "world_info".to_owned(),
        action: if is_update { "update" } else { "create" }.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!(
            "{}世界书「{}」（{} 条目）",
            if is_update { "更新" } else { "新建" },
            entity.data.name,
            entity.data.entries.len()
        ),
        changed_fields: vec!["world_info".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    world_info_to_dto(&entity)
}

pub(crate) fn delete_world_info_in(state: &CoreState, id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut entity = runtime.storage.load_world_info(id)?;
    if entity.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_world_info(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "world_info".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("删除世界书「{}」", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn list_presets_in(state: &CoreState) -> Result<Vec<PresetDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_presets_index(false)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        match runtime.storage.load_preset(&row.id) {
            Ok(entity) if !entity.meta.deleted => out.push(preset_to_dto(&entity)?),
            Ok(_) => {}
            Err(err) if err.code == DuskErrorCode::NotFound => {}
            Err(err) => {
                warn!(preset_id = %row.id, error = %err, "skipping unreadable preset in vault");
            }
        }
    }
    Ok(out)
}

pub(crate) fn upsert_preset_in(state: &CoreState, dto: PresetDto) -> Result<PresetDto, DuskError> {
    if dto.name.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_name",
            "preset name must not be empty",
            false,
        ));
    }
    if dto.max_context_tokens == 0
        || dto.max_response_tokens == 0
        || dto.max_response_tokens >= dto.max_context_tokens
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_preset_budget",
            "preset must satisfy 0 < max_response_tokens < max_context_tokens",
            false,
        ));
    }
    validate_sampling_params(&dto.sampling)?;

    let runtime = state.runtime()?;
    let trimmed_id = dto.id.trim();
    let existing = if trimmed_id.is_empty() {
        None
    } else {
        match runtime.storage.load_preset(trimmed_id) {
            Ok(found) => Some(found),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        }
    };

    let extensions = if dto.extensions_json.trim().is_empty() {
        existing
            .as_ref()
            .map(|e| e.data.extensions.clone())
            .unwrap_or_default()
    } else {
        parse_extensions_json(&dto.extensions_json)?
    };

    let prompt_order = if dto.prompt_order.is_empty() {
        PresetData::default_prompt_order()
    } else {
        dto.prompt_order.into_iter().map(Into::into).collect()
    };

    let regex_scripts = dto_to_regex_scripts(dto.regex_scripts)?;

    let data = PresetData {
        name: dto.name,
        provider_profile_ref: dto.provider_profile_ref,
        model_id: dto.model_id,
        max_context_tokens: dto.max_context_tokens,
        max_response_tokens: dto.max_response_tokens,
        sampling: dto.sampling.into(),
        prompt_order,
        reasoning: dto.reasoning.map(Into::into),
        context: dto.context.map(Into::into),
        regex_scripts,
        extensions,
    };

    let is_update = existing.is_some();
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let entity = match existing {
        Some(mut prev) => {
            prev.meta.deleted = false;
            prev.meta.deleted_at = None;
            prev.data = data;
            let hash = prev.compute_content_hash()?;
            prev.meta.bump_revision(hlc, now, hash);
            prev
        }
        None => {
            let id = if trimmed_id.is_empty() {
                new_uuid_v7()
            } else {
                trimmed_id.to_owned()
            };
            let mut created = Preset {
                meta: EntityMeta::new(id, hlc, now, String::new()),
                data,
            };
            created.refresh_content_hash()?;
            created
        }
    };

    runtime.storage.save_preset(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "preset".to_owned(),
        action: if is_update { "update" } else { "create" }.to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!(
            "{}预设「{}」",
            if is_update { "更新" } else { "新建" },
            entity.data.name
        ),
        changed_fields: vec!["preset".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    preset_to_dto(&entity)
}

pub(crate) fn delete_preset_in(state: &CoreState, id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut entity = runtime.storage.load_preset(id)?;
    if entity.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    entity.mark_deleted(hlc, now)?;
    runtime.storage.save_preset(&entity)?;
    runtime.record_audit(AuditRecordInput {
        category: "preset".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("删除预设「{}」", entity.data.name),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn rebuild_local_index_in(state: &CoreState) -> Result<RebuildStatsDto, DuskError> {
    let runtime = state.runtime()?;
    let stats = runtime.storage.rebuild_index()?;
    let dto = RebuildStatsDto {
        characters: u32::try_from(stats.characters).unwrap_or(u32::MAX),
        personas: u32::try_from(stats.personas).unwrap_or(u32::MAX),
        world_infos: u32::try_from(stats.world_infos).unwrap_or(u32::MAX),
        presets: u32::try_from(stats.presets).unwrap_or(u32::MAX),
        chats: u32::try_from(stats.chats).unwrap_or(u32::MAX),
        group_chats: u32::try_from(stats.group_chats).unwrap_or(u32::MAX),
        messages_indexed: u32::try_from(stats.messages_indexed).unwrap_or(u32::MAX),
        conflicts: u32::try_from(stats.conflicts).unwrap_or(u32::MAX),
        rebuilt_at: stats.rebuilt_at,
    };
    runtime.record_audit(AuditRecordInput {
        category: "system".to_owned(),
        action: "rebuild_index".to_owned(),
        target_id: None,
        summary: format!(
            "重建本地索引（角色 {}，世界书 {}，对话 {}，消息 {}）",
            dto.characters, dto.world_infos, dto.chats, dto.messages_indexed
        ),
        changed_fields: vec!["index_db".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(dto)
}

fn diff_character_fields(prev: &CharacterData, next: &CharacterData) -> Vec<String> {
    let mut fields = Vec::new();
    if prev.name != next.name {
        fields.push("name".to_owned());
    }
    if prev.nickname != next.nickname {
        fields.push("nickname".to_owned());
    }
    if prev.avatar_blob != next.avatar_blob {
        fields.push("avatar".to_owned());
    }
    if prev.description != next.description {
        fields.push("description".to_owned());
    }
    if prev.personality != next.personality {
        fields.push("personality".to_owned());
    }
    if prev.scenario != next.scenario {
        fields.push("scenario".to_owned());
    }
    if prev.first_mes != next.first_mes {
        fields.push("first_mes".to_owned());
    }
    if prev.alternate_greetings != next.alternate_greetings {
        fields.push("alternate_greetings".to_owned());
    }
    if prev.mes_example != next.mes_example {
        fields.push("mes_example".to_owned());
    }
    if prev.system_prompt != next.system_prompt {
        fields.push("system_prompt".to_owned());
    }
    if prev.post_history_instructions != next.post_history_instructions {
        fields.push("post_history_instructions".to_owned());
    }
    if prev.tags != next.tags {
        fields.push("tags".to_owned());
    }
    if prev.bound_world_info_ids != next.bound_world_info_ids {
        fields.push("bound_world_info_ids".to_owned());
    }
    if prev.creator != next.creator
        || prev.character_version != next.character_version
        || prev.creator_notes != next.creator_notes
    {
        fields.push("metadata".to_owned());
    }
    fields
}

// ============================================================================
// Helpers & Conversions
// ============================================================================

fn normalize_and_validate_blob_path(opt: Option<String>) -> Result<Option<String>, DuskError> {
    match opt {
        None => Ok(None),
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                validate_blob_rel_path(trimmed)?;
                Ok(Some(trimmed.to_owned()))
            }
        }
    }
}

fn validate_sampling_params(sampling: &SamplingParamsDto) -> Result<(), DuskError> {
    let fields = [
        ("temperature", sampling.temperature),
        ("top_p", sampling.top_p),
        ("min_p", sampling.min_p),
        ("frequency_penalty", sampling.frequency_penalty),
        ("presence_penalty", sampling.presence_penalty),
        ("repetition_penalty", sampling.repetition_penalty),
    ];
    for (name, value) in fields {
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.entity.invalid_sampling_param",
                    format!("sampling.{name} must be a finite number"),
                    false,
                ));
            }
        }
    }
    Ok(())
}

fn serialize_extensions_json(map: &Map<String, Value>) -> Result<String, DuskError> {
    if map.is_empty() {
        return Ok("{}".to_owned());
    }
    serde_json::to_string(map).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.entity.serialize_extensions_failed",
            format!("failed to serialize extensions JSON: {err}"),
            false,
        )
    })
}

fn parse_extensions_json(raw: &str) -> Result<Map<String, Value>, DuskError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Map::new());
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_extensions_json",
            format!("extensions_json is not valid JSON: {err}"),
            false,
        )
    })?;
    match parsed {
        Value::Object(map) => Ok(map),
        _ => Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.entity.invalid_extensions_json",
            "extensions_json must be a JSON object",
            false,
        )),
    }
}

pub(crate) fn export_character_charx_in(
    state: &CoreState,
    id: &str,
) -> Result<ExportCharxResultDto, DuskError> {
    let runtime = state.runtime()?;
    let character = runtime.storage.load_character(id)?;
    if character.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{id}' has been deleted"),
            false,
        ));
    }

    let mut embedded_wi: Option<WorldInfoData> = None;
    let mut warnings = Vec::new();
    let mut active_bound_wi_count = 0usize;
    for wi_id in &character.data.bound_world_info_ids {
        match runtime.storage.load_world_info(wi_id) {
            Ok(book) if !book.meta.deleted => {
                active_bound_wi_count += 1;
                if embedded_wi.is_none() {
                    embedded_wi = Some(book.data);
                }
            }
            Ok(_) => {}
            Err(err) if err.code == DuskErrorCode::NotFound => {}
            Err(err) => {
                warn!(world_info_id = %wi_id, error = %err, "failed to load bound world info for charx export");
            }
        }
    }
    if active_bound_wi_count > 1 {
        warnings.push(format!(
            "Character binds {active_bound_wi_count} World Info books; CharX character_book embeds the first book."
        ));
    }

    let res = export_character_to_charx(&character.data, embedded_wi.as_ref(), |blob_path| {
        runtime.storage.get_blob(blob_path)
    })?;
    warnings.extend(res.warnings);

    runtime.record_audit(AuditRecordInput {
        category: "character".to_owned(),
        action: "export_charx".to_owned(),
        target_id: Some(character.meta.id.clone()),
        summary: format!(
            "导出角色「{}」CharX（{} 个资源）",
            character.data.name, res.asset_count
        ),
        changed_fields: Vec::new(),
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(ExportCharxResultDto {
        charx_bytes: res.bytes,
        warnings,
        asset_count: u32::try_from(res.asset_count).unwrap_or(u32::MAX),
    })
}

pub(crate) fn import_external_preset_json_in(
    state: &CoreState,
    json_str: &str,
    fallback_name: Option<&str>,
) -> Result<ImportPresetResultDto, DuskError> {
    let runtime = state.runtime()?;
    let bundle = import_external_preset_json_core(json_str, fallback_name)?;
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let mut entity = Preset {
        meta: EntityMeta::new(new_uuid_v7(), hlc, now, String::new()),
        data: bundle.preset,
    };
    entity.refresh_content_hash()?;
    runtime.storage.save_preset(&entity)?;

    runtime.record_audit(AuditRecordInput {
        category: "preset".to_owned(),
        action: "import_external".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!(
            "导入外部预设「{}」（清洗敏感字段 {} 项）",
            entity.data.name,
            bundle.scrubbed_secret_keys.len()
        ),
        changed_fields: vec!["preset".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(ImportPresetResultDto {
        preset: preset_to_dto(&entity)?,
        warnings: bundle.warnings,
        scrubbed_secret_keys: bundle.scrubbed_secret_keys,
    })
}

pub(crate) fn export_external_preset_json_in(
    state: &CoreState,
    preset_id: &str,
) -> Result<String, DuskError> {
    let runtime = state.runtime()?;
    let entity = runtime.storage.load_preset(preset_id)?;
    if entity.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("preset '{preset_id}' has been deleted"),
            false,
        ));
    }
    let json = export_external_preset_json_core(&entity.data)?;
    runtime.record_audit(AuditRecordInput {
        category: "preset".to_owned(),
        action: "export_external".to_owned(),
        target_id: Some(entity.meta.id.clone()),
        summary: format!("导出外部预设「{}」", entity.data.name),
        changed_fields: Vec::new(),
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(json)
}

pub(crate) fn test_regex_script_impl(
    script_dto: RegexScriptDto,
    sample_text: &str,
    placement: RegexPlacementDto,
    depth: u32,
) -> Result<RegexTestResultDto, DuskError> {
    let script = dto_to_regex_script(script_dto)?;
    let track = if script.display_only {
        RegexExecutionTrack::Display
    } else if script.prompt_only {
        RegexExecutionTrack::Prompt
    } else {
        RegexExecutionTrack::Persist
    };
    let scripts = [&script];
    let start = Instant::now();
    let res = apply_regex_scripts(
        sample_text,
        &scripts,
        placement.into(),
        Some(depth),
        track,
        RegexLimits::default(),
    );
    let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    let matched = res.text != sample_text;
    Ok(RegexTestResultDto {
        output_text: res.text,
        matched,
        elapsed_us,
        diagnostics: res.diagnostics.into_iter().map(Into::into).collect(),
    })
}

pub(crate) fn apply_display_regex_batch_in(
    state: &CoreState,
    req: DisplayRegexBatchRequestDto,
) -> Result<DisplayRegexBatchResultDto, DuskError> {
    let runtime = state.runtime()?;
    let preset_scripts = match req
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => match runtime.storage.load_preset(id) {
            Ok(p) if !p.meta.deleted => p.data.regex_scripts,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let char_scripts = match req
        .character_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => match runtime.storage.load_character(id) {
            Ok(c) if !c.meta.deleted => c.data.regex_scripts,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let ordered = collect_ordered_scripts(&preset_scripts, &char_scripts);
    let limits = RegexLimits::default();
    let mut out_items = Vec::with_capacity(req.items.len());
    let mut diagnostics = Vec::new();
    for item in req.items {
        if ordered.is_empty() {
            out_items.push(DisplayRegexOutputItemDto {
                id: item.id,
                text: item.text,
            });
            continue;
        }
        let res = apply_regex_scripts(
            &item.text,
            &ordered,
            item.placement.into(),
            Some(item.depth),
            RegexExecutionTrack::Display,
            limits,
        );
        diagnostics.extend(res.diagnostics.into_iter().map(Into::into));
        out_items.push(DisplayRegexOutputItemDto {
            id: item.id,
            text: res.text,
        });
    }
    Ok(DisplayRegexBatchResultDto {
        items: out_items,
        diagnostics,
    })
}

fn regex_scripts_to_dto(scripts: &[RegexScript]) -> Result<Vec<RegexScriptDto>, DuskError> {
    scripts
        .iter()
        .map(|s| {
            Ok(RegexScriptDto {
                id: s.id.clone(),
                script_name: s.script_name.clone(),
                find_regex: s.find_regex.clone(),
                replace_string: s.replace_string.clone(),
                placement: s.placement.iter().copied().map(Into::into).collect(),
                disabled: s.disabled,
                display_only: s.display_only,
                prompt_only: s.prompt_only,
                min_depth: s.min_depth,
                max_depth: s.max_depth,
                extensions_json: serialize_extensions_json(&s.extensions)?,
            })
        })
        .collect()
}

fn dto_to_regex_script(dto: RegexScriptDto) -> Result<RegexScript, DuskError> {
    let extensions = parse_extensions_json(&dto.extensions_json)?;
    Ok(RegexScript {
        id: if dto.id.trim().is_empty() {
            new_uuid_v7()
        } else {
            dto.id
        },
        script_name: dto.script_name,
        find_regex: dto.find_regex,
        replace_string: dto.replace_string,
        placement: dto.placement.into_iter().map(Into::into).collect(),
        disabled: dto.disabled,
        display_only: dto.display_only,
        prompt_only: dto.prompt_only,
        min_depth: dto.min_depth,
        max_depth: dto.max_depth,
        extensions,
    })
}

fn dto_to_regex_scripts(dtos: Vec<RegexScriptDto>) -> Result<Vec<RegexScript>, DuskError> {
    dtos.into_iter().map(dto_to_regex_script).collect()
}

fn character_to_dto(entity: &Character) -> Result<CharacterDetailDto, DuskError> {
    Ok(CharacterDetailDto {
        id: entity.meta.id.clone(),
        rev: entity.meta.rev,
        updated_at: rfc3339_ms::format_rfc3339_ms(entity.meta.updated_at),
        name: entity.data.name.clone(),
        nickname: entity.data.nickname.clone(),
        avatar_blob: entity.data.avatar_blob.clone(),
        description: entity.data.description.clone(),
        personality: entity.data.personality.clone(),
        scenario: entity.data.scenario.clone(),
        first_mes: entity.data.first_mes.clone(),
        mes_example: entity.data.mes_example.clone(),
        system_prompt: entity.data.system_prompt.clone(),
        post_history_instructions: entity.data.post_history_instructions.clone(),
        alternate_greetings: entity.data.alternate_greetings.clone(),
        group_only_greetings: entity.data.group_only_greetings.clone(),
        creator: entity.data.creator.clone(),
        character_version: entity.data.character_version.clone(),
        creator_notes: entity.data.creator_notes.clone(),
        tags: entity.data.tags.clone(),
        source_spec: entity.data.source_spec.clone(),
        bound_world_info_ids: entity.data.bound_world_info_ids.clone(),
        assets: entity.data.assets.iter().cloned().map(Into::into).collect(),
        regex_scripts: regex_scripts_to_dto(&entity.data.regex_scripts)?,
        extensions_json: serialize_extensions_json(&entity.data.extensions)?,
    })
}

fn persona_to_dto(entity: &Persona) -> PersonaDto {
    PersonaDto {
        id: entity.meta.id.clone(),
        name: entity.data.name.clone(),
        avatar_blob: entity.data.avatar_blob.clone(),
        description: entity.data.description.clone(),
        injection_position: entity.data.injection_position.into(),
        injection_depth: entity.data.injection_depth,
        is_default: entity.data.is_default,
        updated_at: rfc3339_ms::format_rfc3339_ms(entity.meta.updated_at),
    }
}

fn world_info_to_dto(entity: &WorldInfo) -> Result<WorldInfoDto, DuskError> {
    let mut entries = Vec::with_capacity(entity.data.entries.len());
    for entry in &entity.data.entries {
        entries.push(WorldInfoEntryDto {
            uid: entry.uid.clone(),
            comment: entry.comment.clone(),
            enabled: entry.enabled,
            constant: entry.constant,
            keys: entry.keys.clone(),
            secondary_keys: entry.secondary_keys.clone(),
            selective_logic: entry.selective_logic.into(),
            use_regex: entry.use_regex,
            case_sensitive: entry.case_sensitive,
            match_whole_words: entry.match_whole_words,
            content: entry.content.clone(),
            position: entry.position.into(),
            depth: entry.depth,
            role: entry.role.into(),
            order: entry.order,
            priority: entry.priority,
            probability: entry.probability,
            exclude_recursion: entry.exclude_recursion,
            prevent_recursion: entry.prevent_recursion,
            sticky: entry.sticky,
            cooldown: entry.cooldown,
            delay: entry.delay,
            extensions_json: serialize_extensions_json(&entry.extensions)?,
        });
    }

    Ok(WorldInfoDto {
        id: entity.meta.id.clone(),
        name: entity.data.name.clone(),
        description: entity.data.description.clone(),
        scan_depth: entity.data.scan_depth,
        token_budget: entity.data.token_budget,
        recursive_scanning: entity.data.recursive_scanning,
        max_recursion_steps: entity.data.max_recursion_steps,
        entries,
        extensions_json: serialize_extensions_json(&entity.data.extensions)?,
        updated_at: rfc3339_ms::format_rfc3339_ms(entity.meta.updated_at),
    })
}

fn preset_to_dto(entity: &Preset) -> Result<PresetDto, DuskError> {
    Ok(PresetDto {
        id: entity.meta.id.clone(),
        name: entity.data.name.clone(),
        provider_profile_ref: entity.data.provider_profile_ref.clone(),
        model_id: entity.data.model_id.clone(),
        max_context_tokens: entity.data.max_context_tokens,
        max_response_tokens: entity.data.max_response_tokens,
        sampling: entity.data.sampling.clone().into(),
        prompt_order: entity
            .data
            .prompt_order
            .iter()
            .cloned()
            .map(Into::into)
            .collect(),
        reasoning: entity.data.reasoning.clone().map(Into::into),
        context: entity.data.context.clone().map(Into::into),
        regex_scripts: regex_scripts_to_dto(&entity.data.regex_scripts)?,
        extensions_json: serialize_extensions_json(&entity.data.extensions)?,
        updated_at: rfc3339_ms::format_rfc3339_ms(entity.meta.updated_at),
    })
}

/// Generates a minimal valid 4x4 Dusklight teal RGBA PNG for JSON-only character exports.
fn build_placeholder_png() -> Result<Vec<u8>, DuskError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 4, 4);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.formats.placeholder_png_failed",
                format!("failed to write placeholder PNG header: {err}"),
                false,
            )
        })?;
        // Dusklight hue=170 teal (#14B8A6FF) across 4x4 pixels.
        let pixels = [0x14u8, 0xB8, 0xA6, 0xFF].repeat(16);
        writer.write_image_data(&pixels).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.formats.placeholder_png_failed",
                format!("failed to write placeholder PNG pixels: {err}"),
                false,
            )
        })?;
    }
    Ok(out)
}
