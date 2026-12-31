//! FFI business APIs for single-character chats, message trees, swipes, Author's Note,
//! and streaming LLM generation / regeneration with cooperative cancellation.
//!
//! Aligned with `docs/plans/v0.1-mvp-plan.md` Task V1-7 §4–§5, `docs/DATA_AND_SYNC_SPEC.md` §3.5,
//! and `AGENTS.md` §3 & §5.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::tz::Offset;
use serde_json::Map;
use tokio::sync::mpsc;
use tracing::warn;

use crate::api::lifecycle::{global_state, CoreRuntime, CoreState};
use crate::api::types::{
    ActivatedWorldInfoDto, AssembledMessageDto, AuthorNoteDto, ChatMessageDto, ChatMetaDto,
    ChatStorySummaryDto, ChatStreamEventDto, ChatSummaryDto, ChatTreeDto,
    ContinueMessageRequestDto, CreateGroupChatRequestDto, GroupChatMetaDto, GroupChatSummaryDto,
    GroupChatTreeDto, GroupGenerateRequestDto, ImpersonateRequestDto, MessageSwipeDto,
    PromptInspectionDto, PromptPreviewRequestDto, PromptTokenBreakdownDto, ReasoningOverrideDto,
    RegenerateRequestDto, SendMessageRequestDto, SummarizeChatRequestDto, SuppressedTemporalDto,
    UpdateGroupChatMetaRequestDto,
};
use crate::domain::{
    new_uuid_v7, resolve_effective_mounts, rfc3339_ms, AuthorNote, Character, CharacterData,
    ChatMessage, ChatMeta, ChatMetaData, ChatSummary, DuskError, DuskErrorCode, EntityMeta,
    GroupChatMeta, GroupChatMetaData, GroupMember, MemoryMount, MessageRole, MessageSwipe, Persona,
    PersonaData, PresetData, SamplingParams, WorldInfoData, CURRENT_SCHEMA_VERSION,
};
use crate::engine::model_catalog::{
    load_user_catalog_overrides, match_model_profile, merged_model_catalog,
};
use crate::engine::{
    apply_continue_prompt, apply_impersonate_prompt, build_group_swap_prompt, build_prompt,
    build_summary_prompt, estimate_chat_message_tokens, estimate_tokens, expand_macros,
    merge_continued_text, schedule_next_speaker, ActivationReason, GroupScheduleInput,
    GroupScheduleOutcome, GroupSwapPromptInput, MacroContext, PromptAssemblyInput,
    PromptHistoryMessage, PromptMemoryContext, PromptRole, TemporalSuppressionReason,
    WorldInfoScanConfig,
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

/// Marks or unmarks a message node as hidden from LLM prompts and World Info scanning
/// (supports both single and group chats).
pub async fn set_message_hidden(
    chat_id: String,
    msg_id: String,
    hidden: bool,
    is_group: bool,
) -> Result<ChatMessageDto, DuskError> {
    set_message_hidden_in(global_state(), &chat_id, &msg_id, hidden, is_group)
}

/// Continues generating from the end of an existing `assistant` message and persists the
/// merged text as a new swipe candidate (preserving the original swipe for instant rollback).
///
/// Errors are delivered exclusively via [`ChatStreamEventDto`] (`kind == Error`) on `sink`.
pub async fn stream_continue_message(
    req: ContinueMessageRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_continue_message_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
}

/// Streams a drafted reply from `{{user}}`'s perspective without persisting any message node.
///
/// Errors are delivered exclusively via [`ChatStreamEventDto`] (`kind == Error`) on `sink`.
pub async fn stream_impersonate(
    req: ImpersonateRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_impersonate_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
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

/// Updates the per-chat rolling story summary configuration and text (single or group chat).
pub async fn update_chat_summary(
    chat_id: String,
    is_group: bool,
    summary: ChatStorySummaryDto,
) -> Result<ChatStorySummaryDto, DuskError> {
    update_chat_summary_in(global_state(), &chat_id, is_group, summary)
}

/// Streams an incremental or full story summary using either the active or auxiliary LLM model
/// and persists the updated summary + branch anchor upon successful completion.
///
/// Errors are delivered exclusively via [`ChatStreamEventDto`] (`kind == Error`) on `sink`.
pub async fn stream_summarize_chat(
    req: SummarizeChatRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_summarize_chat_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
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

/// Rust-only continuation streaming entry point for integration tests (ignored by FRB v2 codegen).
#[flutter_rust_bridge::frb(ignore)]
pub async fn stream_continue_message_to_channel(
    req: ContinueMessageRequestDto,
    tx: mpsc::UnboundedSender<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    run_continue_message_in(global_state(), req, |ev| tx.send(ev).is_ok()).await
}

/// Rust-only impersonation streaming entry point for integration tests (ignored by FRB v2 codegen).
#[flutter_rust_bridge::frb(ignore)]
pub async fn stream_impersonate_to_channel(
    req: ImpersonateRequestDto,
    tx: mpsc::UnboundedSender<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    run_impersonate_in(global_state(), req, |ev| tx.send(ev).is_ok()).await
}

/// Rust-only summarization streaming entry point for integration tests (ignored by FRB v2 codegen).
#[flutter_rust_bridge::frb(ignore)]
pub async fn stream_summarize_chat_to_channel(
    req: SummarizeChatRequestDto,
    tx: mpsc::UnboundedSender<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    run_summarize_chat_in(global_state(), req, |ev| tx.send(ev).is_ok()).await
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
            memory_mounts_override: None,
            active_leaf_msg_id: active_leaf_msg_id.clone(),
            author_note: AuthorNote::default(),
            summary: ChatSummary::default(),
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
    memory_warnings: Vec<String>,
}

async fn recall_memory_for_texts(
    runtime: &CoreRuntime,
    mounts: &[MemoryMount],
    texts: &[String],
) -> (Option<PromptMemoryContext>, Vec<String>, u32, u32) {
    if !mounts.iter().any(|m| m.enabled) {
        return (None, Vec::new(), 0, 0);
    }
    let query = texts
        .iter()
        .rev()
        .find(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_default();
    let recent: Vec<String> = texts
        .iter()
        .rev()
        .filter(|s| !s.trim().is_empty())
        .skip(1)
        .take(3)
        .cloned()
        .collect();
    let report = runtime
        .memory
        .assemble_memory_context(mounts, &query, &recent)
        .await;
    let core_count = u32::try_from(report.total_core_count()).unwrap_or(u32::MAX);
    let ep_count = u32::try_from(report.total_episode_count()).unwrap_or(u32::MAX);
    let warnings = report.warning_messages();
    let ctx = PromptMemoryContext::from_recall_report(&report);
    (ctx, warnings, core_count, ep_count)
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
async fn prepare_prompt_context(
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
            if msg.deleted || msg.is_hidden() {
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

    let effective_mounts = resolve_effective_mounts(
        meta.data.memory_mounts_override.as_deref(),
        &character.data.default_memory_mounts,
    );
    let history_texts: Vec<String> = history.iter().map(|h| h.content.clone()).collect();
    let (memory_context, memory_warnings, _, _) =
        recall_memory_for_texts(runtime, effective_mounts, &history_texts).await;

    let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
    let assembly_input = PromptAssemblyInput {
        preset: preset.clone(),
        character: character.data.clone(),
        persona,
        world_infos,
        author_note: Some(meta.data.author_note.clone()),
        summary: Some(meta.data.summary.clone()),
        memory_context,
        active_branch_msg_ids: path_ids,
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
        memory_warnings,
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
    )
    .await?;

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
    )
    .with_memory_warnings(prepared.memory_warnings);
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
    )
    .await?;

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
    )
    .with_memory_warnings(prepared.memory_warnings);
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
        summary: meta.data.summary.clone().into(),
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
                conflict_origin: s.conflict_origin.clone(),
            })
            .collect(),
        is_hidden: msg.is_hidden(),
    }
}

// ============================================================================
// Group Chat & Prompt Inspector FFI APIs (v0.3.0)
// ============================================================================

/// Lists active group chats (`kind = 'group'`) ordered by most recent activity.
pub async fn list_group_chats() -> Result<Vec<GroupChatSummaryDto>, DuskError> {
    list_group_chats_in(global_state())
}

/// Creates a new group chat requiring at least two distinct valid characters.
pub async fn create_group_chat(
    req: CreateGroupChatRequestDto,
) -> Result<GroupChatMetaDto, DuskError> {
    create_group_chat_in(global_state(), req)
}

/// Loads full group chat metadata, non-deleted message tree, and resolved active path.
pub async fn get_group_chat(group_id: String) -> Result<GroupChatTreeDto, DuskError> {
    get_group_chat_in(global_state(), &group_id)
}

/// Updates group chat settings (title, members, scheduling strategy, author note, etc.).
pub async fn update_group_chat_meta(
    req: UpdateGroupChatMetaRequestDto,
) -> Result<GroupChatMetaDto, DuskError> {
    update_group_chat_meta_in(global_state(), req)
}

/// Soft-deletes a group chat (idempotent tombstone with canonical `content_hash`).
pub async fn delete_group_chat(group_id: String) -> Result<(), DuskError> {
    delete_group_chat_in(global_state(), &group_id)
}

/// Appends a user message node to a group chat and updates local active leaf view state.
pub async fn append_group_user_message(
    group_id: String,
    content: String,
    parent_msg_id: Option<String>,
) -> Result<ChatMessageDto, DuskError> {
    append_group_user_message_in(global_state(), &group_id, content, parent_msg_id)
}

/// Schedules (or uses `manual_character_id`) and streams one group chat assistant turn.
///
/// Errors are emitted exclusively as [`ChatStreamEventDto`] (`kind == Error`) on `sink` so
/// FRB v2.11.1's `unawaited(...)` Dart wrapper never triggers unhandled root-zone exceptions.
pub async fn stream_group_chat_turn(
    req: GroupGenerateRequestDto,
    sink: StreamSink<ChatStreamEventDto>,
) -> Result<(), DuskError> {
    let _ = run_group_chat_turn_in(global_state(), req, |ev| sink.add(ev).is_ok()).await;
    Ok(())
}

/// Pure, side-effect-free prompt preview for the desktop/mobile Prompt Inspector.
pub async fn preview_chat_prompt(
    req: PromptPreviewRequestDto,
) -> Result<PromptInspectionDto, DuskError> {
    preview_chat_prompt_in(global_state(), req).await
}

// ============================================================================
// Group Chat & Prompt Inspector Internal Implementations
// ============================================================================

fn group_meta_to_dto(meta: &GroupChatMeta, effective_leaf: Option<String>) -> GroupChatMetaDto {
    GroupChatMetaDto {
        id: meta.meta.id.clone(),
        title: meta.data.title.clone(),
        persona_id: meta.data.persona_id.clone(),
        preset_id: meta.data.preset_id.clone(),
        extra_world_info_ids: meta.data.extra_world_info_ids.clone(),
        members: meta.data.members.iter().cloned().map(Into::into).collect(),
        activation_strategy: meta.data.activation_strategy.into(),
        allow_self_response: meta.data.allow_self_response,
        generation_mode: meta.data.generation_mode.into(),
        active_leaf_msg_id: effective_leaf,
        author_note: meta.data.author_note.clone().into(),
        summary: meta.data.summary.clone().into(),
        message_count: meta.data.message_count,
        last_message_preview: meta.data.last_message_preview.clone(),
        updated_at: rfc3339_ms::format_rfc3339_ms(meta.meta.updated_at),
    }
}

