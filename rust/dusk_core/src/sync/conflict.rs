//! Non-destructive three-way entity merger and strict 4-step chat/group-chat merger.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.2, §5.4 and TASK 8:
//! - Ordinary entities (`Character`, `Persona`, `WorldInfo`, `Preset`) use three-way hash
//!   comparison; concurrent divergence keeps the deterministic HLC tie-broken winner on the main
//!   path and archives the loser verbatim under `vault/conflicts/`.
//! - Chats and group chats ALWAYS execute in strict 4-step order:
//!   1. `messages.jsonl` line-level auto-merge by UUIDv7 `id` + HLC (corrupted inputs backed up
//!      to `vault/conflicts/`; same-`id` forks appended into `swipes[]` with `conflict_origin`
//!      and idempotent `(content, reasoning)` deduplication; soft-delete vs edit preserves live text).
//!   2. `meta.json` non-derived business payload merge (excluding `active_leaf_msg_id`,
//!      `message_count`, `last_message_preview`).
//!   3. Deterministic recomputation of `message_count` and `last_message_preview`.
//!   4. Resolution of `active_leaf_msg_id` (local surviving `view_state` leaf first, else highest
//!      HLC live leaf node, else `None`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use tempfile::Builder;

use crate::domain::{
    compare_hlc_with_tie_breaker, new_uuid_v7, ChatMessage, ChatMeta, DuskError, DuskErrorCode,
    GroupChatMeta, Hlc, MemoryEpisode, MessageSwipe, Timestamp, MAX_HLC_COUNTER, MAX_WALL_MS,
};
use crate::storage::vault::{validate_safe_id, DIR_CONFLICTS};

/// Maximum characters retained in recomputed `last_message_preview` summaries.
///
/// Kept aligned with the regular write path (`api::chat::PREVIEW_MAX_CHARS` and
/// `storage::PREVIEW_MAX_CHARS`) so a chat preview never becomes shorter just because a sync
/// merge recomputed it.
pub const MERGE_PREVIEW_MAX_CHARS: usize = 120;

/// Metadata and payload describing a conflict copy destined for `vault/conflicts/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictArchiveRecord {
    pub file_name: String,
    pub rel_path: String,
    pub entity_type: String,
    pub entity_id: String,
    pub winner_hlc: Option<String>,
    pub loser_hlc: Option<String>,
    pub content_bytes: Vec<u8>,
}

/// One side's version metadata for three-way merging.
#[derive(Debug, Clone, Copy)]
pub struct EntityVersion<'a> {
    pub bytes: &'a [u8],
    pub content_hash: &'a str,
    pub hlc: &'a str,
    pub device_id: &'a str,
    pub device_short: &'a str,
}

/// Input bundle for [`merge_entity_three_way`].
#[derive(Debug, Clone, Copy)]
pub struct ThreeWayMergeInput<'a> {
    pub entity_type: &'a str,
    pub entity_id: &'a str,
    pub base_hash: Option<&'a str>,
    pub local: EntityVersion<'a>,
    pub remote: EntityVersion<'a>,
    pub ts_ms: i64,
}

/// Outcome of a non-destructive three-way entity merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreeWayMergeOutcome {
    /// Both sides have identical `content_hash` (no conflict).
    Converged,
    /// Only local diverged from base.
    TakeLocal,
    /// Only remote diverged from base.
    TakeRemote,
    /// Both sides diverged from base; winner stays on main path and loser is archived verbatim.
    ResolvedConflict {
        winner_is_local: bool,
        winner_bytes: Vec<u8>,
        conflict_record: ConflictArchiveRecord,
    },
}

/// Builds the canonical conflict archive filename:
/// `<entity_type>_<entity_id>.conflict.<device_short>.<ts_ms>.json`.
pub fn format_conflict_filename(
    entity_type: &str,
    entity_id: &str,
    device_short: &str,
    ts_ms: i64,
) -> Result<String, DuskError> {
    validate_safe_id(entity_type, "entity_type")?;
    validate_safe_id(entity_id, "entity_id")?;
    validate_safe_id(device_short, "device_short")?;
    let safe_ts = ts_ms.max(0);
    Ok(format!(
        "{entity_type}_{entity_id}.conflict.{device_short}.{safe_ts}.json"
    ))
}

/// Builds a conflict backup filename for a corrupted `messages.jsonl` stream.
pub fn format_corrupted_jsonl_filename(
    entity_type: &str,
    entity_id: &str,
    device_short: &str,
    ts_ms: i64,
) -> Result<String, DuskError> {
    validate_safe_id(entity_type, "entity_type")?;
    validate_safe_id(entity_id, "entity_id")?;
    validate_safe_id(device_short, "device_short")?;
    let safe_ts = ts_ms.max(0);
    Ok(format!(
        "{entity_type}_{entity_id}.conflict.{device_short}.{safe_ts}.corrupt.jsonl"
    ))
}

fn validate_conflict_file_name(file_name: &str) -> Result<(), DuskError> {
    if file_name.is_empty()
        || file_name == "."
        || file_name == ".."
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains('\0')
        || file_name.chars().any(char::is_control)
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_conflict_filename",
            format!("conflict archive file_name '{file_name}' must be a single safe filename"),
            false,
        ));
    }
    let bytes = file_name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_conflict_filename",
            format!("conflict archive file_name '{file_name}' must not contain a drive prefix"),
            false,
        ));
    }
    Ok(())
}

