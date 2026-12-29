//! FFI business APIs for single-character chats, message trees, swipes, Author's Note,
//! and streaming LLM generation / regeneration with cooperative cancellation.
//!
//! Aligned with `docs/plans/v0.1-mvp-plan.md` Task V1-7 §4–§5, `docs/DATA_AND_SYNC_SPEC.md` §3.5,
//! and `AGENTS.md` §3 & §5.

use std::collections::{HashMap, HashSet};

use jiff::tz::Offset;
use serde_json::Map;
use tokio::sync::mpsc;
use tracing::warn;

use crate::api::lifecycle::{global_state, CoreRuntime, CoreState};
use crate::api::types::{
    AuthorNoteDto, ChatMessageDto, ChatMetaDto, ChatStreamEventDto, ChatSummaryDto, ChatTreeDto,
    MessageSwipeDto, ReasoningOverrideDto, RegenerateRequestDto, SendMessageRequestDto,
};
use crate::domain::{
    new_uuid_v7, rfc3339_ms, AuthorNote, Character, ChatMessage, ChatMeta, ChatMetaData, DuskError,
    DuskErrorCode, EntityMeta, MessageRole, MessageSwipe, Persona, PersonaData, PresetData,
    WorldInfoData, CURRENT_SCHEMA_VERSION,
};
use crate::engine::model_catalog::{
    load_user_catalog_overrides, match_model_profile, merged_model_catalog,
};
use crate::engine::{
    build_prompt, estimate_tokens, expand_macros, MacroContext, PromptAssemblyInput,
    PromptHistoryMessage, PromptRole, WorldInfoScanConfig,
};
use crate::frb_generated::StreamSink;
use crate::llm::{
    resolve_reasoning, stream_llm, LlmRequest, LlmStreamChunk, ReasoningOverride, SecretApiKey,
};
use crate::storage::usage_ledger::{
    compute_current_month_budget_status, record_usage, UsageRecordInput,
};
use crate::storage::{AuditRecordInput, ChatGenerationOverride, ChatKind, ChatViewState};

const PREVIEW_MAX_CHARS: usize = 120;

/// Lists active single-character chats from `local/index.db`, optionally filtered by `character_id`.
pub async fn list_chats(character_id: Option<String>) -> Result<Vec<ChatSummaryDto>, DuskError> {
    list_chats_in(global_state(), character_id)
}

/// Creates a new single-character chat.
///
/// If the character has non-empty `first_mes` (and/or `alternate_greetings`), expands v0.1
/// macros and persists them as the initial `assistant` root message with all greetings in
/// `swipes[]`, setting `active_leaf_msg_id` to that root message.
pub async fn create_chat(
    character_id: String,
    persona_id: Option<String>,
    preset_id: Option<String>,
) -> Result<ChatMetaDto, DuskError> {
    create_chat_in(global_state(), &character_id, persona_id, preset_id)
}

/// Soft-deletes a single-character chat (idempotent tombstone with canonical `content_hash`).
pub async fn delete_chat(chat_id: String) -> Result<(), DuskError> {
    delete_chat_in(global_state(), &chat_id)
}

/// Loads full chat metadata, non-deleted message nodes, and resolved active branch lineage.
pub async fn get_chat_tree(chat_id: String) -> Result<ChatTreeDto, DuskError> {
    get_chat_tree_in(global_state(), &chat_id)
}

/// Appends a new `user` message and streams an `assistant` reply from the configured LLM provider.
///
/// All runtime errors (including cancellation, auth failures, and validation errors) are emitted
/// as a single [`ChatStreamEventDto`] (`kind == Error`) on `sink`, and this FFI entrypoint always
/// returns `Ok(())` so FRB v2.11.1's `unawaited(...)` Dart wrapper never throws unhandled
/// root-zone exceptions.
pub async fn stream_send_message(
    req: SendMessageRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_send_message_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
}

/// Regenerates a new swipe candidate for an existing `assistant` message node (or retries
/// generation when `target_msg_id` is omitted and the active leaf is a trailing `user` message)
/// and streams deltas over `sink`.
///
/// Errors are delivered exclusively via [`ChatStreamEventDto`] (`kind == Error`) on `sink` so
/// FRB v2.11.1's `unawaited(...)` Dart wrapper never triggers unhandled root-zone exceptions.
pub async fn stream_regenerate_swipe(
    req: RegenerateRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_regenerate_swipe_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
}

/// Edits the text content of a specific swipe on an existing non-deleted message node.
pub async fn edit_message_content(
    chat_id: String,
    msg_id: String,
    swipe_index: u32,
    new_content: String,
) -> Result<ChatMessageDto, DuskError> {
    edit_message_content_in(global_state(), &chat_id, &msg_id, swipe_index, new_content)
}

/// Soft-deletes a message node and re-anchors `active_leaf_msg_id` if needed.
pub async fn delete_message_soft(chat_id: String, msg_id: String) -> Result<(), DuskError> {
    delete_message_soft_in(global_state(), &chat_id, &msg_id)
}

/// Switches the local active conversation branch leaf in `local/view_state.json`.
pub async fn set_active_branch(chat_id: String, leaf_msg_id: String) -> Result<(), DuskError> {
    set_active_branch_in(global_state(), &chat_id, &leaf_msg_id)
}

/// Switches the local active swipe index for a message in `local/view_state.json`.
pub async fn set_active_swipe(
    chat_id: String,
    msg_id: String,
    swipe_index: u32,
) -> Result<(), DuskError> {
    set_active_swipe_in(global_state(), &chat_id, &msg_id, swipe_index)
}

/// Updates the per-chat Author's Note and persists `vault/chats/<chat_id>/meta.json`.
pub async fn update_author_note(
    chat_id: String,
    note: AuthorNoteDto,
) -> Result<ChatMetaDto, DuskError> {
    update_author_note_in(global_state(), &chat_id, note)
}

/// Reads the local per-chat reasoning override from `local/view_state.json`.
pub async fn get_chat_generation_override(
    chat_id: String,
) -> Result<Option<ReasoningOverrideDto>, DuskError> {
    let runtime = global_state().runtime()?;
    let vs = runtime.storage.get_chat_view_state(&chat_id)?;
    Ok(vs.and_then(|c| c.generation_override).map(Into::into))
}

/// Persists or clears the local per-chat reasoning override in `local/view_state.json`.
pub async fn set_chat_generation_override(
    chat_id: String,
    override_dto: Option<ReasoningOverrideDto>,
) -> Result<(), DuskError> {
    let runtime = global_state().runtime()?;
    let val: Option<ChatGenerationOverride> = override_dto.map(Into::into);
    runtime.storage.set_generation_override(&chat_id, val)
}

/// Rust-only streaming entry point for integration tests (ignored by FRB v2 codegen).
#[flutter_rust_bridge::frb(ignore)]
pub async fn stream_send_message_to_channel(
    req: SendMessageRequestDto,
    tx: mpsc::UnboundedSender<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    run_send_message_in(global_state(), req, |ev| tx.send(ev).is_ok()).await
}

/// Rust-only regeneration streaming entry point for integration tests (ignored by FRB v2 codegen).
#[flutter_rust_bridge::frb(ignore)]
pub async fn stream_regenerate_swipe_to_channel(
    req: RegenerateRequestDto,
    tx: mpsc::UnboundedSender<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    run_regenerate_swipe_in(global_state(), req, |ev| tx.send(ev).is_ok()).await
}

// ============================================================================
// Internal Implementations
// ============================================================================

pub(crate) fn list_chats_in(
    state: &CoreState,
    character_id: Option<String>,
) -> Result<Vec<ChatSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let filter_char = character_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let rows = runtime.storage.list_chats_index(filter_char, false)?;

    let mut out = Vec::new();
    for row in rows {
        if row.kind != ChatKind::Single {
            continue;
        }
        let preview = match runtime.storage.load_chat_meta(&row.id) {
            Ok(m) => m.data.last_message_preview,
            Err(err) if err.code == DuskErrorCode::NotFound => String::new(),
            Err(err) => {
                warn!(chat_id = %row.id, error = %err, "failed to load chat preview from vault");
                String::new()
            }
        };
        out.push(ChatSummaryDto {
            id: row.id,
            title: row.title,
            character_id: row.primary_char_id.unwrap_or_default(),
            message_count: row.message_count,
            last_message_preview: preview,
            updated_hlc: row.updated_hlc,
        });
    }
    Ok(out)
}