fn load_active_group_meta(
    runtime: &CoreRuntime,
    group_id: &str,
) -> Result<GroupChatMeta, DuskError> {
    let meta = runtime.storage.load_group_chat_meta(group_id)?;
    if meta.meta.deleted {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.chat.not_found",
            format!("group chat '{group_id}' has been deleted"),
            false,
        ));
    }
    Ok(meta)
}

pub(crate) fn list_group_chats_in(
    state: &CoreState,
) -> Result<Vec<GroupChatSummaryDto>, DuskError> {
    let runtime = state.runtime()?;
    let rows = runtime.storage.list_group_chats(false)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let (member_character_ids, preview) = match runtime.storage.load_group_chat_meta(&row.id) {
            Ok(meta) if !meta.meta.deleted => {
                let ids = meta
                    .data
                    .members
                    .into_iter()
                    .map(|m| m.character_id)
                    .collect();
                (ids, meta.data.last_message_preview)
            }
            _ => (Vec::new(), String::new()),
        };
        out.push(GroupChatSummaryDto {
            id: row.id,
            title: row.title,
            member_character_ids,
            primary_char_id: row.primary_char_id,
            message_count: row.message_count,
            last_message_preview: preview,
            updated_hlc: row.updated_hlc,
        });
    }
    Ok(out)
}

pub(crate) fn create_group_chat_in(
    state: &CoreState,
    req: CreateGroupChatRequestDto,
) -> Result<GroupChatMetaDto, DuskError> {
    let runtime = state.runtime()?;
    let mut seen = HashSet::new();
    let mut distinct_ids = Vec::new();
    for raw_id in req.member_character_ids {
        let trimmed = raw_id.trim().to_owned();
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            distinct_ids.push(trimmed);
        }
    }
    if distinct_ids.len() < 2 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.group.too_few_members",
            "group chat requires at least 2 distinct characters",
            false,
        ));
    }

    let mut names = Vec::with_capacity(distinct_ids.len());
    let mut members = Vec::with_capacity(distinct_ids.len());
    for (idx, cid) in distinct_ids.iter().enumerate() {
        let ch = load_active_character(runtime.as_ref(), cid)?;
        names.push(ch.data.name);
        members.push(GroupMember {
            character_id: cid.clone(),
            enabled: true,
            muted: false,
            talkativeness: 0.5,
            order: u32::try_from(idx).unwrap_or(u32::MAX),
        });
    }

    let title = if req.title.trim().is_empty() {
        names.join("、")
    } else {
        req.title.trim().to_owned()
    };

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let mut meta = GroupChatMeta {
        meta: EntityMeta::new(new_uuid_v7(), hlc, now, String::new()),
        data: GroupChatMetaData {
            title,
            persona_id: req.persona_id,
            preset_id: req.preset_id,
            extra_world_info_ids: req.extra_world_info_ids,
            memory_mounts_override: None,
            members,
            activation_strategy: req.activation_strategy.into(),
            allow_self_response: req.allow_self_response,
            generation_mode: req.generation_mode.into(),
            active_leaf_msg_id: None,
            author_note: AuthorNote::default(),
            summary: ChatSummary::default(),
            message_count: 0,
            last_message_preview: String::new(),
        },
    };
    meta.refresh_content_hash()?;
    runtime.storage.create_group_chat(&meta)?;

    runtime.record_audit(AuditRecordInput {
        category: "group_chat".to_owned(),
        action: "create".to_owned(),
        target_id: Some(meta.meta.id.clone()),
        summary: format!(
            "新建群聊「{}」（{} 位成员）",
            meta.data.title,
            meta.data.members.len()
        ),
        changed_fields: vec!["group_chat".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(group_meta_to_dto(&meta, None))
}

fn resolve_effective_group_leaf(
    meta: &GroupChatMeta,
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

pub(crate) fn get_group_chat_in(
    state: &CoreState,
    group_id: &str,
) -> Result<GroupChatTreeDto, DuskError> {
    let runtime = state.runtime()?;
    let meta = load_active_group_meta(runtime.as_ref(), group_id)?;
    let all_messages = runtime.storage.load_group_chat_messages(group_id)?;
    let view_state = runtime.storage.get_chat_view_state(group_id)?;
    let effective_leaf = resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref());
    let active_path_ids = build_active_path_ids(&all_messages, effective_leaf.as_deref());

    let mut leaf_preview = meta.data.last_message_preview.clone();
    if let Some(leaf_id) = effective_leaf.as_deref() {
        if let Some(node) = all_messages.iter().find(|m| m.id == leaf_id && !m.deleted) {
            let eff_sw = resolve_effective_swipe(node, view_state.as_ref());
            if let Some(swipe) = node.swipes.get(eff_sw as usize) {
                leaf_preview = preview_for_assistant_output(
                    &swipe.content,
                    swipe.reasoning.as_deref().unwrap_or(""),
                );
            }
        }
    }

    let messages = all_messages
        .iter()
        .filter(|m| !m.deleted)
        .map(|m| {
            let eff_sw = resolve_effective_swipe(m, view_state.as_ref());
            chat_message_to_dto(m, eff_sw)
        })
        .collect();

    let mut meta_dto = group_meta_to_dto(&meta, effective_leaf.clone());
    meta_dto.last_message_preview = leaf_preview;
    Ok(GroupChatTreeDto {
        meta: meta_dto,
        messages,
        active_leaf_msg_id: effective_leaf,
        active_path_ids,
    })
}

pub(crate) fn update_group_chat_meta_in(
    state: &CoreState,
    req: UpdateGroupChatMetaRequestDto,
) -> Result<GroupChatMetaDto, DuskError> {
    let runtime = state.runtime()?;
    let mut meta = load_active_group_meta(runtime.as_ref(), &req.group_id)?;
    if !req.title.trim().is_empty() {
        meta.data.title = req.title.trim().to_owned();
    }
    meta.data.persona_id = req.persona_id;
    meta.data.preset_id = req.preset_id;
    meta.data.extra_world_info_ids = req.extra_world_info_ids;
    let mut seen_members = HashSet::new();
    let mut validated_members = Vec::with_capacity(req.members.len());
    for dto in req.members {
        let cid = dto.character_id.trim().to_owned();
        if cid.is_empty() || !seen_members.insert(cid.clone()) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.group.invalid_member",
                "group member character IDs must be non-empty and distinct",
                false,
            ));
        }
        if dto.enabled {
            let _ = load_active_character(runtime.as_ref(), &cid)?;
        }
        let mut member: GroupMember = dto.into();
        member.character_id = cid;
        validated_members.push(member);
    }
    if validated_members.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.group.empty_members",
            "group chat must contain at least one member",
            false,
        ));
    }
    meta.data.members = validated_members;
    meta.data.activation_strategy = req.activation_strategy.into();
    meta.data.allow_self_response = req.allow_self_response;
    meta.data.generation_mode = req.generation_mode.into();
    meta.data.author_note = req.author_note.into();

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let hash = meta.compute_content_hash()?;
    meta.meta.bump_revision(hlc, now, hash);
    runtime.storage.save_group_chat_meta(&meta)?;

    runtime.record_audit(AuditRecordInput {
        category: "group_chat".to_owned(),
        action: "update".to_owned(),
        target_id: Some(meta.meta.id.clone()),
        summary: format!(
            "更新群聊「{}」（策略：{:?}，成员 {} 位）",
            meta.data.title,
            meta.data.activation_strategy,
            meta.data.members.len()
        ),
        changed_fields: vec!["meta".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    let view_state = runtime.storage.get_chat_view_state(&meta.meta.id)?;
    let eff_leaf = view_state
        .and_then(|vs| vs.active_leaf_msg_id)
        .or_else(|| meta.data.active_leaf_msg_id.clone());
    Ok(group_meta_to_dto(&meta, eff_leaf))
}

pub(crate) fn delete_group_chat_in(state: &CoreState, group_id: &str) -> Result<(), DuskError> {
    let runtime = state.runtime()?;
    let existing = runtime.storage.load_group_chat_meta(group_id)?;
    if existing.meta.deleted {
        return Ok(());
    }
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let deleted = runtime
        .storage
        .soft_delete_group_chat(group_id, &hlc, now)?;
    runtime.record_audit(AuditRecordInput {
        category: "group_chat".to_owned(),
        action: "delete".to_owned(),
        target_id: Some(deleted.meta.id),
        summary: format!("删除群聊「{}」", deleted.data.title),
        changed_fields: vec!["deleted".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });
    Ok(())
}

pub(crate) fn append_group_user_message_in(
    state: &CoreState,
    group_id: &str,
    content: String,
    parent_msg_id: Option<String>,
) -> Result<ChatMessageDto, DuskError> {
    if content.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.empty_message",
            "message content must not be empty",
            false,
        ));
    }
    let runtime = state.runtime()?;
    let meta = load_active_group_meta(runtime.as_ref(), group_id)?;
    let all_messages = runtime.storage.load_group_chat_messages(group_id)?;
    let view_state = runtime.storage.get_chat_view_state(group_id)?;
    let parent_id = parent_msg_id
        .or_else(|| resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref()));
    let persona = meta
        .data
        .persona_id
        .as_deref()
        .and_then(|id| load_active_persona(runtime.as_ref(), id).ok());
    let speaker_name = resolve_user_display_name(persona.as_ref()).to_owned();
    let (hlc, now) = runtime.next_hlc_and_now()?;
    let msg_id = new_uuid_v7();
    let mut msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: msg_id.clone(),
        parent_id,
        rev: 1,
        hlc,
        created_at: now,
        updated_at: now,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::User,
        speaker_id: persona.as_ref().map(|p| p.meta.id.clone()),
        speaker_name,
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: new_uuid_v7(),
            content,
            reasoning: None,
            model: None,
            token_count: None,
            created_at: now,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    msg.refresh_content_hash()?;
    runtime.storage.append_group_chat_message(group_id, &msg)?;
    runtime.storage.set_active_leaf(group_id, Some(msg_id))?;
    Ok(chat_message_to_dto(&msg, 0))
}

fn load_world_infos_for_ids(runtime: &CoreRuntime, ids: &[String]) -> Vec<WorldInfoData> {
    let mut seen = HashSet::new();
    let mut books = Vec::new();
    for wi_id in ids {
        if !seen.insert(wi_id.clone()) {
            continue;
        }
        if let Ok(book) = runtime.storage.load_world_info(wi_id) {
            if !book.meta.deleted {
                books.push(book.data);
            }
        }
    }
    books
}

fn load_preset_data_or_default(runtime: &CoreRuntime, preset_id: Option<&str>) -> PresetData {
    preset_id
        .and_then(|id| runtime.storage.load_preset(id).ok())
        .filter(|p| !p.meta.deleted)
        .map(|p| p.data)
        .unwrap_or_default()
}