/// Atomically writes a [`ConflictArchiveRecord`] under `vault/conflicts/` using `persist_noclobber`,
/// appending a unique UUIDv7 suffix if the target filename already exists so prior conflict
/// archives can never be overwritten even under concurrent writers.
pub fn write_conflict_archive(
    vault_root: &Path,
    record: &ConflictArchiveRecord,
) -> Result<String, DuskError> {
    validate_conflict_file_name(&record.file_name)?;
    let conflicts_dir = vault_root.join(DIR_CONFLICTS);
    fs::create_dir_all(&conflicts_dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.sync.conflict_dir_failed",
            format!("failed to create vault/conflicts/: {err}"),
            false,
        )
    })?;

    let mut file_name = record.file_name.clone();
    for attempt in 0..8usize {
        if attempt > 0 {
            let suffix = new_uuid_v7();
            file_name = if let Some(stem) = record.file_name.strip_suffix(".corrupt.jsonl") {
                format!("{stem}.{suffix}.corrupt.jsonl")
            } else if let Some(stem) = record.file_name.strip_suffix(".json") {
                format!("{stem}.{suffix}.json")
            } else {
                format!("{}.{suffix}", record.file_name)
            };
        }
        let target = conflicts_dir.join(&file_name);
        let mut tmp = Builder::new()
            .prefix(".conflict.tmp.")
            .tempfile_in(&conflicts_dir)
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.sync.conflict_write_failed",
                    format!("failed to create conflict temp file: {err}"),
                    false,
                )
            })?;
        tmp.write_all(&record.content_bytes).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.sync.conflict_write_failed",
                format!("failed to write conflict temp file: {err}"),
                false,
            )
        })?;
        tmp.as_file().sync_all().map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.sync.conflict_write_failed",
                format!("failed to sync conflict temp file: {err}"),
                false,
            )
        })?;

        match tmp.persist_noclobber(&target) {
            Ok(_) => return Ok(format!("{DIR_CONFLICTS}/{file_name}")),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.sync.conflict_write_failed",
                    format!(
                        "failed to persist conflict archive '{file_name}': {}",
                        err.error
                    ),
                    false,
                ));
            }
        }
    }

    Err(DuskError::new(
        DuskErrorCode::IoFailure,
        "error.sync.conflict_write_failed",
        "exceeded retry limit allocating unique conflict archive filename",
        false,
    ))
}

/// Deterministically compares two entity/message versions using HLC + device_id + content_hash.
pub fn compare_versions(
    left_hlc: &str,
    left_device_id: &str,
    left_hash: &str,
    right_hlc: &str,
    right_device_id: &str,
    right_hash: &str,
) -> Ordering {
    match (Hlc::parse(left_hlc), Hlc::parse(right_hlc)) {
        (Ok(lh), Ok(rh)) => compare_hlc_with_tie_breaker(
            &lh,
            left_device_id,
            left_hash,
            &rh,
            right_device_id,
            right_hash,
        ),
        _ => left_hlc
            .cmp(right_hlc)
            .then_with(|| left_device_id.cmp(right_device_id))
            .then_with(|| left_hash.cmp(right_hash)),
    }
}

/// Performs non-destructive three-way merge for a single entity file.
///
/// Guarantees zero silent Last-Write-Wins loss: whenever both sides differ from `base_hash` and
/// from each other, the losing version is preserved intact in `conflict_record`.
pub fn merge_entity_three_way(
    input: ThreeWayMergeInput<'_>,
) -> Result<ThreeWayMergeOutcome, DuskError> {
    if input.local.content_hash == input.remote.content_hash {
        return Ok(ThreeWayMergeOutcome::Converged);
    }

    if let Some(base) = input.base_hash {
        let local_changed = input.local.content_hash != base;
        let remote_changed = input.remote.content_hash != base;
        if local_changed && !remote_changed {
            return Ok(ThreeWayMergeOutcome::TakeLocal);
        }
        if !local_changed && remote_changed {
            return Ok(ThreeWayMergeOutcome::TakeRemote);
        }
    }

    let ordering = compare_versions(
        input.local.hlc,
        input.local.device_id,
        input.local.content_hash,
        input.remote.hlc,
        input.remote.device_id,
        input.remote.content_hash,
    );
    let winner_is_local = ordering.is_ge();
    let (winner, loser) = if winner_is_local {
        (input.local, input.remote)
    } else {
        (input.remote, input.local)
    };

    let file_name = format_conflict_filename(
        input.entity_type,
        input.entity_id,
        loser.device_short,
        input.ts_ms,
    )?;
    let rel_path = format!("{DIR_CONFLICTS}/{file_name}");

    Ok(ThreeWayMergeOutcome::ResolvedConflict {
        winner_is_local,
        winner_bytes: winner.bytes.to_vec(),
        conflict_record: ConflictArchiveRecord {
            file_name,
            rel_path,
            entity_type: input.entity_type.to_owned(),
            entity_id: input.entity_id.to_owned(),
            winner_hlc: Some(winner.hlc.to_owned()),
            loser_hlc: Some(loser.hlc.to_owned()),
            content_bytes: loser.bytes.to_vec(),
        },
    })
}

/// Side-specific metadata accompanying raw `messages.jsonl` bytes during chat merge.
#[derive(Debug, Clone, Copy)]
pub struct MessagesSide<'a> {
    pub raw_jsonl: &'a [u8],
    pub device_id: &'a str,
    pub device_short: &'a str,
}

/// Result of Step 1 line-level `messages.jsonl` merging.
#[derive(Debug, Clone)]
pub struct MergedMessagesResult {
    pub messages: Vec<ChatMessage>,
    pub jsonl_bytes: Vec<u8>,
    pub swipe_forks_merged: u32,
    pub delete_edit_conflicts: u32,
    pub conflict_records: Vec<ConflictArchiveRecord>,
}