pub(crate) fn create_chat_in(
    state: &CoreState,
    character_id: &str,
    persona_id: Option<String>,
    preset_id: Option<String>,
) -> Result<ChatMetaDto, DuskError> {
    let runtime = state.runtime()?;
    let character = load_active_character(&runtime, character_id)?;

    let resolved_persona = match persona_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(pid) => Some(load_active_persona(&runtime, pid)?),
        None => find_default_persona(&runtime)?,
    };

    let resolved_preset_id = match preset_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(prid) => {
            let preset = runtime.storage.load_preset(prid)?;
            if preset.meta.deleted {
                return Err(DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.entity.not_found",
                    format!("preset '{prid}' has been deleted"),
                    false,
                ));
            }
            Some(preset.meta.id)
        }
        None => None,
    };

    let (meta_hlc, meta_now) = runtime.next_hlc_and_now()?;
    let chat_id = new_uuid_v7();

    // Collect non-empty primary + alternate greetings for root assistant message.
    let mut raw_greetings: Vec<&str> = Vec::new();
    if !character.data.first_mes.trim().is_empty() {
        raw_greetings.push(character.data.first_mes.as_str());
    }
    for alt in &character.data.alternate_greetings {
        if !alt.trim().is_empty() {
            raw_greetings.push(alt.as_str());
        }
    }

    let mut greeting_msg: Option<ChatMessage> = None;
    let mut initial_preview = String::new();
    let mut initial_count: u64 = 0;

    if !raw_greetings.is_empty() {
        let user_name = resolve_user_display_name(resolved_persona.as_ref());
        let persona_desc = resolved_persona
            .as_ref()
            .map(|p| p.data.description.as_str())
            .unwrap_or("");

        let macro_ctx = MacroContext {
            char_name: &character.data.name,
            user_name,
            persona: persona_desc,
            description: &character.data.description,
            personality: &character.data.personality,
            scenario: &character.data.scenario,
            last_message: "",
            last_user_message: "",
            last_char_message: "",
            now: meta_now,
            utc_offset_seconds: 0,
            rng_seed: None,
        };

        let (msg_hlc, msg_now) = runtime.next_hlc_and_now()?;
        let mut swipes = Vec::with_capacity(raw_greetings.len());
        for raw in raw_greetings {
            let expanded = expand_macros(raw, &macro_ctx);
            swipes.push(MessageSwipe {
                swipe_id: new_uuid_v7(),
                content: expanded,
                reasoning: None,
                model: None,
                token_count: None,
                created_at: msg_now,
                conflict_origin: None,
            });
        }

        if let Some(first_swipe) = swipes.first() {
            initial_preview = preview_snippet(&first_swipe.content);
        }
        initial_count = 1;

        let msg_id = new_uuid_v7();
        let mut msg = ChatMessage {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: msg_id,
            parent_id: None,
            rev: 1,
            hlc: msg_hlc,
            created_at: msg_now,
            updated_at: msg_now,
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
            role: MessageRole::Assistant,
            speaker_id: Some(character.meta.id.clone()),
            speaker_name: character.data.name.clone(),
            active_swipe: 0,
            swipes,
            extra: Map::new(),
        };
        msg.refresh_content_hash()?;
        greeting_msg = Some(msg);
    }

    let active_leaf_msg_id = greeting_msg.as_ref().map(|m| m.id.clone());
    let title = if character.data.name.trim().is_empty() {
        "New Chat".to_owned()
    } else {
        character.data.name.clone()
    };

    let mut chat_meta = ChatMeta {
        meta: EntityMeta::new(chat_id.clone(), meta_hlc, meta_now, String::new()),
        data: ChatMetaData {
            title,
            character_id: character.meta.id,
            persona_id: resolved_persona.map(|p| p.meta.id),
            preset_id: resolved_preset_id,
            extra_world_info_ids: Vec::new(),
            active_leaf_msg_id: active_leaf_msg_id.clone(),
            author_note: AuthorNote::default(),
            message_count: initial_count,
            last_message_preview: initial_preview,
        },
    };
    chat_meta.refresh_content_hash()?;
    runtime.storage.save_chat_meta(&chat_meta)?;

    if let Some(msg) = greeting_msg {
        runtime.storage.append_chat_message(&chat_id, &msg)?;
        runtime.storage.set_active_leaf(&chat_id, Some(msg.id))?;
    }

    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "create".to_owned(),
        target_id: Some(chat_meta.meta.id.clone()),
        summary: format!("新建与「{}」的对话", chat_meta.data.title),
        changed_fields: vec!["chat".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(chat_meta_to_dto(&chat_meta, active_leaf_msg_id))
}

pub(crate) fn delete_chat_in(state: &CoreState, chat_id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut meta = runtime.storage.load_chat_meta(chat_id)?;
    if meta.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    meta.mark_deleted(hlc, now)?;
    runtime.storage.save_chat_meta(&meta)?;
    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(meta.meta.id.clone()),
        summary: format!("删除对话「{}」", meta.data.title),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn get_chat_tree_in(state: &CoreState, chat_id: &str) -> Result<ChatTreeDto, DuskError> {
    let runtime = state.runtime()?;
    let meta = load_active_chat_meta(&runtime, chat_id)?;
    let raw_messages = runtime.storage.load_chat_messages(chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(chat_id)?;

    let effective_leaf = resolve_effective_leaf(&meta, &raw_messages, view_state.as_ref());
    let active_path_ids = build_active_path_ids(&raw_messages, effective_leaf.as_deref());
    let by_id: HashMap<&str, &ChatMessage> =
        raw_messages.iter().map(|m| (m.id.as_str(), m)).collect();

    let mut active_messages = Vec::new();
    let mut active_count: u64 = 0;
    let mut leaf_preview = meta.data.last_message_preview.clone();

    for msg in &raw_messages {
        if msg.deleted {
            continue;
        }
        active_count = active_count.saturating_add(1);
        let eff_swipe = resolve_effective_swipe(msg, view_state.as_ref());
        if effective_leaf.as_deref() == Some(msg.id.as_str()) {
            if let Some(swipe) = msg.swipes.get(eff_swipe as usize) {
                leaf_preview = preview_for_assistant_output(
                    &swipe.content,
                    swipe.reasoning.as_deref().unwrap_or(""),
                );
            }
        }
        // Remap `parent_id` across any soft-deleted interior ancestors so the UI tree stays
        // connected without mutating immutable parent links stored in `messages.jsonl`.
        let effective_parent_id = resolve_nearest_active_ancestor(
            &by_id,
            Some(msg.id.as_str()),
            msg.parent_id.as_deref(),
        );
        let mut dto = chat_message_to_dto(msg, eff_swipe);
        dto.parent_id = effective_parent_id;
        active_messages.push(dto);
    }

    let mut meta_dto = chat_meta_to_dto(&meta, effective_leaf.clone());
    meta_dto.message_count = active_count;
    meta_dto.last_message_preview = leaf_preview;

    Ok(ChatTreeDto {
        meta: meta_dto,
        messages: active_messages,
        active_leaf_msg_id: effective_leaf,
        active_path_ids,
    })
}

pub(crate) fn edit_message_content_in(
    state: &CoreState,
    chat_id: &str,
    msg_id: &str,
    swipe_index: u32,
    new_content: String,
) -> Result<ChatMessageDto, DuskError> {
    let runtime = state.runtime()?;
    let mut meta = load_active_chat_meta(&runtime, chat_id)?;
    let messages = runtime.storage.load_chat_messages(chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(chat_id)?;

    let mut target = messages
        .iter()
        .find(|m| m.id == msg_id && !m.deleted)
        .cloned()
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("message '{msg_id}' not found in chat '{chat_id}'"),
                false,
            )
        })?;

    let idx = usize::try_from(swipe_index).unwrap_or(usize::MAX);
    let swipe_count = target.swipes.len();
    let swipe = target.swipes.get_mut(idx).ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.invalid_swipe_index",
            format!("swipe_index {swipe_index} is out of bounds (available: {swipe_count})"),
            false,
        )
    })?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    swipe.content = new_content;
    target.rev = target.rev.saturating_add(1);
    target.hlc = hlc;
    target.updated_at = now;
    target.refresh_content_hash()?;

    runtime.storage.append_chat_message(chat_id, &target)?;

    // Sanitized audit log: strictly metadata only — NEVER records message content.
    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "edit_message".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: format!("编辑消息节点（候选 #{}）", swipe_index + 1),
        changed_fields: vec!["message_content".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    // Refresh derived `last_message_preview` if editing the currently active leaf's active swipe.
    let eff_leaf = resolve_effective_leaf(&meta, &messages, view_state.as_ref());
    let eff_swipe = resolve_effective_swipe(&target, view_state.as_ref());
    if eff_leaf.as_deref() == Some(msg_id) && eff_swipe == swipe_index {
        if let Some(updated_swipe) = target.swipes.get(idx) {
            meta.data.last_message_preview = preview_for_assistant_output(
                &updated_swipe.content,
                updated_swipe.reasoning.as_deref().unwrap_or(""),
            );
            let _ = runtime.storage.save_chat_meta(&meta);
        }
    }

    Ok(chat_message_to_dto(&target, eff_swipe))
}