type GroupMemberMaps = (
    BTreeMap<String, CharacterData>,
    BTreeMap<String, (String, Option<String>)>,
);

fn load_group_members_map(runtime: &CoreRuntime, members: &[GroupMember]) -> GroupMemberMaps {
    let mut chars = BTreeMap::new();
    let mut names = BTreeMap::new();
    for member in members {
        if let Ok(ch) = load_active_character(runtime, &member.character_id) {
            names.insert(
                member.character_id.clone(),
                (ch.data.name.clone(), ch.data.nickname.clone()),
            );
            chars.insert(member.character_id.clone(), ch.data);
        }
    }
    (chars, names)
}

fn resolve_active_branch_messages_for_leaf(
    all_messages: &[ChatMessage],
    view_state: Option<&ChatViewState>,
    eff_leaf: Option<String>,
) -> (Option<String>, Vec<ChatMessage>) {
    let path_ids = build_active_path_ids(all_messages, eff_leaf.as_deref());
    let by_id: HashMap<&str, &ChatMessage> =
        all_messages.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut path_msgs = Vec::with_capacity(path_ids.len());
    for id in &path_ids {
        if let Some(orig) = by_id.get(id.as_str()) {
            let mut cloned = (*orig).clone();
            cloned.active_swipe = resolve_effective_swipe(orig, view_state);
            path_msgs.push(cloned);
        }
    }
    (eff_leaf, path_msgs)
}

async fn run_group_chat_turn_in<F>(
    state: &CoreState,
    req: GroupGenerateRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let api_key = SecretApiKey::new(req.api_key);
    let (job_id, cancel_token, _guard) = match state.register_job() {
        Ok(triple) => triple,
        Err(err) => {
            let _ = emit(ChatStreamEventDto::error(
                String::new(),
                req.group_id,
                None,
                err.clone(),
            ));
            return Err(err);
        }
    };

    let runtime = match state.runtime() {
        Ok(rt) => rt,
        Err(err) => {
            let _ = emit(ChatStreamEventDto::error(
                job_id,
                req.group_id,
                None,
                err.clone(),
            ));
            return Err(err);
        }
    };

    let group_id = req.group_id.clone();
    let prep = async {
        let meta = load_active_group_meta(runtime.as_ref(), &group_id)?;
        let all_messages = runtime.storage.load_group_chat_messages(&group_id)?;
        let view_state = runtime.storage.get_chat_view_state(&group_id)?;
        let eff_leaf = resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref());
        let (eff_leaf, branch_msgs) =
            resolve_active_branch_messages_for_leaf(&all_messages, view_state.as_ref(), eff_leaf);
        let (member_chars, member_names) =
            load_group_members_map(runtime.as_ref(), &meta.data.members);

        let speaker_id = match schedule_next_speaker(&GroupScheduleInput {
            members: &meta.data.members,
            character_names: &member_names,
            strategy: meta.data.activation_strategy,
            allow_self_response: meta.data.allow_self_response,
            recent_messages: &branch_msgs,
            manual_character_id: req.manual_character_id.as_deref(),
            rng_seed: None,
        }) {
            GroupScheduleOutcome::Selected { character_id, .. } => character_id,
            GroupScheduleOutcome::AwaitManualSelection => {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.group.manual_selection_required",
                    "manual mode requires selecting a speaker character",
                    false,
                ));
            }
            GroupScheduleOutcome::NoEligibleMember => {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.group.no_eligible_member",
                    "no eligible active group member can speak",
                    false,
                ));
            }
        };

        let active_char = member_chars.get(&speaker_id).cloned().ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.entity.not_found",
                format!("group member character '{speaker_id}' not found"),
                false,
            )
        })?;
        let speaker_name = active_char.name.clone();
        let persona = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|id| load_active_persona(runtime.as_ref(), id).ok())
            .map(|p| p.data);
        let preset = load_preset_data_or_default(runtime.as_ref(), meta.data.preset_id.as_deref());
        let mut wi_ids = active_char.bound_world_info_ids.clone();
        wi_ids.extend(meta.data.extra_world_info_ids.clone());
        let world_infos = load_world_infos_for_ids(runtime.as_ref(), &wi_ids);

        let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
        let utc_offset_seconds = req.utc_offset_seconds.unwrap_or(0);
        if Offset::from_seconds(utc_offset_seconds).is_err() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.engine.invalid_utc_offset",
                "utc_offset_seconds is out of valid range",
                false,
            ));
        }

        let include_reasoning = preset
            .context
            .as_ref()
            .is_some_and(|c| c.include_reasoning_in_history);
        let group_mounts = meta.data.memory_mounts_override.as_deref().unwrap_or(&[]);
        let group_texts: Vec<String> = branch_msgs
            .iter()
            .filter(|m| !m.deleted && !m.is_hidden())
            .filter_map(|m| m.active_swipe_ref().map(|s| s.content.clone()))
            .collect();
        let (memory_context, memory_warnings, _, _) =
            recall_memory_for_texts(runtime.as_ref(), group_mounts, &group_texts).await;

        let prompt_out = build_group_swap_prompt(&GroupSwapPromptInput {
            preset: preset.clone(),
            group_title: meta.data.title.clone(),
            generation_mode: meta.data.generation_mode,
            members: meta.data.members.clone(),
            member_characters: member_chars,
            active_character_id: speaker_id.clone(),
            persona,
            world_infos,
            author_note: Some(meta.data.author_note.clone()),
            summary: Some(meta.data.summary.clone()),
            memory_context,
            history: branch_msgs,
            world_info_config: WorldInfoScanConfig::default(),
            now,
            utc_offset_seconds,
            rng_seed: None,
            include_reasoning,
        })?;

        let provider = req.provider.into();
        let provider_label = format!("{:?}", req.provider);
        let model_id = if req.model_id.trim().is_empty() {
            preset.model_id.clone()
        } else {
            req.model_id.trim().to_owned()
        };
        let overrides =
            load_user_catalog_overrides(runtime.storage.local_root()).unwrap_or_default();
        let catalog = merged_model_catalog(&overrides);
        let catalog_match = match_model_profile(&catalog, &model_id, &req.base_url);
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
            preset.reasoning.as_ref(),
            effective_override.as_ref(),
            provider,
            &req.base_url,
            &model_id,
            catalog_match,
        );
        let llm_req = LlmRequest {
            provider,
            base_url: req.base_url.clone(),
            api_key,
            model_id: model_id.clone(),
            messages: prompt_out.messages,
            sampling: preset.sampling.clone(),
            max_response_tokens: preset.max_response_tokens,
            reasoning: resolved_reasoning,
        };
        Ok::<_, DuskError>((
            eff_leaf,
            speaker_id,
            speaker_name,
            model_id,
            provider_label,
            catalog,
            prompt_out.estimated_prompt_tokens,
            prompt_out.activated_world_info_uids,
            prompt_out.trimmed_history_count,
            memory_warnings,
            llm_req,
        ))
    }
    .await;

    let (
        parent_id,
        speaker_id,
        speaker_name,
        model_id,
        provider_label,
        catalog,
        estimated_prompt_tokens,
        activated_wi_uids,
        trimmed_history_count,
        memory_warnings,
        llm_req,
    ) = match prep {
        Ok(tuple) => tuple,
        Err(err) => {
            let _ = emit(ChatStreamEventDto::error(
                job_id,
                group_id,
                None,
                err.clone(),
            ));
            return Err(err);
        }
    };

    let started_at = std::time::Instant::now();
    let assistant_msg_id = new_uuid_v7();
    let mut sink_disconnected = false;
    if !emit(
        ChatStreamEventDto::started(
            job_id.clone(),
            group_id.clone(),
            None,
            assistant_msg_id.clone(),
            0,
            estimated_prompt_tokens,
            activated_wi_uids,
            u32::try_from(trimmed_history_count).unwrap_or(u32::MAX),
        )
        .with_speaker(Some(speaker_id.clone()), Some(speaker_name.clone()))
        .with_memory_warnings(memory_warnings),
    ) {
        sink_disconnected = true;
        cancel_token.cancel();
    }

    let (tx, mut rx) = mpsc::channel::<LlmStreamChunk>(64);
    let cancel_for_llm = cancel_token.clone();
    let llm_handle = if sink_disconnected {
        drop(tx);
        None
    } else {
        Some(tokio::spawn(async move {
            stream_llm(llm_req, cancel_for_llm, tx).await
        }))
    };

    let mut content_buf = String::new();
    let mut reasoning_buf = String::new();
    let mut prompt_tokens: Option<u32> = None;
    let mut completion_tokens: Option<u32> = None;
    let mut cached_prompt_tokens: Option<u32> = None;
    let mut reasoning_tokens: Option<u32> = None;

    while let Some(chunk) = rx.recv().await {
        let keep_going = match chunk {
            LlmStreamChunk::ReasoningDelta(d) => {
                reasoning_buf.push_str(&d);
                emit(
                    ChatStreamEventDto::reasoning_delta(
                        job_id.clone(),
                        group_id.clone(),
                        assistant_msg_id.clone(),
                        0,
                        d,
                    )
                    .with_speaker(Some(speaker_id.clone()), Some(speaker_name.clone())),
                )
            }
            LlmStreamChunk::ContentDelta(d) => {
                content_buf.push_str(&d);
                emit(
                    ChatStreamEventDto::content_delta(
                        job_id.clone(),
                        group_id.clone(),
                        assistant_msg_id.clone(),
                        0,
                        d,
                    )
                    .with_speaker(Some(speaker_id.clone()), Some(speaker_name.clone())),
                )
            }
            LlmStreamChunk::Usage {
                prompt_tokens: in_tok,
                completion_tokens: out_tok,
                cached_prompt_tokens: cached_tok,
                reasoning_tokens: reason_tok,
            } => {
                prompt_tokens = Some(in_tok);
                completion_tokens = Some(out_tok);
                cached_prompt_tokens = cached_tok;
                reasoning_tokens = reason_tok;
                emit(
                    ChatStreamEventDto::usage(
                        job_id.clone(),
                        group_id.clone(),
                        assistant_msg_id.clone(),
                        0,
                        in_tok,
                        out_tok,
                        cached_tok,
                        reason_tok,
                    )
                    .with_speaker(Some(speaker_id.clone()), Some(speaker_name.clone())),
                )
            }
            LlmStreamChunk::Done => true,
        };
        if !keep_going {
            sink_disconnected = true;
            cancel_token.cancel();
            break;
        }
    }

    let llm_res = match llm_handle {
        Some(handle) => match handle.await {
            Ok(res) => res,
            Err(join_err) => Err(DuskError::new(
                DuskErrorCode::InternalError,
                "error.llm.task_join_failed",
                format!("group LLM streaming task failed unexpectedly: {join_err}"),
                false,
            )),
        },
        None => Err(crate::llm::cancelled_error()),
    };

    let final_res = if sink_disconnected && llm_res.is_ok() {
        Err(crate::llm::cancelled_error())
    } else {
        llm_res
    };

    if let Err(err) = final_res {
        if !sink_disconnected {
            let _ = emit(
                ChatStreamEventDto::error(job_id, group_id, Some(assistant_msg_id), err.clone())
                    .with_speaker(Some(speaker_id), Some(speaker_name)),
            );
        }
        return Err(err);
    }

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let est_out = estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
    let reasoning_opt = if reasoning_buf.trim().is_empty() {
        None
    } else {
        Some(reasoning_buf)
    };
    let mut msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: assistant_msg_id.clone(),
        parent_id,
        rev: 1,
        hlc,
        created_at: now,
        updated_at: now,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::Assistant,
        speaker_id: Some(speaker_id.clone()),
        speaker_name: speaker_name.clone(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: new_uuid_v7(),
            content: content_buf,
            reasoning: reasoning_opt,
            model: Some(model_id.clone()),
            token_count: completion_tokens,
            created_at: now,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    msg.refresh_content_hash()?;
    runtime.storage.append_group_chat_message(&group_id, &msg)?;
    runtime
        .storage
        .set_active_leaf(&group_id, Some(assistant_msg_id.clone()))?;

    let latency_ms = started_at.elapsed().as_millis() as u64;
    let is_estimated = prompt_tokens.is_none() && completion_tokens.is_none();
    let _ = record_usage(
        runtime.storage.local_root(),
        UsageRecordInput {
            chat_id: group_id.clone(),
            character_id: speaker_id.clone(),
            message_id: assistant_msg_id.clone(),
            swipe_id: "0".to_owned(),
            kind: "group_turn".to_owned(),
            provider: provider_label,
            provider_profile_id: req.provider_profile_id.unwrap_or_default(),
            base_url: req.base_url.clone(),
            model_id,
            prompt_tokens: prompt_tokens.unwrap_or(estimated_prompt_tokens),
            completion_tokens: completion_tokens.unwrap_or(est_out),
            cached_prompt_tokens: cached_prompt_tokens.unwrap_or(0),
            reasoning_tokens: reasoning_tokens.unwrap_or(0),
            estimated: is_estimated,
            outcome: "success".to_owned(),
            latency_ms,
        },
    );
    let budget_alert_level =
        compute_current_month_budget_status(runtime.storage.local_root(), &catalog)
            .ok()
            .filter(|b| b.alert_level != "none")
            .map(|b| b.alert_level);

    runtime.record_audit(AuditRecordInput {
        category: "group_chat".to_owned(),
        action: "generate_turn".to_owned(),
        target_id: Some(group_id.clone()),
        summary: format!("群聊成员「{speaker_name}」完成回复"),
        changed_fields: Vec::new(),
        outcome: "success".to_owned(),
        error_code: None,
    });

    let mut done_ev = ChatStreamEventDto::done(job_id, group_id, None, assistant_msg_id, 0)
        .with_speaker(Some(speaker_id), Some(speaker_name));
    done_ev.budget_alert_level = budget_alert_level;
    let _ = emit(done_ev);
    Ok(())
}

