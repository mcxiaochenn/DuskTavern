//! Authoritative local storage engine (`vault/`, `blobs/`, `local/view_state.json`, and
//! rebuildable `local/index.db`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1 & §4:
//! - Every business read of entity details goes directly to `vault/`.
//! - Every mutation persists atomically to `vault/` before updating `local/index.db`.
//! - `local/index.db` is strictly a derived cache that self-heals automatically on [`StorageEngine::open`]
//!   whenever missing, corrupted, or schema-upgraded.
//! - Lock ordering is strictly `vault_rw` -> `index` (and `view_state_lock` is never nested),
//!   guaranteeing thread safety across Windows, Linux, and Android without deadlocks.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::domain::{
    CharacterEntity, ChatMessage, ChatMetaEntity, DuskError, DuskErrorCode, GroupChatMetaEntity,
    Hlc, MemoryBackendProfileEntity, MemoryBankMetaEntity, MemoryCoreDocEntity, MemoryEpisode,
    PersonaEntity, PresetEntity, Timestamp, WorldInfoEntity,
};

pub mod audit_log;
pub mod backup;
pub mod blobs;
pub mod fonts;
pub mod index_db;
pub mod rebuilder;
pub mod storage_report;
pub mod usage_ledger;
pub mod vault;
pub mod view_state;

pub use audit_log::{
    sanitize_audit_text, sanitize_endpoint_host, AuditLogEntry, AuditLogPage, AuditLogPolicy,
    AuditLogPruneResult, AuditLogStore, AuditRecordInput, DEFAULT_MAX_ENTRIES,
    DEFAULT_RETENTION_DAYS, MAX_AUDIT_ENTRIES, MAX_RETENTION_DAYS,
};

pub use index_db::{
    CharacterIndexRow, ChatIndexRow, ChatKind, ConflictIndexRow, MemoryBackendIndexRow,
    MemoryBankIndexRow, MemoryEpisodeSearchHit, MessageSearchHit, PersonaIndexRow, PresetIndexRow,
    WorldInfoIndexRow, INDEX_DB_FILE_NAME, INDEX_SCHEMA_VERSION,
};
pub use rebuilder::RebuildStats;
pub use vault::{
    ConflictFileEntry, VaultEncryptionEnvelope, VaultMeta, DEFAULT_GC_EPOCH, VAULT_FORMAT_VERSION,
};
pub use view_state::{
    ChatGenerationOverride, ChatViewState, ViewState, VIEW_STATE_FILE_NAME,
    VIEW_STATE_SCHEMA_VERSION,
};

/// Thread-safe local storage coordinator for `vault/` files and `local/index.db`.
pub struct StorageEngine {
    vault_root: PathBuf,
    local_root: PathBuf,
    /// Coordinates in-process filesystem reads vs atomic writes/appends under `vault/`,
    /// preventing JSONL torn reads and Windows sharing violations during atomic `persist()`.
    vault_rw: RwLock<()>,
    /// Protects `local/index.db`. Always acquired *after* `vault_rw` when both are needed.
    index: Mutex<Connection>,
    /// Dedicated lock for atomic read-modify-write updates to `local/view_state.json`.
    /// Never nested with `vault_rw` or `index`.
    view_state_lock: Mutex<()>,
}

