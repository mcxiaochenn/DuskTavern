//! Rebuildable local SQLite + FTS5 index (`local/index.db`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §4:
//! `local/index.db` is strictly a derived query/search cache. It can be deleted at any time
//! and losslessly reconstructed from `vault/` via [`crate::storage::rebuilder`].

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::domain::{
    CharacterEntity, ChatMessage, ChatMetaEntity, DuskError, DuskErrorCode, ExtractionMode,
    GroupChatMetaEntity, GroupMember, MemoryBackendKind, MemoryBackendProfileEntity,
    MemoryBankMetaEntity, MemoryEpisode, PersonaEntity, PresetEntity, WorldInfoEntity,
};

/// File name of the derived SQLite index inside `local/`.
pub const INDEX_DB_FILE_NAME: &str = "index.db";

/// Current schema version of `local/index.db`. Bumping triggers automatic full rebuild on open.
pub const INDEX_SCHEMA_VERSION: u32 = 2;

const META_KEY_SCHEMA_VERSION: &str = "index_schema_version";
const META_KEY_LAST_REBUILT_AT: &str = "last_rebuilt_at";

const REQUIRED_TABLES: &[&str] = &[
    "meta_index_info",
    "idx_characters",
    "idx_chats",
    "idx_world_info",
    "idx_presets",
    "idx_personas",
    "idx_memory_backends",
    "idx_memory_banks",
    "idx_memory_episodes_fts_map",
    "fts_memory_episodes",
    "idx_message_fts_map",
    "fts_messages",
    "idx_conflicts",
];

/// Projection row returned from `idx_characters`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterIndexRow {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub avatar_blob: Option<String>,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Projection row returned from `idx_personas`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaIndexRow {
    pub id: String,
    pub name: String,
    pub avatar_blob: Option<String>,
    pub is_default: bool,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Projection row returned from `idx_world_info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldInfoIndexRow {
    pub id: String,
    pub name: String,
    pub entry_count: u64,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Projection row returned from `idx_presets`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetIndexRow {
    pub id: String,
    pub name: String,
    pub model_id: String,
    pub provider_profile_ref: String,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Kind discriminator in `idx_chats`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    Single,
    Group,
}

impl ChatKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Group => "group",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DuskError> {
        match raw {
            "single" => Ok(Self::Single),
            "group" => Ok(Self::Group),
            other => Err(DuskError::new(
                DuskErrorCode::IndexCorrupted,
                "error.index.invalid_chat_kind",
                format!("unexpected chat kind '{other}' in idx_chats"),
                false,
            )),
        }
    }
}

/// Projection row returned from `idx_chats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatIndexRow {
    pub id: String,
    pub kind: ChatKind,
    pub title: String,
    pub primary_char_id: Option<String>,
    pub message_count: u64,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Projection row returned from `idx_conflicts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictIndexRow {
    pub file_name: String,
    pub entity_type: String,
    pub entity_id: String,
    pub rel_path: String,
    pub detected_at: String,
}

/// Ranked full-text search hit returned from `fts_messages`.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageSearchHit {
    pub chat_id: String,
    pub msg_id: String,
    pub speaker_name: String,
    pub snippet: String,
    pub rank: f64,
}

/// Projection row returned from `idx_memory_backends`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryBackendIndexRow {
    pub id: String,
    pub name: String,
    pub kind: MemoryBackendKind,
    pub base_url: Option<String>,
    pub enabled: bool,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Projection row returned from `idx_memory_banks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryBankIndexRow {
    pub id: String,
    pub name: String,
    pub backend_id: String,
    pub namespace: String,
    pub extraction_mode: ExtractionMode,
    pub core_count: u64,
    pub episode_count: u64,
    pub updated_hlc: String,
    pub deleted: bool,
}

/// Ranked FTS5 recall hit returned from `fts_memory_episodes`.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryEpisodeSearchHit {
    pub bank_id: String,
    pub episode_id: String,
    pub content: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub created_at: String,
    pub rank: f64,
}

/// Returns the path to `local/index.db`.
pub fn index_db_path(local_root: &Path) -> PathBuf {
    local_root.join(INDEX_DB_FILE_NAME)
}

fn map_sqlite_err(err: rusqlite::Error, context: &str) -> DuskError {
    let code = match err {
        rusqlite::Error::SqliteFailure(sqlite_err, _)
            if matches!(
                sqlite_err.code,
                rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
            ) =>
        {
            DuskErrorCode::IndexCorrupted
        }
        _ => DuskErrorCode::IoFailure,
    };
    DuskError::new(
        code,
        "error.index.sqlite_error",
        format!("{context}: {err}"),
        false,
    )
}

fn configure_connection(conn: &Connection) -> Result<(), DuskError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|err| map_sqlite_err(err, "configure sqlite pragmas"))
}

fn remove_file_ignoring_not_found(path: &Path) -> Result<(), DuskError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(DuskError::new(
            DuskErrorCode::IoFailure,
            "error.index.cleanup_failed",
            format!(
                "failed to remove stale index file '{}': {err}",
                path.display()
            ),
            false,
        )),
    }
}

fn remove_db_files(db_path: &Path) -> Result<(), DuskError> {
    remove_file_ignoring_not_found(db_path)?;
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    remove_file_ignoring_not_found(&PathBuf::from(wal))?;
    let mut shm = db_path.as_os_str().to_os_string();
    shm.push("-shm");
    remove_file_ignoring_not_found(&PathBuf::from(shm))?;
    Ok(())
}

fn check_existing_index_healthy(conn: &Connection) -> bool {
    let quick_check: Result<String, _> =
        conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0));
    match quick_check {
        Ok(ref status) if status.eq_ignore_ascii_case("ok") => {}
        _ => return false,
    }

    for table in REQUIRED_TABLES {
        let exists: Result<Option<String>, _> = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .optional();
        if !matches!(exists, Ok(Some(_))) {
            return false;
        }
    }

    let stored_version: Result<Option<String>, _> = conn
        .query_row(
            "SELECT value FROM meta_index_info WHERE key = ?1",
            params![META_KEY_SCHEMA_VERSION],
            |row| row.get(0),
        )
        .optional();
    match stored_version {
        Ok(Some(v)) => v.parse::<u32>().ok() == Some(INDEX_SCHEMA_VERSION),
        _ => false,
    }
}

/// Opens `local/index.db`, automatically recreating a corrupted file or cleaning orphaned
/// `-wal`/`-shm` sidecars if needed.
///
/// Returns `(connection, needs_rebuild)` where `needs_rebuild == true` whenever the
/// database was missing, corrupted, incomplete, or had an outdated schema version.
pub fn open_or_prepare_connection(local_root: &Path) -> Result<(Connection, bool), DuskError> {
    let db_path = index_db_path(local_root);
    let existed = db_path.is_file();

    if existed {
        match Connection::open(&db_path) {
            Ok(conn) => {
                if configure_connection(&conn).is_ok() && check_existing_index_healthy(&conn) {
                    return Ok((conn, false));
                }
                // Close handle before deleting corrupted database files (required on Windows).
                drop(conn);
                remove_db_files(&db_path)?;
            }
            Err(_) => {
                remove_db_files(&db_path)?;
            }
        }
    } else {
        // Ensure orphaned `-wal`/`-shm` files left behind after deleting `index.db` cannot corrupt a fresh DB.
        remove_db_files(&db_path)?;
    }

    let conn = Connection::open(&db_path)
        .map_err(|err| map_sqlite_err(err, "open fresh local/index.db"))?;
    configure_connection(&conn)?;
    init_schema(&conn)?;
    Ok((conn, true))
}