pub(crate) fn delete_message_soft_in(
    state: &CoreState,
    chat_id: &str,
    msg_id: &str,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let mut meta = load_active_chat_meta(&runtime, chat_id)?;
    let mut messages = runtime.storage.load_chat_messages(chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(chat_id)?;

    let pos = messages
        .iter()
        .position(|m| m.id == msg_id)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("message '{msg_id}' not found in chat '{chat_id}'"),
                false,
            )
        })?;

    if messages[pos].deleted {
        return Ok(());
    }

    // Resolve the active leaf BEFORE marking `msg_id` deleted so deleting the active leaf of
    // a non-latest branch re-anchors to its own parent instead of jumping to an unrelated branch.
    let prev_leaf = resolve_effective_leaf(&meta, &messages, view_state.as_ref());

    let (hlc, now) = runtime.next_hlc_and_now()?;
    messages[pos].mark_deleted(hlc, now)?;
    let deleted_msg = messages[pos].clone();
    runtime.storage.append_chat_message(chat_id, &deleted_msg)?;

    // Re-anchor active_leaf_msg_id if the deleted node was the active leaf (or became invalid).
    let next_leaf = if prev_leaf.is_none() || prev_leaf.as_deref() == Some(msg_id) {
        find_nearest_active_ancestor(&messages, deleted_msg.parent_id.as_deref())
            .or_else(|| find_latest_active_message_id(&messages))
    } else {
        prev_leaf
    };

    runtime
        .storage
        .set_active_leaf(chat_id, next_leaf.clone())?;

    let active_count = u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(0);
    meta.data.message_count = active_count;
    meta.data.last_message_preview = next_leaf
        .as_deref()
        .and_then(|leaf_id| messages.iter().find(|m| m.id == leaf_id && !m.deleted))
        .and_then(|m| {
            let idx = resolve_effective_swipe(m, view_state.as_ref()) as usize;
            m.swipes.get(idx).map(|s| {
                preview_for_assistant_output(&s.content, s.reasoning.as_deref().unwrap_or(""))
            })
        })
        .unwrap_or_default();
    runtime.storage.save_chat_meta(&meta)?;

    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "delete_message".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: "删除一条对话消息".to_owned(),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(())
}

pub(crate) fn set_active_branch_in(
    state: &CoreState,
    chat_id: &str,
    leaf_msg_id: &str,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let _meta = load_active_chat_meta(&runtime, chat_id)?;
    let messages = runtime.storage.load_chat_messages(chat_id)?;

    let exists_active = messages.iter().any(|m| m.id == leaf_msg_id && !m.deleted);
    if !exists_active {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.chat.message_not_found",
            format!("active message '{leaf_msg_id}' not found in chat '{chat_id}'"),
            false,
        ));
    }

    runtime
        .storage
        .set_active_leaf(chat_id, Some(leaf_msg_id.to_owned()))?;
    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "switch_branch".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: "切换对话分支".to_owned(),
        changed_fields: vec!["active_leaf_msg_id".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn set_active_swipe_in(
    state: &CoreState,
    chat_id: &str,
    msg_id: &str,
    swipe_index: u32,
) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let _meta = load_active_chat_meta(&runtime, chat_id)?;
    let messages = runtime.storage.load_chat_messages(chat_id)?;

    let target = messages
        .iter()
        .find(|m| m.id == msg_id && !m.deleted)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("message '{msg_id}' not found in chat '{chat_id}'"),
                false,
            )
        })?;

    let idx = usize::try_from(swipe_index).unwrap_or(usize::MAX);
    if idx >= target.swipes.len() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.invalid_swipe_index",
            format!(
                "swipe_index {swipe_index} is out of bounds (available: {})",
                target.swipes.len()
            ),
            false,
        ));
    }

    runtime
        .storage
        .set_active_swipe(chat_id, msg_id, swipe_index)?;
    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "switch_swipe".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: format!("切换候选回复至 #{}", swipe_index + 1),
        changed_fields: vec!["active_swipe".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn update_author_note_in(
    state: &CoreState,
    chat_id: &str,
    note: AuthorNoteDto,
) -> Result<ChatMetaDto, DuskError> {
    let runtime = state.runtime()?;
    let mut meta = load_active_chat_meta(&runtime, chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(chat_id)?;

    let note_enabled = note.enabled;
    let note_depth = note.depth;
    let (hlc, now) = runtime.next_hlc_and_now()?;
    meta.data.author_note = note.into();
    let hash = meta.compute_content_hash()?;
    meta.meta.bump_revision(hlc, now, hash);
    runtime.storage.save_chat_meta(&meta)?;

    // Sanitized audit log: never logs the Author's Note body text.
    runtime.record_audit(AuditRecordInput {
        category: "chat".to_owned(),
        action: "update_author_note".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: format!(
            "更新作者注释配置（{}，位置 {}）",
            if note_enabled {
                "已启用"
            } else {
                "已关闭"
            },
            note_depth
        ),
        changed_fields: vec!["author_note".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    let effective_leaf = view_state
        .and_then(|vs| vs.active_leaf_msg_id)
        .or_else(|| meta.data.active_leaf_msg_id.clone());
    Ok(chat_meta_to_dto(&meta, effective_leaf))
}

// ============================================================================
// Streaming Generation & Regeneration Orchestration
// ============================================================================

struct PreparedPromptContext {
    character: Character,
    preset: PresetData,
    output: crate::engine::PromptAssemblyOutput,
}

fn validate_stream_inputs(
    base_url: &str,
    model_id: &str,
    utc_offset_seconds: i32,
) -> Result<(), DuskError> {
    if base_url.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_base_url",
            "base_url must not be empty",
            false,
        ));
    }
    if model_id.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.empty_model_id",
            "model_id must not be empty",
            false,
        ));
    }
    if Offset::from_seconds(utc_offset_seconds).is_err() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.engine.invalid_utc_offset",
            format!("utc_offset_seconds ({utc_offset_seconds}) is outside valid range"),
            false,
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn prepare_prompt_context(
    runtime: &CoreRuntime,
    meta: &ChatMeta,
    messages: &[ChatMessage],
    view_state: Option<&ChatViewState>,
    leaf_id: Option<&str>,
    utc_offset_seconds: i32,
    model_id: &str,
    base_url: &str,
) -> Result<PreparedPromptContext, DuskError> {
    let character = load_active_character(runtime, &meta.data.character_id)?;

    let persona: Option<PersonaData> = match meta.data.persona_id.as_deref() {
        Some(pid) => match runtime.storage.load_persona(pid) {
            Ok(p) if !p.meta.deleted => Some(p.data),
            Ok(_) => None,
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => {
                warn!(persona_id = %pid, error = %err, "ignoring unreadable persona during prompt assembly");
                None
            }
        },
        None => find_default_persona(runtime)?.map(|p| p.data),
    };

    let mut preset: PresetData = match meta.data.preset_id.as_deref() {
        Some(prid) => match runtime.storage.load_preset(prid) {
            Ok(p) if !p.meta.deleted => p.data,
            Ok(_) => PresetData::default(),
            Err(err) if err.code == DuskErrorCode::NotFound => PresetData::default(),
            Err(err) => {
                warn!(preset_id = %prid, error = %err, "falling back to default preset due to load error");
                PresetData::default()
            }
        },
        None => PresetData::default(),
    };

    let auto_ctx = preset
        .context
        .as_ref()
        .map(|c| c.auto_context_from_catalog)
        .unwrap_or(true);
    if auto_ctx {
        if let Ok(overrides) = load_user_catalog_overrides(runtime.storage.local_root()) {
            let catalog = merged_model_catalog(&overrides);
            if let Some(matched) = match_model_profile(&catalog, model_id, base_url) {
                if matched.context_window > 0 {
                    let capped = preset.max_context_tokens.min(matched.context_window);
                    if capped > preset.max_response_tokens {
                        preset.max_context_tokens = capped;
                    }
                }
            }
        }
    }

    // Merge character-bound World Info IDs + chat-level extra World Info IDs without duplicates.
    let mut seen_wi = HashSet::new();
    let mut world_infos: Vec<WorldInfoData> = Vec::new();
    for wi_id in character
        .data
        .bound_world_info_ids
        .iter()
        .chain(meta.data.extra_world_info_ids.iter())
    {
        if seen_wi.insert(wi_id.clone()) {
            match runtime.storage.load_world_info(wi_id) {
                Ok(book) if !book.meta.deleted => world_infos.push(book.data),
                Ok(_) => {}
                Err(err) if err.code == DuskErrorCode::NotFound => {}
                Err(err) => {
                    warn!(world_info_id = %wi_id, error = %err, "skipping unreadable world info during prompt assembly");
                }
            }
        }
    }

    let path_ids = build_active_path_ids(messages, leaf_id);
    let by_id: HashMap<&str, &ChatMessage> = messages.iter().map(|m| (m.id.as_str(), m)).collect();

    let include_reasoning = preset
        .context
        .as_ref()
        .is_some_and(|c| c.include_reasoning_in_history);
    let mut history = Vec::with_capacity(path_ids.len());
    for id in &path_ids {
        if let Some(msg) = by_id.get(id.as_str()) {
            if msg.deleted {
                continue;
            }
            let eff_swipe = resolve_effective_swipe(msg, view_state) as usize;
            if let Some(swipe) = msg.swipes.get(eff_swipe) {
                let content = if include_reasoning {
                    if let Some(reasoning) = swipe
                        .reasoning
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        format!("<think>\n{reasoning}\n</think>\n{}", swipe.content)
                    } else {
                        swipe.content.clone()
                    }
                } else {
                    swipe.content.clone()
                };
                history.push(PromptHistoryMessage {
                    id: msg.id.clone(),
                    role: PromptRole::from(msg.role),
                    speaker_name: msg.speaker_name.clone(),
                    content,
                });
            }
        }
    }

    let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
    let assembly_input = PromptAssemblyInput {
        preset: preset.clone(),
        character: character.data.clone(),
        persona,
        world_infos,
        author_note: Some(meta.data.author_note.clone()),
        history,
        world_info_config: WorldInfoScanConfig::default(),
        now,
        utc_offset_seconds,
        rng_seed: None,
    };

    let output = build_prompt(&assembly_input)?;
    Ok(PreparedPromptContext {
        character,
        preset,
        output,
    })
}