impl StorageEngine {
    /// Opens the storage engine, initializing `vault/` + `local/` directories and `vault/meta/vault.json`.
    ///
    /// Automatically detects missing, corrupted, or outdated `local/index.db` (including orphaned
    /// `-wal`/`-shm` sidecars) and runs [`rebuilder::rebuild_index_from_vault`] to restore full parity.
    pub fn open(vault_dir: PathBuf, local_dir: PathBuf) -> Result<Self, DuskError> {
        let _meta = vault::ensure_vault_layout(&vault_dir, &local_dir)?;
        let (mut conn, needs_rebuild) = index_db::open_or_prepare_connection(&local_dir)?;

        if needs_rebuild {
            rebuilder::rebuild_index_from_vault(&vault_dir, &mut conn)?;
        }

        Ok(Self {
            vault_root: vault_dir,
            local_root: local_dir,
            vault_rw: RwLock::new(()),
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
        let _read = self.read_vault()?;
        vault::load_vault_meta(&self.vault_root)
    }

    /// Validates and atomically persists `vault/meta/vault.json`.
    pub fn save_vault_meta(&self, meta: &VaultMeta) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        vault::save_vault_meta(&self.vault_root, meta)
    }

    pub(crate) fn read_vault(&self) -> Result<RwLockReadGuard<'_, ()>, DuskError> {
        self.vault_rw.read().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.lock_poisoned",
                "internal storage vault rwlock poisoned",
                false,
            )
        })
    }

    pub(crate) fn write_vault(&self) -> Result<RwLockWriteGuard<'_, ()>, DuskError> {
        self.vault_rw.write().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.lock_poisoned",
                "internal storage vault rwlock poisoned",
                false,
            )
        })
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
        let _write = self.write_vault()?;
        blobs::put_blob(&self.vault_root, bytes, ext)
    }

    /// Loads and SHA-256 verifies a blob by canonical relative path `"blobs/xx/xxx.ext"`.
    pub fn get_blob(&self, rel_path: &str) -> Result<Vec<u8>, DuskError> {
        let _read = self.read_vault()?;
        blobs::get_blob(&self.vault_root, rel_path)
    }

    /// Returns `true` if the canonical blob path exists on disk.
    pub fn blob_exists(&self, rel_path: &str) -> Result<bool, DuskError> {
        let _read = self.read_vault()?;
        blobs::blob_exists(&self.vault_root, rel_path)
    }

    // -------------------------------------------------------------------------
    // Characters (`vault/characters/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a character entity to `vault/` and updates `idx_characters`.
    pub fn save_character(&self, entity: &CharacterEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_character(&self.vault_root, entity)?;
        index_db::upsert_character(&conn, entity)
    }

    /// Loads a full character entity directly from `vault/characters/<id>.json`.
    pub fn load_character(&self, id: &str) -> Result<CharacterEntity, DuskError> {
        let _read = self.read_vault()?;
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
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_persona(&self.vault_root, entity)?;
        index_db::upsert_persona(&conn, entity)
    }

    /// Loads a full persona entity directly from `vault/personas/<id>.json`.
    pub fn load_persona(&self, id: &str) -> Result<PersonaEntity, DuskError> {
        let _read = self.read_vault()?;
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
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_world_info(&self.vault_root, entity)?;
        index_db::upsert_world_info(&conn, entity)
    }

    /// Loads a full world info book directly from `vault/world_info/<id>.json`.
    pub fn load_world_info(&self, id: &str) -> Result<WorldInfoEntity, DuskError> {
        let _read = self.read_vault()?;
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
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_preset(&self.vault_root, entity)?;
        index_db::upsert_preset(&conn, entity)
    }

    /// Loads a full preset entity directly from `vault/presets/<id>.json`.
    pub fn load_preset(&self, id: &str) -> Result<PresetEntity, DuskError> {
        let _read = self.read_vault()?;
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
    // Memory Backends (`vault/memory_backends/<id>.json`)
    // -------------------------------------------------------------------------

    /// Atomically saves a memory backend profile to `vault/` and updates `idx_memory_backends`.
    pub fn save_memory_backend(
        &self,
        entity: &MemoryBackendProfileEntity,
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_memory_backend(&self.vault_root, entity)?;
        index_db::upsert_memory_backend(&conn, entity)
    }

    /// Loads a memory backend profile directly from `vault/memory_backends/<id>.json`.
    pub fn load_memory_backend(&self, id: &str) -> Result<MemoryBackendProfileEntity, DuskError> {
        let _read = self.read_vault()?;
        vault::load_memory_backend(&self.vault_root, id)
    }

    /// Lists memory backend projections from `local/index.db`.
    pub fn list_memory_backends_index(
        &self,
        include_deleted: bool,
    ) -> Result<Vec<MemoryBackendIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_memory_backends(&conn, include_deleted)
    }

    // -------------------------------------------------------------------------
    // Memory Banks (`vault/memory_banks/<bank_id>/`)
    // -------------------------------------------------------------------------

    /// Atomically saves memory bank metadata to `vault/memory_banks/<id>/meta.json` and updates index.
    pub fn save_memory_bank_meta(&self, entity: &MemoryBankMetaEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::save_memory_bank_meta(&self.vault_root, entity)?;

        let core_doc = match vault::load_memory_core_doc(&self.vault_root, &entity.meta.id) {
            Ok(doc) => Some(doc),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        let active_core_count = core_doc
            .as_ref()
            .filter(|c| !c.meta.deleted)
            .map(|c| u64::try_from(c.active_facts().len()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        let core_hlc = core_doc.as_ref().map(|c| c.meta.hlc.as_str());

        let tx = begin_immediate(&mut conn, "save_memory_bank_meta")?;
        let existing_deleted = index_db::get_memory_bank_deleted_state(&tx, &entity.meta.id)?;

        match existing_deleted {
            Some(prev_deleted) if prev_deleted == entity.meta.deleted => {
                let (active_ep_count, max_ep_hlc) =
                    index_db::query_memory_bank_episode_stats(&tx, &entity.meta.id)?;
                let mut indexed = entity.clone();
                if let Some(c_hlc) = core_hlc {
                    if c_hlc > indexed.meta.hlc.as_str() {
                        indexed.meta.hlc = c_hlc.to_owned();
                    }
                }
                if let Some(e_hlc) = max_ep_hlc {
                    if e_hlc > indexed.meta.hlc {
                        indexed.meta.hlc = e_hlc;
                    }
                }
                index_db::upsert_memory_bank(&tx, &indexed, active_core_count, active_ep_count)?;
            }
            Some(false) if entity.meta.deleted => {
                index_db::clear_fts_memory_episodes_keeping_map(&tx, &entity.meta.id)?;
                let (active_ep_count, max_ep_hlc) =
                    index_db::query_memory_bank_episode_stats(&tx, &entity.meta.id)?;
                let mut indexed = entity.clone();
                if let Some(c_hlc) = core_hlc {
                    if c_hlc > indexed.meta.hlc.as_str() {
                        indexed.meta.hlc = c_hlc.to_owned();
                    }
                }
                if let Some(e_hlc) = max_ep_hlc {
                    if e_hlc > indexed.meta.hlc {
                        indexed.meta.hlc = e_hlc;
                    }
                }
                index_db::upsert_memory_bank(&tx, &indexed, active_core_count, active_ep_count)?;
            }
            _ => {
                let episodes = vault::load_memory_episodes(&self.vault_root, &entity.meta.id)?;
                let active_ep_count = u64::try_from(episodes.iter().filter(|e| !e.deleted).count())
                    .unwrap_or(u64::MAX);
                let mut indexed = entity.clone();
                indexed.meta.hlc = vault::compute_effective_memory_bank_hlc(
                    Some(&entity.meta.hlc),
                    core_hlc,
                    &episodes,
                );
                index_db::upsert_memory_bank(&tx, &indexed, active_core_count, active_ep_count)?;
                index_db::delete_fts_memory_episodes_for_bank(&tx, &entity.meta.id)?;
                for ep in &episodes {
                    index_db::insert_fts_memory_episode_unchecked(
                        &tx,
                        &entity.meta.id,
                        ep,
                        !entity.meta.deleted,
                    )?;
                }
            }
        }

        commit_tx(tx, "save_memory_bank_meta")
    }

    /// Loads memory bank metadata directly from `vault/memory_banks/<bank_id>/meta.json`.
    pub fn load_memory_bank_meta(&self, bank_id: &str) -> Result<MemoryBankMetaEntity, DuskError> {
        let _read = self.read_vault()?;
        vault::load_memory_bank_meta(&self.vault_root, bank_id)
    }

    /// Lists memory bank projections from `local/index.db`.
    pub fn list_memory_banks_index(
        &self,
        backend_id: Option<&str>,
        include_deleted: bool,
    ) -> Result<Vec<MemoryBankIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_memory_banks(&conn, backend_id, include_deleted)
    }

    /// Atomically saves a core memory document to `vault/memory_banks/<bank_id>/core.json`
    /// and updates `core_count` & `updated_hlc` in `idx_memory_banks`.
    pub fn save_memory_core_doc(&self, entity: &MemoryCoreDocEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        vault::save_memory_core_doc(&self.vault_root, entity)?;
        let active_core_count = if entity.meta.deleted {
            0
        } else {
            u64::try_from(entity.active_facts().len()).unwrap_or(u64::MAX)
        };
        index_db::update_memory_bank_core_stats(
            &conn,
            &entity.meta.id,
            active_core_count,
            &entity.meta.hlc,
        )
    }

    /// Loads a core memory document from `vault/memory_banks/<bank_id>/core.json`.
    pub fn load_memory_core_doc(&self, bank_id: &str) -> Result<MemoryCoreDocEntity, DuskError> {
        let _read = self.read_vault()?;
        vault::load_memory_core_doc(&self.vault_root, bank_id)
    }

    /// Appends a memory episode to `vault/memory_banks/<bank_id>/episodes.jsonl` and updates FTS5.
    pub fn append_memory_episode(
        &self,
        bank_id: &str,
        episode: &MemoryEpisode,
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::append_memory_episode(&self.vault_root, bank_id, episode)?;

        let tx = begin_immediate(&mut conn, "append_memory_episode")?;
        let bank_deleted = index_db::get_memory_bank_deleted_state(&tx, bank_id)? == Some(true);
        index_db::upsert_fts_memory_episode(&tx, bank_id, episode, !bank_deleted)?;
        let (active_ep_count, max_ep_hlc) =
            index_db::query_memory_bank_episode_stats(&tx, bank_id)?;
        let candidate_hlc = max_ep_hlc.as_deref().unwrap_or(episode.hlc.as_str());
        index_db::update_memory_bank_episode_stats(&tx, bank_id, active_ep_count, candidate_hlc)?;
        commit_tx(tx, "append_memory_episode")
    }

    /// Atomically rewrites `vault/memory_banks/<bank_id>/episodes.jsonl` and refreshes FTS5.
    pub fn rewrite_memory_episodes(
        &self,
        bank_id: &str,
        episodes: &[MemoryEpisode],
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::rewrite_memory_episodes(&self.vault_root, bank_id, episodes)?;

        let deduped = vault::load_memory_episodes(&self.vault_root, bank_id)?;
        let meta_hlc = match vault::load_memory_bank_meta(&self.vault_root, bank_id) {
            Ok(meta) => Some(meta.meta.hlc),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        let core_hlc = match vault::load_memory_core_doc(&self.vault_root, bank_id) {
            Ok(core) => Some(core.meta.hlc),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        let active_ep_count =
            u64::try_from(deduped.iter().filter(|e| !e.deleted).count()).unwrap_or(u64::MAX);
        let effective_hlc = vault::compute_effective_memory_bank_hlc(
            meta_hlc.as_deref(),
            core_hlc.as_deref(),
            &deduped,
        );

        let tx = begin_immediate(&mut conn, "rewrite_memory_episodes")?;
        let bank_deleted = index_db::get_memory_bank_deleted_state(&tx, bank_id)? == Some(true);
        index_db::delete_fts_memory_episodes_for_bank(&tx, bank_id)?;
        for ep in &deduped {
            index_db::insert_fts_memory_episode_unchecked(&tx, bank_id, ep, !bank_deleted)?;
        }
        index_db::set_memory_bank_episode_stats(&tx, bank_id, active_ep_count, &effective_hlc)?;
        commit_tx(tx, "rewrite_memory_episodes")
    }

    /// Loads deduplicated memory episodes from `vault/memory_banks/<bank_id>/episodes.jsonl`.
    pub fn load_memory_episodes(&self, bank_id: &str) -> Result<Vec<MemoryEpisode>, DuskError> {
        let _read = self.read_vault()?;
        vault::load_memory_episodes(&self.vault_root, bank_id)
    }

    /// Searches active episodes within a memory bank via FTS5 (`unicode61`).
    pub fn search_memory_episodes_fts(
        &self,
        bank_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryEpisodeSearchHit>, DuskError> {
        vault::validate_safe_id(bank_id, "bank_id")?;
        let conn = self.lock_index()?;
        index_db::search_memory_episodes_fts(&conn, bank_id, query, limit)
    }

    // -------------------------------------------------------------------------
    // Single-Character Chats (`vault/chats/<chat_id>/`)
    // -------------------------------------------------------------------------

    /// Atomically saves chat metadata to `vault/chats/<id>/meta.json` and updates `idx_chats`.
    ///
    /// Avoids reloading `messages.jsonl` or touching FTS5 when the soft-delete flag is unchanged;
    /// synchronizes FTS5 immediately when creating, soft-deleting, or restoring a chat.
    pub fn save_chat_meta(&self, entity: &ChatMetaEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::save_chat_meta(&self.vault_root, entity)?;

        let tx = begin_immediate(&mut conn, "save_chat_meta")?;
        let existing_deleted = index_db::get_chat_deleted_state(&tx, &entity.meta.id)?;

        match existing_deleted {
            Some(prev_deleted) if prev_deleted == entity.meta.deleted => {
                let (active_count, max_msg_hlc) =
                    index_db::query_chat_message_stats(&tx, &entity.meta.id)?;
                let mut indexed_meta = entity.clone();
                if let Some(msg_hlc) = max_msg_hlc {
                    if msg_hlc > indexed_meta.meta.hlc {
                        indexed_meta.meta.hlc = msg_hlc;
                    }
                }
                index_db::upsert_chat_meta(&tx, &indexed_meta, active_count)?;
            }
            Some(false) if entity.meta.deleted => {
                index_db::clear_fts_rows_keeping_map(&tx, &entity.meta.id)?;
                let (active_count, max_msg_hlc) =
                    index_db::query_chat_message_stats(&tx, &entity.meta.id)?;
                let mut indexed_meta = entity.clone();
                if let Some(msg_hlc) = max_msg_hlc {
                    if msg_hlc > indexed_meta.meta.hlc {
                        indexed_meta.meta.hlc = msg_hlc;
                    }
                }
                index_db::upsert_chat_meta(&tx, &indexed_meta, active_count)?;
            }
            _ => {
                let messages = vault::load_chat_messages(&self.vault_root, &entity.meta.id)?;
                let active_msg_count =
                    u64::try_from(messages.iter().filter(|m| !m.deleted).count())
                        .unwrap_or(u64::MAX);
                let mut indexed_meta = entity.clone();
                indexed_meta.meta.hlc =
                    vault::compute_effective_chat_hlc(Some(&entity.meta.hlc), &messages);
                index_db::upsert_chat_meta(&tx, &indexed_meta, active_msg_count)?;
                index_db::delete_fts_messages_for_chat(&tx, &entity.meta.id)?;
                for msg in &messages {
                    index_db::insert_fts_message_unchecked(
                        &tx,
                        &entity.meta.id,
                        msg,
                        !entity.meta.deleted,
                    )?;
                }
            }
        }

        commit_tx(tx, "save_chat_meta")
    }

    /// Loads chat metadata directly from `vault/chats/<chat_id>/meta.json`.
    pub fn load_chat_meta(&self, chat_id: &str) -> Result<ChatMetaEntity, DuskError> {
        let _read = self.read_vault()?;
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

    /// Appends a message to `vault/chats/<chat_id>/messages.jsonl` and synchronizes FTS5 & stats
    /// in $O(\log N)$ time without re-reading the full JSONL stream.
    pub fn append_chat_message(&self, chat_id: &str, msg: &ChatMessage) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::append_chat_message(&self.vault_root, chat_id, msg)?;

        let tx = begin_immediate(&mut conn, "append_chat_message")?;
        let chat_deleted = index_db::get_chat_deleted_state(&tx, chat_id)? == Some(true);
        index_db::upsert_fts_message(&tx, chat_id, msg, !chat_deleted)?;
        let (active_msg_count, max_msg_hlc) = index_db::query_chat_message_stats(&tx, chat_id)?;
        let candidate_hlc = max_msg_hlc.as_deref().unwrap_or(msg.hlc.as_str());
        index_db::update_chat_message_stats(&tx, chat_id, active_msg_count, candidate_hlc)?;
        commit_tx(tx, "append_chat_message")
    }

    /// Atomically rewrites `vault/chats/<chat_id>/messages.jsonl` and refreshes FTS5 & stats
    /// with exact parity against `rebuild_index()`.
    pub fn rewrite_chat_messages(
        &self,
        chat_id: &str,
        messages: &[ChatMessage],
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::rewrite_chat_messages(&self.vault_root, chat_id, messages)?;

        let deduped = vault::load_chat_messages(&self.vault_root, chat_id)?;
        let meta_hlc = match vault::load_chat_meta(&self.vault_root, chat_id) {
            Ok(meta) => Some(meta.meta.hlc),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        let active_msg_count =
            u64::try_from(deduped.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);
        let effective_hlc = vault::compute_effective_chat_hlc(meta_hlc.as_deref(), &deduped);

        let tx = begin_immediate(&mut conn, "rewrite_chat_messages")?;
        let chat_deleted = index_db::get_chat_deleted_state(&tx, chat_id)? == Some(true);
        index_db::delete_fts_messages_for_chat(&tx, chat_id)?;
        for msg in &deduped {
            index_db::insert_fts_message_unchecked(&tx, chat_id, msg, !chat_deleted)?;
        }
        index_db::set_chat_message_stats(&tx, chat_id, active_msg_count, &effective_hlc)?;
        commit_tx(tx, "rewrite_chat_messages")
    }

    /// Loads all deduplicated messages directly from `vault/chats/<chat_id>/messages.jsonl`.
    pub fn load_chat_messages(&self, chat_id: &str) -> Result<Vec<ChatMessage>, DuskError> {
        let _read = self.read_vault()?;
        vault::load_chat_messages(&self.vault_root, chat_id)
    }

    // -------------------------------------------------------------------------
    // Group Chats (`vault/group_chats/<group_id>/`)
    // -------------------------------------------------------------------------

    /// Creates a new group chat directory and `meta.json`, rejecting duplicate IDs
    /// (including collisions with single chats sharing `idx_chats`).
    pub fn create_group_chat(&self, entity: &GroupChatMetaEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::validate_safe_id(&entity.meta.id, "group_id")?;
        let meta_path = self
            .vault_root
            .join(vault::DIR_GROUP_CHATS)
            .join(&entity.meta.id)
            .join(vault::FILE_CHAT_META);
        let single_meta_path = self
            .vault_root
            .join(vault::DIR_CHATS)
            .join(&entity.meta.id)
            .join(vault::FILE_CHAT_META);
        if meta_path.exists()
            || single_meta_path.exists()
            || index_db::get_chat_deleted_state(&conn, &entity.meta.id)?.is_some()
        {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.storage.already_exists",
                format!("chat or group_chat '{}' already exists", entity.meta.id),
                false,
            ));
        }
        vault::save_group_chat_meta(&self.vault_root, entity)?;
        self.sync_group_chat_meta_index_locked(&mut conn, entity)
    }

    /// Atomically saves group chat metadata to `vault/group_chats/<id>/meta.json` and updates index.
    pub fn save_group_chat_meta(&self, entity: &GroupChatMetaEntity) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::save_group_chat_meta(&self.vault_root, entity)?;
        self.sync_group_chat_meta_index_locked(&mut conn, entity)
    }

    fn sync_group_chat_meta_index_locked(
        &self,
        conn: &mut Connection,
        entity: &GroupChatMetaEntity,
    ) -> Result<(), DuskError> {
        let tx = begin_immediate(conn, "save_group_chat_meta")?;
        let existing_deleted = index_db::get_chat_deleted_state(&tx, &entity.meta.id)?;

        match existing_deleted {
            Some(prev_deleted) if prev_deleted == entity.meta.deleted => {
                let (active_count, max_msg_hlc) =
                    index_db::query_chat_message_stats(&tx, &entity.meta.id)?;
                let mut indexed_meta = entity.clone();
                if let Some(msg_hlc) = max_msg_hlc {
                    if msg_hlc > indexed_meta.meta.hlc {
                        indexed_meta.meta.hlc = msg_hlc;
                    }
                }
                index_db::upsert_group_chat_meta(&tx, &indexed_meta, active_count)?;
            }
            Some(false) if entity.meta.deleted => {
                index_db::clear_fts_rows_keeping_map(&tx, &entity.meta.id)?;
                let (active_count, max_msg_hlc) =
                    index_db::query_chat_message_stats(&tx, &entity.meta.id)?;
                let mut indexed_meta = entity.clone();
                if let Some(msg_hlc) = max_msg_hlc {
                    if msg_hlc > indexed_meta.meta.hlc {
                        indexed_meta.meta.hlc = msg_hlc;
                    }
                }
                index_db::upsert_group_chat_meta(&tx, &indexed_meta, active_count)?;
            }
            _ => {
                let messages = vault::load_group_chat_messages(&self.vault_root, &entity.meta.id)?;
                let active_msg_count =
                    u64::try_from(messages.iter().filter(|m| !m.deleted).count())
                        .unwrap_or(u64::MAX);
                let mut indexed_meta = entity.clone();
                indexed_meta.meta.hlc =
                    vault::compute_effective_chat_hlc(Some(&entity.meta.hlc), &messages);
                index_db::upsert_group_chat_meta(&tx, &indexed_meta, active_msg_count)?;
                index_db::delete_fts_messages_for_chat(&tx, &entity.meta.id)?;
                for msg in &messages {
                    index_db::insert_fts_message_unchecked(
                        &tx,
                        &entity.meta.id,
                        msg,
                        !entity.meta.deleted,
                    )?;
                }
            }
        }

        commit_tx(tx, "save_group_chat_meta")
    }

    /// Loads group chat metadata directly from `vault/group_chats/<group_id>/meta.json`.
    pub fn load_group_chat_meta(&self, group_id: &str) -> Result<GroupChatMetaEntity, DuskError> {
        let _read = self.read_vault()?;
        vault::load_group_chat_meta(&self.vault_root, group_id)
    }

    /// Alias of [`Self::load_group_chat_meta`] matching the group chat CRUD surface.
    pub fn get_group_chat_meta(&self, group_id: &str) -> Result<GroupChatMetaEntity, DuskError> {
        self.load_group_chat_meta(group_id)
    }

    /// Lists group chat projections (`kind = 'group'`) from `local/index.db`.
    pub fn list_group_chats(&self, include_deleted: bool) -> Result<Vec<ChatIndexRow>, DuskError> {
        let conn = self.lock_index()?;
        index_db::list_group_chats(&conn, include_deleted)
    }

    /// Marks a group chat as soft-deleted (creating a tombstone with refreshed `content_hash`)
    /// and removes its messages from FTS5 search.
    pub fn soft_delete_group_chat(
        &self,
        group_id: &str,
        hlc: &str,
        now: Timestamp,
    ) -> Result<GroupChatMetaEntity, DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        let mut meta = vault::load_group_chat_meta(&self.vault_root, group_id)?;
        let _ = meta.mark_deleted(hlc, now)?;
        vault::save_group_chat_meta(&self.vault_root, &meta)?;
        self.sync_group_chat_meta_index_locked(&mut conn, &meta)?;
        Ok(meta)
    }

    /// Appends a message to `vault/group_chats/<group_id>/messages.jsonl`, updates derived
    /// `message_count`/`last_message_preview` in `meta.json` (when present), and synchronizes
    /// `idx_chats` & FTS5.
    pub fn append_group_chat_message(
        &self,
        group_id: &str,
        msg: &ChatMessage,
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::append_group_chat_message(&self.vault_root, group_id, msg)?;

        let tx = begin_immediate(&mut conn, "append_group_chat_message")?;
        let existed_in_map: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM idx_message_fts_map WHERE chat_id = ?1 AND msg_id = ?2)",
                rusqlite::params![group_id, msg.id],
                |row| row.get(0),
            )
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.index.sqlite_error",
                    format!("check existing group message in map: {err}"),
                    false,
                )
            })?;
        let chat_deleted = index_db::get_chat_deleted_state(&tx, group_id)? == Some(true);
        index_db::upsert_fts_message(&tx, group_id, msg, !chat_deleted)?;
        let (active_msg_count, max_msg_hlc) = index_db::query_chat_message_stats(&tx, group_id)?;
        let candidate_hlc = max_msg_hlc.as_deref().unwrap_or(msg.hlc.as_str());
        index_db::update_chat_message_stats(&tx, group_id, active_msg_count, candidate_hlc)?;

        // Update derived summary fields in `meta.json` BEFORE committing SQLite so an I/O or
        // parse error rolls back the index transaction instead of leaving partial drift.
        let meta_opt = match vault::load_group_chat_meta(&self.vault_root, group_id) {
            Ok(meta) => Some(meta),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        if let Some(mut meta) = meta_opt {
            let (derived_count, derived_preview) = if !existed_in_map && !msg.deleted {
                (active_msg_count, preview_for_chat_message(msg))
            } else {
                let deduped = vault::load_group_chat_messages(&self.vault_root, group_id)?;
                compute_group_summary(&deduped)
            };
            if meta.data.message_count != derived_count
                || meta.data.last_message_preview != derived_preview
            {
                meta.data.message_count = derived_count;
                meta.data.last_message_preview = derived_preview;
                vault::save_group_chat_meta(&self.vault_root, &meta)?;
            }
        }
        commit_tx(tx, "append_group_chat_message")
    }

    /// Updates an existing message node inside `vault/group_chats/<group_id>/messages.jsonl`,
    /// recomputes derived `message_count`/`last_message_preview` in `meta.json`, and refreshes
    /// `idx_chats` & FTS5 with exact parity against `rebuild_index()`.
    pub fn update_group_chat_message(
        &self,
        group_id: &str,
        msg: &ChatMessage,
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        vault::validate_safe_id(&msg.id, "message_id")?;

        let mut messages = vault::load_group_chat_messages(&self.vault_root, group_id)?;
        let Some(pos) = messages.iter().position(|m| m.id == msg.id) else {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.storage.message_not_found",
                format!("message '{}' not found in group_chat '{group_id}'", msg.id),
                false,
            ));
        };
        let existing = &messages[pos];
        if (msg.hlc.as_str(), msg.rev) < (existing.hlc.as_str(), existing.rev) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.storage.stale_message_revision",
                format!(
                    "cannot overwrite group message '{}' with strictly older (hlc, rev)",
                    msg.id
                ),
                false,
            ));
        }
        messages[pos] = msg.clone();

        self.rewrite_and_sync_group_messages_locked(&mut conn, group_id, &messages)
    }

    /// Atomically rewrites `vault/group_chats/<group_id>/messages.jsonl`, recomputes derived
    /// `message_count`/`last_message_preview` in `meta.json` (when present), and refreshes
    /// FTS5 & stats with exact parity against `rebuild_index()`.
    pub fn rewrite_group_chat_messages(
        &self,
        group_id: &str,
        messages: &[ChatMessage],
    ) -> Result<(), DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;
        self.rewrite_and_sync_group_messages_locked(&mut conn, group_id, messages)
    }

    fn rewrite_and_sync_group_messages_locked(
        &self,
        conn: &mut Connection,
        group_id: &str,
        messages: &[ChatMessage],
    ) -> Result<(), DuskError> {
        vault::rewrite_group_chat_messages(&self.vault_root, group_id, messages)?;

        let deduped = vault::load_group_chat_messages(&self.vault_root, group_id)?;
        let (active_msg_count, last_preview) = compute_group_summary(&deduped);

        let mut meta_opt = match vault::load_group_chat_meta(&self.vault_root, group_id) {
            Ok(meta) => Some(meta),
            Err(err) if err.code == DuskErrorCode::NotFound => None,
            Err(err) => return Err(err),
        };
        let meta_hlc = meta_opt.as_ref().map(|m| m.meta.hlc.clone());
        if let Some(ref mut meta) = meta_opt {
            if meta.data.message_count != active_msg_count
                || meta.data.last_message_preview != last_preview
            {
                meta.data.message_count = active_msg_count;
                meta.data.last_message_preview = last_preview;
                vault::save_group_chat_meta(&self.vault_root, meta)?;
            }
        }
        let effective_hlc = vault::compute_effective_chat_hlc(meta_hlc.as_deref(), &deduped);

        let tx = begin_immediate(conn, "rewrite_group_chat_messages")?;
        let chat_deleted = index_db::get_chat_deleted_state(&tx, group_id)? == Some(true);
        index_db::delete_fts_messages_for_chat(&tx, group_id)?;
        for msg in &deduped {
            index_db::insert_fts_message_unchecked(&tx, group_id, msg, !chat_deleted)?;
        }
        index_db::set_chat_message_stats(&tx, group_id, active_msg_count, &effective_hlc)?;
        commit_tx(tx, "rewrite_group_chat_messages")
    }

    /// Loads all deduplicated messages from `vault/group_chats/<group_id>/messages.jsonl`.
    pub fn load_group_chat_messages(&self, group_id: &str) -> Result<Vec<ChatMessage>, DuskError> {
        let _read = self.read_vault()?;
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

    /// Removes a resolved conflict archive from `vault/conflicts/` and deletes its `idx_conflicts` row.
    pub fn delete_conflict_file_and_index(&self, file_name: &str) -> Result<(), DuskError> {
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
                "error.storage.invalid_conflict_file",
                format!("invalid conflict archive filename '{file_name}'"),
                false,
            ));
        }
        let _write = self.write_vault()?;
        let conn = self.lock_index()?;
        let path = self.vault_root.join(vault::DIR_CONFLICTS).join(file_name);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.storage.invalid_conflict_file",
                    format!("conflict archive '{file_name}' must not be a symlink"),
                    false,
                ));
            }
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.storage.delete_conflict_failed",
                    format!("failed to remove conflict file '{file_name}': {err}"),
                    false,
                ));
            }
        }
        index_db::delete_conflict(&conn, file_name)
    }

    /// Returns the maximum valid persisted [`Hlc`] across all indexed entities and messages.
    pub fn max_persisted_hlc(&self) -> Result<Option<Hlc>, DuskError> {
        let conn = self.lock_index()?;
        index_db::max_persisted_hlc(&conn)
    }

    /// Sets or clears the local reasoning generation override for `chat_id`.
    pub fn set_generation_override(
        &self,
        chat_id: &str,
        override_val: Option<ChatGenerationOverride>,
    ) -> Result<(), DuskError> {
        let _guard = self.lock_view_state()?;
        let mut vs = view_state::load_view_state(&self.local_root)?;
        vs.set_generation_override(chat_id, override_val)?;
        view_state::save_view_state(&self.local_root, &vs)
    }

    /// Atomically swaps `vault_root` with a validated staging directory while holding
    /// `vault_rw` (write) -> `index` locks, rebuilds `local/index.db`, and rolls back
    /// automatically if layout initialization, swap, or index validation fails.
    pub(crate) fn swap_vault_dir_and_rebuild(
        &self,
        stage_dir: &Path,
        backup_old_dir: &Path,
    ) -> Result<RebuildStats, DuskError> {
        let _write = self.write_vault()?;
        let mut conn = self.lock_index()?;

        // Ensure canonical directories exist and validate `vault/meta/vault.json` before swap.
        let _meta = vault::ensure_vault_layout(stage_dir, &self.local_root)?;

        if let Err(err) = std::fs::rename(&self.vault_root, backup_old_dir) {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.swap_failed",
                format!("failed to move existing vault aside: {err}"),
                false,
            ));
        }
        if let Err(err) = std::fs::rename(stage_dir, &self.vault_root) {
            let _ = std::fs::rename(backup_old_dir, &self.vault_root);
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.swap_failed",
                format!("failed to activate restored vault (rolled back): {err}"),
                false,
            ));
        }

        match rebuilder::rebuild_index_from_vault(&self.vault_root, &mut conn) {
            Ok(stats) => {
                let _ = std::fs::remove_dir_all(backup_old_dir);
                Ok(stats)
            }
            Err(err) => {
                // Roll back the invalid restored vault to the preserved original vault.
                let broken_dir = backup_old_dir.with_extension("broken");
                let _ = std::fs::remove_dir_all(&broken_dir);
                if std::fs::rename(&self.vault_root, &broken_dir).is_ok() {
                    let _ = std::fs::rename(backup_old_dir, &self.vault_root);
                    let _ = std::fs::remove_dir_all(&broken_dir);
                    let _ = rebuilder::rebuild_index_from_vault(&self.vault_root, &mut conn);
                }
                Err(err)
            }
        }
    }

    /// Rebuilds `local/index.db` when the caller already holds the exclusive `write_vault` lock.
    pub(crate) fn rebuild_index_under_write_lock(&self) -> Result<RebuildStats, DuskError> {
        let mut conn = self.lock_index()?;
        rebuilder::rebuild_index_from_vault(&self.vault_root, &mut conn)
    }

    /// Runs SQLite WAL checkpoint and `VACUUM` on the rebuildable `local/index.db`.
    pub fn vacuum_index_db(&self) -> Result<(), DuskError> {
        let conn = self.lock_index()?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.index.vacuum_failed",
                    format!("failed to vacuum index.db: {err}"),
                    false,
                )
            })
    }

    /// Rebuilds all tables of `local/index.db` losslessly from `vault/` in $O(N)$ time.
    pub fn rebuild_index(&self) -> Result<RebuildStats, DuskError> {
        let _read = self.read_vault()?;
        let mut conn = self.lock_index()?;
        rebuilder::rebuild_index_from_vault(&self.vault_root, &mut conn)
    }

    /// Incrementally refreshes `local/index.db` for only the supplied vault-relative paths
    /// (with or without leading `"vault/"`), keeping exact parity with [`Self::rebuild_index`].
    pub fn refresh_index_for_paths(&self, rel_paths: &[String]) -> Result<(), DuskError> {
        if rel_paths.is_empty() {
            return Ok(());
        }

        let _read = self.read_vault()?;
        let mut conn = self.lock_index()?;
        let now_str = crate::domain::rfc3339_ms::format_rfc3339_ms(crate::domain::Timestamp::now());

        let mut characters = std::collections::BTreeSet::new();
        let mut personas = std::collections::BTreeSet::new();
        let mut world_infos = std::collections::BTreeSet::new();
        let mut presets = std::collections::BTreeSet::new();
        let mut memory_backends = std::collections::BTreeSet::new();
        let mut memory_banks = std::collections::BTreeSet::new();
        let mut chats = std::collections::BTreeSet::new();
        let mut group_chats = std::collections::BTreeSet::new();
        let mut conflicts = std::collections::BTreeSet::new();

        for raw in rel_paths {
            let trimmed = raw.trim().trim_matches('/');
            let vault_rel = trimmed.strip_prefix("vault/").unwrap_or(trimmed);
            let parts: Vec<&str> = vault_rel.split('/').collect();
            match parts.as_slice() {
                ["characters", file] => {
                    if let Some(id) = file.strip_suffix(".json") {
                        if vault::validate_safe_id(id, "character_id").is_ok() {
                            characters.insert(id.to_owned());
                        }
                    }
                }
                ["personas", file] => {
                    if let Some(id) = file.strip_suffix(".json") {
                        if vault::validate_safe_id(id, "persona_id").is_ok() {
                            personas.insert(id.to_owned());
                        }
                    }
                }
                ["world_info", file] => {
                    if let Some(id) = file.strip_suffix(".json") {
                        if vault::validate_safe_id(id, "world_info_id").is_ok() {
                            world_infos.insert(id.to_owned());
                        }
                    }
                }
                ["presets", file] => {
                    if let Some(id) = file.strip_suffix(".json") {
                        if vault::validate_safe_id(id, "preset_id").is_ok() {
                            presets.insert(id.to_owned());
                        }
                    }
                }
                ["memory_backends", file] => {
                    if let Some(id) = file.strip_suffix(".json") {
                        if vault::validate_safe_id(id, "memory_backend_id").is_ok() {
                            memory_backends.insert(id.to_owned());
                        }
                    }
                }
                ["memory_banks", bank_id, _] => {
                    if vault::validate_safe_id(bank_id, "bank_id").is_ok() {
                        memory_banks.insert((*bank_id).to_owned());
                    }
                }
                ["chats", chat_id, _] => {
                    if vault::validate_safe_id(chat_id, "chat_id").is_ok() {
                        chats.insert((*chat_id).to_owned());
                    }
                }
                ["group_chats", group_id, _] => {
                    if vault::validate_safe_id(group_id, "group_id").is_ok() {
                        group_chats.insert((*group_id).to_owned());
                    }
                }
                ["conflicts", file_name] => {
                    if !file_name.is_empty() && !file_name.starts_with('.') {
                        conflicts.insert((*file_name).to_owned());
                    }
                }
                _ => {}
            }
        }

        let tx = begin_immediate(&mut conn, "refresh_index_for_paths")?;

        for id in characters {
            let path = self
                .vault_root
                .join(vault::DIR_CHARACTERS)
                .join(format!("{id}.json"));
            if path.is_file() {
                let entity = vault::load_character(&self.vault_root, &id)?;
                index_db::upsert_character(&tx, &entity)?;
            } else {
                index_db::delete_character(&tx, &id)?;
            }
        }

        for id in personas {
            let path = self
                .vault_root
                .join(vault::DIR_PERSONAS)
                .join(format!("{id}.json"));
            if path.is_file() {
                let entity = vault::load_persona(&self.vault_root, &id)?;
                index_db::upsert_persona(&tx, &entity)?;
            } else {
                index_db::delete_persona(&tx, &id)?;
            }
        }

        for id in world_infos {
            let path = self
                .vault_root
                .join(vault::DIR_WORLD_INFO)
                .join(format!("{id}.json"));
            if path.is_file() {
                let entity = vault::load_world_info(&self.vault_root, &id)?;
                index_db::upsert_world_info(&tx, &entity)?;
            } else {
                index_db::delete_world_info(&tx, &id)?;
            }
        }

        for id in presets {
            let path = self
                .vault_root
                .join(vault::DIR_PRESETS)
                .join(format!("{id}.json"));
            if path.is_file() {
                let entity = vault::load_preset(&self.vault_root, &id)?;
                index_db::upsert_preset(&tx, &entity)?;
            } else {
                index_db::delete_preset(&tx, &id)?;
            }
        }

        for id in memory_backends {
            let path = self
                .vault_root
                .join(vault::DIR_MEMORY_BACKENDS)
                .join(format!("{id}.json"));
            if path.is_file() {
                let entity = vault::load_memory_backend(&self.vault_root, &id)?;
                index_db::upsert_memory_backend(&tx, &entity)?;
            } else {
                index_db::delete_memory_backend(&tx, &id)?;
            }
        }

        for bank_id in memory_banks {
            let dir = self.vault_root.join(vault::DIR_MEMORY_BANKS).join(&bank_id);
            let meta_path = dir.join(vault::FILE_MEMORY_META);
            let core_path = dir.join(vault::FILE_MEMORY_CORE);
            let core = if core_path.is_file() {
                Some(vault::load_memory_core_doc(&self.vault_root, &bank_id)?)
            } else {
                None
            };
            let episodes = if dir.is_dir() {
                vault::load_memory_episodes(&self.vault_root, &bank_id)?
            } else {
                Vec::new()
            };
            let active_core_count = core
                .as_ref()
                .filter(|c| !c.meta.deleted)
                .map(|c| u64::try_from(c.active_facts().len()).unwrap_or(u64::MAX))
                .unwrap_or(0);
            let active_ep_count =
                u64::try_from(episodes.iter().filter(|e| !e.deleted).count()).unwrap_or(u64::MAX);
            let bank_deleted = if meta_path.is_file() {
                let mut meta = vault::load_memory_bank_meta(&self.vault_root, &bank_id)?;
                let deleted = meta.meta.deleted;
                meta.meta.hlc = vault::compute_effective_memory_bank_hlc(
                    Some(&meta.meta.hlc),
                    core.as_ref().map(|c| c.meta.hlc.as_str()),
                    &episodes,
                );
                index_db::upsert_memory_bank(&tx, &meta, active_core_count, active_ep_count)?;
                deleted
            } else {
                index_db::delete_memory_bank(&tx, &bank_id)?;
                false
            };
            index_db::delete_fts_memory_episodes_for_bank(&tx, &bank_id)?;
            for ep in &episodes {
                index_db::insert_fts_memory_episode_unchecked(&tx, &bank_id, ep, !bank_deleted)?;
            }
        }

        for chat_id in chats {
            let dir = self.vault_root.join(vault::DIR_CHATS).join(&chat_id);
            let meta_path = dir.join(vault::FILE_CHAT_META);
            let messages = if dir.is_dir() {
                vault::load_chat_messages(&self.vault_root, &chat_id)?
            } else {
                Vec::new()
            };
            let active_msg_count =
                u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);
            let chat_deleted = if meta_path.is_file() {
                let mut meta = vault::load_chat_meta(&self.vault_root, &chat_id)?;
                let deleted = meta.meta.deleted;
                meta.meta.hlc = vault::compute_effective_chat_hlc(Some(&meta.meta.hlc), &messages);
                index_db::upsert_chat_meta(&tx, &meta, active_msg_count)?;
                deleted
            } else {
                index_db::delete_chat_meta(&tx, &chat_id)?;
                false
            };
            index_db::delete_fts_messages_for_chat(&tx, &chat_id)?;
            for msg in &messages {
                index_db::insert_fts_message_unchecked(&tx, &chat_id, msg, !chat_deleted)?;
            }
        }

        for group_id in group_chats {
            let dir = self.vault_root.join(vault::DIR_GROUP_CHATS).join(&group_id);
            let meta_path = dir.join(vault::FILE_CHAT_META);
            let messages = if dir.is_dir() {
                vault::load_group_chat_messages(&self.vault_root, &group_id)?
            } else {
                Vec::new()
            };
            let active_msg_count =
                u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);
            let group_deleted = if meta_path.is_file() {
                let mut meta = vault::load_group_chat_meta(&self.vault_root, &group_id)?;
                let deleted = meta.meta.deleted;
                meta.meta.hlc = vault::compute_effective_chat_hlc(Some(&meta.meta.hlc), &messages);
                index_db::upsert_group_chat_meta(&tx, &meta, active_msg_count)?;
                deleted
            } else {
                index_db::delete_chat_meta(&tx, &group_id)?;
                false
            };
            index_db::delete_fts_messages_for_chat(&tx, &group_id)?;
            for msg in &messages {
                index_db::insert_fts_message_unchecked(&tx, &group_id, msg, !group_deleted)?;
            }
        }

        for file_name in conflicts {
            let path = self.vault_root.join(vault::DIR_CONFLICTS).join(&file_name);
            let is_valid_ext = file_name.ends_with(".json") || file_name.ends_with(".jsonl");
            let is_regular = std::fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_file() && !m.file_type().is_symlink())
                .unwrap_or(false);
            if is_valid_ext && is_regular {
                let (entity_type, entity_id) = vault::parse_conflict_filename(&file_name);
                index_db::upsert_conflict(
                    &tx,
                    &index_db::ConflictIndexRow {
                        rel_path: format!("{}/{file_name}", vault::DIR_CONFLICTS),
                        file_name,
                        entity_type,
                        entity_id,
                        detected_at: now_str.clone(),
                    },
                )?;
            } else {
                index_db::delete_conflict(&tx, &file_name)?;
            }
        }

        commit_tx(tx, "refresh_index_for_paths")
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

const PREVIEW_MAX_CHARS: usize = 120;

fn preview_for_chat_message(msg: &ChatMessage) -> String {
    let Some(swipe) = msg.active_swipe_ref() else {
        return String::new();
    };
    let source = if !swipe.content.trim().is_empty() {
        swipe.content.as_str()
    } else if let Some(reasoning) = swipe
        .reasoning
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        reasoning
    } else {
        return String::new();
    };
    let collapsed: String = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(PREVIEW_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn compute_group_summary(messages: &[ChatMessage]) -> (u64, String) {
    let active_count =
        u64::try_from(messages.iter().filter(|m| !m.deleted).count()).unwrap_or(u64::MAX);
    let last_preview = messages
        .iter()
        .rev()
        .find(|m| !m.deleted)
        .map(preview_for_chat_message)
        .unwrap_or_default();
    (active_count, last_preview)
}