pub(crate) async fn preview_chat_prompt_in(
    state: &CoreState,
    req: PromptPreviewRequestDto,
) -> Result<PromptInspectionDto, DuskError> {
    let runtime = state.runtime()?;
    let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
    let utc_offset_seconds = req.utc_offset_seconds.unwrap_or(0);
    if Offset::from_seconds(utc_offset_seconds).is_err() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.engine.invalid_utc_offset",
            "utc_offset_seconds is out of valid range",
            false,
        ));
    }

    let (
        output,
        max_context,
        reserved_response,
        resolved_speaker_id,
        resolved_speaker_name,
        memory_core_count,
        memory_recalled_count,
        memory_warnings,
    ) = if req.is_group {
        let meta = load_active_group_meta(runtime.as_ref(), &req.chat_id)?;
        let all_messages = runtime.storage.load_group_chat_messages(&req.chat_id)?;
        let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;
        let eff_leaf = resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref());
        let (_, mut branch_msgs) =
            resolve_active_branch_messages_for_leaf(&all_messages, view_state.as_ref(), eff_leaf);
        let persona = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|id| load_active_persona(runtime.as_ref(), id).ok())
            .map(|p| p.data);
        if let Some(pending) = req
            .pending_user_input
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut tmp = ChatMessage {
                schema_version: CURRENT_SCHEMA_VERSION,
                id: "preview-pending".to_owned(),
                parent_id: branch_msgs.last().map(|m| m.id.clone()),
                rev: 1,
                hlc: String::new(),
                created_at: now,
                updated_at: now,
                content_hash: String::new(),
                deleted: false,
                deleted_at: None,
                role: MessageRole::User,
                speaker_id: None,
                speaker_name: persona
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "User".to_owned()),
                active_swipe: 0,
                swipes: vec![MessageSwipe {
                    swipe_id: "preview-swipe".to_owned(),
                    content: pending.to_owned(),
                    reasoning: None,
                    model: None,
                    token_count: None,
                    created_at: now,
                    conflict_origin: None,
                }],
                extra: Map::new(),
            };
            let _ = tmp.refresh_content_hash();
            branch_msgs.push(tmp);
        }

        let (member_chars, member_names) =
            load_group_members_map(runtime.as_ref(), &meta.data.members);
        let speaker_id = if let Some(explicit) = req
            .speaker_character_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            explicit.to_owned()
        } else {
            match schedule_next_speaker(&GroupScheduleInput {
                members: &meta.data.members,
                character_names: &member_names,
                strategy: meta.data.activation_strategy,
                allow_self_response: meta.data.allow_self_response,
                recent_messages: &branch_msgs,
                manual_character_id: None,
                rng_seed: Some(0),
            }) {
                GroupScheduleOutcome::Selected { character_id, .. } => character_id,
                _ => meta
                    .data
                    .members
                    .iter()
                    .find(|m| m.enabled)
                    .map(|m| m.character_id.clone())
                    .ok_or_else(|| {
                        DuskError::new(
                            DuskErrorCode::InvalidInput,
                            "error.group.no_eligible_member",
                            "no enabled group member available for preview",
                            false,
                        )
                    })?,
            }
        };
        let active_char = member_chars.get(&speaker_id).cloned().ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.entity.not_found",
                format!("group member character '{speaker_id}' not found"),
                false,
            )
        })?;
        let speaker_name = active_char.name.clone();
        let preset = load_preset_data_or_default(runtime.as_ref(), meta.data.preset_id.as_deref());
        let mut wi_ids = active_char.bound_world_info_ids.clone();
        wi_ids.extend(meta.data.extra_world_info_ids.clone());
        let world_infos = load_world_infos_for_ids(runtime.as_ref(), &wi_ids);

        let include_reasoning = preset
            .context
            .as_ref()
            .is_some_and(|c| c.include_reasoning_in_history);
        let group_mounts = meta.data.memory_mounts_override.as_deref().unwrap_or(&[]);
        let group_texts: Vec<String> = branch_msgs
            .iter()
            .filter(|m| !m.deleted && !m.is_hidden())
            .filter_map(|m| m.active_swipe_ref().map(|s| s.content.clone()))
            .collect();
        let (memory_context, memory_warnings, mem_core_cnt, mem_ep_cnt) =
            recall_memory_for_texts(runtime.as_ref(), group_mounts, &group_texts).await;

        let out = build_group_swap_prompt(&GroupSwapPromptInput {
            preset: preset.clone(),
            group_title: meta.data.title,
            generation_mode: meta.data.generation_mode,
            members: meta.data.members,
            member_characters: member_chars,
            active_character_id: speaker_id.clone(),
            persona,
            world_infos,
            author_note: Some(meta.data.author_note),
            summary: Some(meta.data.summary),
            memory_context,
            history: branch_msgs,
            world_info_config: WorldInfoScanConfig::default(),
            now,
            utc_offset_seconds,
            rng_seed: Some(0),
            include_reasoning,
        })?;
        (
            out,
            preset.max_context_tokens,
            preset.max_response_tokens,
            Some(speaker_id),
            Some(speaker_name),
            mem_core_cnt,
            mem_ep_cnt,
            memory_warnings,
        )
    } else {
        let meta = load_active_chat_meta(runtime.as_ref(), &req.chat_id)?;
        let character = load_active_character(runtime.as_ref(), &meta.data.character_id)?;
        let persona = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|id| load_active_persona(runtime.as_ref(), id).ok())
            .map(|p| p.data);
        let preset = load_preset_data_or_default(runtime.as_ref(), meta.data.preset_id.as_deref());
        let mut wi_ids = character.data.bound_world_info_ids.clone();
        wi_ids.extend(meta.data.extra_world_info_ids.clone());
        let world_infos = load_world_infos_for_ids(runtime.as_ref(), &wi_ids);

        let all_messages = runtime.storage.load_chat_messages(&req.chat_id)?;
        let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;
        let eff_leaf = resolve_effective_leaf(&meta, &all_messages, view_state.as_ref());
        let (_, branch_msgs) =
            resolve_active_branch_messages_for_leaf(&all_messages, view_state.as_ref(), eff_leaf);
        let include_reasoning = preset
            .context
            .as_ref()
            .is_some_and(|c| c.include_reasoning_in_history);
        let mut history =
            PromptHistoryMessage::from_chat_messages_with_options(&branch_msgs, include_reasoning);
        if let Some(pending) = req
            .pending_user_input
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            history.push(PromptHistoryMessage::new(PromptRole::User, pending));
        }

        let effective_mounts = resolve_effective_mounts(
            meta.data.memory_mounts_override.as_deref(),
            &character.data.default_memory_mounts,
        );
        let history_texts: Vec<String> = history.iter().map(|h| h.content.clone()).collect();
        let (memory_context, memory_warnings, mem_core_cnt, mem_ep_cnt) =
            recall_memory_for_texts(runtime.as_ref(), effective_mounts, &history_texts).await;

        let out = build_prompt(&PromptAssemblyInput {
            preset: preset.clone(),
            character: character.data.clone(),
            persona,
            world_infos,
            author_note: Some(meta.data.author_note),
            summary: Some(meta.data.summary),
            memory_context,
            active_branch_msg_ids: branch_msgs.iter().map(|m| m.id.clone()).collect(),
            history,
            world_info_config: WorldInfoScanConfig::default(),
            now,
            utc_offset_seconds,
            rng_seed: Some(0),
        })?;
        (
            out,
            preset.max_context_tokens,
            preset.max_response_tokens,
            Some(character.meta.id),
            Some(character.data.name),
            mem_core_cnt,
            mem_ep_cnt,
            memory_warnings,
        )
    };

    let mut sys_tokens = 0u32;
    let mut char_tokens = 0u32;
    let mut persona_tokens = 0u32;
    let mut wi_tokens = 0u32;
    let mut an_tokens = 0u32;
    let mut history_tokens = 0u32;

    let assembled_messages = output
        .messages
        .into_iter()
        .map(|m| {
            let tok = estimate_chat_message_tokens(&m.content);
            if m.source_tag.starts_with("world_info:") {
                wi_tokens = wi_tokens.saturating_add(tok);
            } else if m.source_tag == "persona" {
                persona_tokens = persona_tokens.saturating_add(tok);
            } else if m.source_tag == "author_note" {
                an_tokens = an_tokens.saturating_add(tok);
            } else if m.source_tag == "chat_history" {
                history_tokens = history_tokens.saturating_add(tok);
            } else if matches!(
                m.source_tag.as_str(),
                "char_system_prompt"
                    | "char_description"
                    | "char_personality"
                    | "scenario"
                    | "dialogue_examples"
                    | "post_history"
                    | "group_roster"
            ) {
                char_tokens = char_tokens.saturating_add(tok);
            } else {
                sys_tokens = sys_tokens.saturating_add(tok);
            }
            AssembledMessageDto {
                role: MessageRole::from(m.role).into(),
                source_tag: m.source_tag,
                content: m.content,
                estimated_tokens: tok,
            }
        })
        .collect();

    let world_info_activated = output
        .activated_world_info
        .into_iter()
        .map(|e| {
            let (reason, remaining_turns, step) = match e.activation_reason {
                ActivationReason::Constant => ("constant", None, None),
                ActivationReason::DirectMatch => ("direct_match", None, None),
                ActivationReason::RegexMatch => ("regex_match", None, None),
                ActivationReason::Recursive { step } => ("recursive", None, Some(step)),
                ActivationReason::Sticky { remaining_turns } => {
                    ("sticky", Some(remaining_turns), None)
                }
            };
            ActivatedWorldInfoDto {
                uid: e.uid,
                name: e.name,
                activation_reason: reason.to_owned(),
                remaining_turns,
                step,
                estimated_tokens: e.estimated_tokens,
            }
        })
        .collect();

    let world_info_suppressed_temporal = output
        .suppressed_temporal
        .into_iter()
        .map(|e| SuppressedTemporalDto {
            uid: e.uid,
            name: e.name,
            reason: match e.reason {
                TemporalSuppressionReason::Delay => "delay".to_owned(),
                TemporalSuppressionReason::Cooldown => "cooldown".to_owned(),
            },
            remaining_turns: e.remaining_turns,
        })
        .collect();

    Ok(PromptInspectionDto {
        assembled_messages,
        token_breakdown: PromptTokenBreakdownDto {
            system: sys_tokens,
            character: char_tokens,
            persona: persona_tokens,
            world_info: wi_tokens,
            author_note: an_tokens,
            history: history_tokens,
            reserved_response,
            max_context,
            total_prompt: output.estimated_prompt_tokens,
            trimmed_history_count: u32::try_from(output.trimmed_history_count).unwrap_or(u32::MAX),
        },
        world_info_activated,
        world_info_skipped_budget: output.skipped_budget_uids,
        world_info_suppressed_temporal,
        diagnostics: output.diagnostics.into_iter().map(Into::into).collect(),
        resolved_speaker_id,
        resolved_speaker_name,
        memory_core_count: Some(memory_core_count),
        memory_recalled_count: Some(memory_recalled_count),
        memory_warnings: (!memory_warnings.is_empty()).then_some(memory_warnings),
    })
}