/// Result of the strict 4-step single-character chat bundle merge.
#[derive(Debug, Clone)]
pub struct MergedChatBundle {
    pub meta: ChatMeta,
    pub messages: Vec<ChatMessage>,
    pub messages_jsonl: Vec<u8>,
    pub meta_conflict: bool,
    pub swipe_forks_merged: u32,
    pub delete_edit_conflicts: u32,
    pub resolved_active_leaf: Option<String>,
    pub conflict_records: Vec<ConflictArchiveRecord>,
}

/// Result of the strict 4-step group chat bundle merge.
#[derive(Debug, Clone)]
pub struct MergedGroupChatBundle {
    pub meta: GroupChatMeta,
    pub messages: Vec<ChatMessage>,
    pub messages_jsonl: Vec<u8>,
    pub meta_conflict: bool,
    pub swipe_forks_merged: u32,
    pub delete_edit_conflicts: u32,
    pub resolved_active_leaf: Option<String>,
    pub conflict_records: Vec<ConflictArchiveRecord>,
}

/// Step 1: Line-level auto-merge of local and remote `messages.jsonl` streams.
///
/// - Corrupted/truncated JSONL bytes are backed up verbatim to `conflict_records` while all
///   valid lines still participate in merging.
/// - Disjoint `id`s (including sibling branches sharing `parent_id`) merge cleanly with zero
///   conflict files.
/// - Same `id` with identical `content_hash` keeps the newer header and local clamped
///   `active_swipe`.
/// - Same `id` with divergent `content_hash` merges missing loser `swipes[]` (deduplicated by
///   `(content, reasoning)`) annotated with `conflict_origin`.
/// - Output is deterministically sorted by `(hlc ASC, id ASC)`.
pub fn merge_messages_jsonl(
    entity_type: &str,
    chat_id: &str,
    local: MessagesSide<'_>,
    remote: MessagesSide<'_>,
    local_swipe_prefs: Option<&BTreeMap<String, u32>>,
    ts_ms: i64,
) -> Result<MergedMessagesResult, DuskError> {
    let mut conflict_records = Vec::new();
    let (local_map, local_corrupt) = parse_jsonl_tolerant(local.raw_jsonl);
    if local_corrupt {
        let file_name =
            format_corrupted_jsonl_filename(entity_type, chat_id, local.device_short, ts_ms)?;
        conflict_records.push(ConflictArchiveRecord {
            rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
            file_name,
            entity_type: entity_type.to_owned(),
            entity_id: chat_id.to_owned(),
            winner_hlc: None,
            loser_hlc: None,
            content_bytes: local.raw_jsonl.to_vec(),
        });
    }

    let (remote_map, remote_corrupt) = parse_jsonl_tolerant(remote.raw_jsonl);
    if remote_corrupt {
        let file_name =
            format_corrupted_jsonl_filename(entity_type, chat_id, remote.device_short, ts_ms)?;
        conflict_records.push(ConflictArchiveRecord {
            rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
            file_name,
            entity_type: entity_type.to_owned(),
            entity_id: chat_id.to_owned(),
            winner_hlc: None,
            loser_hlc: None,
            content_bytes: remote.raw_jsonl.to_vec(),
        });
    }

    let mut all_ids: Vec<String> = local_map
        .keys()
        .chain(remote_map.keys())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    all_ids.sort();

    let mut merged_messages = Vec::with_capacity(all_ids.len());
    let mut swipe_forks_merged = 0u32;
    let mut delete_edit_conflicts = 0u32;

    for id in all_ids {
        match (local_map.get(&id), remote_map.get(&id)) {
            (Some(l_msg), None) => {
                let mut msg = l_msg.clone();
                apply_local_swipe_pref(&mut msg, Some(l_msg.active_swipe), local_swipe_prefs);
                merged_messages.push(msg);
            }
            (None, Some(r_msg)) => {
                let mut msg = r_msg.clone();
                apply_local_swipe_pref(&mut msg, None, local_swipe_prefs);
                merged_messages.push(msg);
            }
            (Some(l_msg), Some(r_msg)) => {
                let (merged, forked, del_conflict) = merge_single_message_pair(
                    l_msg,
                    local.device_id,
                    local.device_short,
                    r_msg,
                    remote.device_id,
                    remote.device_short,
                    local_swipe_prefs,
                )?;
                if forked {
                    swipe_forks_merged = swipe_forks_merged.saturating_add(1);
                }
                if del_conflict {
                    delete_edit_conflicts = delete_edit_conflicts.saturating_add(1);
                }
                merged_messages.push(merged);
            }
            (None, None) => {}
        }
    }

    merged_messages.sort_by(|a, b| compare_hlc_asc(&a.hlc, &b.hlc).then_with(|| a.id.cmp(&b.id)));
    let jsonl_bytes = serialize_messages_jsonl(&merged_messages)?;

    Ok(MergedMessagesResult {
        messages: merged_messages,
        jsonl_bytes,
        swipe_forks_merged,
        delete_edit_conflicts,
        conflict_records,
    })
}