pub(crate) async fn run_send_message_in<F>(
    state: &CoreState,
    mut req: SendMessageRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let chat_id = req.chat_id.clone();
    let mut error_emitted = false;

    let res = run_send_message_inner(state, req, secret_key, &mut emit, &mut error_emitted).await;
    if let Err(err) = res {
        if !error_emitted {
            let _ = emit(ChatStreamEventDto::error(
                String::new(),
                chat_id,
                None,
                err.clone(),
            ));
        }
        return Err(err);
    }
    Ok(())
}

async fn run_send_message_inner<F>(
    state: &CoreState,
    req: SendMessageRequestDto,
    secret_key: SecretApiKey,
    emit: &mut F,
    error_emitted: &mut bool,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let utc_offset = req.utc_offset_seconds.unwrap_or(0);
    if req.user_content.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.empty_user_message",
            "user_content must not be empty",
            false,
        ));
    }
    validate_stream_inputs(&req.base_url, &req.model_id, utc_offset)?;

    let runtime = state.runtime()?;
    let mut meta = load_active_chat_meta(&runtime, &req.chat_id)?;
    let mut messages = runtime.storage.load_chat_messages(&req.chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;

    // Resolve parent_id (explicit branch parent or current active leaf).
    let parent_id = match req
        .parent_msg_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(explicit_parent) => {
            if !messages
                .iter()
                .any(|m| m.id == explicit_parent && !m.deleted)
            {
                return Err(DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.chat.message_not_found",
                    format!("parent_msg_id '{explicit_parent}' not found in chat"),
                    false,
                ));
            }
            Some(explicit_parent.to_owned())
        }
        None => resolve_effective_leaf(&meta, &messages, view_state.as_ref()),
    };

    // Verify character and preset budget BEFORE mutating `messages.jsonl` so invalid
    // configuration never orphans a user message.
    let _character_check = load_active_character(&runtime, &meta.data.character_id)?;
    if let Some(prid) = meta.data.preset_id.as_deref() {
        if let Ok(preset_entity) = runtime.storage.load_preset(prid) {
            if !preset_entity.meta.deleted
                && (preset_entity.data.max_context_tokens == 0
                    || preset_entity.data.max_response_tokens
                        >= preset_entity.data.max_context_tokens)
            {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.engine.invalid_context_budget",
                    "preset max_response_tokens must be strictly less than max_context_tokens",
                    false,
                ));
            }
        }
    }

    let persona = match meta.data.persona_id.as_deref() {
        Some(pid) => match runtime.storage.load_persona(pid) {
            Ok(p) if !p.meta.deleted => Some(p),
            Ok(_) => None,
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => {
                warn!(persona_id = %pid, error = %err, "ignoring unreadable persona when sending user message");
                None
            }
        },
        None => find_default_persona(&runtime)?,
    };

    // 1. Persist the user message atomically before contacting upstream LLM.
    let (user_hlc, user_now) = runtime.next_hlc_and_now()?;
    let user_msg_id = new_uuid_v7();
    let user_msg = {
        let mut msg = ChatMessage {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: user_msg_id.clone(),
            parent_id,
            rev: 1,
            hlc: user_hlc,
            created_at: user_now,
            updated_at: user_now,
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
            role: MessageRole::User,
            speaker_id: persona.as_ref().map(|p| p.meta.id.clone()),
            speaker_name: resolve_user_display_name(persona.as_ref()).to_owned(),
            active_swipe: 0,
            swipes: vec![MessageSwipe {
                swipe_id: new_uuid_v7(),
                content: req.user_content.clone(),
                reasoning: None,
                model: None,
                token_count: None,
                created_at: user_now,
                conflict_origin: None,
            }],
            extra: Map::new(),
        };
        msg.refresh_content_hash()?;
        msg
    };

    runtime
        .storage
        .append_chat_message(&req.chat_id, &user_msg)?;
    runtime
        .storage
        .set_active_leaf(&req.chat_id, Some(user_msg_id.clone()))?;
    messages.push(user_msg);

    let active_count = u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(0);
    meta.data.message_count = active_count;
    meta.data.last_message_preview = preview_snippet(&req.user_content);
    runtime.storage.save_chat_meta(&meta)?;

    // 2. Assemble prompt up to the newly persisted user message.
    let prepared = prepare_prompt_context(
        &runtime,
        &meta,
        &messages,
        view_state.as_ref(),
        Some(&user_msg_id),
        utc_offset,
        &req.model_id,
        &req.base_url,
    )?;

    // 3. Register cancellable generation job and emit `Started`.
    let (job_id, cancel_token, _job_guard) = state.register_job()?;
    let assistant_msg_id = new_uuid_v7();
    let trimmed_model = req.model_id.trim().to_owned();

    let started = ChatStreamEventDto::started(
        job_id.clone(),
        req.chat_id.clone(),
        Some(user_msg_id.clone()),
        assistant_msg_id.clone(),
        0,
        prepared.output.estimated_prompt_tokens,
        prepared.output.activated_world_info_uids,
        u32::try_from(prepared.output.trimmed_history_count).unwrap_or(u32::MAX),
    );
    if !emit(started) {
        cancel_token.cancel();
        return Err(crate::llm::cancelled_error());
    }

    // 4. Stream from configured LLM provider.
    let started_at = std::time::Instant::now();
    let catalog_overrides =
        load_user_catalog_overrides(runtime.storage.local_root()).unwrap_or_default();
    let catalog = merged_model_catalog(&catalog_overrides);
    let catalog_match = match_model_profile(&catalog, &trimmed_model, &req.base_url);
    let saved_override: Option<ReasoningOverride> = view_state
        .as_ref()
        .and_then(|v| v.generation_override.as_ref())
        .map(|o| ReasoningOverride {
            mode: o.reasoning_mode,
            effort: o.reasoning_effort,
            budget_tokens: None,
        });
    let req_override: Option<ReasoningOverride> = req.reasoning_override.map(Into::into);
    let effective_override = req_override.or(saved_override);
    let resolved_reasoning = resolve_reasoning(
        prepared.preset.reasoning.as_ref(),
        effective_override.as_ref(),
        req.provider.into(),
        &req.base_url,
        &trimmed_model,
        catalog_match,
    );
    let provider_profile_id = req.provider_profile_id.unwrap_or_default();
    let base_url_for_usage = req.base_url.clone();
    let provider_label = format!("{:?}", req.provider);
    let estimated_prompt = prepared.output.estimated_prompt_tokens;

    let llm_req = LlmRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: trimmed_model.clone(),
        messages: prepared.output.messages,
        sampling: prepared.preset.sampling,
        max_response_tokens: prepared.preset.max_response_tokens,
        reasoning: resolved_reasoning,
    };

    let (chunk_tx, mut chunk_rx) = mpsc::channel::<LlmStreamChunk>(64);
    let cancel_for_llm = cancel_token.clone();
    let llm_handle =
        tokio::spawn(async move { stream_llm(llm_req, cancel_for_llm, chunk_tx).await });

    let mut content_buf = String::new();
    let mut reasoning_buf = String::new();
    let mut prompt_tokens_seen: Option<u32> = None;
    let mut completion_tokens: Option<u32> = None;
    let mut cached_tokens_seen: Option<u32> = None;
    let mut reasoning_tokens_seen: Option<u32> = None;
    let mut sink_disconnected = false;

    while let Some(chunk) = chunk_rx.recv().await {
        let keep_going = match chunk {
            LlmStreamChunk::ReasoningDelta(r) => {
                reasoning_buf.push_str(&r);
                emit(ChatStreamEventDto::reasoning_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    0,
                    r,
                ))
            }
            LlmStreamChunk::ContentDelta(c) => {
                content_buf.push_str(&c);
                emit(ChatStreamEventDto::content_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    0,
                    c,
                ))
            }
            LlmStreamChunk::Usage {
                prompt_tokens,
                completion_tokens: out_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            } => {
                prompt_tokens_seen = Some(prompt_tokens);
                completion_tokens = Some(out_tokens);
                if let Some(cached) = cached_prompt_tokens {
                    cached_tokens_seen = Some(cached);
                }
                if let Some(reasoning) = reasoning_tokens {
                    reasoning_tokens_seen = Some(reasoning);
                }
                emit(ChatStreamEventDto::usage(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    0,
                    prompt_tokens,
                    out_tokens,
                    cached_tokens_seen,
                    reasoning_tokens_seen,
                ))
            }
            LlmStreamChunk::Done => true,
        };
        if !keep_going {
            sink_disconnected = true;
            cancel_token.cancel();
            break;
        }
    }

    let llm_res = match llm_handle.await {
        Ok(res) => res,
        Err(join_err) => Err(DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.task_join_failed",
            format!("LLM streaming task failed unexpectedly: {join_err}"),
            false,
        )),
    };

    // If the downstream sink disconnected before draining the channel, treat the stream as
    // cancelled even if the upstream task finished before observing cancellation.
    let final_res = if sink_disconnected && llm_res.is_ok() {
        Err(crate::llm::cancelled_error())
    } else {
        llm_res
    };

    match final_res {
        Ok(()) => {
            let latency_ms = started_at.elapsed().as_millis() as u64;
            let est_out =
                estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
            let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
            let _ = record_usage(
                runtime.storage.local_root(),
                UsageRecordInput {
                    chat_id: req.chat_id.clone(),
                    character_id: prepared.character.meta.id.clone(),
                    message_id: assistant_msg_id.clone(),
                    swipe_id: "0".to_owned(),
                    kind: "send".to_owned(),
                    provider: provider_label.clone(),
                    provider_profile_id: provider_profile_id.clone(),
                    base_url: base_url_for_usage.clone(),
                    model_id: trimmed_model.clone(),
                    prompt_tokens: prompt_tokens_seen.unwrap_or(estimated_prompt),
                    completion_tokens: completion_tokens.unwrap_or(est_out),
                    cached_prompt_tokens: cached_tokens_seen.unwrap_or(0),
                    reasoning_tokens: reasoning_tokens_seen.unwrap_or(0),
                    estimated: is_estimated,
                    outcome: "success".to_owned(),
                    latency_ms,
                },
            );
            let budget_alert =
                compute_current_month_budget_status(runtime.storage.local_root(), &catalog)
                    .ok()
                    .filter(|b| b.alert_level != "none")
                    .map(|b| b.alert_level);
            if let Err(err) = persist_new_assistant_message(
                &runtime,
                &req.chat_id,
                &assistant_msg_id,
                &user_msg_id,
                &prepared.character,
                content_buf,
                reasoning_buf,
                trimmed_model.clone(),
                completion_tokens,
            ) {
                *error_emitted = true;
                let _ = emit(ChatStreamEventDto::error(
                    job_id,
                    req.chat_id,
                    Some(assistant_msg_id),
                    err.clone(),
                ));
                return Err(err);
            }
            // Sanitized metadata-only audit entry (zero message/reasoning text or API key).
            runtime.record_audit(AuditRecordInput {
                category: "chat".to_owned(),
                action: "send_message".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!("完成一轮对话生成（模型：{trimmed_model}）"),
                changed_fields: vec!["messages".to_owned()],
                outcome: "success".to_owned(),
                error_code: None,
            });
            let mut done_ev = ChatStreamEventDto::done(
                job_id,
                req.chat_id,
                Some(user_msg_id),
                assistant_msg_id,
                0,
            );
            done_ev.budget_alert_level = budget_alert;
            let _ = emit(done_ev);
            Ok(())
        }
        Err(err) => {
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty()
                    || !reasoning_buf.is_empty()
                    || prompt_tokens_seen.is_some()
                    || completion_tokens.is_some())
            {
                let latency_ms = started_at.elapsed().as_millis() as u64;
                let est_out =
                    estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
                let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
                let _ = record_usage(
                    runtime.storage.local_root(),
                    UsageRecordInput {
                        chat_id: req.chat_id.clone(),
                        character_id: prepared.character.meta.id.clone(),
                        message_id: assistant_msg_id.clone(),
                        swipe_id: "0".to_owned(),
                        kind: "send".to_owned(),
                        provider: provider_label.clone(),
                        provider_profile_id: provider_profile_id.clone(),
                        base_url: base_url_for_usage.clone(),
                        model_id: trimmed_model.clone(),
                        prompt_tokens: prompt_tokens_seen.unwrap_or(estimated_prompt),
                        completion_tokens: completion_tokens.unwrap_or(est_out),
                        cached_prompt_tokens: cached_tokens_seen.unwrap_or(0),
                        reasoning_tokens: reasoning_tokens_seen.unwrap_or(0),
                        estimated: is_estimated,
                        outcome: "cancelled".to_owned(),
                        latency_ms,
                    },
                );
            }
            // Preserve partial reply on user cancellation when non-empty output already arrived.
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty() || !reasoning_buf.is_empty())
            {
                let _ = persist_new_assistant_message(
                    &runtime,
                    &req.chat_id,
                    &assistant_msg_id,
                    &user_msg_id,
                    &prepared.character,
                    content_buf,
                    reasoning_buf,
                    trimmed_model.clone(),
                    completion_tokens,
                );
            }
            runtime.record_audit(AuditRecordInput {
                category: "chat".to_owned(),
                action: "send_message".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "{}（模型：{trimmed_model}）",
                    if err.code == DuskErrorCode::Cancelled {
                        "用户中止对话生成"
                    } else {
                        "对话生成未完成"
                    }
                ),
                changed_fields: vec!["messages".to_owned()],
                outcome: if err.code == DuskErrorCode::Cancelled {
                    "cancelled"
                } else {
                    "error"
                }
                .to_owned(),
                error_code: Some(format!("{:?}", err.code)),
            });
            *error_emitted = true;
            let _ = emit(ChatStreamEventDto::error(
                job_id,
                req.chat_id,
                Some(assistant_msg_id),
                err.clone(),
            ));
            Err(err)
        }
    }
}

