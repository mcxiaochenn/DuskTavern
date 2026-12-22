//! Authoritative local storage engine (`vault/`, `blobs/`, `local/view_state.json`, and
//! rebuildable `local/index.db`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1 & §4:
//! - Every business read of entity details goes directly to `vault/`.
//! - Every mutation persists atomically to `vault/` before updating `local/index.db`.
//! - `local/index.db` is strictly a derived cache that self-heals automatically on [`StorageEngine::open`]
//!   whenever missing, corrupted, or schema-upgraded.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::domain::{
    CharacterEntity, ChatMessage, ChatMetaEntity, DuskError, DuskErrorCode, GroupChatMetaEntity,
    PersonaEntity, PresetEntity, WorldInfoEntity,
};

pub mod blobs;
pub mod index_db;
pub mod rebuilder;
pub mod vault;
pub mod view_state;

pub use index_db::{
    CharacterIndexRow, ChatIndexRow, ChatKind, ConflictIndexRow, MessageSearchHit, PersonaIndexRow,
    PresetIndexRow, WorldInfoIndexRow, INDEX_DB_FILE_NAME, INDEX_SCHEMA_VERSION,
};
pub use rebuilder::RebuildStats;
pub use vault::{
    ConflictFileEntry, VaultEncryptionEnvelope, VaultMeta, DEFAULT_GC_EPOCH, VAULT_FORMAT_VERSION,
};
pub use view_state::{ChatViewState, ViewState, VIEW_STATE_FILE_NAME, VIEW_STATE_SCHEMA_VERSION};

/// Thread-safe local storage coordinator for `vault/` files and `local/index.db`.
pub struct StorageEngine {
    vault_root: PathBuf,
    local_root: PathBuf,
    /// Serializes vault mutations and SQLite index access to prevent concurrent JSONL/index races.
    index: Mutex<Connection>,
    /// Dedicated lock for atomic read-modify-write updates to `local/view_state.json`.
    /// Never nested with `index` lock.
    view_state_lock: Mutex<()>,
}

impl StorageEngine {
    /// Opens the storage engine, initializing `vault/` + `local/` directories and `vault/meta/vault.json`.
    ///
    /// Automatically detects missing, corrupted, or outdated `local/index.db` and runs
    /// [`rebuilder::rebuild_index_from_vault`] to restore full index parity.
    pub fn open(vault_dir: PathBuf, local_dir: PathBuf) -> Result<Self, DuskError> {
        let _meta = vault::ensure_vault_layout(&vault_dir, &local_dir)?;
        let (mut conn, needs_rebuild) = index_db::open_or_prepare_connection(&local_dir)?;

        if needs_rebuild {
            rebuilder::rebuild_index_from_vault(&vault_dir, &mut conn)?;
        }

        Ok(Self {
            vault_root: vault_dir,
            local_root: local_dir,
            index: Mutex::new(conn),
            view_state_lock: Mutex::new(()),
        })
    }

    /// Returns the authoritative `vault/` root directory.
    pub fn vault_root(&self) -> &Path {
        &self.vault_root
    }

    /// Returns the non-synced `local/` root directory.
    pub fn local_root(&self) -> &Path {
        &self.local_root
    }

    /// Reads and validates `vault/meta/vault.json`.
    pub fn vault_meta(&self) -> Result<VaultMeta, DuskError> {
        vault::load_vault_meta(&self.vault_root)
    }