/// Strict 4-step merge for a single-character chat (`meta.json` + `messages.jsonl`).
#[allow(clippy::too_many_arguments)]
pub fn merge_chat_bundle(
    chat_id: &str,
    base_meta_hash: Option<&str>,
    local_meta: &ChatMeta,
    remote_meta: &ChatMeta,
    local_messages: MessagesSide<'_>,
    remote_messages: MessagesSide<'_>,
    local_view_active_leaf: Option<&str>,
    local_swipe_prefs: Option<&BTreeMap<String, u32>>,
    ts_ms: i64,
) -> Result<MergedChatBundle, DuskError> {
    // Step 1: Line-level auto-merge of messages.jsonl.
    let msg_res = merge_messages_jsonl(
        "chatmsg",
        chat_id,
        local_messages,
        remote_messages,
        local_swipe_prefs,
        ts_ms,
    )?;

    // Step 2: Merge non-derived meta.json business configuration.
    let local_hash = local_meta.compute_content_hash()?;
    let remote_hash = remote_meta.compute_content_hash()?;
    let mut local_norm = local_meta.clone();
    local_norm.meta.content_hash = local_hash.clone();
    let mut remote_norm = remote_meta.clone();
    remote_norm.meta.content_hash = remote_hash.clone();

    let local_meta_bytes = serialize_json_bytes(&local_norm, "local chat meta")?;
    let remote_meta_bytes = serialize_json_bytes(&remote_norm, "remote chat meta")?;

    let mut conflict_records = msg_res.conflict_records;
    let meta_outcome = merge_entity_three_way(ThreeWayMergeInput {
        entity_type: "chatmeta",
        entity_id: chat_id,
        base_hash: base_meta_hash,
        local: EntityVersion {
            bytes: &local_meta_bytes,
            content_hash: &local_hash,
            hlc: &local_norm.meta.hlc,
            device_id: local_messages.device_id,
            device_short: local_messages.device_short,
        },
        remote: EntityVersion {
            bytes: &remote_meta_bytes,
            content_hash: &remote_hash,
            hlc: &remote_norm.meta.hlc,
            device_id: remote_messages.device_id,
            device_short: remote_messages.device_short,
        },
        ts_ms,
    })?;

    let (mut winner_meta, meta_conflict) = match meta_outcome {
        ThreeWayMergeOutcome::Converged => {
            if compare_versions(
                &local_norm.meta.hlc,
                local_messages.device_id,
                &local_hash,
                &remote_norm.meta.hlc,
                remote_messages.device_id,
                &remote_hash,
            )
            .is_ge()
            {
                (local_norm, false)
            } else {
                (remote_norm, false)
            }
        }
        ThreeWayMergeOutcome::TakeLocal => (local_norm, false),
        ThreeWayMergeOutcome::TakeRemote => (remote_norm, false),
        ThreeWayMergeOutcome::ResolvedConflict {
            winner_is_local,
            conflict_record,
            ..
        } => {
            conflict_records.push(conflict_record);
            if winner_is_local {
                (local_norm, true)
            } else {
                (remote_norm, true)
            }
        }
    };

    // Step 4 candidate resolution feeds Step 3 preview deterministically.
    let resolved_active_leaf =
        resolve_active_leaf_msg_id(&msg_res.messages, local_view_active_leaf);

    // Step 3: Deterministically recompute derived summary fields.
    let (message_count, last_message_preview) =
        compute_chat_summary(&msg_res.messages, resolved_active_leaf.as_deref());
    winner_meta.data.message_count = message_count;
    winner_meta.data.last_message_preview = last_message_preview;
    winner_meta.data.active_leaf_msg_id = resolved_active_leaf.clone();

    Ok(MergedChatBundle {
        meta: winner_meta,
        messages: msg_res.messages,
        messages_jsonl: msg_res.jsonl_bytes,
        meta_conflict,
        swipe_forks_merged: msg_res.swipe_forks_merged,
        delete_edit_conflicts: msg_res.delete_edit_conflicts,
        resolved_active_leaf,
        conflict_records,
    })
}

/// Strict 4-step merge for a group chat (`meta.json` + `messages.jsonl`).
#[allow(clippy::too_many_arguments)]
pub fn merge_group_chat_bundle(
    group_id: &str,
    base_meta_hash: Option<&str>,
    local_meta: &GroupChatMeta,
    remote_meta: &GroupChatMeta,
    local_messages: MessagesSide<'_>,
    remote_messages: MessagesSide<'_>,
    local_view_active_leaf: Option<&str>,
    local_swipe_prefs: Option<&BTreeMap<String, u32>>,
    ts_ms: i64,
) -> Result<MergedGroupChatBundle, DuskError> {
    // Step 1: Line-level auto-merge of messages.jsonl.
    let msg_res = merge_messages_jsonl(
        "groupmsg",
        group_id,
        local_messages,
        remote_messages,
        local_swipe_prefs,
        ts_ms,
    )?;

    // Step 2: Merge non-derived group meta.json business configuration.
    let local_hash = local_meta.compute_content_hash()?;
    let remote_hash = remote_meta.compute_content_hash()?;
    let mut local_norm = local_meta.clone();
    local_norm.meta.content_hash = local_hash.clone();
    let mut remote_norm = remote_meta.clone();
    remote_norm.meta.content_hash = remote_hash.clone();

    let local_meta_bytes = serialize_json_bytes(&local_norm, "local group meta")?;
    let remote_meta_bytes = serialize_json_bytes(&remote_norm, "remote group meta")?;

    let mut conflict_records = msg_res.conflict_records;
    let meta_outcome = merge_entity_three_way(ThreeWayMergeInput {
        entity_type: "groupmeta",
        entity_id: group_id,
        base_hash: base_meta_hash,
        local: EntityVersion {
            bytes: &local_meta_bytes,
            content_hash: &local_hash,
            hlc: &local_norm.meta.hlc,
            device_id: local_messages.device_id,
            device_short: local_messages.device_short,
        },
        remote: EntityVersion {
            bytes: &remote_meta_bytes,
            content_hash: &remote_hash,
            hlc: &remote_norm.meta.hlc,
            device_id: remote_messages.device_id,
            device_short: remote_messages.device_short,
        },
        ts_ms,
    })?;

    let (mut winner_meta, meta_conflict) = match meta_outcome {
        ThreeWayMergeOutcome::Converged => {
            if compare_versions(
                &local_norm.meta.hlc,
                local_messages.device_id,
                &local_hash,
                &remote_norm.meta.hlc,
                remote_messages.device_id,
                &remote_hash,
            )
            .is_ge()
            {
                (local_norm, false)
            } else {
                (remote_norm, false)
            }
        }
        ThreeWayMergeOutcome::TakeLocal => (local_norm, false),
        ThreeWayMergeOutcome::TakeRemote => (remote_norm, false),
        ThreeWayMergeOutcome::ResolvedConflict {
            winner_is_local,
            conflict_record,
            ..
        } => {
            conflict_records.push(conflict_record);
            if winner_is_local {
                (local_norm, true)
            } else {
                (remote_norm, true)
            }
        }
    };

    // Step 4: Resolve active leaf node.
    let resolved_active_leaf =
        resolve_active_leaf_msg_id(&msg_res.messages, local_view_active_leaf);

    // Step 3: Deterministically recompute derived summary fields.
    let (message_count, last_message_preview) =
        compute_chat_summary(&msg_res.messages, resolved_active_leaf.as_deref());
    winner_meta.data.message_count = message_count;
    winner_meta.data.last_message_preview = last_message_preview;
    winner_meta.data.active_leaf_msg_id = resolved_active_leaf.clone();

    Ok(MergedGroupChatBundle {
        meta: winner_meta,
        messages: msg_res.messages,
        messages_jsonl: msg_res.jsonl_bytes,
        meta_conflict,
        swipe_forks_merged: msg_res.swipe_forks_merged,
        delete_edit_conflicts: msg_res.delete_edit_conflicts,
        resolved_active_leaf,
        conflict_records,
    })
}