pub(crate) async fn run_regenerate_swipe_in<F>(
    state: &CoreState,
    mut req: RegenerateRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let chat_id = req.chat_id.clone();
    let mut error_emitted = false;

    let res =
        run_regenerate_swipe_inner(state, req, secret_key, &mut emit, &mut error_emitted).await;
    if let Err(err) = res {
        if !error_emitted {
            let _ = emit(ChatStreamEventDto::error(
                String::new(),
                chat_id,
                None,
                err.clone(),
            ));
        }
        return Err(err);
    }
    Ok(())
}

async fn run_regenerate_swipe_inner<F>(
    state: &CoreState,
    req: RegenerateRequestDto,
    secret_key: SecretApiKey,
    emit: &mut F,
    error_emitted: &mut bool,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let utc_offset = req.utc_offset_seconds.unwrap_or(0);
    validate_stream_inputs(&req.base_url, &req.model_id, utc_offset)?;

    let runtime = state.runtime()?;
    let meta = load_active_chat_meta(&runtime, &req.chat_id)?;
    let messages = runtime.storage.load_chat_messages(&req.chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;

    let explicit_target = req
        .target_msg_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let target_id = match explicit_target {
        Some(explicit) => explicit.to_owned(),
        None => resolve_effective_leaf(&meta, &messages, view_state.as_ref()).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                "chat has no active message to regenerate",
                false,
            )
        })?,
    };

    let target_msg = messages
        .iter()
        .find(|m| m.id == target_id && !m.deleted)
        .cloned()
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("message '{target_id}' not found in chat"),
                false,
            )
        })?;

    // When `target_msg_id` is omitted and the active leaf is a `user` turn (e.g., retrying
    // after a previous LLM 429/401/network failure), generate a fresh `assistant` child reply.
    // Explicitly targeting a non-assistant message remains an error.
    let retry_from_user_leaf = match target_msg.role {
        MessageRole::Assistant => false,
        MessageRole::User if explicit_target.is_none() => true,
        _ => {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.regenerate_requires_assistant",
                "only assistant messages can be regenerated as new swipes",
                false,
            ));
        }
    };

    let prompt_leaf_id = if retry_from_user_leaf {
        Some(target_msg.id.as_str())
    } else {
        target_msg.parent_id.as_deref()
    };

    let prepared = prepare_prompt_context(
        &runtime,
        &meta,
        &messages,
        view_state.as_ref(),
        prompt_leaf_id,
        utc_offset,
        &req.model_id,
        &req.base_url,
    )?;

    let (job_id, cancel_token, _job_guard) = state.register_job()?;
    let (assistant_msg_id, user_parent_id, predicted_swipe_index) = if retry_from_user_leaf {
        (new_uuid_v7(), Some(target_msg.id.clone()), 0u32)
    } else {
        (
            target_msg.id.clone(),
            target_msg.parent_id.clone(),
            u32::try_from(target_msg.swipes.len()).unwrap_or(u32::MAX),
        )
    };
    let trimmed_model = req.model_id.trim().to_owned();

    let started = ChatStreamEventDto::started(
        job_id.clone(),
        req.chat_id.clone(),
        user_parent_id.clone(),
        assistant_msg_id.clone(),
        predicted_swipe_index,
        prepared.output.estimated_prompt_tokens,
        prepared.output.activated_world_info_uids,
        u32::try_from(prepared.output.trimmed_history_count).unwrap_or(u32::MAX),
    );
    if !emit(started) {
        cancel_token.cancel();
        return Err(crate::llm::cancelled_error());
    }

    let started_at = std::time::Instant::now();
    let catalog_overrides =
        load_user_catalog_overrides(runtime.storage.local_root()).unwrap_or_default();
    let catalog = merged_model_catalog(&catalog_overrides);
    let catalog_match = match_model_profile(&catalog, &trimmed_model, &req.base_url);
    let saved_override: Option<ReasoningOverride> = view_state
        .as_ref()
        .and_then(|v| v.generation_override.as_ref())
        .map(|o| ReasoningOverride {
            mode: o.reasoning_mode,
            effort: o.reasoning_effort,
            budget_tokens: None,
        });
    let req_override: Option<ReasoningOverride> = req.reasoning_override.map(Into::into);
    let effective_override = req_override.or(saved_override);
    let resolved_reasoning = resolve_reasoning(
        prepared.preset.reasoning.as_ref(),
        effective_override.as_ref(),
        req.provider.into(),
        &req.base_url,
        &trimmed_model,
        catalog_match,
    );
    let provider_profile_id = req.provider_profile_id.unwrap_or_default();
    let base_url_for_usage = req.base_url.clone();
    let provider_label = format!("{:?}", req.provider);
    let estimated_prompt = prepared.output.estimated_prompt_tokens;

    let llm_req = LlmRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: trimmed_model.clone(),
        messages: prepared.output.messages,
        sampling: prepared.preset.sampling,
        max_response_tokens: prepared.preset.max_response_tokens,
        reasoning: resolved_reasoning,
    };

    let (chunk_tx, mut chunk_rx) = mpsc::channel::<LlmStreamChunk>(64);
    let cancel_for_llm = cancel_token.clone();
    let llm_handle =
        tokio::spawn(async move { stream_llm(llm_req, cancel_for_llm, chunk_tx).await });

    let mut content_buf = String::new();
    let mut reasoning_buf = String::new();
    let mut prompt_tokens_seen: Option<u32> = None;
    let mut completion_tokens: Option<u32> = None;
    let mut cached_tokens_seen: Option<u32> = None;
    let mut reasoning_tokens_seen: Option<u32> = None;
    let mut sink_disconnected = false;

    while let Some(chunk) = chunk_rx.recv().await {
        let keep_going = match chunk {
            LlmStreamChunk::ReasoningDelta(r) => {
                reasoning_buf.push_str(&r);
                emit(ChatStreamEventDto::reasoning_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    predicted_swipe_index,
                    r,
                ))
            }
            LlmStreamChunk::ContentDelta(c) => {
                content_buf.push_str(&c);
                emit(ChatStreamEventDto::content_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    predicted_swipe_index,
                    c,
                ))
            }
            LlmStreamChunk::Usage {
                prompt_tokens,
                completion_tokens: out_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            } => {
                prompt_tokens_seen = Some(prompt_tokens);
                completion_tokens = Some(out_tokens);
                if let Some(cached) = cached_prompt_tokens {
                    cached_tokens_seen = Some(cached);
                }
                if let Some(reasoning) = reasoning_tokens {
                    reasoning_tokens_seen = Some(reasoning);
                }
                emit(ChatStreamEventDto::usage(
                    job_id.clone(),
                    req.chat_id.clone(),
                    assistant_msg_id.clone(),
                    predicted_swipe_index,
                    prompt_tokens,
                    out_tokens,
                    cached_tokens_seen,
                    reasoning_tokens_seen,
                ))
            }
            LlmStreamChunk::Done => true,
        };
        if !keep_going {
            sink_disconnected = true;
            cancel_token.cancel();
            break;
        }
    }

    let llm_res = match llm_handle.await {
        Ok(res) => res,
        Err(join_err) => Err(DuskError::new(
            DuskErrorCode::InternalError,
            "error.llm.task_join_failed",
            format!("LLM streaming task failed unexpectedly: {join_err}"),
            false,
        )),
    };

    let final_res = if sink_disconnected && llm_res.is_ok() {
        Err(crate::llm::cancelled_error())
    } else {
        llm_res
    };

    match final_res {
        Ok(()) => {
            let latency_ms = started_at.elapsed().as_millis() as u64;
            let est_out =
                estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
            let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
            let _ = record_usage(
                runtime.storage.local_root(),
                UsageRecordInput {
                    chat_id: req.chat_id.clone(),
                    character_id: prepared.character.meta.id.clone(),
                    message_id: assistant_msg_id.clone(),
                    swipe_id: predicted_swipe_index.to_string(),
                    kind: "regenerate".to_owned(),
                    provider: provider_label.clone(),
                    provider_profile_id: provider_profile_id.clone(),
                    base_url: base_url_for_usage.clone(),
                    model_id: trimmed_model.clone(),
                    prompt_tokens: prompt_tokens_seen.unwrap_or(estimated_prompt),
                    completion_tokens: completion_tokens.unwrap_or(est_out),
                    cached_prompt_tokens: cached_tokens_seen.unwrap_or(0),
                    reasoning_tokens: reasoning_tokens_seen.unwrap_or(0),
                    estimated: is_estimated,
                    outcome: "success".to_owned(),
                    latency_ms,
                },
            );
            let budget_alert =
                compute_current_month_budget_status(runtime.storage.local_root(), &catalog)
                    .ok()
                    .filter(|b| b.alert_level != "none")
                    .map(|b| b.alert_level);
            let persist_res = if retry_from_user_leaf {
                persist_new_assistant_message(
                    &runtime,
                    &req.chat_id,
                    &assistant_msg_id,
                    &target_msg.id,
                    &prepared.character,
                    content_buf,
                    reasoning_buf,
                    trimmed_model.clone(),
                    completion_tokens,
                )
                .map(|()| 0)
            } else {
                append_regenerated_swipe(
                    &runtime,
                    &req.chat_id,
                    &assistant_msg_id,
                    content_buf,
                    reasoning_buf,
                    trimmed_model.clone(),
                    completion_tokens,
                )
            };
            let final_swipe_idx = match persist_res {
                Ok(idx) => idx,
                Err(err) => {
                    *error_emitted = true;
                    let _ = emit(ChatStreamEventDto::error(
                        job_id,
                        req.chat_id,
                        Some(assistant_msg_id),
                        err.clone(),
                    ));
                    return Err(err);
                }
            };
            runtime.record_audit(AuditRecordInput {
                category: "chat".to_owned(),
                action: "regenerate_swipe".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "重新生成回复完成（模型：{trimmed_model}，候选 #{}）",
                    final_swipe_idx + 1
                ),
                changed_fields: vec!["swipes".to_owned()],
                outcome: "success".to_owned(),
                error_code: None,
            });
            let mut done_ev = ChatStreamEventDto::done(
                job_id,
                req.chat_id,
                user_parent_id,
                assistant_msg_id,
                final_swipe_idx,
            );
            done_ev.budget_alert_level = budget_alert;
            let _ = emit(done_ev);
            Ok(())
        }
        Err(err) => {
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty()
                    || !reasoning_buf.is_empty()
                    || prompt_tokens_seen.is_some()
                    || completion_tokens.is_some())
            {
                let latency_ms = started_at.elapsed().as_millis() as u64;
                let est_out =
                    estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
                let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
                let _ = record_usage(
                    runtime.storage.local_root(),
                    UsageRecordInput {
                        chat_id: req.chat_id.clone(),
                        character_id: prepared.character.meta.id.clone(),
                        message_id: assistant_msg_id.clone(),
                        swipe_id: predicted_swipe_index.to_string(),
                        kind: "regenerate".to_owned(),
                        provider: provider_label.clone(),
                        provider_profile_id: provider_profile_id.clone(),
                        base_url: base_url_for_usage.clone(),
                        model_id: trimmed_model.clone(),
                        prompt_tokens: prompt_tokens_seen.unwrap_or(estimated_prompt),
                        completion_tokens: completion_tokens.unwrap_or(est_out),
                        cached_prompt_tokens: cached_tokens_seen.unwrap_or(0),
                        reasoning_tokens: reasoning_tokens_seen.unwrap_or(0),
                        estimated: is_estimated,
                        outcome: "cancelled".to_owned(),
                        latency_ms,
                    },
                );
            }
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty() || !reasoning_buf.is_empty())
            {
                if retry_from_user_leaf {
                    let _ = persist_new_assistant_message(
                        &runtime,
                        &req.chat_id,
                        &assistant_msg_id,
                        &target_msg.id,
                        &prepared.character,
                        content_buf,
                        reasoning_buf,
                        trimmed_model.clone(),
                        completion_tokens,
                    );
                } else {
                    let _ = append_regenerated_swipe(
                        &runtime,
                        &req.chat_id,
                        &assistant_msg_id,
                        content_buf,
                        reasoning_buf,
                        trimmed_model.clone(),
                        completion_tokens,
                    );
                }
            }
            runtime.record_audit(AuditRecordInput {
                category: "chat".to_owned(),
                action: "regenerate_swipe".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "{}（模型：{trimmed_model}）",
                    if err.code == DuskErrorCode::Cancelled {
                        "用户中止重新生成"
                    } else {
                        "重新生成回复失败"
                    }
                ),
                changed_fields: vec!["swipes".to_owned()],
                outcome: if err.code == DuskErrorCode::Cancelled {
                    "cancelled"
                } else {
                    "error"
                }
                .to_owned(),
                error_code: Some(format!("{:?}", err.code)),
            });
            *error_emitted = true;
            let _ = emit(ChatStreamEventDto::error(
                job_id,
                req.chat_id,
                Some(assistant_msg_id),
                err.clone(),
            ));
            Err(err)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn persist_new_assistant_message(
    runtime: &CoreRuntime,
    chat_id: &str,
    assistant_msg_id: &str,
    user_msg_id: &str,
    character: &Character,
    content: String,
    reasoning: String,
    model_id: String,
    completion_tokens: Option<u32>,
) -> Result<(), DuskError> {
    // Re-load authoritative `meta.json` fresh from `vault/` so concurrent `update_author_note`
    // or `delete_chat` mutations during the async stream are never overwritten or resurrected.
    let mut latest_meta = load_active_chat_meta(runtime, chat_id)?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let preview = preview_for_assistant_output(&content, &reasoning);
    let mut msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: assistant_msg_id.to_owned(),
        parent_id: Some(user_msg_id.to_owned()),
        rev: 1,
        hlc,
        created_at: now,
        updated_at: now,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::Assistant,
        speaker_id: Some(character.meta.id.clone()),
        speaker_name: character.data.name.clone(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: new_uuid_v7(),
            content,
            reasoning: if reasoning.is_empty() {
                None
            } else {
                Some(reasoning)
            },
            model: Some(model_id),
            token_count: completion_tokens,
            created_at: now,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    msg.refresh_content_hash()?;

    runtime.storage.append_chat_message(chat_id, &msg)?;
    runtime
        .storage
        .set_active_leaf(chat_id, Some(assistant_msg_id.to_owned()))?;

    let active_count = runtime
        .storage
        .load_chat_messages(chat_id)
        .map(|msgs| u64::try_from(msgs.iter().filter(|m| !m.deleted).count()).unwrap_or(0))
        .unwrap_or_else(|_| latest_meta.data.message_count.saturating_add(1));

    latest_meta.data.message_count = active_count;
    latest_meta.data.last_message_preview = preview;
    runtime.storage.save_chat_meta(&latest_meta)
}

#[allow(clippy::too_many_arguments)]
fn append_regenerated_swipe(
    runtime: &CoreRuntime,
    chat_id: &str,
    target_msg_id: &str,
    content: String,
    reasoning: String,
    model_id: String,
    completion_tokens: Option<u32>,
) -> Result<u32, DuskError> {
    // Re-load authoritative `meta.json` fresh from `vault/` to prevent stale overwrites.
    let mut latest_meta = load_active_chat_meta(runtime, chat_id)?;

    let latest_messages = runtime.storage.load_chat_messages(chat_id)?;
    let active_count =
        u64::try_from(latest_messages.iter().filter(|m| !m.deleted).count()).unwrap_or(0);
    let mut latest_target = latest_messages
        .into_iter()
        .find(|m| m.id == target_msg_id && !m.deleted)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("target message '{target_msg_id}' was deleted during regeneration"),
                false,
            )
        })?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let preview = preview_for_assistant_output(&content, &reasoning);
    latest_target.swipes.push(MessageSwipe {
        swipe_id: new_uuid_v7(),
        content,
        reasoning: if reasoning.is_empty() {
            None
        } else {
            Some(reasoning)
        },
        model: Some(model_id),
        token_count: completion_tokens,
        created_at: now,
        conflict_origin: None,
    });
    let new_swipe_idx = u32::try_from(latest_target.swipes.len().saturating_sub(1)).unwrap_or(0);
    latest_target.rev = latest_target.rev.saturating_add(1);
    latest_target.hlc = hlc;
    latest_target.updated_at = now;
    latest_target.refresh_content_hash()?;

    runtime
        .storage
        .append_chat_message(chat_id, &latest_target)?;
    runtime
        .storage
        .set_active_swipe(chat_id, target_msg_id, new_swipe_idx)?;
    runtime
        .storage
        .set_active_leaf(chat_id, Some(target_msg_id.to_owned()))?;

    latest_meta.data.message_count = active_count;
    latest_meta.data.last_message_preview = preview;
    runtime.storage.save_chat_meta(&latest_meta)?;
    Ok(new_swipe_idx)
}