// ============================================================================
// Chat Quick Actions: Hide Message, Continue, Impersonate (Single & Group)
// ============================================================================

pub(crate) fn set_message_hidden_in(
    state: &CoreState,
    chat_id: &str,
    msg_id: &str,
    hidden: bool,
    is_group: bool,
) -> Result<ChatMessageDto, DuskError> {
    let runtime = state.runtime()?;
    let messages = if is_group {
        let _meta = load_active_group_meta(runtime.as_ref(), chat_id)?;
        runtime.storage.load_group_chat_messages(chat_id)?
    } else {
        let _meta = load_active_chat_meta(runtime.as_ref(), chat_id)?;
        runtime.storage.load_chat_messages(chat_id)?
    };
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

    if target.is_hidden() != hidden {
        let (hlc, now) = runtime.next_hlc_and_now()?;
        target.set_hidden(hidden);
        target.rev = target.rev.saturating_add(1);
        target.hlc = hlc;
        target.updated_at = now;
        target.refresh_content_hash()?;

        if is_group {
            runtime
                .storage
                .append_group_chat_message(chat_id, &target)?;
        } else {
            runtime.storage.append_chat_message(chat_id, &target)?;
        }

        runtime.record_audit(AuditRecordInput {
            category: if is_group { "group_chat" } else { "chat" }.to_owned(),
            action: if hidden {
                "hide_message"
            } else {
                "unhide_message"
            }
            .to_owned(),
            target_id: Some(chat_id.to_owned()),
            summary: if hidden {
                "将一条消息设为隐藏（不参与对话上下文）".to_owned()
            } else {
                "恢复一条隐藏消息参与对话上下文".to_owned()
            },
            changed_fields: vec!["extra.hidden".to_owned()],
            outcome: "success".to_owned(),
            error_code: None,
        });
    }

    let eff_swipe = resolve_effective_swipe(&target, view_state.as_ref());
    Ok(chat_message_to_dto(&target, eff_swipe))
}

#[allow(clippy::too_many_arguments)]
fn append_continued_swipe(
    runtime: &CoreRuntime,
    chat_id: &str,
    target_msg_id: &str,
    content: String,
    reasoning: String,
    model_id: String,
    completion_tokens: Option<u32>,
) -> Result<u32, DuskError> {
    let mut latest_meta = load_active_chat_meta(runtime, chat_id)?;
    let latest_messages = runtime.storage.load_chat_messages(chat_id)?;
    let view_state = runtime.storage.get_chat_view_state(chat_id)?;
    let prev_leaf = resolve_effective_leaf(&latest_meta, &latest_messages, view_state.as_ref());

    let mut target = latest_messages
        .iter()
        .find(|m| m.id == target_msg_id && !m.deleted)
        .cloned()
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("target message '{target_msg_id}' not found in chat '{chat_id}'"),
                false,
            )
        })?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let preview = preview_for_assistant_output(&content, &reasoning);
    let swipe = MessageSwipe {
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
    };

    target.swipes.push(swipe);
    let new_swipe_idx = u32::try_from(target.swipes.len().saturating_sub(1)).unwrap_or(0);
    target.active_swipe = new_swipe_idx;
    target.rev = target.rev.saturating_add(1);
    target.hlc = hlc;
    target.updated_at = now;
    target.refresh_content_hash()?;

    runtime.storage.append_chat_message(chat_id, &target)?;
    runtime
        .storage
        .set_active_swipe(chat_id, target_msg_id, new_swipe_idx)?;

    // Never roll back `active_leaf_msg_id` when continuing a historical message; only refresh
    // `last_message_preview` when continuing the current active leaf.
    if prev_leaf.as_deref() == Some(target_msg_id) {
        let active_count =
            u64::try_from(latest_messages.iter().filter(|m| !m.deleted).count()).unwrap_or(0);
        latest_meta.data.message_count = active_count;
        latest_meta.data.last_message_preview = preview;
        runtime.storage.save_chat_meta(&latest_meta)?;
    }
    Ok(new_swipe_idx)
}

#[allow(clippy::too_many_arguments)]
fn append_group_continued_swipe(
    runtime: &CoreRuntime,
    group_id: &str,
    target_msg_id: &str,
    content: String,
    reasoning: String,
    model_id: String,
    completion_tokens: Option<u32>,
) -> Result<u32, DuskError> {
    let mut latest_meta = load_active_group_meta(runtime, group_id)?;
    let latest_messages = runtime.storage.load_group_chat_messages(group_id)?;
    let view_state = runtime.storage.get_chat_view_state(group_id)?;
    let prev_leaf =
        resolve_effective_group_leaf(&latest_meta, &latest_messages, view_state.as_ref());

    let mut target = latest_messages
        .iter()
        .find(|m| m.id == target_msg_id && !m.deleted)
        .cloned()
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.chat.message_not_found",
                format!("target message '{target_msg_id}' not found in group '{group_id}'"),
                false,
            )
        })?;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    let preview = preview_for_assistant_output(&content, &reasoning);
    let swipe = MessageSwipe {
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
    };

    target.swipes.push(swipe);
    let new_swipe_idx = u32::try_from(target.swipes.len().saturating_sub(1)).unwrap_or(0);
    target.active_swipe = new_swipe_idx;
    target.rev = target.rev.saturating_add(1);
    target.hlc = hlc;
    target.updated_at = now;
    target.refresh_content_hash()?;

    runtime
        .storage
        .append_group_chat_message(group_id, &target)?;
    runtime
        .storage
        .set_active_swipe(group_id, target_msg_id, new_swipe_idx)?;

    // Never roll back `active_leaf_msg_id` when continuing a historical group message; only
    // refresh `last_message_preview` when continuing the current active leaf.
    if prev_leaf.as_deref() == Some(target_msg_id) {
        let active_count =
            u64::try_from(latest_messages.iter().filter(|m| !m.deleted).count()).unwrap_or(0);
        latest_meta.data.message_count = active_count;
        latest_meta.data.last_message_preview = preview;
        runtime.storage.save_group_chat_meta(&latest_meta)?;
    }
    Ok(new_swipe_idx)
}

fn merge_optional_reasoning(existing: Option<&str>, added: &str) -> String {
    let base = existing.unwrap_or("").trim();
    let delta = added.trim();
    match (base.is_empty(), delta.is_empty()) {
        (true, true) => String::new(),
        (false, true) => base.to_owned(),
        (true, false) => delta.to_owned(),
        (false, false) => format!("{base}\n\n{delta}"),
    }
}