/// Resolves `active_leaf_msg_id` per §5.4 Step 4:
/// 1. Prefer `local_view_active_leaf` when it exists and is not soft-deleted.
/// 2. Otherwise select the live leaf node (no live child points to it) with the highest HLC.
/// 3. If all live messages form an unexpected cycle, fall back to the highest-HLC live message.
/// 4. Return `None` when no live messages exist.
pub fn resolve_active_leaf_msg_id(
    messages: &[ChatMessage],
    local_view_active_leaf: Option<&str>,
) -> Option<String> {
    let live: Vec<&ChatMessage> = messages.iter().filter(|m| !m.deleted).collect();
    if live.is_empty() {
        return None;
    }

    if let Some(pref) = local_view_active_leaf {
        if live.iter().any(|m| m.id == pref) {
            return Some(pref.to_owned());
        }
    }

    let parent_ids: HashSet<&str> = live.iter().filter_map(|m| m.parent_id.as_deref()).collect();

    let best_leaf = live
        .iter()
        .filter(|m| !parent_ids.contains(m.id.as_str()))
        .max_by(|a, b| compare_hlc_asc(&a.hlc, &b.hlc).then_with(|| a.id.cmp(&b.id)));

    if let Some(leaf) = best_leaf {
        return Some(leaf.id.clone());
    }

    live.iter()
        .max_by(|a, b| compare_hlc_asc(&a.hlc, &b.hlc).then_with(|| a.id.cmp(&b.id)))
        .map(|m| m.id.clone())
}

/// Deterministically recomputes `(message_count, last_message_preview)` from merged messages.
pub fn compute_chat_summary(
    messages: &[ChatMessage],
    active_leaf_msg_id: Option<&str>,
) -> (u64, String) {
    let live: Vec<&ChatMessage> = messages.iter().filter(|m| !m.deleted).collect();
    let count = live.len() as u64;
    if live.is_empty() {
        return (0, String::new());
    }

    let target = active_leaf_msg_id
        .and_then(|id| live.iter().copied().find(|m| m.id == id))
        .or_else(|| {
            live.iter()
                .copied()
                .max_by(|a, b| compare_hlc_asc(&a.hlc, &b.hlc).then_with(|| a.id.cmp(&b.id)))
        });

    let preview = target
        .and_then(|m| m.active_swipe_ref())
        .map(|sw| {
            let text = if !sw.content.trim().is_empty() {
                sw.content.as_str()
            } else {
                sw.reasoning.as_deref().unwrap_or("")
            };
            format_preview_snippet(text)
        })
        .unwrap_or_default();

    (count, preview)
}