    fn lock_index(&self) -> Result<MutexGuard<'_, Connection>, DuskError> {
        self.index.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.lock_poisoned",
                "internal storage index mutex poisoned",
                false,
            )
        })
    }

    fn lock_view_state(&self) -> Result<MutexGuard<'_, ()>, DuskError> {
        self.view_state_lock.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.lock_poisoned",
                "internal view_state mutex poisoned",
                false,
            )
        })
    }

    // -------------------------------------------------------------------------
    // Content-Addressed Blobs (`vault/blobs/`)
    // -------------------------------------------------------------------------

    /// Stores immutable bytes under `vault/blobs/<sha256[0..2]>/<sha256>.<ext>` with deduplication.
    ///
    /// Returns the canonical relative path `"blobs/xx/xxx.ext"`.
    pub fn put_blob(&self, bytes: &[u8], ext: &str) -> Result<String, DuskError> {
        blobs::put_blob(&self.vault_root, bytes, ext)
    }

    /// Loads and SHA-256 verifies a blob by canonical relative path `"blobs/xx/xxx.ext"`.
    pub fn get_blob(&self, rel_path: &str) -> Result<Vec<u8>, DuskError> {
        blobs::get_blob(&self.vault_root, rel_path)
    }

    /// Returns `true` if the canonical blob path exists on disk.
    pub fn blob_exists(&self, rel_path: &str) -> Result<bool, DuskError> {
        blobs::blob_exists(&self.vault_root, rel_path)
    }

    // -------------------------------------------------------------------------
    // Characters (`vault/characters/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a character entity to `vault/` and updates `idx_characters`.
    pub fn save_character(&self, entity: &CharacterEntity) -> Result<(), DuskError> {
        let conn = self.lock_index()?;
        vault::save_character(&self.vault_root, entity)?;
        index_db::upsert_character(&conn, entity)
    }

    /// Loads a full character entity directly from `vault/characters/<id>.json`.
    pub fn load_character(&self, id: &str) -> Result<CharacterEntity, DuskError> {
        vault::load_character(&self.vault_root, id)
    }

    /// Lists character projections from `local/index.db`.
    pub fn list_characters_index(
        &self,
        include_deleted: bool,
    ) -> Result<Vec<CharacterIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_characters(&conn, include_deleted)
    }

    // -------------------------------------------------------------------------
    // Personas (`vault/personas/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a persona entity to `vault/` and updates `idx_personas`.
    pub fn save_persona(&self, entity: &PersonaEntity) -> Result<(), DuskError> {
        let conn = self.lock_index()?;
        vault::save_persona(&self.vault_root, entity)?;
        index_db::upsert_persona(&conn, entity)
    }

    /// Loads a full persona entity directly from `vault/personas/<id>.json`.
    pub fn load_persona(&self, id: &str) -> Result<PersonaEntity, DuskError> {
        vault::load_persona(&self.vault_root, id)
    }

    /// Lists persona projections from `local/index.db`.
    pub fn list_personas_index(
        &self,
        include_deleted: bool,
    ) -> Result<Vec<PersonaIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_personas(&conn, include_deleted)
    }

    // -------------------------------------------------------------------------
    // World Info (`vault/world_info/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a world info book to `vault/` and updates `idx_world_info`.
    pub fn save_world_info(&self, entity: &WorldInfoEntity) -> Result<(), DuskError> {
        let conn = self.lock_index()?;
        vault::save_world_info(&self.vault_root, entity)?;
        index_db::upsert_world_info(&conn, entity)
    }

    /// Loads a full world info book directly from `vault/world_info/<id>.json`.
    pub fn load_world_info(&self, id: &str) -> Result<WorldInfoEntity, DuskError> {
        vault::load_world_info(&self.vault_root, id)
    }

    /// Lists world info projections from `local/index.db`.
    pub fn list_world_infos_index(
        &self,
        include_deleted: bool,
    ) -> Result<Vec<WorldInfoIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_world_infos(&conn, include_deleted)
    }

    // -------------------------------------------------------------------------
    // Presets (`vault/presets/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a preset entity to `vault/` and updates `idx_presets`.
    pub fn save_preset(&self, entity: &PresetEntity) -> Result<(), DuskError> {
        let conn = self.lock_index()?;
        vault::save_preset(&self.vault_root, entity)?;
        index_db::upsert_preset(&conn, entity)
    }

    /// Loads a full preset entity directly from `vault/presets/<id>.json`.
    pub fn load_preset(&self, id: &str) -> Result<PresetEntity, DuskError> {
        vault::load_preset(&self.vault_root, id)
    }

    /// Lists preset projections from `local/index.db`.
    pub fn list_presets_index(
        &self,
        include_deleted: bool,
    ) -> Result<Vec<PresetIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_presets(&conn, include_deleted)
    }

    // -------------------------------------------------------------------------
    // Single-Character Chats (`vault/chats/<chat_id>/`)
    // -------------------------------------------------------------------------

    /// Atomically saves chat metadata to `vault/chats/<id>/meta.json` and updates `idx_chats`.
    ///
    /// Recomputes derived `message_count` from `messages.jsonl` (if present) and updates
    /// FTS5 entries when toggling soft-delete state.
    pub fn save_chat_meta(&self, entity: &ChatMetaEntity) -> Result<(), DuskError> {
        let mut conn = self.lock_index()?;
        vault::save_chat_meta(&self.vault_root, entity)?;

        let messages = vault::load_chat_messages(&self.vault_root, &entity.meta.id)?;
        let active_msg_count =
            u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);

        let mut effective_hlc = entity.meta.hlc.as_str();
        for msg in &messages {
            if msg.hlc.as_str() > effective_hlc {
                effective_hlc = msg.hlc.as_str();
            }
        }
        let mut indexed_meta = entity.clone();
        indexed_meta.meta.hlc = effective_hlc.to_string();

        let tx = begin_immediate(&mut conn, "save_chat_meta")?;
        index_db::upsert_chat_meta(&tx, &indexed_meta, active_msg_count)?;
        index_db::delete_fts_messages_for_chat(&tx, &entity.meta.id)?;
        if !entity.meta.deleted {
            for msg in &messages {
                if !msg.deleted {
                    index_db::upsert_fts_message(&tx, &entity.meta.id, msg)?;
                }
            }
        }
        commit_tx(tx, "save_chat_meta")
    }

    /// Loads chat metadata directly from `vault/chats/<chat_id>/meta.json`.
    pub fn load_chat_meta(&self, chat_id: &str) -> Result<ChatMetaEntity, DuskError> {
        vault::load_chat_meta(&self.vault_root, chat_id)
    }

    /// Lists chat projections from `local/index.db`.
    pub fn list_chats_index(
        &self,
        character_id: Option<&str>,
        include_deleted: bool,
    ) -> Result<Vec<ChatIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_chats(&conn, character_id, include_deleted)
    }

    /// Appends a message to `vault/chats/<chat_id>/messages.jsonl` and synchronizes FTS5 & stats.
    pub fn append_chat_message(&self, chat_id: &str, msg: &ChatMessage) -> Result<(), DuskError> {
        let mut conn = self.lock_index()?;
        vault::append_chat_message(&self.vault_root, chat_id, msg)?;

        let messages = vault::load_chat_messages(&self.vault_root, chat_id)?;
        let active_msg_count =
            u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);

        let tx = begin_immediate(&mut conn, "append_chat_message")?;
        let chat_deleted = index_db::is_chat_marked_deleted(&tx, chat_id)?;
        if !chat_deleted {
            index_db::upsert_fts_message(&tx, chat_id, msg)?;
        }
        index_db::update_chat_message_stats(&tx, chat_id, active_msg_count, &msg.hlc)?;
        commit_tx(tx, "append_chat_message")
    }

    /// Atomically rewrites `vault/chats/<chat_id>/messages.jsonl` and refreshes FTS5 & stats.
    pub fn rewrite_chat_messages(
        &self,
        chat_id: &str,
        messages: &[ChatMessage],
    ) -> Result<(), DuskError> {
        let mut conn = self.lock_index()?;
        vault::rewrite_chat_messages(&self.vault_root, chat_id, messages)?;

        let deduped = vault::load_chat_messages(&self.vault_root, chat_id)?;
        let active_msg_count =
            u64::try_from(deduped.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);
        let max_hlc = deduped
            .iter()
            .map(|m| m.hlc.as_str())
            .max()
            .unwrap_or_default();

        let tx = begin_immediate(&mut conn, "rewrite_chat_messages")?;
        let chat_deleted = index_db::is_chat_marked_deleted(&tx, chat_id)?;
        index_db::delete_fts_messages_for_chat(&tx, chat_id)?;
        if !chat_deleted {
            for msg in &deduped {
                if !msg.deleted {
                    index_db::upsert_fts_message(&tx, chat_id, msg)?;
                }
            }
        }
        index_db::update_chat_message_stats(&tx, chat_id, active_msg_count, max_hlc)?;
        commit_tx(tx, "rewrite_chat_messages")
    }

    /// Loads all deduplicated messages directly from `vault/chats/<chat_id>/messages.jsonl`.
    pub fn load_chat_messages(&self, chat_id: &str) -> Result<Vec<ChatMessage>, DuskError> {
        vault::load_chat_messages(&self.vault_root, chat_id)
    }

    // -------------------------------------------------------------------------
    // Group Chats (`vault/group_chats/<group_id>/`, reserved schema support)
    // -------------------------------------------------------------------------

    /// Atomically saves group chat metadata to `vault/group_chats/<id>/meta.json` and updates index.
    pub fn save_group_chat_meta(&self, entity: &GroupChatMetaEntity) -> Result<(), DuskError> {
        let mut conn = self.lock_index()?;
        vault::save_group_chat_meta(&self.vault_root, entity)?;

        let messages = vault::load_group_chat_messages(&self.vault_root, &entity.meta.id)?;
        let active_msg_count =
            u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);

        let mut effective_hlc = entity.meta.hlc.as_str();
        for msg in &messages {
            if msg.hlc.as_str() > effective_hlc {
                effective_hlc = msg.hlc.as_str();
            }
        }
        let mut indexed_meta = entity.clone();
        indexed_meta.meta.hlc = effective_hlc.to_string();

        let tx = begin_immediate(&mut conn, "save_group_chat_meta")?;
        index_db::upsert_group_chat_meta(&tx, &indexed_meta, active_msg_count)?;
        index_db::delete_fts_messages_for_chat(&tx, &entity.meta.id)?;
        if !entity.meta.deleted {
            for msg in &messages {
                if !msg.deleted {
                    index_db::upsert_fts_message(&tx, &entity.meta.id, msg)?;
                }
            }
        }
        commit_tx(tx, "save_group_chat_meta")
    }

    /// Loads group chat metadata directly from `vault/group_chats/<group_id>/meta.json`.
    pub fn load_group_chat_meta(&self, group_id: &str) -> Result<GroupChatMetaEntity, DuskError> {
        vault::load_group_chat_meta(&self.vault_root, group_id)
    }

    /// Appends a message to `vault/group_chats/<group_id>/messages.jsonl` and updates index.
    pub fn append_group_chat_message(
        &self,
        group_id: &str,
        msg: &ChatMessage,
    ) -> Result<(), DuskError> {
        let mut conn = self.lock_index()?;
        vault::append_group_chat_message(&self.vault_root, group_id, msg)?;

        let messages = vault::load_group_chat_messages(&self.vault_root, group_id)?;
        let active_msg_count =
            u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);

        let tx = begin_immediate(&mut conn, "append_group_chat_message")?;
        let chat_deleted = index_db::is_chat_marked_deleted(&tx, group_id)?;
        if !chat_deleted {
            index_db::upsert_fts_message(&tx, group_id, msg)?;
        }
        index_db::update_chat_message_stats(&tx, group_id, active_msg_count, &msg.hlc)?;
        commit_tx(tx, "append_group_chat_message")
    }

    /// Loads all deduplicated messages from `vault/group_chats/<group_id>/messages.jsonl`.
    pub fn load_group_chat_messages(&self, group_id: &str) -> Result<Vec<ChatMessage>, DuskError> {
        vault::load_group_chat_messages(&self.vault_root, group_id)
    }

    // -------------------------------------------------------------------------
    // Local View State (`local/view_state.json`)
    // -------------------------------------------------------------------------

    /// Loads the complete local view state (`local/view_state.json`).
    pub fn load_view_state(&self) -> Result<ViewState, DuskError> {
        let _guard = self.lock_view_state()?;
        view_state::load_view_state(&self.local_root)
    }

    /// Returns the local view state override for `chat_id`, if present.
    pub fn get_chat_view_state(&self, chat_id: &str) -> Result<Option<ChatViewState>, DuskError> {
        vault::validate_safe_id(chat_id, "chat_id")?;
        let state = self.load_view_state()?;
        Ok(state.chat(chat_id).cloned())
    }

    /// Atomically updates `active_leaf_msg_id` for `chat_id` in `local/view_state.json`.
    pub fn set_active_leaf(
        &self,
        chat_id: &str,
        leaf_msg_id: Option<String>,
    ) -> Result<(), DuskError> {
        let _guard = self.lock_view_state()?;
        let mut state = view_state::load_view_state(&self.local_root)?;
        state.set_active_leaf(chat_id, leaf_msg_id)?;
        view_state::save_view_state(&self.local_root, &state)
    }

    /// Atomically updates `active_swipe` for `(chat_id, msg_id)` in `local/view_state.json`.
    pub fn set_active_swipe(
        &self,
        chat_id: &str,
        msg_id: &str,
        swipe_index: u32,
    ) -> Result<(), DuskError> {
        let _guard = self.lock_view_state()?;
        let mut state = view_state::load_view_state(&self.local_root)?;
        state.set_active_swipe(chat_id, msg_id, swipe_index)?;
        view_state::save_view_state(&self.local_root, &state)
    }

    // -------------------------------------------------------------------------
    // FTS5 Full-Text Search, Conflicts & Index Rebuild
    // -------------------------------------------------------------------------

    /// Searches all active chat messages via FTS5 (`unicode61`) across the vault.
    pub fn search_messages_fts(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MessageSearchHit>, DuskError> {
        let conn = self.lock_index()?;
        index_db::search_messages_fts(&conn, None, query, limit)
    }

    /// Searches active messages within a single `chat_id` via FTS5 (`unicode61`).
    pub fn search_chat_messages_fts(
        &self,
        chat_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MessageSearchHit>, DuskError> {
        vault::validate_safe_id(chat_id, "chat_id")?;
        let conn = self.lock_index()?;
        index_db::search_messages_fts(&conn, Some(chat_id), query, limit)
    }

    /// Lists indexed conflict archive files from `idx_conflicts`.
    pub fn list_conflicts_index(&self) -> Result<Vec<ConflictIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_conflicts(&conn)
    }

    /// Rebuilds all tables of `local/index.db` losslessly from `vault/`.
    pub fn rebuild_index(&self) -> Result<RebuildStats, DuskError> {
        let mut conn = self.lock_index()?;
        rebuilder::rebuild_index_from_vault(&self.vault_root, &mut conn)
    }
}

fn begin_immediate<'a>(
    conn: &'a mut Connection,
    context: &str,
) -> Result<Transaction<'a>, DuskError> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.index.transaction_failed",
                format!("{context}: failed to begin sqlite transaction: {err}"),
                false,
            )
        })
}

fn commit_tx(tx: Transaction<'_>, context: &str) -> Result<(), DuskError> {
    tx.commit().map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.index.commit_failed",
            format!("{context}: failed to commit sqlite transaction: {err}"),
            false,
        )
    })
}