// ============================================================================
// Tree & Entity Resolution Helpers
// ============================================================================

fn load_active_character(runtime: &CoreRuntime, id: &str) -> Result<Character, DuskError> {
    let character = runtime.storage.load_character(id)?;
    if character.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("character '{id}' has been deleted"),
            false,
        ));
    }
    Ok(character)
}

fn load_active_persona(runtime: &CoreRuntime, id: &str) -> Result<Persona, DuskError> {
    let persona = runtime.storage.load_persona(id)?;
    if persona.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.entity.not_found",
            format!("persona '{id}' has been deleted"),
            false,
        ));
    }
    Ok(persona)
}

fn find_default_persona(runtime: &CoreRuntime) -> Result<Option<Persona>, DuskError> {
    for row in runtime.storage.list_personas_index(false)? {
        if row.is_default {
            if let Ok(persona) = runtime.storage.load_persona(&row.id) {
                if !persona.meta.deleted {
                    return Ok(Some(persona));
                }
            }
        }
    }
    Ok(None)
}

fn load_active_chat_meta(runtime: &CoreRuntime, chat_id: &str) -> Result<ChatMeta, DuskError> {
    let meta = runtime.storage.load_chat_meta(chat_id)?;
    if meta.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.chat.not_found",
            format!("chat '{chat_id}' has been deleted"),
            false,
        ));
    }
    Ok(meta)
}

