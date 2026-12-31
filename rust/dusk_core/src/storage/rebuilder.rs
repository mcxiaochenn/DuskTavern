//! Full lossless index rebuilder from `vault/` into `local/index.db`.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §4:
//! Scans every authoritative entity, chat JSONL stream, group chat stream, and conflict archive
//! under `vault/`, then atomically replaces the SQLite index inside a single transaction
//! in $O(N)$ time.

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::domain::{
    rfc3339_ms, CharacterEntity, ChatMessage, ChatMetaEntity, DuskError, DuskErrorCode,
    GroupChatMetaEntity, MemoryBackendProfileEntity, MemoryBankMetaEntity, MemoryCoreDocEntity,
    MemoryEpisode, PersonaEntity, PresetEntity, Timestamp, WorldInfoEntity,
};
use crate::storage::index_db::{
    clear_all_index_tables, init_schema, insert_fts_memory_episode_unchecked,
    insert_fts_message_unchecked, upsert_character, upsert_chat_meta, upsert_conflict,
    upsert_group_chat_meta, upsert_memory_backend, upsert_memory_bank, upsert_persona,
    upsert_preset, upsert_world_info, write_index_meta, ConflictIndexRow,
};
use crate::storage::vault::{
    compute_effective_chat_hlc, compute_effective_memory_bank_hlc, list_character_ids,
    list_chat_ids, list_conflict_files, list_group_chat_ids, list_memory_backend_ids,
    list_memory_bank_ids, list_persona_ids, list_preset_ids, list_world_info_ids, load_character,
    load_chat_messages, load_chat_meta, load_group_chat_messages, load_group_chat_meta,
    load_memory_backend, load_memory_bank_meta, load_memory_core_doc, load_memory_episodes,
    load_persona, load_preset, load_world_info, DIR_CHATS, DIR_GROUP_CHATS, DIR_MEMORY_BANKS,
    FILE_CHAT_META, FILE_MEMORY_CORE, FILE_MEMORY_META,
};

/// Summary statistics returned by [`rebuild_index_from_vault`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RebuildStats {
    pub characters: usize,
    pub personas: usize,
    pub world_infos: usize,
    pub presets: usize,
    pub chats: usize,
    pub group_chats: usize,
    pub messages_indexed: usize,
    pub memory_backends: usize,
    pub memory_banks: usize,
    pub memory_episodes_indexed: usize,
    pub conflicts: usize,
    pub rebuilt_at: String,
}

struct LoadedMemoryBankBundle {
    bank_id: String,
    meta: Option<MemoryBankMetaEntity>,
    core: Option<MemoryCoreDocEntity>,
    episodes: Vec<MemoryEpisode>,
}

struct LoadedChatBundle {
    chat_id: String,
    meta: Option<ChatMetaEntity>,
    messages: Vec<ChatMessage>,
}

struct LoadedGroupChatBundle {
    group_id: String,
    meta: Option<GroupChatMetaEntity>,
    messages: Vec<ChatMessage>,
}