fn format_preview_snippet(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(MERGE_PREVIEW_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn compare_hlc_asc(a: &str, b: &str) -> Ordering {
    match (Hlc::parse(a), Hlc::parse(b)) {
        (Ok(ah), Ok(bh)) => ah.cmp(&bh),
        _ => a.cmp(b),
    }
}

fn apply_local_swipe_pref(
    msg: &mut ChatMessage,
    local_existing: Option<u32>,
    local_swipe_prefs: Option<&BTreeMap<String, u32>>,
) {
    let preferred = local_swipe_prefs
        .and_then(|prefs| prefs.get(&msg.id).copied())
        .or(local_existing)
        .unwrap_or(msg.active_swipe);
    msg.active_swipe = if msg.swipes.is_empty() {
        0
    } else {
        preferred.min(msg.swipes.len().saturating_sub(1) as u32)
    };
}

fn merge_single_message_pair(
    local: &ChatMessage,
    local_device_id: &str,
    local_device_short: &str,
    remote: &ChatMessage,
    remote_device_id: &str,
    remote_device_short: &str,
    local_swipe_prefs: Option<&BTreeMap<String, u32>>,
) -> Result<(ChatMessage, bool, bool), DuskError> {
    let local_hash = local.compute_content_hash()?;
    let remote_hash = remote.compute_content_hash()?;

    let local_wins_hlc = compare_versions(
        &local.hlc,
        local_device_id,
        &local_hash,
        &remote.hlc,
        remote_device_id,
        &remote_hash,
    )
    .is_ge();

    // Converged content: keep newer metadata header and clamped local active_swipe.
    if local_hash == remote_hash {
        let mut winner = if local_wins_hlc {
            local.clone()
        } else {
            remote.clone()
        };
        winner.content_hash = local_hash;
        apply_local_swipe_pref(&mut winner, Some(local.active_swipe), local_swipe_prefs);
        return Ok((winner, false, false));
    }

    let local_keys: HashSet<(&str, Option<&str>)> = local
        .swipes
        .iter()
        .map(|s| (s.content.as_str(), s.reasoning.as_deref()))
        .collect();
    let remote_keys: HashSet<(&str, Option<&str>)> = remote
        .swipes
        .iter()
        .map(|s| (s.content.as_str(), s.reasoning.as_deref()))
        .collect();
    let local_covers_remote = remote_keys.is_subset(&local_keys);
    let remote_covers_local = local_keys.is_subset(&remote_keys);

    // Distinguish normal one-sided soft-delete propagation from a true concurrent edit-vs-delete.
    let (winner_is_local, delete_edit_conflict) = if local.deleted != remote.deleted {
        let live_has_unique_text = if local.deleted {
            !local_covers_remote
        } else {
            !remote_covers_local
        };
        if live_has_unique_text {
            // True concurrent edit vs delete: preserve live user text without silent loss.
            (!local.deleted, true)
        } else {
            // Normal soft-delete or restore with no divergent live text: newer HLC wins.
            (local_wins_hlc, false)
        }
    } else if local_covers_remote && !remote_covers_local {
        // Strict superset preference guarantees idempotency on repeated re-merges even when
        // the parent's `device_id` sorts higher than the merged node's device_id.
        (true, false)
    } else if remote_covers_local && !local_covers_remote {
        (false, false)
    } else {
        (local_wins_hlc, false)
    };

    let (mut winner, loser, loser_device_short) = if winner_is_local {
        (local.clone(), remote, remote_device_short)
    } else {
        (remote.clone(), local, local_device_short)
    };

    let mut seen_bodies: HashSet<(&str, Option<&str>)> = winner
        .swipes
        .iter()
        .map(|s| (s.content.as_str(), s.reasoning.as_deref()))
        .collect();
    let mut used_ids: HashSet<String> = winner.swipes.iter().map(|s| s.swipe_id.clone()).collect();

    let mut to_append: Vec<MessageSwipe> = Vec::new();
    for loser_sw in &loser.swipes {
        let key = (loser_sw.content.as_str(), loser_sw.reasoning.as_deref());
        if seen_bodies.contains(&key) {
            continue;
        }
        seen_bodies.insert(key);

        let mut copy: MessageSwipe = loser_sw.clone();
        if copy.conflict_origin.is_none() {
            copy.conflict_origin = Some(format!("{loser_device_short}@{}", loser.hlc));
        }
        copy.swipe_id = ensure_unique_swipe_id(&copy.swipe_id, loser_device_short, &mut used_ids);
        to_append.push(copy);
    }
    let appended = !to_append.is_empty();
    winner.swipes.extend(to_append);

    let loser_hlc_ord = compare_hlc_asc(&loser.hlc, &winner.hlc);
    // Advance revision metadata when swipes were merged OR when a live-edit-vs-delete resolution
    // needs to strictly dominate a newer/equal tombstone so subsequent re-syncs stay idempotent.
    if appended || (delete_edit_conflict && loser_hlc_ord.is_ge()) {
        winner.rev = local.rev.max(remote.rev).saturating_add(1);
        if delete_edit_conflict && loser_hlc_ord.is_ge() {
            winner.hlc = bump_hlc_strictly_after(&loser.hlc, local_device_short);
        } else if loser_hlc_ord.is_gt() {
            winner.hlc = loser.hlc.clone();
        }
        let max_ts: Timestamp = winner.updated_at.max(loser.updated_at);
        winner.updated_at = max_ts;
    }
    winner.refresh_content_hash()?;
    apply_local_swipe_pref(&mut winner, Some(local.active_swipe), local_swipe_prefs);

    Ok((winner, appended, delete_edit_conflict))
}

fn bump_hlc_strictly_after(target_hlc: &str, preferred_device_short: &str) -> String {
    let Ok(parsed) = Hlc::parse(target_hlc) else {
        return target_hlc.to_owned();
    };
    let (next_wall, next_counter) = if parsed.counter() < MAX_HLC_COUNTER {
        (parsed.wall_ms(), parsed.counter() + 1)
    } else if parsed.wall_ms() < MAX_WALL_MS {
        (parsed.wall_ms() + 1, 0)
    } else {
        return target_hlc.to_owned();
    };
    Hlc::new(next_wall, next_counter, preferred_device_short)
        .or_else(|_| Hlc::new(next_wall, next_counter, parsed.device_short()))
        .map(|h| h.to_canonical_string())
        .unwrap_or_else(|_| target_hlc.to_owned())
}

fn ensure_unique_swipe_id(
    base_id: &str,
    loser_device_short: &str,
    used_ids: &mut HashSet<String>,
) -> String {
    if used_ids.insert(base_id.to_owned()) {
        return base_id.to_owned();
    }
    let stem = format!("{base_id}-c-{loser_device_short}");
    if used_ids.insert(stem.clone()) {
        return stem;
    }
    let mut idx = 2usize;
    loop {
        let candidate = format!("{stem}-{idx}");
        if used_ids.insert(candidate.clone()) {
            return candidate;
        }
        idx += 1;
    }
}

fn parse_jsonl_tolerant(raw: &[u8]) -> (BTreeMap<String, ChatMessage>, bool) {
    let mut by_id: BTreeMap<String, (ChatMessage, usize)> = BTreeMap::new();

    match std::str::from_utf8(raw) {
        Ok(text) => parse_jsonl_lines(text, &mut by_id, false),
        Err(_) => {
            // Decode lossily to salvage valid lines while flagging corruption for backup.
            let lossy = String::from_utf8_lossy(raw);
            parse_jsonl_lines(&lossy, &mut by_id, true)
        }
    }
}

fn parse_jsonl_lines(
    text: &str,
    by_id: &mut BTreeMap<String, (ChatMessage, usize)>,
    initial_corrupt: bool,
) -> (BTreeMap<String, ChatMessage>, bool) {
    let mut had_corruption = initial_corrupt;
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<ChatMessage>(trimmed) else {
            had_corruption = true;
            continue;
        };
        if validate_safe_id(&parsed.id, "message_id").is_err() {
            had_corruption = true;
            continue;
        }
        match by_id.get(&parsed.id) {
            None => {
                by_id.insert(parsed.id.clone(), (parsed, line_no));
            }
            Some((existing, existing_line)) => {
                let incoming_key = (&parsed.hlc, parsed.rev, line_no);
                let existing_key = (&existing.hlc, existing.rev, *existing_line);
                if incoming_key >= existing_key {
                    by_id.insert(parsed.id.clone(), (parsed, line_no));
                }
            }
        }
    }

    let map = std::mem::take(by_id)
        .into_iter()
        .map(|(id, (msg, _))| (id, msg))
        .collect();
    (map, had_corruption)
}

fn serialize_messages_jsonl(messages: &[ChatMessage]) -> Result<Vec<u8>, DuskError> {
    let mut out = Vec::new();
    for msg in messages {
        let line = serde_json::to_string(msg).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!(
                    "failed to serialize merged chat message '{}': {err}",
                    msg.id
                ),
                false,
            )
        })?;
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    Ok(out)
}