fn resolve_effective_swipe(msg: &ChatMessage, view_state: Option<&ChatViewState>) -> u32 {
    if msg.swipes.is_empty() {
        return 0;
    }
    let max_idx = u32::try_from(msg.swipes.len().saturating_sub(1)).unwrap_or(0);
    let raw = view_state
        .and_then(|vs| vs.active_swipes.get(&msg.id).copied())
        .unwrap_or(msg.active_swipe);
    raw.min(max_idx)
}

fn resolve_effective_leaf(
    meta: &ChatMeta,
    messages: &[ChatMessage],
    view_state: Option<&ChatViewState>,
) -> Option<String> {
    let candidates = [
        view_state.and_then(|vs| vs.active_leaf_msg_id.as_deref()),
        meta.data.active_leaf_msg_id.as_deref(),
    ];
    for candidate in candidates.into_iter().flatten() {
        if messages.iter().any(|m| m.id == candidate && !m.deleted) {
            return Some(candidate.to_owned());
        }
    }
    find_latest_active_message_id(messages)
}

fn find_latest_active_message_id(messages: &[ChatMessage]) -> Option<String> {
    messages
        .iter()
        .filter(|m| !m.deleted)
        .max_by(|a, b| a.hlc.cmp(&b.hlc))
        .map(|m| m.id.clone())
}