/// Creates all required index tables and FTS5 virtual table if absent.
pub fn init_schema(conn: &Connection) -> Result<(), DuskError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta_index_info (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS idx_characters (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            tags_json TEXT NOT NULL,
            avatar_blob TEXT,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_characters_active_hlc
            ON idx_characters (deleted, updated_hlc DESC);

        CREATE TABLE IF NOT EXISTS idx_chats (
            id TEXT PRIMARY KEY NOT NULL,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            primary_char_id TEXT,
            message_count INTEGER NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_chats_char_hlc
            ON idx_chats (deleted, primary_char_id, updated_hlc DESC);

        CREATE TABLE IF NOT EXISTS idx_world_info (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            entry_count INTEGER NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS idx_presets (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            model_id TEXT NOT NULL,
            provider_profile_ref TEXT NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS idx_personas (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            avatar_blob TEXT,
            is_default INTEGER NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS idx_memory_backends (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            base_url TEXT,
            enabled INTEGER NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS idx_memory_banks (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            backend_id TEXT NOT NULL,
            namespace TEXT NOT NULL,
            extraction_mode TEXT NOT NULL,
            core_count INTEGER NOT NULL,
            episode_count INTEGER NOT NULL,
            updated_hlc TEXT NOT NULL,
            deleted INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_memory_banks_backend
            ON idx_memory_banks (deleted, backend_id, updated_hlc DESC);

        CREATE TABLE IF NOT EXISTS idx_memory_episodes_fts_map (
            bank_id TEXT NOT NULL,
            episode_id TEXT NOT NULL,
            fts_rowid INTEGER,
            hlc TEXT NOT NULL,
            rev INTEGER NOT NULL,
            importance INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            deleted INTEGER NOT NULL,
            PRIMARY KEY (bank_id, episode_id)
        );
        CREATE INDEX IF NOT EXISTS idx_memory_episodes_map_bank
            ON idx_memory_episodes_fts_map (bank_id, deleted);

        CREATE VIRTUAL TABLE IF NOT EXISTS fts_memory_episodes USING fts5(
            bank_id UNINDEXED,
            episode_id UNINDEXED,
            tags,
            content,
            tokenize='unicode61'
        );

        CREATE TABLE IF NOT EXISTS idx_message_fts_map (
            chat_id TEXT NOT NULL,
            msg_id TEXT NOT NULL,
            fts_rowid INTEGER,
            hlc TEXT NOT NULL,
            rev INTEGER NOT NULL,
            deleted INTEGER NOT NULL,
            PRIMARY KEY (chat_id, msg_id)
        );
        CREATE INDEX IF NOT EXISTS idx_message_fts_map_chat
            ON idx_message_fts_map (chat_id, deleted);

        CREATE VIRTUAL TABLE IF NOT EXISTS fts_messages USING fts5(
            chat_id UNINDEXED,
            msg_id UNINDEXED,
            speaker_name,
            content,
            tokenize='unicode61'
        );

        CREATE TABLE IF NOT EXISTS idx_conflicts (
            file_name TEXT PRIMARY KEY NOT NULL,
            entity_type TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            rel_path TEXT NOT NULL,
            detected_at TEXT NOT NULL
        );",
    )
    .map_err(|err| map_sqlite_err(err, "initialize local/index.db schema"))
}

/// Clears all index tables inside an active transaction prior to full rebuild.
pub fn clear_all_index_tables(tx: &Transaction<'_>) -> Result<(), DuskError> {
    tx.execute_batch(
        "DELETE FROM idx_characters;
         DELETE FROM idx_chats;
         DELETE FROM idx_world_info;
         DELETE FROM idx_presets;
         DELETE FROM idx_personas;
         DELETE FROM idx_memory_backends;
         DELETE FROM idx_memory_banks;
         DELETE FROM idx_memory_episodes_fts_map;
         DELETE FROM fts_memory_episodes;
         DELETE FROM idx_message_fts_map;
         DELETE FROM fts_messages;
         DELETE FROM idx_conflicts;
         DELETE FROM meta_index_info;",
    )
    .map_err(|err| map_sqlite_err(err, "clear index tables for rebuild"))
}

/// Records `index_schema_version` and `last_rebuilt_at` in `meta_index_info`.
pub fn write_index_meta(tx: &Transaction<'_>, rebuilt_at: &str) -> Result<(), DuskError> {
    tx.execute(
        "INSERT OR REPLACE INTO meta_index_info (key, value) VALUES (?1, ?2)",
        params![META_KEY_SCHEMA_VERSION, INDEX_SCHEMA_VERSION.to_string()],
    )
    .map_err(|err| map_sqlite_err(err, "write index_schema_version"))?;

    tx.execute(
        "INSERT OR REPLACE INTO meta_index_info (key, value) VALUES (?1, ?2)",
        params![META_KEY_LAST_REBUILT_AT, rebuilt_at],
    )
    .map_err(|err| map_sqlite_err(err, "write last_rebuilt_at"))?;

    Ok(())
}

/// Reads a key from `meta_index_info`.
pub fn read_index_meta(conn: &Connection, key: &str) -> Result<Option<String>, DuskError> {
    conn.query_row(
        "SELECT value FROM meta_index_info WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|err| map_sqlite_err(err, "read meta_index_info"))
}

/// Upserts a character projection row into `idx_characters`.
pub fn upsert_character(conn: &Connection, entity: &CharacterEntity) -> Result<(), DuskError> {
    let tags_json = serde_json::to_string(&entity.data.tags).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.index.serialize_tags",
            format!("failed to serialize character tags: {err}"),
            false,
        )
    })?;

    conn.execute(
        "INSERT OR REPLACE INTO idx_characters
            (id, name, tags_json, avatar_blob, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            entity.meta.id,
            entity.data.name,
            tags_json,
            entity.data.avatar_blob,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_characters"))?;
    Ok(())
}

/// Upserts a persona projection row into `idx_personas`.
pub fn upsert_persona(conn: &Connection, entity: &PersonaEntity) -> Result<(), DuskError> {
    conn.execute(
        "INSERT OR REPLACE INTO idx_personas
            (id, name, avatar_blob, is_default, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            entity.meta.id,
            entity.data.name,
            entity.data.avatar_blob,
            i64::from(entity.data.is_default),
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_personas"))?;
    Ok(())
}

/// Upserts a world info projection row into `idx_world_info`.
pub fn upsert_world_info(conn: &Connection, entity: &WorldInfoEntity) -> Result<(), DuskError> {
    let entry_count = i64::try_from(entity.data.entries.len()).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT OR REPLACE INTO idx_world_info
            (id, name, entry_count, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            entity.meta.id,
            entity.data.name,
            entry_count,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_world_info"))?;
    Ok(())
}

/// Upserts a preset projection row into `idx_presets`.
pub fn upsert_preset(conn: &Connection, entity: &PresetEntity) -> Result<(), DuskError> {
    conn.execute(
        "INSERT OR REPLACE INTO idx_presets
            (id, name, model_id, provider_profile_ref, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            entity.meta.id,
            entity.data.name,
            entity.data.model_id,
            entity.data.provider_profile_ref,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_presets"))?;
    Ok(())
}

/// Upserts a single-character chat projection row into `idx_chats`.
pub fn upsert_chat_meta(
    conn: &Connection,
    entity: &ChatMetaEntity,
    message_count: u64,
) -> Result<(), DuskError> {
    let count_i64 = i64::try_from(message_count).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT OR REPLACE INTO idx_chats
            (id, kind, title, primary_char_id, message_count, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entity.meta.id,
            ChatKind::Single.as_str(),
            entity.data.title,
            Some(&entity.data.character_id),
            count_i64,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_chats (single)"))?;
    Ok(())
}

/// Deterministically selects the primary display member ID for a group chat:
/// lowest-`order` enabled member (tie-broken by `character_id ASC`), falling back to
/// lowest-`order` member overall.
pub(crate) fn primary_group_member_id(members: &[GroupMember]) -> Option<&str> {
    members
        .iter()
        .filter(|m| m.enabled)
        .min_by(|a, b| {
            a.order
                .cmp(&b.order)
                .then_with(|| a.character_id.cmp(&b.character_id))
        })
        .or_else(|| {
            members.iter().min_by(|a, b| {
                a.order
                    .cmp(&b.order)
                    .then_with(|| a.character_id.cmp(&b.character_id))
            })
        })
        .map(|m| m.character_id.as_str())
}

/// Upserts a group chat projection row into `idx_chats`.
///
/// Picks the lowest-`order` enabled member (tie-breaking by `character_id ASC`, falling back to
/// lowest-`order` member overall) as `primary_char_id` for deterministic display regardless of
/// array ordering.
pub fn upsert_group_chat_meta(
    conn: &Connection,
    entity: &GroupChatMetaEntity,
    message_count: u64,
) -> Result<(), DuskError> {
    let primary_char_id = primary_group_member_id(&entity.data.members);
    let count_i64 = i64::try_from(message_count).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT OR REPLACE INTO idx_chats
            (id, kind, title, primary_char_id, message_count, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entity.meta.id,
            ChatKind::Group.as_str(),
            entity.data.title,
            primary_char_id,
            count_i64,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_chats (group)"))?;
    Ok(())
}

/// Updates derived `message_count` and advances `updated_hlc` if `candidate_hlc` is newer.
pub fn update_chat_message_stats(
    conn: &Connection,
    chat_id: &str,
    message_count: u64,
    candidate_hlc: &str,
) -> Result<(), DuskError> {
    let count_i64 = i64::try_from(message_count).unwrap_or(i64::MAX);
    conn.execute(
        "UPDATE idx_chats
         SET message_count = ?1,
             updated_hlc = CASE WHEN ?2 > updated_hlc THEN ?2 ELSE updated_hlc END
         WHERE id = ?3",
        params![count_i64, candidate_hlc, chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "update idx_chats stats"))?;
    Ok(())
}

/// Directly sets derived `message_count` and exact `effective_hlc` on `idx_chats`
/// (used after full message rewrites so `updated_hlc` matches `rebuild_index()`).
pub fn set_chat_message_stats(
    conn: &Connection,
    chat_id: &str,
    message_count: u64,
    effective_hlc: &str,
) -> Result<(), DuskError> {
    let count_i64 = i64::try_from(message_count).unwrap_or(i64::MAX);
    conn.execute(
        "UPDATE idx_chats
         SET message_count = ?1,
             updated_hlc = ?2
         WHERE id = ?3",
        params![count_i64, effective_hlc, chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "set idx_chats stats"))?;
    Ok(())
}

/// Returns `Some(true)` if indexed & deleted, `Some(false)` if indexed & active, or `None` if absent.
pub fn get_chat_deleted_state(conn: &Connection, chat_id: &str) -> Result<Option<bool>, DuskError> {
    let deleted: Option<i64> = conn
        .query_row(
            "SELECT deleted FROM idx_chats WHERE id = ?1",
            params![chat_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| map_sqlite_err(err, "check idx_chats deleted status"))?;
    Ok(deleted.map(|v| v != 0))
}

/// Queries `(active_message_count, max_hlc)` for a chat from `idx_message_fts_map` in $O(\log N)$.
pub fn query_chat_message_stats(
    conn: &Connection,
    chat_id: &str,
) -> Result<(u64, Option<String>), DuskError> {
    let (active_count, max_hlc): (i64, Option<String>) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN deleted = 0 THEN 1 ELSE 0 END), 0),
                    MAX(hlc)
             FROM idx_message_fts_map
             WHERE chat_id = ?1",
            params![chat_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| map_sqlite_err(err, "query chat message stats"))?;
    Ok((u64::try_from(active_count).unwrap_or(0), max_hlc))
}

/// Collects indexable full-text content across all non-empty swipes of a [`ChatMessage`].
fn collect_searchable_content(msg: &ChatMessage) -> String {
    let mut joined = String::new();
    for swipe in &msg.swipes {
        if swipe.content.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(&swipe.content);
    }
    joined
}

fn insert_fts_row_if_searchable(
    conn: &Connection,
    chat_id: &str,
    msg: &ChatMessage,
    index_into_fts: bool,
) -> Result<Option<i64>, DuskError> {
    if !index_into_fts || msg.deleted {
        return Ok(None);
    }

    let content = collect_searchable_content(msg);
    if content.trim().is_empty() && msg.speaker_name.trim().is_empty() {
        return Ok(None);
    }

    conn.execute(
        "INSERT INTO fts_messages (chat_id, msg_id, speaker_name, content)
         VALUES (?1, ?2, ?3, ?4)",
        params![chat_id, msg.id, msg.speaker_name, content],
    )
    .map_err(|err| map_sqlite_err(err, "insert fts_messages entry"))?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Inserts a deduplicated message directly into `idx_message_fts_map` (and `fts_messages` when
/// `index_into_fts && !msg.deleted`) without pre-delete scanning.
///
/// Used by full rebuilds and full chat rewrites for strict $O(N)$ indexing performance.
/// Returns `Ok(true)` if a row was inserted into `fts_messages`.
pub fn insert_fts_message_unchecked(
    conn: &Connection,
    chat_id: &str,
    msg: &ChatMessage,
    index_into_fts: bool,
) -> Result<bool, DuskError> {
    let fts_rowid = insert_fts_row_if_searchable(conn, chat_id, msg, index_into_fts)?;
    let rev_i64 = i64::try_from(msg.rev).unwrap_or(i64::MAX);

    conn.execute(
        "INSERT INTO idx_message_fts_map (chat_id, msg_id, fts_rowid, hlc, rev, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            chat_id,
            msg.id,
            fts_rowid,
            msg.hlc,
            rev_i64,
            i64::from(msg.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "insert idx_message_fts_map entry"))?;

    Ok(fts_rowid.is_some())
}

/// Incrementally synchronizes an appended [`ChatMessage`] into `idx_message_fts_map` & `fts_messages`
/// in $O(\log N)$ time using primary-key + FTS `rowid` lookup.
///
/// Mirrors `vault::load_jsonl_messages` winner resolution: if an existing indexed revision has a
/// strictly higher `(hlc, rev)`, the stale incoming revision is ignored so index state remains
/// 100% consistent with `rebuild_index()`.
/// Returns `Ok(true)` if the incoming message won and was inserted into `fts_messages`.
pub fn upsert_fts_message(
    conn: &Connection,
    chat_id: &str,
    msg: &ChatMessage,
    index_into_fts: bool,
) -> Result<bool, DuskError> {
    let existing: Option<(Option<i64>, String, i64)> = conn
        .query_row(
            "SELECT fts_rowid, hlc, rev
             FROM idx_message_fts_map
             WHERE chat_id = ?1 AND msg_id = ?2",
            params![chat_id, msg.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|err| map_sqlite_err(err, "lookup idx_message_fts_map"))?;

    if let Some((old_rowid, existing_hlc, existing_rev_i64)) = existing {
        let existing_rev = u64::try_from(existing_rev_i64).unwrap_or(0);
        if (msg.hlc.as_str(), msg.rev) < (existing_hlc.as_str(), existing_rev) {
            return Ok(false);
        }
        if let Some(rowid) = old_rowid {
            conn.execute("DELETE FROM fts_messages WHERE rowid = ?1", params![rowid])
                .map_err(|err| map_sqlite_err(err, "delete prior fts_messages row by rowid"))?;
        }
    }

    let fts_rowid = insert_fts_row_if_searchable(conn, chat_id, msg, index_into_fts)?;
    let rev_i64 = i64::try_from(msg.rev).unwrap_or(i64::MAX);

    conn.execute(
        "INSERT OR REPLACE INTO idx_message_fts_map (chat_id, msg_id, fts_rowid, hlc, rev, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            chat_id,
            msg.id,
            fts_rowid,
            msg.hlc,
            rev_i64,
            i64::from(msg.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_message_fts_map entry"))?;

    Ok(fts_rowid.is_some())
}

/// Removes all FTS5 rows and mapping records belonging to `chat_id` using indexed rowids.
pub fn delete_fts_messages_for_chat(conn: &Connection, chat_id: &str) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM fts_messages
         WHERE rowid IN (
             SELECT fts_rowid
             FROM idx_message_fts_map
             WHERE chat_id = ?1 AND fts_rowid IS NOT NULL
         )",
        params![chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "delete fts_messages rows for chat"))?;

    conn.execute(
        "DELETE FROM idx_message_fts_map WHERE chat_id = ?1",
        params![chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "delete idx_message_fts_map rows for chat"))?;

    Ok(())
}

/// Removes all FTS5 rows for a newly soft-deleted chat while preserving `idx_message_fts_map`
/// metadata (`hlc`, `rev`, `deleted`) for $O(\log N)$ stat queries.
pub fn clear_fts_rows_keeping_map(conn: &Connection, chat_id: &str) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM fts_messages
         WHERE rowid IN (
             SELECT fts_rowid
             FROM idx_message_fts_map
             WHERE chat_id = ?1 AND fts_rowid IS NOT NULL
         )",
        params![chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "clear fts_messages rows for soft-deleted chat"))?;

    conn.execute(
        "UPDATE idx_message_fts_map SET fts_rowid = NULL WHERE chat_id = ?1",
        params![chat_id],
    )
    .map_err(|err| map_sqlite_err(err, "clear fts_rowid pointers for soft-deleted chat"))?;

    Ok(())
}

/// Upserts a conflict archive record into `idx_conflicts`.
pub fn upsert_conflict(conn: &Connection, row: &ConflictIndexRow) -> Result<(), DuskError> {
    conn.execute(
        "INSERT OR REPLACE INTO idx_conflicts
            (file_name, entity_type, entity_id, rel_path, detected_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            row.file_name,
            row.entity_type,
            row.entity_id,
            row.rel_path,
            row.detected_at,
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_conflicts"))?;
    Ok(())
}

/// Removes a character projection row from `idx_characters`.
pub fn delete_character(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_characters WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_characters"))?;
    Ok(())
}

/// Removes a persona projection row from `idx_personas`.
pub fn delete_persona(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_personas WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_personas"))?;
    Ok(())
}

/// Removes a world info projection row from `idx_world_info`.
pub fn delete_world_info(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_world_info WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_world_info"))?;
    Ok(())
}

/// Removes a preset projection row from `idx_presets`.
pub fn delete_preset(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_presets WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_presets"))?;
    Ok(())
}

/// Removes a chat or group chat projection row from `idx_chats`.
pub fn delete_chat_meta(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_chats WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_chats"))?;
    Ok(())
}

/// Removes a conflict archive row from `idx_conflicts`.
pub fn delete_conflict(conn: &Connection, file_name: &str) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM idx_conflicts WHERE file_name = ?1",
        params![file_name],
    )
    .map_err(|err| map_sqlite_err(err, "delete idx_conflicts"))?;
    Ok(())
}

/// Upserts a memory backend projection row into `idx_memory_backends`.
pub fn upsert_memory_backend(
    conn: &Connection,
    entity: &MemoryBackendProfileEntity,
) -> Result<(), DuskError> {
    conn.execute(
        "INSERT OR REPLACE INTO idx_memory_backends
            (id, name, kind, base_url, enabled, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entity.meta.id,
            entity.data.name,
            entity.data.kind.as_str(),
            entity.data.base_url,
            i64::from(entity.data.enabled),
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_memory_backends"))?;
    Ok(())
}

/// Removes a memory backend projection row from `idx_memory_backends`.
pub fn delete_memory_backend(conn: &Connection, id: &str) -> Result<(), DuskError> {
    conn.execute("DELETE FROM idx_memory_backends WHERE id = ?1", params![id])
        .map_err(|err| map_sqlite_err(err, "delete idx_memory_backends"))?;
    Ok(())
}

/// Lists memory backend index rows ordered by `updated_hlc DESC, id ASC`.
pub fn list_memory_backends(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<MemoryBackendIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, name, kind, base_url, enabled, updated_hlc, deleted
         FROM idx_memory_backends
         ORDER BY updated_hlc DESC, id ASC"
    } else {
        "SELECT id, name, kind, base_url, enabled, updated_hlc, deleted
         FROM idx_memory_backends
         WHERE deleted = 0
         ORDER BY updated_hlc DESC, id ASC"
    };
    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_memory_backends"))?;
    let iter = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|err| map_sqlite_err(err, "query list_memory_backends"))?;

    let mut out = Vec::new();
    for item in iter {
        let (id, name, kind_raw, base_url, enabled, updated_hlc, deleted) =
            item.map_err(|err| map_sqlite_err(err, "read idx_memory_backends row"))?;
        out.push(MemoryBackendIndexRow {
            id,
            name,
            kind: MemoryBackendKind::parse(&kind_raw)?,
            base_url,
            enabled: enabled != 0,
            updated_hlc,
            deleted: deleted != 0,
        });
    }
    Ok(out)
}

/// Upserts a memory bank projection row into `idx_memory_banks`.
pub fn upsert_memory_bank(
    conn: &Connection,
    entity: &MemoryBankMetaEntity,
    core_count: u64,
    episode_count: u64,
) -> Result<(), DuskError> {
    let core_i64 = i64::try_from(core_count).unwrap_or(i64::MAX);
    let ep_i64 = i64::try_from(episode_count).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT OR REPLACE INTO idx_memory_banks
            (id, name, backend_id, namespace, extraction_mode, core_count, episode_count, updated_hlc, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            entity.meta.id,
            entity.data.name,
            entity.data.backend_id,
            entity.data.namespace,
            entity.data.extraction_mode.as_str(),
            core_i64,
            ep_i64,
            entity.meta.hlc,
            i64::from(entity.meta.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_memory_banks"))?;
    Ok(())
}

/// Removes a memory bank projection row from `idx_memory_banks`.
pub fn delete_memory_bank(conn: &Connection, bank_id: &str) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM idx_memory_banks WHERE id = ?1",
        params![bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "delete idx_memory_banks"))?;
    Ok(())
}

/// Returns `Some(true)` if bank is indexed & deleted, `Some(false)` if active, or `None`.
pub fn get_memory_bank_deleted_state(
    conn: &Connection,
    bank_id: &str,
) -> Result<Option<bool>, DuskError> {
    let deleted: Option<i64> = conn
        .query_row(
            "SELECT deleted FROM idx_memory_banks WHERE id = ?1",
            params![bank_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| map_sqlite_err(err, "check idx_memory_banks deleted status"))?;
    Ok(deleted.map(|v| v != 0))
}

/// Updates derived `core_count` and advances `updated_hlc` on `idx_memory_banks`.
pub fn update_memory_bank_core_stats(
    conn: &Connection,
    bank_id: &str,
    core_count: u64,
    candidate_hlc: &str,
) -> Result<(), DuskError> {
    let core_i64 = i64::try_from(core_count).unwrap_or(i64::MAX);
    conn.execute(
        "UPDATE idx_memory_banks
         SET core_count = ?1,
             updated_hlc = CASE WHEN ?2 > updated_hlc THEN ?2 ELSE updated_hlc END
         WHERE id = ?3",
        params![core_i64, candidate_hlc, bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "update idx_memory_banks core stats"))?;
    Ok(())
}

/// Updates derived `episode_count` and advances `updated_hlc` on `idx_memory_banks`.
pub fn update_memory_bank_episode_stats(
    conn: &Connection,
    bank_id: &str,
    episode_count: u64,
    candidate_hlc: &str,
) -> Result<(), DuskError> {
    let ep_i64 = i64::try_from(episode_count).unwrap_or(i64::MAX);
    conn.execute(
        "UPDATE idx_memory_banks
         SET episode_count = ?1,
             updated_hlc = CASE WHEN ?2 > updated_hlc THEN ?2 ELSE updated_hlc END
         WHERE id = ?3",
        params![ep_i64, candidate_hlc, bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "update idx_memory_banks episode stats"))?;
    Ok(())
}

/// Directly sets `episode_count` and exact `effective_hlc` on `idx_memory_banks`.
pub fn set_memory_bank_episode_stats(
    conn: &Connection,
    bank_id: &str,
    episode_count: u64,
    effective_hlc: &str,
) -> Result<(), DuskError> {
    let ep_i64 = i64::try_from(episode_count).unwrap_or(i64::MAX);
    conn.execute(
        "UPDATE idx_memory_banks
         SET episode_count = ?1,
             updated_hlc = ?2
         WHERE id = ?3",
        params![ep_i64, effective_hlc, bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "set idx_memory_banks episode stats"))?;
    Ok(())
}

/// Queries `(active_episode_count, max_hlc)` for a bank from `idx_memory_episodes_fts_map`.
pub fn query_memory_bank_episode_stats(
    conn: &Connection,
    bank_id: &str,
) -> Result<(u64, Option<String>), DuskError> {
    let (active_count, max_hlc): (i64, Option<String>) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN deleted = 0 THEN 1 ELSE 0 END), 0),
                    MAX(hlc)
             FROM idx_memory_episodes_fts_map
             WHERE bank_id = ?1",
            params![bank_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|err| map_sqlite_err(err, "query memory bank episode stats"))?;
    Ok((u64::try_from(active_count).unwrap_or(0), max_hlc))
}

/// Lists memory bank index rows, optionally filtered by `backend_id`.
pub fn list_memory_banks(
    conn: &Connection,
    backend_id: Option<&str>,
    include_deleted: bool,
) -> Result<Vec<MemoryBankIndexRow>, DuskError> {
    let sql = match (backend_id, include_deleted) {
        (Some(_), true) => {
            "SELECT id, name, backend_id, namespace, extraction_mode, core_count, episode_count, updated_hlc, deleted
             FROM idx_memory_banks
             WHERE backend_id = ?1
             ORDER BY updated_hlc DESC, id ASC"
        }
        (Some(_), false) => {
            "SELECT id, name, backend_id, namespace, extraction_mode, core_count, episode_count, updated_hlc, deleted
             FROM idx_memory_banks
             WHERE backend_id = ?1 AND deleted = 0
             ORDER BY updated_hlc DESC, id ASC"
        }
        (None, true) => {
            "SELECT id, name, backend_id, namespace, extraction_mode, core_count, episode_count, updated_hlc, deleted
             FROM idx_memory_banks
             ORDER BY updated_hlc DESC, id ASC"
        }
        (None, false) => {
            "SELECT id, name, backend_id, namespace, extraction_mode, core_count, episode_count, updated_hlc, deleted
             FROM idx_memory_banks
             WHERE deleted = 0
             ORDER BY updated_hlc DESC, id ASC"
        }
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_memory_banks"))?;
    let mut raw_rows = Vec::new();
    if let Some(bid) = backend_id {
        let iter = stmt
            .query_map(params![bid], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            })
            .map_err(|err| map_sqlite_err(err, "query list_memory_banks by backend"))?;
        for item in iter {
            raw_rows.push(item.map_err(|err| map_sqlite_err(err, "read idx_memory_banks row"))?);
        }
    } else {
        let iter = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            })
            .map_err(|err| map_sqlite_err(err, "query list_memory_banks"))?;
        for item in iter {
            raw_rows.push(item.map_err(|err| map_sqlite_err(err, "read idx_memory_banks row"))?);
        }
    }

    let mut out = Vec::with_capacity(raw_rows.len());
    for (id, name, bid, namespace, mode_raw, core_c, ep_c, updated_hlc, deleted) in raw_rows {
        out.push(MemoryBankIndexRow {
            id,
            name,
            backend_id: bid,
            namespace,
            extraction_mode: ExtractionMode::parse(&mode_raw)?,
            core_count: u64::try_from(core_c).unwrap_or(0),
            episode_count: u64::try_from(ep_c).unwrap_or(0),
            updated_hlc,
            deleted: deleted != 0,
        });
    }
    Ok(out)
}

fn insert_memory_episode_fts_if_searchable(
    conn: &Connection,
    bank_id: &str,
    ep: &MemoryEpisode,
    index_into_fts: bool,
) -> Result<Option<i64>, DuskError> {
    if !index_into_fts || ep.deleted {
        return Ok(None);
    }
    let tags_str = ep.tags.join(" ");
    if ep.content.trim().is_empty() && tags_str.trim().is_empty() {
        return Ok(None);
    }
    conn.execute(
        "INSERT INTO fts_memory_episodes (bank_id, episode_id, tags, content)
         VALUES (?1, ?2, ?3, ?4)",
        params![bank_id, ep.id, tags_str, ep.content],
    )
    .map_err(|err| map_sqlite_err(err, "insert fts_memory_episodes entry"))?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Inserts a deduplicated memory episode directly into `idx_memory_episodes_fts_map` & FTS5.
pub fn insert_fts_memory_episode_unchecked(
    conn: &Connection,
    bank_id: &str,
    ep: &MemoryEpisode,
    index_into_fts: bool,
) -> Result<bool, DuskError> {
    let fts_rowid = insert_memory_episode_fts_if_searchable(conn, bank_id, ep, index_into_fts)?;
    let rev_i64 = i64::try_from(ep.rev).unwrap_or(i64::MAX);
    let created_str = crate::domain::rfc3339_ms::format_rfc3339_ms(ep.created_at);
    conn.execute(
        "INSERT INTO idx_memory_episodes_fts_map
            (bank_id, episode_id, fts_rowid, hlc, rev, importance, created_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            bank_id,
            ep.id,
            fts_rowid,
            ep.hlc,
            rev_i64,
            i64::from(ep.importance),
            created_str,
            i64::from(ep.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "insert idx_memory_episodes_fts_map entry"))?;
    Ok(fts_rowid.is_some())
}

/// Incrementally upserts a [`MemoryEpisode`] into `idx_memory_episodes_fts_map` & `fts_memory_episodes`.
pub fn upsert_fts_memory_episode(
    conn: &Connection,
    bank_id: &str,
    ep: &MemoryEpisode,
    index_into_fts: bool,
) -> Result<bool, DuskError> {
    let existing: Option<(Option<i64>, String, i64)> = conn
        .query_row(
            "SELECT fts_rowid, hlc, rev
             FROM idx_memory_episodes_fts_map
             WHERE bank_id = ?1 AND episode_id = ?2",
            params![bank_id, ep.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|err| map_sqlite_err(err, "lookup idx_memory_episodes_fts_map"))?;

    if let Some((old_rowid, existing_hlc, existing_rev_i64)) = existing {
        let existing_rev = u64::try_from(existing_rev_i64).unwrap_or(0);
        if (ep.hlc.as_str(), ep.rev) < (existing_hlc.as_str(), existing_rev) {
            return Ok(false);
        }
        if let Some(rowid) = old_rowid {
            conn.execute(
                "DELETE FROM fts_memory_episodes WHERE rowid = ?1",
                params![rowid],
            )
            .map_err(|err| map_sqlite_err(err, "delete prior fts_memory_episodes row"))?;
        }
    }

    let fts_rowid = insert_memory_episode_fts_if_searchable(conn, bank_id, ep, index_into_fts)?;
    let rev_i64 = i64::try_from(ep.rev).unwrap_or(i64::MAX);
    let created_str = crate::domain::rfc3339_ms::format_rfc3339_ms(ep.created_at);
    conn.execute(
        "INSERT OR REPLACE INTO idx_memory_episodes_fts_map
            (bank_id, episode_id, fts_rowid, hlc, rev, importance, created_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            bank_id,
            ep.id,
            fts_rowid,
            ep.hlc,
            rev_i64,
            i64::from(ep.importance),
            created_str,
            i64::from(ep.deleted),
        ],
    )
    .map_err(|err| map_sqlite_err(err, "upsert idx_memory_episodes_fts_map entry"))?;

    Ok(fts_rowid.is_some())
}

/// Deletes all FTS5 rows and mapping records for a memory bank.
pub fn delete_fts_memory_episodes_for_bank(
    conn: &Connection,
    bank_id: &str,
) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM fts_memory_episodes
         WHERE rowid IN (
             SELECT fts_rowid
             FROM idx_memory_episodes_fts_map
             WHERE bank_id = ?1 AND fts_rowid IS NOT NULL
         )",
        params![bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "delete fts_memory_episodes rows for bank"))?;

    conn.execute(
        "DELETE FROM idx_memory_episodes_fts_map WHERE bank_id = ?1",
        params![bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "delete idx_memory_episodes_fts_map rows for bank"))?;
    Ok(())
}

/// Clears FTS5 rows for a soft-deleted memory bank while retaining `idx_memory_episodes_fts_map`.
pub fn clear_fts_memory_episodes_keeping_map(
    conn: &Connection,
    bank_id: &str,
) -> Result<(), DuskError> {
    conn.execute(
        "DELETE FROM fts_memory_episodes
         WHERE rowid IN (
             SELECT fts_rowid
             FROM idx_memory_episodes_fts_map
             WHERE bank_id = ?1 AND fts_rowid IS NOT NULL
         )",
        params![bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "clear fts_memory_episodes for soft-deleted bank"))?;

    conn.execute(
        "UPDATE idx_memory_episodes_fts_map SET fts_rowid = NULL WHERE bank_id = ?1",
        params![bank_id],
    )
    .map_err(|err| map_sqlite_err(err, "clear fts_rowid pointers for soft-deleted bank"))?;
    Ok(())
}

/// Builds a safe FTS5 `OR` query for natural-language memory recall.
///
/// Splits on non-alphanumeric boundaries, deduplicates terms case-insensitively, caps term count
/// at `max_terms`, quotes each term safely, and joins with `" OR "` so BM25 ranks partial
/// natural-language and multi-turn matches instead of requiring every word to co-occur.
pub fn build_fts5_or_query(raw: &str, max_terms: usize) -> Option<String> {
    if max_terms == 0 {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut terms = Vec::new();
    let mut buf = String::new();

    let flush = |buf: &mut String,
                 seen: &mut std::collections::HashSet<String>,
                 terms: &mut Vec<String>| {
        if buf.is_empty() || terms.len() >= max_terms {
            buf.clear();
            return;
        }
        let lower = buf.to_lowercase();
        if seen.insert(lower) {
            let escaped = buf.replace('"', "\"\"");
            terms.push(format!("\"{escaped}\""));
        }
        buf.clear();
    };

    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            buf.push(ch);
        } else {
            flush(&mut buf, &mut seen, &mut terms);
            if terms.len() >= max_terms {
                break;
            }
        }
    }
    flush(&mut buf, &mut seen, &mut terms);

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

/// Searches `fts_memory_episodes` within a single bank using BM25 ranking with `OR` semantics.
pub fn search_memory_episodes_fts(
    conn: &Connection,
    bank_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<MemoryEpisodeSearchHit>, DuskError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(fts_query) = build_fts5_or_query(query, 24) else {
        return Ok(Vec::new());
    };
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);

    let mut stmt = conn
        .prepare(
            "SELECT f.bank_id,
                    f.episode_id,
                    f.content,
                    f.tags,
                    m.importance,
                    m.created_at,
                    bm25(fts_memory_episodes) AS rank
             FROM fts_memory_episodes f
             JOIN idx_memory_episodes_fts_map m
               ON m.bank_id = f.bank_id AND m.episode_id = f.episode_id
             WHERE fts_memory_episodes MATCH ?1
               AND f.bank_id = ?2
               AND m.deleted = 0
             ORDER BY rank ASC, m.importance DESC, f.episode_id ASC
             LIMIT ?3",
        )
        .map_err(|err| map_sqlite_err(err, "prepare fts_memory_episodes search"))?;

    let rows = stmt
        .query_map(params![fts_query, bank_id, limit_i64], |row| {
            let tags_raw: String = row.get(3)?;
            let tags: Vec<String> = tags_raw.split_whitespace().map(str::to_owned).collect();
            let importance_i64: i64 = row.get(4)?;
            Ok(MemoryEpisodeSearchHit {
                bank_id: row.get(0)?,
                episode_id: row.get(1)?,
                content: row.get(2)?,
                tags,
                importance: u8::try_from(importance_i64).unwrap_or(5),
                created_at: row.get(5)?,
                rank: row.get(6)?,
            })
        })
        .map_err(|err| map_sqlite_err(err, "execute fts_memory_episodes search"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_sqlite_err(err, "read fts_memory_episodes hit"))
}

/// Lists character index rows ordered by `updated_hlc DESC, id ASC`.
pub fn list_characters(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<CharacterIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, name, tags_json, avatar_blob, updated_hlc, deleted
         FROM idx_characters
         ORDER BY updated_hlc DESC, id ASC"
    } else {
        "SELECT id, name, tags_json, avatar_blob, updated_hlc, deleted
         FROM idx_characters
         WHERE deleted = 0
         ORDER BY updated_hlc DESC, id ASC"
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_characters"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|err| map_sqlite_err(err, "query list_characters"))?;

    let mut result = Vec::new();
    for item in rows {
        let (id, name, tags_json, avatar_blob, updated_hlc, deleted) =
            item.map_err(|err| map_sqlite_err(err, "read idx_characters row"))?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IndexCorrupted,
                "error.index.corrupted_tags_json",
                format!("corrupted tags_json for character '{id}': {err}"),
                false,
            )
        })?;
        result.push(CharacterIndexRow {
            id,
            name,
            tags,
            avatar_blob,
            updated_hlc,
            deleted: deleted != 0,
        });
    }
    Ok(result)
}

/// Lists persona index rows ordered by `is_default DESC, updated_hlc DESC, id ASC`.
pub fn list_personas(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<PersonaIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, name, avatar_blob, is_default, updated_hlc, deleted
         FROM idx_personas
         ORDER BY is_default DESC, updated_hlc DESC, id ASC"
    } else {
        "SELECT id, name, avatar_blob, is_default, updated_hlc, deleted
         FROM idx_personas
         WHERE deleted = 0
         ORDER BY is_default DESC, updated_hlc DESC, id ASC"
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_personas"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PersonaIndexRow {
                id: row.get(0)?,
                name: row.get(1)?,
                avatar_blob: row.get(2)?,
                is_default: row.get::<_, i64>(3)? != 0,
                updated_hlc: row.get(4)?,
                deleted: row.get::<_, i64>(5)? != 0,
            })
        })
        .map_err(|err| map_sqlite_err(err, "query list_personas"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_sqlite_err(err, "read idx_personas row"))
}

/// Lists world info index rows ordered by `updated_hlc DESC, id ASC`.
pub fn list_world_infos(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<WorldInfoIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, name, entry_count, updated_hlc, deleted
         FROM idx_world_info
         ORDER BY updated_hlc DESC, id ASC"
    } else {
        "SELECT id, name, entry_count, updated_hlc, deleted
         FROM idx_world_info
         WHERE deleted = 0
         ORDER BY updated_hlc DESC, id ASC"
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_world_infos"))?;
    let rows = stmt
        .query_map([], |row| {
            let count = row.get::<_, i64>(2)?;
            Ok(WorldInfoIndexRow {
                id: row.get(0)?,
                name: row.get(1)?,
                entry_count: u64::try_from(count).unwrap_or(0),
                updated_hlc: row.get(3)?,
                deleted: row.get::<_, i64>(4)? != 0,
            })
        })
        .map_err(|err| map_sqlite_err(err, "query list_world_infos"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_sqlite_err(err, "read idx_world_info row"))
}

/// Lists preset index rows ordered by `updated_hlc DESC, id ASC`.
pub fn list_presets(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<PresetIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, name, model_id, provider_profile_ref, updated_hlc, deleted
         FROM idx_presets
         ORDER BY updated_hlc DESC, id ASC"
    } else {
        "SELECT id, name, model_id, provider_profile_ref, updated_hlc, deleted
         FROM idx_presets
         WHERE deleted = 0
         ORDER BY updated_hlc DESC, id ASC"
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_presets"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(PresetIndexRow {
                id: row.get(0)?,
                name: row.get(1)?,
                model_id: row.get(2)?,
                provider_profile_ref: row.get(3)?,
                updated_hlc: row.get(4)?,
                deleted: row.get::<_, i64>(5)? != 0,
            })
        })
        .map_err(|err| map_sqlite_err(err, "query list_presets"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_sqlite_err(err, "read idx_presets row"))
}

/// Lists chat index rows, optionally filtered by `primary_char_id`, ordered by `updated_hlc DESC, id ASC`.
pub fn list_chats(
    conn: &Connection,
    character_id: Option<&str>,
    include_deleted: bool,
) -> Result<Vec<ChatIndexRow>, DuskError> {
    let (sql, char_param): (&str, Option<&str>) = match (character_id, include_deleted) {
        (Some(cid), true) => (
            "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
             FROM idx_chats
             WHERE primary_char_id = ?1
             ORDER BY updated_hlc DESC, id ASC",
            Some(cid),
        ),
        (Some(cid), false) => (
            "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
             FROM idx_chats
             WHERE primary_char_id = ?1 AND deleted = 0
             ORDER BY updated_hlc DESC, id ASC",
            Some(cid),
        ),
        (None, true) => (
            "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
             FROM idx_chats
             ORDER BY updated_hlc DESC, id ASC",
            None,
        ),
        (None, false) => (
            "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
             FROM idx_chats
             WHERE deleted = 0
             ORDER BY updated_hlc DESC, id ASC",
            None,
        ),
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_chats"))?;

    let mut raw_rows = Vec::new();
    if let Some(cid) = char_param {
        let iter = stmt
            .query_map(params![cid], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|err| map_sqlite_err(err, "query list_chats by character"))?;
        for item in iter {
            raw_rows.push(item.map_err(|err| map_sqlite_err(err, "read idx_chats row"))?);
        }
    } else {
        let iter = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|err| map_sqlite_err(err, "query list_chats"))?;
        for item in iter {
            raw_rows.push(item.map_err(|err| map_sqlite_err(err, "read idx_chats row"))?);
        }
    }

    let mut result = Vec::with_capacity(raw_rows.len());
    for (id, kind_raw, title, primary_char_id, count, updated_hlc, deleted) in raw_rows {
        result.push(ChatIndexRow {
            id,
            kind: ChatKind::parse(&kind_raw)?,
            title,
            primary_char_id,
            message_count: u64::try_from(count).unwrap_or(0),
            updated_hlc,
            deleted: deleted != 0,
        });
    }
    Ok(result)
}

/// Lists group chat index rows (`kind = 'group'`), ordered by `updated_hlc DESC, id ASC`.
pub fn list_group_chats(
    conn: &Connection,
    include_deleted: bool,
) -> Result<Vec<ChatIndexRow>, DuskError> {
    let sql = if include_deleted {
        "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
         FROM idx_chats
         WHERE kind = 'group'
         ORDER BY updated_hlc DESC, id ASC"
    } else {
        "SELECT id, kind, title, primary_char_id, message_count, updated_hlc, deleted
         FROM idx_chats
         WHERE kind = 'group' AND deleted = 0
         ORDER BY updated_hlc DESC, id ASC"
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_sqlite_err(err, "prepare list_group_chats"))?;

    let iter = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|err| map_sqlite_err(err, "query list_group_chats"))?;

    let mut result = Vec::new();
    for item in iter {
        let (id, kind_raw, title, primary_char_id, count, updated_hlc, deleted) =
            item.map_err(|err| map_sqlite_err(err, "read idx_chats group row"))?;
        result.push(ChatIndexRow {
            id,
            kind: ChatKind::parse(&kind_raw)?,
            title,
            primary_char_id,
            message_count: u64::try_from(count).unwrap_or(0),
            updated_hlc,
            deleted: deleted != 0,
        });
    }
    Ok(result)
}

/// Lists archived conflict rows ordered by `file_name ASC`.
pub fn list_conflicts(conn: &Connection) -> Result<Vec<ConflictIndexRow>, DuskError> {
    let mut stmt = conn
        .prepare(
            "SELECT file_name, entity_type, entity_id, rel_path, detected_at
             FROM idx_conflicts
             ORDER BY file_name ASC",
        )
        .map_err(|err| map_sqlite_err(err, "prepare list_conflicts"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(ConflictIndexRow {
                file_name: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                rel_path: row.get(3)?,
                detected_at: row.get(4)?,
            })
        })
        .map_err(|err| map_sqlite_err(err, "query list_conflicts"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_sqlite_err(err, "read idx_conflicts row"))
}

/// Sanitizes an arbitrary user search string into a safe FTS5 `MATCH` expression.
///
/// - Replaces control characters (including `\0`) with spaces to prevent C-string truncation.
/// - Drops punctuation-only tokens that `unicode61` would reduce to empty phrases.
/// - Quotes each remaining term (`"..."` with doubled inner quotes) so FTS5 operators
///   (`AND`, `OR`, `:`, `*`, `-`, unmatched quotes) cannot trigger syntax errors.
pub fn build_fts5_query(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();

    let mut terms = Vec::new();
    for token in cleaned.split_whitespace() {
        if !token.chars().any(char::is_alphanumeric) {
            continue;
        }
        let escaped = token.replace('"', "\"\"");
        terms.push(format!("\"{escaped}\""));
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

/// Searches `fts_messages` using BM25 ranking with deterministic secondary ordering.
///
/// Uses `snippet(fts_messages, -1, ...)` so SQLite automatically highlights the best-matching
/// indexed column (`speaker_name` or `content`).
pub fn search_messages_fts(
    conn: &Connection,
    chat_id_filter: Option<&str>,
    query: &str,
    limit: usize,
) -> Result<Vec<MessageSearchHit>, DuskError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(fts_query) = build_fts5_query(query) else {
        return Ok(Vec::new());
    };
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);

    if let Some(chat_id) = chat_id_filter {
        let mut stmt = conn
            .prepare(
                "SELECT chat_id,
                        msg_id,
                        speaker_name,
                        snippet(fts_messages, -1, '[', ']', '...', 16) AS snippet,
                        bm25(fts_messages) AS rank
                 FROM fts_messages
                 WHERE fts_messages MATCH ?1 AND chat_id = ?2
                 ORDER BY rank ASC, chat_id ASC, msg_id ASC
                 LIMIT ?3",
            )
            .map_err(|err| map_sqlite_err(err, "prepare scoped fts_messages search"))?;

        let rows = stmt
            .query_map(params![fts_query, chat_id, limit_i64], |row| {
                Ok(MessageSearchHit {
                    chat_id: row.get(0)?,
                    msg_id: row.get(1)?,
                    speaker_name: row.get(2)?,
                    snippet: row.get(3)?,
                    rank: row.get(4)?,
                })
            })
            .map_err(|err| map_sqlite_err(err, "execute scoped fts_messages search"))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_sqlite_err(err, "read scoped fts_messages hit"))
    } else {
        let mut stmt = conn
            .prepare(
                "SELECT chat_id,
                        msg_id,
                        speaker_name,
                        snippet(fts_messages, -1, '[', ']', '...', 16) AS snippet,
                        bm25(fts_messages) AS rank
                 FROM fts_messages
                 WHERE fts_messages MATCH ?1
                 ORDER BY rank ASC, chat_id ASC, msg_id ASC
                 LIMIT ?2",
            )
            .map_err(|err| map_sqlite_err(err, "prepare fts_messages search"))?;

        let rows = stmt
            .query_map(params![fts_query, limit_i64], |row| {
                Ok(MessageSearchHit {
                    chat_id: row.get(0)?,
                    msg_id: row.get(1)?,
                    speaker_name: row.get(2)?,
                    snippet: row.get(3)?,
                    rank: row.get(4)?,
                })
            })
            .map_err(|err| map_sqlite_err(err, "execute fts_messages search"))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_sqlite_err(err, "read fts_messages hit"))
    }
}

/// Returns the maximum valid persisted [`Hlc`] across all indexed entities and chat messages.
///
/// Filters rows in SQL using the canonical 27-byte `GLOB` pattern before taking `MAX(...)` and
/// validates with [`crate::domain::Hlc::parse`], so malformed or legacy strings (e.g. `"zzz"`)
/// can never shadow valid HLC entries in the same table.
pub fn max_persisted_hlc(conn: &Connection) -> Result<Option<crate::domain::Hlc>, DuskError> {
    const HLC_GLOB: &str = "[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]-[0-9][0-9][0-9][0-9]-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]";
    const QUERIES: [&str; 9] = [
        "SELECT MAX(updated_hlc) FROM idx_characters WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_chats WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_world_info WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_presets WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_personas WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(hlc) FROM idx_message_fts_map WHERE length(hlc) = 27 AND hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_memory_backends WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(updated_hlc) FROM idx_memory_banks WHERE length(updated_hlc) = 27 AND updated_hlc GLOB ?1",
        "SELECT MAX(hlc) FROM idx_memory_episodes_fts_map WHERE length(hlc) = 27 AND hlc GLOB ?1",
    ];

    let mut best: Option<crate::domain::Hlc> = None;
    for sql in QUERIES {
        let raw: Option<String> = conn
            .query_row(sql, params![HLC_GLOB], |row| row.get(0))
            .map_err(|err| map_sqlite_err(err, "query max persisted hlc"))?;
        if let Some(hlc_str) = raw {
            if let Ok(parsed) = crate::domain::Hlc::parse(&hlc_str) {
                if best.as_ref().is_none_or(|cur| parsed > *cur) {
                    best = Some(parsed);
                }
            }
        }
    }
    Ok(best)
}