fn serialize_json_bytes<T: serde::Serialize>(val: &T, label: &str) -> Result<Vec<u8>, DuskError> {
    serde_json::to_vec_pretty(val).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.sync.serialize_failed",
            format!("failed to serialize {label}: {err}"),
            false,
        )
    })
}

/// Result of line-level auto-merge for `vault/memory_banks/<bank_id>/episodes.jsonl`.
#[derive(Debug, Clone)]
pub struct MergedEpisodesResult {
    pub episodes: Vec<MemoryEpisode>,
    pub jsonl_bytes: Vec<u8>,
    pub episode_conflicts: u32,
    pub delete_edit_conflicts: u32,
    pub conflict_records: Vec<ConflictArchiveRecord>,
}

/// Line-level non-destructive auto-merge of local and remote `episodes.jsonl` streams by
/// `UUIDv7` `id` + `HLC`.
///
/// - Disjoint `id`s merge cleanly without conflicts and are sorted deterministically by `(hlc, id)`.
/// - Corrupted JSONL inputs are backed up verbatim to `conflict_records` while salvaging valid lines.
/// - Same-`id` concurrent edit vs soft-delete preserves live episode text and advances HLC/rev.
/// - Same-`id` concurrent live edits keep the deterministic HLC winner and archive the loser snapshot
///   under `vault/conflicts/` so no memory content is ever silently overwritten.
pub fn merge_memory_episodes_jsonl(
    bank_id: &str,
    local: MessagesSide<'_>,
    remote: MessagesSide<'_>,
    ts_ms: i64,
) -> Result<MergedEpisodesResult, DuskError> {
    let mut conflict_records = Vec::new();
    let (local_map, local_corrupt) = parse_episodes_jsonl_tolerant(local.raw_jsonl);
    if local_corrupt {
        let file_name =
            format_corrupted_jsonl_filename("memory_episodes", bank_id, local.device_short, ts_ms)?;
        conflict_records.push(ConflictArchiveRecord {
            rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
            file_name,
            entity_type: "memory_episodes".to_owned(),
            entity_id: bank_id.to_owned(),
            winner_hlc: None,
            loser_hlc: None,
            content_bytes: local.raw_jsonl.to_vec(),
        });
    }

    let (remote_map, remote_corrupt) = parse_episodes_jsonl_tolerant(remote.raw_jsonl);
    if remote_corrupt {
        let file_name = format_corrupted_jsonl_filename(
            "memory_episodes",
            bank_id,
            remote.device_short,
            ts_ms,
        )?;
        conflict_records.push(ConflictArchiveRecord {
            rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
            file_name,
            entity_type: "memory_episodes".to_owned(),
            entity_id: bank_id.to_owned(),
            winner_hlc: None,
            loser_hlc: None,
            content_bytes: remote.raw_jsonl.to_vec(),
        });
    }

    let mut all_ids: Vec<String> = local_map
        .keys()
        .chain(remote_map.keys())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    all_ids.sort();

    let mut merged = Vec::with_capacity(all_ids.len());
    let mut episode_conflicts = 0u32;
    let mut delete_edit_conflicts = 0u32;

    for id in all_ids {
        match (local_map.get(&id), remote_map.get(&id)) {
            (Some(l_ep), None) => merged.push(l_ep.clone()),
            (None, Some(r_ep)) => merged.push(r_ep.clone()),
            (Some(l_ep), Some(r_ep)) => {
                let (ep, conflict_rec, del_conflict) = merge_single_episode_pair(
                    l_ep,
                    local.device_id,
                    local.device_short,
                    r_ep,
                    remote.device_id,
                    remote.device_short,
                    ts_ms,
                )?;
                if let Some(rec) = conflict_rec {
                    episode_conflicts = episode_conflicts.saturating_add(1);
                    conflict_records.push(rec);
                }
                if del_conflict {
                    delete_edit_conflicts = delete_edit_conflicts.saturating_add(1);
                }
                merged.push(ep);
            }
            (None, None) => {}
        }
    }

    merged.sort_by(|a, b| compare_hlc_asc(&a.hlc, &b.hlc).then_with(|| a.id.cmp(&b.id)));
    let jsonl_bytes = serialize_episodes_jsonl(&merged)?;

    Ok(MergedEpisodesResult {
        episodes: merged,
        jsonl_bytes,
        episode_conflicts,
        delete_edit_conflicts,
        conflict_records,
    })
}