fn resolve_user_display_name(persona: Option<&Persona>) -> &str {
    persona
        .map(|p| p.data.name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("User")
}

fn find_nearest_active_ancestor(
    messages: &[ChatMessage],
    start_parent: Option<&str>,
) -> Option<String> {
    let by_id: HashMap<&str, &ChatMessage> = messages.iter().map(|m| (m.id.as_str(), m)).collect();
    resolve_nearest_active_ancestor(&by_id, None, start_parent)
}

fn resolve_nearest_active_ancestor(
    by_id: &HashMap<&str, &ChatMessage>,
    self_id: Option<&str>,
    start_parent: Option<&str>,
) -> Option<String> {
    let mut visited = HashSet::new();
    if let Some(sid) = self_id {
        visited.insert(sid);
    }
    let mut cursor = start_parent;
    while let Some(id) = cursor {
        if !visited.insert(id) {
            break;
        }
        let Some(node) = by_id.get(id) else {
            break;
        };
        if !node.deleted {
            return Some(node.id.clone());
        }
        cursor = node.parent_id.as_deref();
    }
    None
}

fn build_active_path_ids(messages: &[ChatMessage], leaf_id: Option<&str>) -> Vec<String> {
    let Some(start) = leaf_id else {
        return Vec::new();
    };
    let by_id: HashMap<&str, &ChatMessage> = messages.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut visited = HashSet::new();
    let mut reversed = Vec::new();
    let mut cursor = Some(start);

    while let Some(id) = cursor {
        if !visited.insert(id) {
            break;
        }
        let Some(node) = by_id.get(id) else {
            break;
        };
        if !node.deleted {
            reversed.push(node.id.clone());
        }
        cursor = node.parent_id.as_deref();
    }

    reversed.reverse();
    reversed
}

fn preview_snippet(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(PREVIEW_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn preview_for_assistant_output(content: &str, reasoning: &str) -> String {
    if !content.trim().is_empty() {
        preview_snippet(content)
    } else if !reasoning.trim().is_empty() {
        preview_snippet(reasoning)
    } else {
        String::new()
    }
}

fn chat_meta_to_dto(meta: &ChatMeta, effective_leaf: Option<String>) -> ChatMetaDto {
    ChatMetaDto {
        id: meta.meta.id.clone(),
        title: meta.data.title.clone(),
        character_id: meta.data.character_id.clone(),
        persona_id: meta.data.persona_id.clone(),
        preset_id: meta.data.preset_id.clone(),
        extra_world_info_ids: meta.data.extra_world_info_ids.clone(),
        active_leaf_msg_id: effective_leaf,
        author_note: meta.data.author_note.clone().into(),
        message_count: meta.data.message_count,
        last_message_preview: meta.data.last_message_preview.clone(),
        updated_at: rfc3339_ms::format_rfc3339_ms(meta.meta.updated_at),
    }
}

fn chat_message_to_dto(msg: &ChatMessage, effective_swipe: u32) -> ChatMessageDto {
    ChatMessageDto {
        id: msg.id.clone(),
        parent_id: msg.parent_id.clone(),
        rev: msg.rev,
        created_at: rfc3339_ms::format_rfc3339_ms(msg.created_at),
        updated_at: rfc3339_ms::format_rfc3339_ms(msg.updated_at),
        role: msg.role.into(),
        speaker_id: msg.speaker_id.clone(),
        speaker_name: msg.speaker_name.clone(),
        active_swipe: effective_swipe,
        swipes: msg
            .swipes
            .iter()
            .map(|s| MessageSwipeDto {
                swipe_id: s.swipe_id.clone(),
                content: s.content.clone(),
                reasoning: s.reasoning.clone(),
                model: s.model.clone(),
                token_count: s.token_count,
                created_at: rfc3339_ms::format_rfc3339_ms(s.created_at),
            })
            .collect(),
    }
}