pub(crate) async fn run_continue_message_in<F>(
    state: &CoreState,
    mut req: ContinueMessageRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let chat_id = req.chat_id.clone();
    let mut error_emitted = false;

    let res =
        run_continue_message_inner(state, req, secret_key, &mut emit, &mut error_emitted).await;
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

async fn run_continue_message_inner<F>(
    state: &CoreState,
    req: ContinueMessageRequestDto,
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
    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;
    let explicit_target = req
        .target_msg_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (
        target_msg,
        base_content,
        base_reasoning,
        speaker_id,
        speaker_name,
        character_id_for_usage,
        preset,
        mut prompt_out,
        memory_warnings,
    ) = if req.is_group {
        let meta = load_active_group_meta(&runtime, &req.chat_id)?;
        let all_messages = runtime.storage.load_group_chat_messages(&req.chat_id)?;
        let target_id = match explicit_target {
            Some(id) => id.to_owned(),
            None => resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref())
                .ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::NotFound,
                        "error.chat.message_not_found",
                        "group chat has no active message to continue",
                        false,
                    )
                })?,
        };
        let target = all_messages
            .iter()
            .find(|m| m.id == target_id && !m.deleted)
            .cloned()
            .ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.chat.message_not_found",
                    format!("message '{target_id}' not found in group chat"),
                    false,
                )
            })?;
        if target.role != MessageRole::Assistant {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.continue_requires_assistant",
                "only assistant messages can be continued",
                false,
            ));
        }
        if target.is_hidden() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.continue_hidden_message",
                "hidden messages cannot be continued; unhide first",
                false,
            ));
        }
        let max_swipe_idx = target.swipes.len().saturating_sub(1);
        let eff_idx = match req.base_swipe_index {
            Some(explicit) => usize::try_from(explicit)
                .unwrap_or(max_swipe_idx)
                .min(max_swipe_idx),
            None => resolve_effective_swipe(&target, view_state.as_ref()) as usize,
        };
        let base_swipe = target.swipes.get(eff_idx).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.empty_swipes",
                "target assistant message has no swipe to continue",
                false,
            )
        })?;
        let base_content = base_swipe.content.clone();
        let base_reasoning = base_swipe.reasoning.clone();
        let mut effective_view_state = view_state.clone().unwrap_or_default();
        effective_view_state
            .active_swipes
            .insert(target.id.clone(), u32::try_from(eff_idx).unwrap_or(0));

        let (member_chars, _) = load_group_members_map(&runtime, &meta.data.members);
        let active_speaker_id = target
            .speaker_id
            .clone()
            .filter(|id| member_chars.contains_key(id))
            .or_else(|| {
                meta.data
                    .members
                    .iter()
                    .find(|m| m.enabled && member_chars.contains_key(&m.character_id))
                    .map(|m| m.character_id.clone())
            })
            .ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.entity.not_found",
                    "no valid character found for group message continuation",
                    false,
                )
            })?;
        let active_char = member_chars
            .get(&active_speaker_id)
            .cloned()
            .ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.entity.not_found",
                    format!("group member character '{active_speaker_id}' not found"),
                    false,
                )
            })?;
        let speaker_name = if !target.speaker_name.trim().is_empty() {
            target.speaker_name.clone()
        } else {
            active_char.name.clone()
        };
        let persona = meta
            .data
            .persona_id
            .as_deref()
            .and_then(|id| load_active_persona(&runtime, id).ok())
            .map(|p| p.data);
        let mut preset = load_preset_data_or_default(&runtime, meta.data.preset_id.as_deref());
        let auto_ctx = preset
            .context
            .as_ref()
            .map(|c| c.auto_context_from_catalog)
            .unwrap_or(true);
        if auto_ctx {
            if let Ok(overrides) = load_user_catalog_overrides(runtime.storage.local_root()) {
                let catalog = merged_model_catalog(&overrides);
                if let Some(matched) = match_model_profile(&catalog, &req.model_id, &req.base_url) {
                    if matched.context_window > 0 {
                        let capped = preset.max_context_tokens.min(matched.context_window);
                        if capped > preset.max_response_tokens {
                            preset.max_context_tokens = capped;
                        }
                    }
                }
            }
        }
        let mut wi_ids = active_char.bound_world_info_ids.clone();
        wi_ids.extend(meta.data.extra_world_info_ids.clone());
        let world_infos = load_world_infos_for_ids(&runtime, &wi_ids);
        let (_, branch_msgs) = resolve_active_branch_messages_for_leaf(
            &all_messages,
            Some(&effective_view_state),
            Some(target.id.clone()),
        );
        let include_reasoning = preset
            .context
            .as_ref()
            .is_some_and(|c| c.include_reasoning_in_history);
        let group_mounts = meta.data.memory_mounts_override.as_deref().unwrap_or(&[]);
        let group_texts: Vec<String> = branch_msgs
            .iter()
            .filter(|m| !m.deleted && !m.is_hidden())
            .filter_map(|m| m.active_swipe_ref().map(|s| s.content.clone()))
            .collect();
        let (memory_context, memory_warnings, _, _) =
            recall_memory_for_texts(runtime.as_ref(), group_mounts, &group_texts).await;
        let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
        let out = build_group_swap_prompt(&GroupSwapPromptInput {
            preset: preset.clone(),
            group_title: meta.data.title.clone(),
            generation_mode: meta.data.generation_mode,
            members: meta.data.members.clone(),
            member_characters: member_chars,
            active_character_id: active_speaker_id.clone(),
            persona,
            world_infos,
            author_note: Some(meta.data.author_note.clone()),
            summary: Some(meta.data.summary.clone()),
            memory_context,
            history: branch_msgs,
            world_info_config: WorldInfoScanConfig::default(),
            now,
            utc_offset_seconds: utc_offset,
            rng_seed: None,
            include_reasoning,
        })?;
        (
            target,
            base_content,
            base_reasoning,
            Some(active_speaker_id.clone()),
            speaker_name,
            active_speaker_id,
            preset,
            out,
            memory_warnings,
        )
    } else {
        let meta = load_active_chat_meta(&runtime, &req.chat_id)?;
        let messages = runtime.storage.load_chat_messages(&req.chat_id)?;
        let target_id = match explicit_target {
            Some(id) => id.to_owned(),
            None => {
                resolve_effective_leaf(&meta, &messages, view_state.as_ref()).ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::NotFound,
                        "error.chat.message_not_found",
                        "chat has no active message to continue",
                        false,
                    )
                })?
            }
        };
        let target = messages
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
        if target.role != MessageRole::Assistant {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.continue_requires_assistant",
                "only assistant messages can be continued",
                false,
            ));
        }
        if target.is_hidden() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.continue_hidden_message",
                "hidden messages cannot be continued; unhide first",
                false,
            ));
        }
        let max_swipe_idx = target.swipes.len().saturating_sub(1);
        let eff_idx = match req.base_swipe_index {
            Some(explicit) => usize::try_from(explicit)
                .unwrap_or(max_swipe_idx)
                .min(max_swipe_idx),
            None => resolve_effective_swipe(&target, view_state.as_ref()) as usize,
        };
        let base_swipe = target.swipes.get(eff_idx).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.chat.empty_swipes",
                "target assistant message has no swipe to continue",
                false,
            )
        })?;
        let base_content = base_swipe.content.clone();
        let base_reasoning = base_swipe.reasoning.clone();
        let mut effective_view_state = view_state.clone().unwrap_or_default();
        effective_view_state
            .active_swipes
            .insert(target.id.clone(), u32::try_from(eff_idx).unwrap_or(0));

        let prepared = prepare_prompt_context(
            &runtime,
            &meta,
            &messages,
            Some(&effective_view_state),
            Some(&target.id),
            utc_offset,
            &req.model_id,
            &req.base_url,
        )
        .await?;
        let char_id = prepared.character.meta.id.clone();
        let speaker_name = prepared.character.data.name.clone();
        (
            target,
            base_content,
            base_reasoning,
            Some(char_id.clone()),
            speaker_name,
            char_id,
            prepared.preset,
            prepared.output,
            prepared.memory_warnings,
        )
    };

    apply_continue_prompt(&mut prompt_out.messages, &speaker_name);

    let (job_id, cancel_token, _job_guard) = state.register_job()?;
    let assistant_msg_id = target_msg.id.clone();
    let user_parent_id = target_msg.parent_id.clone();
    let predicted_swipe_index = u32::try_from(target_msg.swipes.len()).unwrap_or(u32::MAX);
    let trimmed_model = req.model_id.trim().to_owned();

    let started = ChatStreamEventDto::started(
        job_id.clone(),
        req.chat_id.clone(),
        user_parent_id.clone(),
        assistant_msg_id.clone(),
        predicted_swipe_index,
        prompt_out.estimated_prompt_tokens,
        prompt_out.activated_world_info_uids,
        u32::try_from(prompt_out.trimmed_history_count).unwrap_or(u32::MAX),
    )
    .with_speaker(speaker_id.clone(), Some(speaker_name.clone()))
    .with_memory_warnings(memory_warnings);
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
        preset.reasoning.as_ref(),
        effective_override.as_ref(),
        req.provider.into(),
        &req.base_url,
        &trimmed_model,
        catalog_match,
    );
    let provider_profile_id = req.provider_profile_id.unwrap_or_default();
    let base_url_for_usage = req.base_url.clone();
    let provider_label = format!("{:?}", req.provider);
    let estimated_prompt = prompt_out.estimated_prompt_tokens;

    let llm_req = LlmRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: trimmed_model.clone(),
        messages: prompt_out.messages,
        sampling: preset.sampling,
        max_response_tokens: preset.max_response_tokens,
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

    let merged_content = merge_continued_text(&base_content, &content_buf);
    let merged_reasoning = merge_optional_reasoning(base_reasoning.as_deref(), &reasoning_buf);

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
                    character_id: character_id_for_usage,
                    message_id: assistant_msg_id.clone(),
                    swipe_id: predicted_swipe_index.to_string(),
                    kind: "continue".to_owned(),
                    provider: provider_label,
                    provider_profile_id,
                    base_url: base_url_for_usage,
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
            let persist_res = if req.is_group {
                append_group_continued_swipe(
                    &runtime,
                    &req.chat_id,
                    &assistant_msg_id,
                    merged_content,
                    merged_reasoning,
                    trimmed_model.clone(),
                    completion_tokens,
                )
            } else {
                append_continued_swipe(
                    &runtime,
                    &req.chat_id,
                    &assistant_msg_id,
                    merged_content,
                    merged_reasoning,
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
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "continue_message".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "续写回复完成（模型：{trimmed_model}，保存为候选 #{}）",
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
            )
            .with_speaker(speaker_id, Some(speaker_name));
            done_ev.budget_alert_level = budget_alert;
            let _ = emit(done_ev);
            Ok(())
        }
        Err(err) => {
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty() || !reasoning_buf.is_empty())
            {
                let latency_ms = started_at.elapsed().as_millis() as u64;
                let est_out =
                    estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
                let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
                let _ = record_usage(
                    runtime.storage.local_root(),
                    UsageRecordInput {
                        chat_id: req.chat_id.clone(),
                        character_id: character_id_for_usage,
                        message_id: assistant_msg_id.clone(),
                        swipe_id: predicted_swipe_index.to_string(),
                        kind: "continue".to_owned(),
                        provider: provider_label,
                        provider_profile_id,
                        base_url: base_url_for_usage,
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
                if req.is_group {
                    let _ = append_group_continued_swipe(
                        &runtime,
                        &req.chat_id,
                        &assistant_msg_id,
                        merged_content,
                        merged_reasoning,
                        trimmed_model.clone(),
                        completion_tokens,
                    );
                } else {
                    let _ = append_continued_swipe(
                        &runtime,
                        &req.chat_id,
                        &assistant_msg_id,
                        merged_content,
                        merged_reasoning,
                        trimmed_model.clone(),
                        completion_tokens,
                    );
                }
            }
            runtime.record_audit(AuditRecordInput {
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "continue_message".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "{}（模型：{trimmed_model}）",
                    if err.code == DuskErrorCode::Cancelled {
                        "用户中止续写"
                    } else {
                        "续写回复失败"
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

pub(crate) async fn run_impersonate_in<F>(
    state: &CoreState,
    mut req: ImpersonateRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let chat_id = req.chat_id.clone();
    let mut error_emitted = false;

    let res = run_impersonate_inner(state, req, secret_key, &mut emit, &mut error_emitted).await;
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

async fn run_impersonate_inner<F>(
    state: &CoreState,
    req: ImpersonateRequestDto,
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
    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;

    let (character_id_for_usage, user_name, persona_desc, preset, mut prompt_out, memory_warnings) =
        if req.is_group {
            let meta = load_active_group_meta(&runtime, &req.chat_id)?;
            let all_messages = runtime.storage.load_group_chat_messages(&req.chat_id)?;
            let eff_leaf = resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref());
            let (_, branch_msgs) = resolve_active_branch_messages_for_leaf(
                &all_messages,
                view_state.as_ref(),
                eff_leaf,
            );
            let (member_chars, _) = load_group_members_map(&runtime, &meta.data.members);
            let anchor_char_id = branch_msgs
                .iter()
                .rev()
                .find(|m| !m.deleted && !m.is_hidden() && m.role == MessageRole::Assistant)
                .and_then(|m| m.speaker_id.as_deref())
                .filter(|id| member_chars.contains_key(*id))
                .map(ToOwned::to_owned)
                .or_else(|| {
                    meta.data
                        .members
                        .iter()
                        .find(|m| m.enabled && member_chars.contains_key(&m.character_id))
                        .map(|m| m.character_id.clone())
                })
                .ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.group.no_eligible_member",
                        "no enabled group member available for impersonation",
                        false,
                    )
                })?;
            let anchor_char = member_chars.get(&anchor_char_id).cloned().ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.entity.not_found",
                    format!("group member character '{anchor_char_id}' not found"),
                    false,
                )
            })?;
            let persona = match meta.data.persona_id.as_deref() {
                Some(pid) => load_active_persona(&runtime, pid).ok(),
                None => find_default_persona(&runtime)?,
            };
            let user_name = resolve_user_display_name(persona.as_ref()).to_owned();
            let persona_desc = persona
                .as_ref()
                .map(|p| p.data.description.clone())
                .unwrap_or_default();
            let mut preset = load_preset_data_or_default(&runtime, meta.data.preset_id.as_deref());
            let auto_ctx = preset
                .context
                .as_ref()
                .map(|c| c.auto_context_from_catalog)
                .unwrap_or(true);
            if auto_ctx {
                if let Ok(overrides) = load_user_catalog_overrides(runtime.storage.local_root()) {
                    let catalog = merged_model_catalog(&overrides);
                    if let Some(matched) =
                        match_model_profile(&catalog, &req.model_id, &req.base_url)
                    {
                        if matched.context_window > 0 {
                            let capped = preset.max_context_tokens.min(matched.context_window);
                            if capped > preset.max_response_tokens {
                                preset.max_context_tokens = capped;
                            }
                        }
                    }
                }
            }
            let mut wi_ids = anchor_char.bound_world_info_ids.clone();
            wi_ids.extend(meta.data.extra_world_info_ids.clone());
            let world_infos = load_world_infos_for_ids(&runtime, &wi_ids);
            let include_reasoning = preset
                .context
                .as_ref()
                .is_some_and(|c| c.include_reasoning_in_history);
            let group_mounts = meta.data.memory_mounts_override.as_deref().unwrap_or(&[]);
            let group_texts: Vec<String> = branch_msgs
                .iter()
                .filter(|m| !m.deleted && !m.is_hidden())
                .filter_map(|m| m.active_swipe_ref().map(|s| s.content.clone()))
                .collect();
            let (memory_context, memory_warnings, _, _) =
                recall_memory_for_texts(runtime.as_ref(), group_mounts, &group_texts).await;
            let now = rfc3339_ms::truncate_to_millis(crate::domain::Timestamp::now());
            let out = build_group_swap_prompt(&GroupSwapPromptInput {
                preset: preset.clone(),
                group_title: meta.data.title.clone(),
                generation_mode: meta.data.generation_mode,
                members: meta.data.members.clone(),
                member_characters: member_chars,
                active_character_id: anchor_char_id.clone(),
                persona: persona.map(|p| p.data),
                world_infos,
                author_note: Some(meta.data.author_note.clone()),
                summary: Some(meta.data.summary.clone()),
                memory_context,
                history: branch_msgs,
                world_info_config: WorldInfoScanConfig::default(),
                now,
                utc_offset_seconds: utc_offset,
                rng_seed: None,
                include_reasoning,
            })?;
            (
                anchor_char_id,
                user_name,
                persona_desc,
                preset,
                out,
                memory_warnings,
            )
        } else {
            let meta = load_active_chat_meta(&runtime, &req.chat_id)?;
            let messages = runtime.storage.load_chat_messages(&req.chat_id)?;
            let eff_leaf = resolve_effective_leaf(&meta, &messages, view_state.as_ref());
            let persona = match meta.data.persona_id.as_deref() {
                Some(pid) => load_active_persona(&runtime, pid).ok(),
                None => find_default_persona(&runtime)?,
            };
            let user_name = resolve_user_display_name(persona.as_ref()).to_owned();
            let persona_desc = persona
                .as_ref()
                .map(|p| p.data.description.clone())
                .unwrap_or_default();
            let prepared = prepare_prompt_context(
                &runtime,
                &meta,
                &messages,
                view_state.as_ref(),
                eff_leaf.as_deref(),
                utc_offset,
                &req.model_id,
                &req.base_url,
            )
            .await?;
            (
                prepared.character.meta.id,
                user_name,
                persona_desc,
                prepared.preset,
                prepared.output,
                prepared.memory_warnings,
            )
        };

    apply_impersonate_prompt(
        &mut prompt_out.messages,
        &user_name,
        &persona_desc,
        req.draft_hint.as_deref(),
    );

    let (job_id, cancel_token, _job_guard) = state.register_job()?;
    let draft_id = new_uuid_v7();
    let trimmed_model = req.model_id.trim().to_owned();

    let started = ChatStreamEventDto::started(
        job_id.clone(),
        req.chat_id.clone(),
        None,
        draft_id.clone(),
        0,
        prompt_out.estimated_prompt_tokens,
        prompt_out.activated_world_info_uids,
        u32::try_from(prompt_out.trimmed_history_count).unwrap_or(u32::MAX),
    )
    .with_speaker(None, Some(user_name))
    .with_memory_warnings(memory_warnings);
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
        preset.reasoning.as_ref(),
        effective_override.as_ref(),
        req.provider.into(),
        &req.base_url,
        &trimmed_model,
        catalog_match,
    );
    let provider_profile_id = req.provider_profile_id.unwrap_or_default();
    let base_url_for_usage = req.base_url.clone();
    let provider_label = format!("{:?}", req.provider);
    let estimated_prompt = prompt_out.estimated_prompt_tokens;

    let llm_req = LlmRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: trimmed_model.clone(),
        messages: prompt_out.messages,
        sampling: preset.sampling,
        max_response_tokens: preset.max_response_tokens,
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
                    draft_id.clone(),
                    0,
                    r,
                ))
            }
            LlmStreamChunk::ContentDelta(c) => {
                content_buf.push_str(&c);
                emit(ChatStreamEventDto::content_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    draft_id.clone(),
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
                    draft_id.clone(),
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
                    character_id: character_id_for_usage,
                    message_id: draft_id.clone(),
                    swipe_id: "0".to_owned(),
                    kind: "impersonate".to_owned(),
                    provider: provider_label,
                    provider_profile_id,
                    base_url: base_url_for_usage,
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
            runtime.record_audit(AuditRecordInput {
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "impersonate".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!("代写草稿完成（模型：{trimmed_model}）"),
                changed_fields: vec!["impersonate".to_owned()],
                outcome: "success".to_owned(),
                error_code: None,
            });
            let mut done_ev = ChatStreamEventDto::done(job_id, req.chat_id, None, draft_id, 0);
            done_ev.budget_alert_level = budget_alert;
            let _ = emit(done_ev);
            Ok(())
        }
        Err(err) => {
            if err.code == DuskErrorCode::Cancelled
                && (!content_buf.is_empty() || !reasoning_buf.is_empty())
            {
                let latency_ms = started_at.elapsed().as_millis() as u64;
                let est_out =
                    estimate_tokens(&content_buf).saturating_add(estimate_tokens(&reasoning_buf));
                let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
                let _ = record_usage(
                    runtime.storage.local_root(),
                    UsageRecordInput {
                        chat_id: req.chat_id.clone(),
                        character_id: character_id_for_usage,
                        message_id: draft_id.clone(),
                        swipe_id: "0".to_owned(),
                        kind: "impersonate".to_owned(),
                        provider: provider_label,
                        provider_profile_id,
                        base_url: base_url_for_usage,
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
            runtime.record_audit(AuditRecordInput {
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "impersonate".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "{}（模型：{trimmed_model}）",
                    if err.code == DuskErrorCode::Cancelled {
                        "用户中止代写"
                    } else {
                        "代写草稿失败"
                    }
                ),
                changed_fields: vec!["impersonate".to_owned()],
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
                Some(draft_id),
                err.clone(),
            ));
            Err(err)
        }
    }
}

// ============================================================================
// Short-Term Memory: Per-Chat Rolling Story Summary (Single & Group)
// ============================================================================

pub(crate) fn update_chat_summary_in(
    state: &CoreState,
    chat_id: &str,
    is_group: bool,
    summary_dto: ChatStorySummaryDto,
) -> Result<ChatStorySummaryDto, DuskError> {
    let runtime = state.runtime()?;
    let next_summary: ChatSummary = summary_dto.into();
    let enabled = next_summary.enabled;
    let inject_depth = next_summary.inject_depth;
    let auto_turns = next_summary.auto_every_n_turns;

    let (hlc, now) = runtime.next_hlc_and_now()?;
    if is_group {
        let mut meta = load_active_group_meta(&runtime, chat_id)?;
        meta.data.summary = next_summary.clone();
        let hash = meta.compute_content_hash()?;
        meta.meta.bump_revision(hlc, now, hash);
        runtime.storage.save_group_chat_meta(&meta)?;
    } else {
        let mut meta = load_active_chat_meta(&runtime, chat_id)?;
        meta.data.summary = next_summary.clone();
        let hash = meta.compute_content_hash()?;
        meta.meta.bump_revision(hlc, now, hash);
        runtime.storage.save_chat_meta(&meta)?;
    }

    // Sanitized audit log: never logs summary text content.
    runtime.record_audit(AuditRecordInput {
        category: if is_group { "group_chat" } else { "chat" }.to_owned(),
        action: "update_summary".to_owned(),
        target_id: Some(chat_id.to_owned()),
        summary: format!(
            "更新剧情摘要配置（{}，注入深度 {}，自动轮次 {}）",
            if enabled { "已启用" } else { "已关闭" },
            inject_depth,
            auto_turns
        ),
        changed_fields: vec!["summary".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    });

    Ok(next_summary.into())
}

pub(crate) async fn run_summarize_chat_in<F>(
    state: &CoreState,
    mut req: SummarizeChatRequestDto,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(ChatStreamEventDto) -> bool,
{
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let chat_id = req.chat_id.clone();
    let mut error_emitted = false;

    let res = run_summarize_chat_inner(state, req, secret_key, &mut emit, &mut error_emitted).await;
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

async fn run_summarize_chat_inner<F>(
    state: &CoreState,
    req: SummarizeChatRequestDto,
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
    let view_state = runtime.storage.get_chat_view_state(&req.chat_id)?;

    let (chat_title, character_id_for_usage, current_summary, branch_msgs) = if req.is_group {
        let meta = load_active_group_meta(&runtime, &req.chat_id)?;
        let all_messages = runtime.storage.load_group_chat_messages(&req.chat_id)?;
        let eff_leaf = resolve_effective_group_leaf(&meta, &all_messages, view_state.as_ref());
        let (_, branch_msgs) =
            resolve_active_branch_messages_for_leaf(&all_messages, view_state.as_ref(), eff_leaf);
        let char_id = meta
            .data
            .members
            .first()
            .map(|m| m.character_id.clone())
            .unwrap_or_default();
        (meta.data.title, char_id, meta.data.summary, branch_msgs)
    } else {
        let meta = load_active_chat_meta(&runtime, &req.chat_id)?;
        let all_messages = runtime.storage.load_chat_messages(&req.chat_id)?;
        let eff_leaf = resolve_effective_leaf(&meta, &all_messages, view_state.as_ref());
        let (_, branch_msgs) =
            resolve_active_branch_messages_for_leaf(&all_messages, view_state.as_ref(), eff_leaf);
        (
            meta.data.title,
            meta.data.character_id,
            meta.data.summary,
            branch_msgs,
        )
    };

    // Determine incremental slice vs full branch slice (skipping deleted & hidden messages).
    let anchor_pos = if req.incremental && !current_summary.content.trim().is_empty() {
        current_summary
            .covered_until_msg_id
            .as_deref()
            .and_then(|aid| branch_msgs.iter().position(|m| m.id == aid))
    } else {
        None
    };

    let (existing_summary, slice_msgs): (Option<&str>, &[ChatMessage]) = match anchor_pos {
        Some(pos) => (
            Some(current_summary.content.as_str()),
            &branch_msgs[pos + 1..],
        ),
        None => (None, &branch_msgs[..]),
    };

    let visible_all_newest_id = branch_msgs
        .iter()
        .rev()
        .find(|m| !m.deleted && !m.is_hidden())
        .map(|m| m.id.clone());

    let Some(newest_visible_msg_id) = visible_all_newest_id else {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.summary_empty_history",
            "chat has no visible messages to summarize",
            false,
        ));
    };

    let mut turns: Vec<(String, String)> = Vec::new();
    for msg in slice_msgs {
        if msg.deleted || msg.is_hidden() {
            continue;
        }
        if let Some(swipe) = msg.active_swipe_ref() {
            if !swipe.content.trim().is_empty() {
                let speaker = if !msg.speaker_name.trim().is_empty() {
                    msg.speaker_name.clone()
                } else {
                    match msg.role {
                        MessageRole::User => "用户".to_owned(),
                        MessageRole::Assistant => "角色".to_owned(),
                        MessageRole::System => "系统".to_owned(),
                    }
                };
                turns.push((speaker, swipe.content.clone()));
            }
        }
    }

    let (job_id, cancel_token, _job_guard) = state.register_job()?;
    let summary_job_msg_id = new_uuid_v7();
    let trimmed_model = req.model_id.trim().to_owned();

    // Incremental fast-path: if anchor already covers the latest visible message, ensure
    // `enabled = true` is persisted (matching UI expectations) and emit existing summary
    // directly without spending tokens.
    if turns.is_empty() {
        if let Some(existing) = existing_summary {
            if !current_summary.enabled {
                let (hlc, now) = runtime.next_hlc_and_now()?;
                let persist_res: Result<(), DuskError> = if req.is_group {
                    load_active_group_meta(&runtime, &req.chat_id).and_then(|mut latest_meta| {
                        latest_meta.data.summary.enabled = true;
                        let hash = latest_meta.compute_content_hash()?;
                        latest_meta.meta.bump_revision(hlc, now, hash);
                        runtime.storage.save_group_chat_meta(&latest_meta)
                    })
                } else {
                    load_active_chat_meta(&runtime, &req.chat_id).and_then(|mut latest_meta| {
                        latest_meta.data.summary.enabled = true;
                        let hash = latest_meta.compute_content_hash()?;
                        latest_meta.meta.bump_revision(hlc, now, hash);
                        runtime.storage.save_chat_meta(&latest_meta)
                    })
                };
                if let Err(err) = persist_res {
                    *error_emitted = true;
                    let _ = emit(ChatStreamEventDto::error(
                        job_id,
                        req.chat_id,
                        Some(summary_job_msg_id),
                        err.clone(),
                    ));
                    return Err(err);
                }
            }
            let started = ChatStreamEventDto::started(
                job_id.clone(),
                req.chat_id.clone(),
                None,
                summary_job_msg_id.clone(),
                0,
                0,
                Vec::new(),
                0,
            );
            let _ = emit(started);
            let _ = emit(ChatStreamEventDto::content_delta(
                job_id.clone(),
                req.chat_id.clone(),
                summary_job_msg_id.clone(),
                0,
                existing.to_owned(),
            ));
            let _ = emit(ChatStreamEventDto::done(
                job_id,
                req.chat_id,
                None,
                summary_job_msg_id,
                0,
            ));
            return Ok(());
        }
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.chat.summary_empty_history",
            "no visible non-empty messages available to summarize",
            false,
        ));
    }

    let summary_messages = build_summary_prompt(&chat_title, existing_summary, &turns);
    let estimated_prompt: u32 = summary_messages
        .iter()
        .map(|m| estimate_chat_message_tokens(&m.content))
        .fold(0u32, u32::saturating_add);

    let started = ChatStreamEventDto::started(
        job_id.clone(),
        req.chat_id.clone(),
        None,
        summary_job_msg_id.clone(),
        0,
        estimated_prompt,
        Vec::new(),
        0,
    );
    if !emit(started) {
        cancel_token.cancel();
        return Err(crate::llm::cancelled_error());
    }

    let started_at = std::time::Instant::now();
    let catalog_overrides =
        load_user_catalog_overrides(runtime.storage.local_root()).unwrap_or_default();
    let catalog = merged_model_catalog(&catalog_overrides);
    let provider_profile_id = req.provider_profile_id.unwrap_or_default();
    let base_url_for_usage = req.base_url.clone();
    let provider_label = format!("{:?}", req.provider);

    let llm_req = LlmRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: trimmed_model.clone(),
        messages: summary_messages,
        sampling: SamplingParams {
            temperature: Some(0.3),
            ..SamplingParams::default()
        },
        max_response_tokens: 1024,
        reasoning: None,
    };

    let (chunk_tx, mut chunk_rx) = mpsc::channel::<LlmStreamChunk>(64);
    let cancel_for_llm = cancel_token.clone();
    let llm_handle =
        tokio::spawn(async move { stream_llm(llm_req, cancel_for_llm, chunk_tx).await });

    let mut content_buf = String::new();
    let mut prompt_tokens_seen: Option<u32> = None;
    let mut completion_tokens: Option<u32> = None;
    let mut cached_tokens_seen: Option<u32> = None;
    let mut reasoning_tokens_seen: Option<u32> = None;
    let mut sink_disconnected = false;

    while let Some(chunk) = chunk_rx.recv().await {
        let keep_going = match chunk {
            LlmStreamChunk::ReasoningDelta(_) => true,
            LlmStreamChunk::ContentDelta(c) => {
                content_buf.push_str(&c);
                emit(ChatStreamEventDto::content_delta(
                    job_id.clone(),
                    req.chat_id.clone(),
                    summary_job_msg_id.clone(),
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
                    summary_job_msg_id.clone(),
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
            format!("LLM summary task failed unexpectedly: {join_err}"),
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
            let trimmed_summary = content_buf.trim().to_owned();
            if trimmed_summary.is_empty() {
                let err = DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.chat.summary_empty_output",
                    "model returned an empty story summary",
                    true,
                );
                *error_emitted = true;
                let _ = emit(ChatStreamEventDto::error(
                    job_id,
                    req.chat_id,
                    Some(summary_job_msg_id),
                    err.clone(),
                ));
                return Err(err);
            }

            let latency_ms = started_at.elapsed().as_millis() as u64;
            let est_out = estimate_tokens(&trimmed_summary);
            let is_estimated = prompt_tokens_seen.is_none() && completion_tokens.is_none();
            let _ = record_usage(
                runtime.storage.local_root(),
                UsageRecordInput {
                    chat_id: req.chat_id.clone(),
                    character_id: character_id_for_usage,
                    message_id: summary_job_msg_id.clone(),
                    swipe_id: "0".to_owned(),
                    kind: "summary".to_owned(),
                    provider: provider_label,
                    provider_profile_id,
                    base_url: base_url_for_usage,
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

            // Reload latest metadata before persisting summary so concurrent edits are never lost.
            let (hlc, now) = runtime.next_hlc_and_now()?;
            let persist_res: Result<(), DuskError> = if req.is_group {
                load_active_group_meta(&runtime, &req.chat_id).and_then(|mut latest_meta| {
                    latest_meta.data.summary.enabled = true;
                    latest_meta.data.summary.content = trimmed_summary;
                    latest_meta.data.summary.covered_until_msg_id = Some(newest_visible_msg_id);
                    let hash = latest_meta.compute_content_hash()?;
                    latest_meta.meta.bump_revision(hlc, now, hash);
                    runtime.storage.save_group_chat_meta(&latest_meta)
                })
            } else {
                load_active_chat_meta(&runtime, &req.chat_id).and_then(|mut latest_meta| {
                    latest_meta.data.summary.enabled = true;
                    latest_meta.data.summary.content = trimmed_summary;
                    latest_meta.data.summary.covered_until_msg_id = Some(newest_visible_msg_id);
                    let hash = latest_meta.compute_content_hash()?;
                    latest_meta.meta.bump_revision(hlc, now, hash);
                    runtime.storage.save_chat_meta(&latest_meta)
                })
            };

            if let Err(err) = persist_res {
                *error_emitted = true;
                let _ = emit(ChatStreamEventDto::error(
                    job_id,
                    req.chat_id,
                    Some(summary_job_msg_id),
                    err.clone(),
                ));
                return Err(err);
            }

            runtime.record_audit(AuditRecordInput {
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "summarize_chat".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "完成{}剧情摘要更新（模型：{trimmed_model}）",
                    if existing_summary.is_some() {
                        "增量"
                    } else {
                        "全量"
                    }
                ),
                changed_fields: vec!["summary".to_owned()],
                outcome: "success".to_owned(),
                error_code: None,
            });
            let mut done_ev =
                ChatStreamEventDto::done(job_id, req.chat_id, None, summary_job_msg_id, 0);
            done_ev.budget_alert_level = budget_alert;
            let _ = emit(done_ev);
            Ok(())
        }
        Err(err) => {
            runtime.record_audit(AuditRecordInput {
                category: if req.is_group { "group_chat" } else { "chat" }.to_owned(),
                action: "summarize_chat".to_owned(),
                target_id: Some(req.chat_id.clone()),
                summary: format!(
                    "{}（模型：{trimmed_model}）",
                    if err.code == DuskErrorCode::Cancelled {
                        "用户中止剧情摘要生成"
                    } else {
                        "剧情摘要生成失败"
                    }
                ),
                changed_fields: vec!["summary".to_owned()],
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
                Some(summary_job_msg_id),
                err.clone(),
            ));
            Err(err)
        }
    }
}