fn merge_single_episode_pair(
    local: &MemoryEpisode,
    local_device_id: &str,
    local_device_short: &str,
    remote: &MemoryEpisode,
    remote_device_id: &str,
    remote_device_short: &str,
    ts_ms: i64,
) -> Result<(MemoryEpisode, Option<ConflictArchiveRecord>, bool), DuskError> {
    let local_hash = local.compute_content_hash()?;
    let remote_hash = remote.compute_content_hash()?;

    let local_wins_hlc = compare_versions(
        &local.hlc,
        local_device_id,
        &local_hash,
        &remote.hlc,
        remote_device_id,
        &remote_hash,
    )
    .is_ge();

    if local_hash == remote_hash {
        let mut winner = if local_wins_hlc {
            local.clone()
        } else {
            remote.clone()
        };
        winner.content_hash = local_hash;
        return Ok((winner, None, false));
    }

    let same_payload = local.content == remote.content
        && local.tags == remote.tags
        && local.importance == remote.importance
        && local.source_chat_id == remote.source_chat_id
        && local.source_msg_id == remote.source_msg_id;

    // One-sided soft delete vs concurrent live edit.
    if local.deleted != remote.deleted {
        if same_payload {
            let mut winner = if local_wins_hlc {
                local.clone()
            } else {
                remote.clone()
            };
            winner.refresh_content_hash()?;
            return Ok((winner, None, false));
        }
        // True concurrent edit vs delete: preserve live episode content without silent loss.
        let (mut winner, loser) = if !local.deleted {
            (local.clone(), remote)
        } else {
            (remote.clone(), local)
        };
        if compare_hlc_asc(&loser.hlc, &winner.hlc).is_ge() {
            winner.rev = local.rev.max(remote.rev).saturating_add(1);
            winner.hlc = bump_hlc_strictly_after(&loser.hlc, local_device_short);
            winner.updated_at = winner.updated_at.max(loser.updated_at);
        }
        winner.refresh_content_hash()?;
        return Ok((winner, None, true));
    }

    // Concurrent divergent edits on the same episode ID: keep HLC winner and archive loser.
    let (mut winner, loser, fallback_loser_short) = if local_wins_hlc {
        (local.clone(), remote, remote_device_short)
    } else {
        (remote.clone(), local, local_device_short)
    };
    let loser_short = Hlc::parse(&loser.hlc)
        .map(|h| h.device_short().to_owned())
        .unwrap_or_else(|_| fallback_loser_short.to_owned());
    winner.refresh_content_hash()?;
    let loser_bytes = serialize_json_bytes(loser, "conflicting memory episode")?;
    let file_name = format_conflict_filename("memory_episodes", &loser.id, &loser_short, ts_ms)?;
    let conflict_rec = ConflictArchiveRecord {
        rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
        file_name,
        entity_type: "memory_episodes".to_owned(),
        entity_id: loser.id.clone(),
        winner_hlc: Some(winner.hlc.clone()),
        loser_hlc: Some(loser.hlc.clone()),
        content_bytes: loser_bytes,
    };
    Ok((winner, Some(conflict_rec), false))
}

fn parse_episodes_jsonl_tolerant(raw: &[u8]) -> (BTreeMap<String, MemoryEpisode>, bool) {
    let mut by_id: BTreeMap<String, (MemoryEpisode, usize)> = BTreeMap::new();
    match std::str::from_utf8(raw) {
        Ok(text) => parse_episode_lines(text, &mut by_id, false),
        Err(_) => {
            let lossy = String::from_utf8_lossy(raw);
            parse_episode_lines(&lossy, &mut by_id, true)
        }
    }
}

fn parse_episode_lines(
    text: &str,
    by_id: &mut BTreeMap<String, (MemoryEpisode, usize)>,
    initial_corrupt: bool,
) -> (BTreeMap<String, MemoryEpisode>, bool) {
    let mut had_corruption = initial_corrupt;
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<MemoryEpisode>(trimmed) else {
            had_corruption = true;
            continue;
        };
        if validate_safe_id(&parsed.id, "episode_id").is_err() {
            had_corruption = true;
            continue;
        }
        match by_id.get(&parsed.id) {
            None => {
                by_id.insert(parsed.id.clone(), (parsed, line_no));
            }
            Some((existing, existing_line)) => {
                let incoming_key = (&parsed.hlc, parsed.rev, line_no);
                let existing_key = (&existing.hlc, existing.rev, *existing_line);
                if incoming_key >= existing_key {
                    by_id.insert(parsed.id.clone(), (parsed, line_no));
                }
            }
        }
    }

    let map = std::mem::take(by_id)
        .into_iter()
        .map(|(id, (ep, _))| (id, ep))
        .collect();
    (map, had_corruption)
}

fn serialize_episodes_jsonl(episodes: &[MemoryEpisode]) -> Result<Vec<u8>, DuskError> {
    let mut out = Vec::new();
    for ep in episodes {
        let line = serde_json::to_string(ep).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.serialize_failed",
                format!(
                    "failed to serialize merged memory episode '{}': {err}",
                    ep.id
                ),
                false,
            )
        })?;
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    Ok(out)
}