/// Scans `vault/` completely and atomically rebuilds all tables in `local/index.db` in $O(N)$.
///
/// All files under `vault/` are loaded and validated before clearing the existing index
/// transaction so a mid-scan I/O or parse error leaves the prior index intact.
pub fn rebuild_index_from_vault(
    vault_root: &Path,
    conn: &mut Connection,
) -> Result<RebuildStats, DuskError> {
    let rebuilt_at = rfc3339_ms::format_rfc3339_ms(Timestamp::now());

    // Phase 1: Read and validate authoritative vault data before touching SQLite.
    let characters: Vec<CharacterEntity> = list_character_ids(vault_root)?
        .into_iter()
        .map(|id| load_character(vault_root, &id))
        .collect::<Result<_, _>>()?;

    let personas: Vec<PersonaEntity> = list_persona_ids(vault_root)?
        .into_iter()
        .map(|id| load_persona(vault_root, &id))
        .collect::<Result<_, _>>()?;

    let world_infos: Vec<WorldInfoEntity> = list_world_info_ids(vault_root)?
        .into_iter()
        .map(|id| load_world_info(vault_root, &id))
        .collect::<Result<_, _>>()?;

    let presets: Vec<PresetEntity> = list_preset_ids(vault_root)?
        .into_iter()
        .map(|id| load_preset(vault_root, &id))
        .collect::<Result<_, _>>()?;

    let memory_backends: Vec<MemoryBackendProfileEntity> = list_memory_backend_ids(vault_root)?
        .into_iter()
        .map(|id| load_memory_backend(vault_root, &id))
        .collect::<Result<_, _>>()?;

    let mut memory_bank_bundles = Vec::new();
    for bank_id in list_memory_bank_ids(vault_root)? {
        let bank_dir = vault_root.join(DIR_MEMORY_BANKS).join(&bank_id);
        let meta = if bank_dir.join(FILE_MEMORY_META).is_file() {
            Some(load_memory_bank_meta(vault_root, &bank_id)?)
        } else {
            None
        };
        let core = if bank_dir.join(FILE_MEMORY_CORE).is_file() {
            Some(load_memory_core_doc(vault_root, &bank_id)?)
        } else {
            None
        };
        let episodes = load_memory_episodes(vault_root, &bank_id)?;
        memory_bank_bundles.push(LoadedMemoryBankBundle {
            bank_id,
            meta,
            core,
            episodes,
        });
    }

    let mut chat_bundles = Vec::new();
    for chat_id in list_chat_ids(vault_root)? {
        let meta_path = vault_root
            .join(DIR_CHATS)
            .join(&chat_id)
            .join(FILE_CHAT_META);
        let meta = if meta_path.is_file() {
            Some(load_chat_meta(vault_root, &chat_id)?)
        } else {
            None
        };
        let messages = load_chat_messages(vault_root, &chat_id)?;
        chat_bundles.push(LoadedChatBundle {
            chat_id,
            meta,
            messages,
        });
    }

    let mut group_bundles = Vec::new();
    for group_id in list_group_chat_ids(vault_root)? {
        let meta_path = vault_root
            .join(DIR_GROUP_CHATS)
            .join(&group_id)
            .join(FILE_CHAT_META);
        let meta = if meta_path.is_file() {
            Some(load_group_chat_meta(vault_root, &group_id)?)
        } else {
            None
        };
        let messages = load_group_chat_messages(vault_root, &group_id)?;
        group_bundles.push(LoadedGroupChatBundle {
            group_id,
            meta,
            messages,
        });
    }

    let conflict_files = list_conflict_files(vault_root)?;

    // Phase 2: Replace all index tables inside a single immediate SQLite transaction.
    init_schema(conn)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.index.transaction_failed",
                format!("failed to begin rebuild transaction: {err}"),
                false,
            )
        })?;

    clear_all_index_tables(&tx)?;

    for entity in &characters {
        upsert_character(&tx, entity)?;
    }
    for entity in &personas {
        upsert_persona(&tx, entity)?;
    }
    for entity in &world_infos {
        upsert_world_info(&tx, entity)?;
    }
    for entity in &presets {
        upsert_preset(&tx, entity)?;
    }
    for entity in &memory_backends {
        upsert_memory_backend(&tx, entity)?;
    }

    let mut memory_banks_count = 0usize;
    let mut memory_episodes_indexed = 0usize;
    for bundle in &memory_bank_bundles {
        let active_core_count = bundle
            .core
            .as_ref()
            .filter(|c| !c.meta.deleted)
            .map(|c| u64::try_from(c.active_facts().len()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        let active_episode_count =
            u64::try_from(bundle.episodes.iter().filter(|e| !e.deleted).count())
                .unwrap_or(u64::MAX);
        let bank_deleted = bundle.meta.as_ref().is_some_and(|m| m.meta.deleted);

        if let Some(meta) = &bundle.meta {
            let mut indexed_meta = meta.clone();
            indexed_meta.meta.hlc = compute_effective_memory_bank_hlc(
                Some(&meta.meta.hlc),
                bundle.core.as_ref().map(|c| c.meta.hlc.as_str()),
                &bundle.episodes,
            );
            upsert_memory_bank(&tx, &indexed_meta, active_core_count, active_episode_count)?;
            memory_banks_count += 1;
        }

        for ep in &bundle.episodes {
            if insert_fts_memory_episode_unchecked(&tx, &bundle.bank_id, ep, !bank_deleted)? {
                memory_episodes_indexed += 1;
            }
        }
    }

    let mut chats_count = 0usize;
    let mut messages_indexed = 0usize;
    for bundle in &chat_bundles {
        let active_msg_count =
            u64::try_from(bundle.messages.iter().filter(|msg| !msg.deleted).count())
                .unwrap_or(u64::MAX);

        let chat_deleted = bundle.meta.as_ref().is_some_and(|meta| meta.meta.deleted);

        if let Some(meta) = &bundle.meta {
            let mut indexed_meta = meta.clone();
            indexed_meta.meta.hlc =
                compute_effective_chat_hlc(Some(&meta.meta.hlc), &bundle.messages);
            upsert_chat_meta(&tx, &indexed_meta, active_msg_count)?;
            chats_count += 1;
        }

        for msg in &bundle.messages {
            if insert_fts_message_unchecked(&tx, &bundle.chat_id, msg, !chat_deleted)? {
                messages_indexed += 1;
            }
        }
    }

    let mut group_chats_count = 0usize;
    for bundle in &group_bundles {
        let active_msg_count =
            u64::try_from(bundle.messages.iter().filter(|msg| !msg.deleted).count())
                .unwrap_or(u64::MAX);

        let group_deleted = bundle.meta.as_ref().is_some_and(|meta| meta.meta.deleted);

        if let Some(meta) = &bundle.meta {
            let mut indexed_meta = meta.clone();
            indexed_meta.meta.hlc =
                compute_effective_chat_hlc(Some(&meta.meta.hlc), &bundle.messages);
            upsert_group_chat_meta(&tx, &indexed_meta, active_msg_count)?;
            group_chats_count += 1;
        }

        for msg in &bundle.messages {
            if insert_fts_message_unchecked(&tx, &bundle.group_id, msg, !group_deleted)? {
                messages_indexed += 1;
            }
        }
    }

    for conflict in &conflict_files {
        upsert_conflict(
            &tx,
            &ConflictIndexRow {
                file_name: conflict.file_name.clone(),
                entity_type: conflict.entity_type.clone(),
                entity_id: conflict.entity_id.clone(),
                rel_path: conflict.rel_path.clone(),
                detected_at: rebuilt_at.clone(),
            },
        )?;
    }

    write_index_meta(&tx, &rebuilt_at)?;

    tx.commit().map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.index.commit_failed",
            format!("failed to commit rebuild transaction: {err}"),
            false,
        )
    })?;

    Ok(RebuildStats {
        characters: characters.len(),
        personas: personas.len(),
        world_infos: world_infos.len(),
        presets: presets.len(),
        chats: chats_count,
        group_chats: group_chats_count,
        messages_indexed,
        memory_backends: memory_backends.len(),
        memory_banks: memory_banks_count,
        memory_episodes_indexed,
        conflicts: conflict_files.len(),
        rebuilt_at,
    })
}
