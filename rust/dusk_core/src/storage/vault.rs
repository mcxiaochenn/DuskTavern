//! Atomic `vault/` entity storage, `messages.jsonl` persistence, and vault metadata initialization.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1, §3, and §6.
//! All writes under `vault/` and `local/` JSON files follow the atomic write protocol:
//! write sibling `.tmp.<rand>` -> `sync_all()` -> atomic `persist` (rename).

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tempfile::Builder;

use crate::domain::{
    new_uuid_v7, CharacterEntity, ChatMessage, ChatMetaEntity, DuskError, DuskErrorCode,
    GroupChatMetaEntity, MemoryBackendProfileEntity, MemoryBankMetaEntity, MemoryCoreDocEntity,
    MemoryEpisode, PersonaEntity, PresetEntity, WorldInfoEntity,
};

/// Current on-disk vault layout format version (`DATA_AND_SYNC_SPEC.md` §6).
pub const VAULT_FORMAT_VERSION: u32 = 1;

/// Initial monotonic garbage-collection epoch for a newly initialized vault.
pub const DEFAULT_GC_EPOCH: u64 = 1;

/// Subdirectory names under `vault/`.
pub const DIR_META: &str = "meta";
pub const DIR_META_DEVICES: &str = "devices";
pub const DIR_CHARACTERS: &str = "characters";
pub const DIR_PERSONAS: &str = "personas";
pub const DIR_WORLD_INFO: &str = "world_info";
pub const DIR_PRESETS: &str = "presets";
pub const DIR_MEMORY_BACKENDS: &str = "memory_backends";
pub const DIR_MEMORY_BANKS: &str = "memory_banks";
pub const DIR_CHATS: &str = "chats";
pub const DIR_GROUP_CHATS: &str = "group_chats";
pub const DIR_BLOBS: &str = "blobs";
pub const DIR_CONFLICTS: &str = "conflicts";

/// Subdirectory names under `local/`.
pub const DIR_LOCAL_THUMBNAILS: &str = "thumbnails";
pub const DIR_LOCAL_LOGS: &str = "logs";

/// Standard file names inside `vault/`.
pub const FILE_VAULT_META: &str = "vault.json";
pub const FILE_CHAT_META: &str = "meta.json";
pub const FILE_CHAT_MESSAGES: &str = "messages.jsonl";
pub const FILE_MEMORY_META: &str = "meta.json";
pub const FILE_MEMORY_CORE: &str = "core.json";
pub const FILE_MEMORY_EPISODES: &str = "episodes.jsonl";

const MAX_ENTITY_ID_LEN: usize = 128;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Reserved client-side E2EE envelope header stored in `vault/meta/vault.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEncryptionEnvelope {
    pub enabled: bool,
    pub envelope_version: u32,
    pub kdf: String,
    pub kdf_salt_b64: Option<String>,
    pub cipher: String,
    pub key_check_tag: Option<String>,
}

impl Default for VaultEncryptionEnvelope {
    fn default() -> Self {
        Self {
            enabled: false,
            envelope_version: 0,
            kdf: "argon2id".to_string(),
            kdf_salt_b64: None,
            cipher: "xchacha20poly1305".to_string(),
            key_check_tag: None,
        }
    }
}

/// Vault metadata persisted at `vault/meta/vault.json` (`DATA_AND_SYNC_SPEC.md` §1 & §6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultMeta {
    pub vault_format_version: u32,
    pub vault_id: String,
    pub gc_epoch: u64,
    #[serde(default)]
    pub encryption: VaultEncryptionEnvelope,
}

impl VaultMeta {
    /// Constructs default metadata for a newly created vault (`gc_epoch: 1`, plaintext envelope 0).
    pub fn new_default() -> Self {
        Self {
            vault_format_version: VAULT_FORMAT_VERSION,
            vault_id: new_uuid_v7(),
            gc_epoch: DEFAULT_GC_EPOCH,
            encryption: VaultEncryptionEnvelope::default(),
        }
    }

    fn validate(&self) -> Result<(), DuskError> {
        if self.vault_format_version == 0 {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.invalid_vault_meta",
                "vault.json vault_format_version must be >= 1",
                false,
            ));
        }
        if self.vault_format_version > VAULT_FORMAT_VERSION {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.storage.unsupported_vault_version",
                format!(
                    "vault.json vault_format_version {} exceeds supported version {}",
                    self.vault_format_version, VAULT_FORMAT_VERSION
                ),
                false,
            ));
        }
        if self.vault_id.trim().is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.invalid_vault_meta",
                "vault.json vault_id must not be empty",
                false,
            ));
        }
        if self.gc_epoch == 0 {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.invalid_vault_meta",
                "vault.json gc_epoch must be >= 1",
                false,
            ));
        }
        if self.encryption.enabled || self.encryption.envelope_version != 0 {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.storage.unsupported_encryption",
                format!(
                    "encrypted vaults (enabled={}, envelope_version={}) are not supported by this version",
                    self.encryption.enabled, self.encryption.envelope_version
                ),
                false,
            ));
        }
        Ok(())
    }
}

/// Metadata extracted from a conflict archive file under `vault/conflicts/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictFileEntry {
    pub file_name: String,
    pub entity_type: String,
    pub entity_id: String,
    pub rel_path: String,
}

/// Computes the deterministic effective `updated_hlc` for a chat index entry from
/// its optional `meta.json` HLC and deduplicated messages.
pub fn compute_effective_chat_hlc(meta_hlc: Option<&str>, messages: &[ChatMessage]) -> String {
    let mut effective = meta_hlc.unwrap_or("");
    for msg in messages {
        if msg.hlc.as_str() > effective {
            effective = msg.hlc.as_str();
        }
    }
    effective.to_string()
}

/// Validates an entity or chat identifier used as a single path segment.
///
/// Permits only ASCII alphanumerics, `-`, and `_` (1..=128 chars) and rejects
/// Windows reserved device names, eliminating path traversal and cross-OS issues.
pub fn validate_safe_id(id: &str, label: &str) -> Result<(), DuskError> {
    if id.is_empty() || id.len() > MAX_ENTITY_ID_LEN {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_id",
            format!("{label} length must be within 1..={MAX_ENTITY_ID_LEN} characters"),
            false,
        ));
    }

    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_id",
            format!("{label} '{id}' contains disallowed path characters"),
            false,
        ));
    }

    let upper = id.to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&upper.as_str()) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_id",
            format!("{label} '{id}' is a reserved filename"),
            false,
        ));
    }

    Ok(())
}

/// Atomically writes `bytes` to `target` using a sibling temporary file, `sync_all()`, and `persist()`.
pub fn atomic_write_bytes(target: &Path, bytes: &[u8], context: &str) -> Result<(), DuskError> {
    let parent = target.parent().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_path",
            format!("{context}: target path has no parent directory"),
            false,
        )
    })?;

    fs::create_dir_all(parent).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.create_dir_failed",
            format!("{context}: failed to create parent directory: {err}"),
            false,
        )
    })?;

    let stem = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let prefix = format!(".{stem}.tmp.");

    let mut tmp = Builder::new()
        .prefix(&prefix)
        .tempfile_in(parent)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.atomic_write_failed",
                format!("{context}: failed to create sibling temp file: {err}"),
                false,
            )
        })?;

    tmp.write_all(bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.atomic_write_failed",
            format!("{context}: failed to write temp file: {err}"),
            false,
        )
    })?;

    tmp.as_file().sync_all().map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.atomic_write_failed",
            format!("{context}: failed to fsync temp file: {err}"),
            false,
        )
    })?;

    tmp.persist(target).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.atomic_write_failed",
            format!(
                "{context}: failed to atomically replace target: {}",
                err.error
            ),
            false,
        )
    })?;

    best_effort_sync_dir(parent);
    Ok(())
}

/// Serializes `value` as pretty UTF-8 JSON with a trailing newline and writes it atomically.
pub fn atomic_write_json<T: Serialize>(
    target: &Path,
    value: &T,
    context: &str,
) -> Result<(), DuskError> {
    let mut payload = serde_json::to_vec_pretty(value).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.storage.serialize_failed",
            format!("{context}: failed to serialize JSON: {err}"),
            false,
        )
    })?;
    payload.push(b'\n');
    atomic_write_bytes(target, &payload, context)
}

#[cfg(unix)]
fn best_effort_sync_dir(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
fn best_effort_sync_dir(_dir: &Path) {}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves a possibly non-existent path by canonicalizing its deepest existing ancestor
/// and re-attaching the remaining lexically normalized suffix.
fn resolve_comparable_path(path: &Path, label: &str) -> Result<PathBuf, DuskError> {
    if path.as_os_str().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_directory",
            format!("{label} path must not be empty"),
            false,
        ));
    }

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.storage.canonicalize_failed",
                    format!("failed to resolve current directory for {label}: {err}"),
                    false,
                )
            })?
            .join(path)
    };
    let normalized = normalize_lexical(&abs);

    let mut suffix = Vec::new();
    let mut cursor = normalized.as_path();
    while !cursor.exists() {
        if let Some(name) = cursor.file_name() {
            suffix.push(name.to_os_string());
        } else {
            break;
        }
        match cursor.parent() {
            Some(parent) => cursor = parent,
            None => break,
        }
    }

    let mut resolved = if cursor.exists() {
        fs::canonicalize(cursor).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.canonicalize_failed",
                format!("failed to canonicalize ancestor of {label}: {err}"),
                false,
            )
        })?
    } else {
        cursor.to_path_buf()
    };

    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn check_non_overlapping(a: &Path, b: &Path) -> Result<(), DuskError> {
    if a == b || a.starts_with(b) || b.starts_with(a) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.overlapping_roots",
            "vault_dir and local_dir must be strictly separated non-overlapping directories",
            false,
        ));
    }
    Ok(())
}

fn ensure_directory(path: &Path, label: &str) -> Result<(), DuskError> {
    if path.exists() && !path.is_dir() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_directory",
            format!("{label} exists and is not a directory"),
            false,
        ));
    }

    fs::create_dir_all(path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.create_dir_failed",
            format!("failed to create {label} directory: {err}"),
            false,
        )
    })
}

/// Ensures the canonical `vault/` and `local/` directory topology exists and initializes
/// or loads `vault/meta/vault.json`.
///
/// Validates non-overlapping roots *before* creating any directories so an invalid
/// `local_dir` inside `vault_dir` can never pollute `vault/`.
pub fn ensure_vault_layout(vault_root: &Path, local_root: &Path) -> Result<VaultMeta, DuskError> {
    let pre_vault = resolve_comparable_path(vault_root, "vault_dir")?;
    let pre_local = resolve_comparable_path(local_root, "local_dir")?;
    check_non_overlapping(&pre_vault, &pre_local)?;

    ensure_directory(vault_root, "vault_dir")?;
    ensure_directory(local_root, "local_dir")?;

    let canon_vault = fs::canonicalize(vault_root).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.canonicalize_failed",
            format!("failed to canonicalize vault_dir: {err}"),
            false,
        )
    })?;
    let canon_local = fs::canonicalize(local_root).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.canonicalize_failed",
            format!("failed to canonicalize local_dir: {err}"),
            false,
        )
    })?;
    check_non_overlapping(&canon_vault, &canon_local)?;

    for sub in [
        PathBuf::from(DIR_META),
        PathBuf::from(DIR_META).join(DIR_META_DEVICES),
        PathBuf::from(DIR_CHARACTERS),
        PathBuf::from(DIR_PERSONAS),
        PathBuf::from(DIR_WORLD_INFO),
        PathBuf::from(DIR_PRESETS),
        PathBuf::from(DIR_MEMORY_BACKENDS),
        PathBuf::from(DIR_MEMORY_BANKS),
        PathBuf::from(DIR_CHATS),
        PathBuf::from(DIR_GROUP_CHATS),
        PathBuf::from(DIR_BLOBS),
        PathBuf::from(DIR_CONFLICTS),
    ] {
        ensure_directory(&vault_root.join(&sub), &format!("vault/{}", sub.display()))?;
    }

    for sub in [DIR_LOCAL_THUMBNAILS, DIR_LOCAL_LOGS] {
        ensure_directory(&local_root.join(sub), &format!("local/{sub}"))?;
    }

    match load_vault_meta(vault_root) {
        Ok(meta) => Ok(meta),
        Err(err) if err.code == DuskErrorCode::NotFound => {
            let meta = VaultMeta::new_default();
            atomic_write_json(&vault_meta_path(vault_root), &meta, "vault/meta/vault.json")?;
            Ok(meta)
        }
        Err(err) => Err(err),
    }
}

/// Loads and validates `vault/meta/vault.json`.
pub fn load_vault_meta(vault_root: &Path) -> Result<VaultMeta, DuskError> {
    let meta_path = vault_meta_path(vault_root);
    let meta: VaultMeta = read_json_file(&meta_path, "vault/meta/vault.json")?;
    meta.validate()?;
    Ok(meta)
}

/// Validates and atomically persists `vault/meta/vault.json`.
pub fn save_vault_meta(vault_root: &Path, meta: &VaultMeta) -> Result<(), DuskError> {
    meta.validate()?;
    let meta_path = vault_meta_path(vault_root);
    atomic_write_json(&meta_path, meta, "vault/meta/vault.json")
}

fn vault_meta_path(vault_root: &Path) -> PathBuf {
    vault_root.join(DIR_META).join(FILE_VAULT_META)
}

fn read_json_file<T: DeserializeOwned>(path: &Path, context: &str) -> Result<T, DuskError> {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.storage.not_found",
                format!("{context} not found"),
                false,
            ));
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to read {context}: {err}"),
                false,
            ));
        }
    };

    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.storage.corrupted_json",
            format!("failed to parse {context}: {err}"),
            false,
        )
    })
}

fn entity_json_path(vault_root: &Path, dir: &str, id: &str) -> Result<PathBuf, DuskError> {
    validate_safe_id(id, dir)?;
    Ok(vault_root.join(dir).join(format!("{id}.json")))
}

fn chat_dir_path(vault_root: &Path, root_dir: &str, chat_id: &str) -> Result<PathBuf, DuskError> {
    validate_safe_id(chat_id, root_dir)?;
    Ok(vault_root.join(root_dir).join(chat_id))
}

fn verify_loaded_id(expected: &str, actual: &str, context: &str) -> Result<(), DuskError> {
    if expected != actual {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.storage.id_mismatch",
            format!("{context}: expected id '{expected}', found '{actual}'"),
            false,
        ));
    }
    Ok(())
}

/// Atomically persists a [`CharacterEntity`] to `vault/characters/<id>.json`.
pub fn save_character(vault_root: &Path, entity: &CharacterEntity) -> Result<(), DuskError> {
    let path = entity_json_path(vault_root, DIR_CHARACTERS, &entity.meta.id)?;
    atomic_write_json(&path, entity, "character")
}

/// Loads a [`CharacterEntity`] from `vault/characters/<id>.json`.
pub fn load_character(vault_root: &Path, id: &str) -> Result<CharacterEntity, DuskError> {
    let path = entity_json_path(vault_root, DIR_CHARACTERS, id)?;
    let entity: CharacterEntity = read_json_file(&path, &format!("character '{id}'"))?;
    verify_loaded_id(id, &entity.meta.id, "character")?;
    Ok(entity)
}

/// Atomically persists a [`PersonaEntity`] to `vault/personas/<id>.json`.
pub fn save_persona(vault_root: &Path, entity: &PersonaEntity) -> Result<(), DuskError> {
    let path = entity_json_path(vault_root, DIR_PERSONAS, &entity.meta.id)?;
    atomic_write_json(&path, entity, "persona")
}

/// Loads a [`PersonaEntity`] from `vault/personas/<id>.json`.
pub fn load_persona(vault_root: &Path, id: &str) -> Result<PersonaEntity, DuskError> {
    let path = entity_json_path(vault_root, DIR_PERSONAS, id)?;
    let entity: PersonaEntity = read_json_file(&path, &format!("persona '{id}'"))?;
    verify_loaded_id(id, &entity.meta.id, "persona")?;
    Ok(entity)
}

/// Atomically persists a [`WorldInfoEntity`] to `vault/world_info/<id>.json`.
pub fn save_world_info(vault_root: &Path, entity: &WorldInfoEntity) -> Result<(), DuskError> {
    let path = entity_json_path(vault_root, DIR_WORLD_INFO, &entity.meta.id)?;
    atomic_write_json(&path, entity, "world_info")
}

/// Loads a [`WorldInfoEntity`] from `vault/world_info/<id>.json`.
pub fn load_world_info(vault_root: &Path, id: &str) -> Result<WorldInfoEntity, DuskError> {
    let path = entity_json_path(vault_root, DIR_WORLD_INFO, id)?;
    let entity: WorldInfoEntity = read_json_file(&path, &format!("world_info '{id}'"))?;
    verify_loaded_id(id, &entity.meta.id, "world_info")?;
    Ok(entity)
}

/// Atomically persists a [`PresetEntity`] to `vault/presets/<id>.json`.
pub fn save_preset(vault_root: &Path, entity: &PresetEntity) -> Result<(), DuskError> {
    let path = entity_json_path(vault_root, DIR_PRESETS, &entity.meta.id)?;
    atomic_write_json(&path, entity, "preset")
}

/// Loads a [`PresetEntity`] from `vault/presets/<id>.json`.
pub fn load_preset(vault_root: &Path, id: &str) -> Result<PresetEntity, DuskError> {
    let path = entity_json_path(vault_root, DIR_PRESETS, id)?;
    let entity: PresetEntity = read_json_file(&path, &format!("preset '{id}'"))?;
    verify_loaded_id(id, &entity.meta.id, "preset")?;
    Ok(entity)
}

/// Atomically persists a [`MemoryBackendProfileEntity`] to `vault/memory_backends/<id>.json`.
pub fn save_memory_backend(
    vault_root: &Path,
    entity: &MemoryBackendProfileEntity,
) -> Result<(), DuskError> {
    let path = entity_json_path(vault_root, DIR_MEMORY_BACKENDS, &entity.meta.id)?;
    atomic_write_json(&path, entity, "memory_backend")
}

/// Loads a [`MemoryBackendProfileEntity`] from `vault/memory_backends/<id>.json`.
pub fn load_memory_backend(
    vault_root: &Path,
    id: &str,
) -> Result<MemoryBackendProfileEntity, DuskError> {
    let path = entity_json_path(vault_root, DIR_MEMORY_BACKENDS, id)?;
    let entity: MemoryBackendProfileEntity =
        read_json_file(&path, &format!("memory_backend '{id}'"))?;
    verify_loaded_id(id, &entity.meta.id, "memory_backend")?;
    Ok(entity)
}

/// Atomically persists a [`MemoryBankMetaEntity`] to `vault/memory_banks/<bank_id>/meta.json`.
pub fn save_memory_bank_meta(
    vault_root: &Path,
    entity: &MemoryBankMetaEntity,
) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, &entity.meta.id)?;
    let path = dir.join(FILE_MEMORY_META);
    atomic_write_json(&path, entity, "memory_bank meta")
}

/// Loads a [`MemoryBankMetaEntity`] from `vault/memory_banks/<bank_id>/meta.json`.
pub fn load_memory_bank_meta(
    vault_root: &Path,
    bank_id: &str,
) -> Result<MemoryBankMetaEntity, DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, bank_id)?;
    let path = dir.join(FILE_MEMORY_META);
    let entity: MemoryBankMetaEntity =
        read_json_file(&path, &format!("memory_bank meta '{bank_id}'"))?;
    verify_loaded_id(bank_id, &entity.meta.id, "memory_bank meta")?;
    Ok(entity)
}

/// Atomically persists a [`MemoryCoreDocEntity`] to `vault/memory_banks/<bank_id>/core.json`.
pub fn save_memory_core_doc(
    vault_root: &Path,
    entity: &MemoryCoreDocEntity,
) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, &entity.meta.id)?;
    let path = dir.join(FILE_MEMORY_CORE);
    atomic_write_json(&path, entity, "memory_bank core")
}

/// Loads a [`MemoryCoreDocEntity`] from `vault/memory_banks/<bank_id>/core.json`.
pub fn load_memory_core_doc(
    vault_root: &Path,
    bank_id: &str,
) -> Result<MemoryCoreDocEntity, DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, bank_id)?;
    let path = dir.join(FILE_MEMORY_CORE);
    let entity: MemoryCoreDocEntity =
        read_json_file(&path, &format!("memory_bank core '{bank_id}'"))?;
    verify_loaded_id(bank_id, &entity.meta.id, "memory_bank core")?;
    Ok(entity)
}

/// Computes deterministic effective `updated_hlc` for a memory bank from its meta, core doc,
/// and deduplicated episodes.
pub fn compute_effective_memory_bank_hlc(
    meta_hlc: Option<&str>,
    core_hlc: Option<&str>,
    episodes: &[MemoryEpisode],
) -> String {
    let mut effective = meta_hlc.unwrap_or("");
    if let Some(c) = core_hlc {
        if c > effective {
            effective = c;
        }
    }
    for ep in episodes {
        if ep.hlc.as_str() > effective {
            effective = ep.hlc.as_str();
        }
    }
    effective.to_string()
}

/// Appends a single [`MemoryEpisode`] line to `vault/memory_banks/<bank_id>/episodes.jsonl` and fsyncs.
pub fn append_memory_episode(
    vault_root: &Path,
    bank_id: &str,
    episode: &MemoryEpisode,
) -> Result<(), DuskError> {
    validate_safe_id(&episode.id, "episode_id")?;
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, bank_id)?;
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.create_dir_failed",
            format!("failed to create {DIR_MEMORY_BANKS}/{bank_id} directory: {err}"),
            false,
        )
    })?;

    let serialized = serde_json::to_string(episode).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.storage.serialize_failed",
            format!("failed to serialize memory episode '{}': {err}", episode.id),
            false,
        )
    })?;

    let path = dir.join(FILE_MEMORY_EPISODES);
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&path)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.append_failed",
                format!(
                    "failed to open {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES} for append: {err}"
                ),
                false,
            )
        })?;

    let mut needs_leading_newline = false;
    let len = file
        .metadata()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!(
                    "failed to stat {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"
                ),
                false,
            )
        })?
        .len();
    if len > 0 {
        file.seek(SeekFrom::End(-1)).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!(
                    "failed to seek {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"
                ),
                false,
            )
        })?;
        let mut last = [0u8; 1];
        file.read_exact(&mut last).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to read tail byte of episodes.jsonl: {err}"),
                false,
            )
        })?;
        if last[0] != b'\n' {
            needs_leading_newline = true;
        }
    }

    let mut payload = Vec::with_capacity(serialized.len() + usize::from(needs_leading_newline) + 1);
    if needs_leading_newline {
        payload.push(b'\n');
    }
    payload.extend_from_slice(serialized.as_bytes());
    payload.push(b'\n');

    file.write_all(&payload).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.append_failed",
            format!(
                "failed to append episode to {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"
            ),
            false,
        )
    })?;

    file.sync_all().map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.append_failed",
            format!("failed to fsync {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"),
            false,
        )
    })?;

    best_effort_sync_dir(&dir);
    Ok(())
}

/// Atomically rewrites `vault/memory_banks/<bank_id>/episodes.jsonl`.
pub fn rewrite_memory_episodes(
    vault_root: &Path,
    bank_id: &str,
    episodes: &[MemoryEpisode],
) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, bank_id)?;
    let mut buf = Vec::new();
    for ep in episodes {
        validate_safe_id(&ep.id, "episode_id")?;
        let line = serde_json::to_string(ep).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.serialize_failed",
                format!("failed to serialize memory episode '{}': {err}", ep.id),
                false,
            )
        })?;
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
    }
    atomic_write_bytes(
        &dir.join(FILE_MEMORY_EPISODES),
        &buf,
        &format!("{DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}"),
    )
}

/// Loads all deduplicated episodes from `vault/memory_banks/<bank_id>/episodes.jsonl`.
///
/// Returns `Ok(Vec::new())` if the bank directory exists without `episodes.jsonl` yet,
/// and `Err(NotFound)` if the bank directory does not exist.
pub fn load_memory_episodes(
    vault_root: &Path,
    bank_id: &str,
) -> Result<Vec<MemoryEpisode>, DuskError> {
    let dir = chat_dir_path(vault_root, DIR_MEMORY_BANKS, bank_id)?;
    if !dir.is_dir() {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.storage.memory_bank_not_found",
            format!("{DIR_MEMORY_BANKS}/{bank_id} directory does not exist"),
            false,
        ));
    }

    let path = dir.join(FILE_MEMORY_EPISODES);
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!(
                    "failed to open {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"
                ),
                false,
            ));
        }
    };

    let reader = BufReader::new(file);
    let mut ordered_ids: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, (MemoryEpisode, usize)> = HashMap::new();

    for (zero_idx, line_res) in reader.lines().enumerate() {
        let line_no = zero_idx + 1;
        let line = line_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!(
                    "failed to read line {line_no} of {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES}: {err}"
                ),
                false,
            )
        })?;

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parsed: MemoryEpisode = serde_json::from_str(trimmed).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.corrupted_jsonl",
                format!(
                    "corrupted JSONL at {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES} line {line_no}: {err}"
                ),
                false,
            )
        })?;

        if validate_safe_id(&parsed.id, "episode_id").is_err() {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.corrupted_jsonl",
                format!(
                    "invalid episode_id '{}' at {DIR_MEMORY_BANKS}/{bank_id}/{FILE_MEMORY_EPISODES} line {line_no}",
                    parsed.id
                ),
                false,
            ));
        }

        match by_id.get(&parsed.id) {
            None => {
                ordered_ids.push(parsed.id.clone());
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

    let mut result = Vec::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if let Some((ep, _)) = by_id.remove(&id) {
            result.push(ep);
        }
    }
    Ok(result)
}

/// Atomically persists a [`ChatMetaEntity`] to `vault/chats/<chat_id>/meta.json`.
pub fn save_chat_meta(vault_root: &Path, entity: &ChatMetaEntity) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, DIR_CHATS, &entity.meta.id)?;
    let path = dir.join(FILE_CHAT_META);
    atomic_write_json(&path, entity, "chat meta")
}

/// Loads a [`ChatMetaEntity`] from `vault/chats/<chat_id>/meta.json`.
pub fn load_chat_meta(vault_root: &Path, chat_id: &str) -> Result<ChatMetaEntity, DuskError> {
    let dir = chat_dir_path(vault_root, DIR_CHATS, chat_id)?;
    let path = dir.join(FILE_CHAT_META);
    let entity: ChatMetaEntity = read_json_file(&path, &format!("chat meta '{chat_id}'"))?;
    verify_loaded_id(chat_id, &entity.meta.id, "chat meta")?;
    Ok(entity)
}

/// Atomically persists a [`GroupChatMetaEntity`] to `vault/group_chats/<group_id>/meta.json`.
pub fn save_group_chat_meta(
    vault_root: &Path,
    entity: &GroupChatMetaEntity,
) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, DIR_GROUP_CHATS, &entity.meta.id)?;
    let path = dir.join(FILE_CHAT_META);
    atomic_write_json(&path, entity, "group_chat meta")
}

/// Loads a [`GroupChatMetaEntity`] from `vault/group_chats/<group_id>/meta.json`.
pub fn load_group_chat_meta(
    vault_root: &Path,
    group_id: &str,
) -> Result<GroupChatMetaEntity, DuskError> {
    let dir = chat_dir_path(vault_root, DIR_GROUP_CHATS, group_id)?;
    let path = dir.join(FILE_CHAT_META);
    let entity: GroupChatMetaEntity =
        read_json_file(&path, &format!("group_chat meta '{group_id}'"))?;
    verify_loaded_id(group_id, &entity.meta.id, "group_chat meta")?;
    Ok(entity)
}

/// Appends a single [`ChatMessage`] line to `vault/chats/<chat_id>/messages.jsonl` and fsyncs.
pub fn append_chat_message(
    vault_root: &Path,
    chat_id: &str,
    msg: &ChatMessage,
) -> Result<(), DuskError> {
    append_jsonl_message(vault_root, DIR_CHATS, chat_id, msg)
}

/// Appends a single [`ChatMessage`] line to `vault/group_chats/<group_id>/messages.jsonl` and fsyncs.
pub fn append_group_chat_message(
    vault_root: &Path,
    group_id: &str,
    msg: &ChatMessage,
) -> Result<(), DuskError> {
    append_jsonl_message(vault_root, DIR_GROUP_CHATS, group_id, msg)
}

/// Atomically rewrites `vault/chats/<chat_id>/messages.jsonl` with the provided message sequence.
pub fn rewrite_chat_messages(
    vault_root: &Path,
    chat_id: &str,
    messages: &[ChatMessage],
) -> Result<(), DuskError> {
    rewrite_jsonl_messages(vault_root, DIR_CHATS, chat_id, messages)
}

/// Atomically rewrites `vault/group_chats/<group_id>/messages.jsonl` with the provided sequence.
pub fn rewrite_group_chat_messages(
    vault_root: &Path,
    group_id: &str,
    messages: &[ChatMessage],
) -> Result<(), DuskError> {
    rewrite_jsonl_messages(vault_root, DIR_GROUP_CHATS, group_id, messages)
}

/// Loads all deduplicated messages from `vault/chats/<chat_id>/messages.jsonl`.
///
/// Returns `Ok(Vec::new())` if the chat directory exists without a `messages.jsonl` yet,
/// and `Err(NotFound)` if the chat directory does not exist.
pub fn load_chat_messages(vault_root: &Path, chat_id: &str) -> Result<Vec<ChatMessage>, DuskError> {
    load_jsonl_messages(vault_root, DIR_CHATS, chat_id)
}

/// Loads all deduplicated messages from `vault/group_chats/<group_id>/messages.jsonl`.
pub fn load_group_chat_messages(
    vault_root: &Path,
    group_id: &str,
) -> Result<Vec<ChatMessage>, DuskError> {
    load_jsonl_messages(vault_root, DIR_GROUP_CHATS, group_id)
}

fn append_jsonl_message(
    vault_root: &Path,
    root_dir: &str,
    chat_id: &str,
    msg: &ChatMessage,
) -> Result<(), DuskError> {
    validate_safe_id(&msg.id, "message_id")?;
    let dir = chat_dir_path(vault_root, root_dir, chat_id)?;
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.create_dir_failed",
            format!("failed to create {root_dir}/{chat_id} directory: {err}"),
            false,
        )
    })?;

    let serialized = serde_json::to_string(msg).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.storage.serialize_failed",
            format!("failed to serialize chat message '{}': {err}", msg.id),
            false,
        )
    })?;

    let path = dir.join(FILE_CHAT_MESSAGES);
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&path)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.append_failed",
                format!("failed to open {root_dir}/{chat_id}/messages.jsonl for append: {err}"),
                false,
            )
        })?;

    let mut needs_leading_newline = false;
    let len = file
        .metadata()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to stat {root_dir}/{chat_id}/messages.jsonl: {err}"),
                false,
            )
        })?
        .len();
    if len > 0 {
        file.seek(SeekFrom::End(-1)).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to seek {root_dir}/{chat_id}/messages.jsonl: {err}"),
                false,
            )
        })?;
        let mut last = [0u8; 1];
        file.read_exact(&mut last).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to read tail byte of messages.jsonl: {err}"),
                false,
            )
        })?;
        if last[0] != b'\n' {
            needs_leading_newline = true;
        }
    }

    let mut payload = Vec::with_capacity(serialized.len() + usize::from(needs_leading_newline) + 1);
    if needs_leading_newline {
        payload.push(b'\n');
    }
    payload.extend_from_slice(serialized.as_bytes());
    payload.push(b'\n');

    file.write_all(&payload).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.append_failed",
            format!("failed to append message to {root_dir}/{chat_id}/messages.jsonl: {err}"),
            false,
        )
    })?;

    file.sync_all().map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.storage.append_failed",
            format!("failed to fsync {root_dir}/{chat_id}/messages.jsonl: {err}"),
            false,
        )
    })?;

    best_effort_sync_dir(&dir);
    Ok(())
}

fn rewrite_jsonl_messages(
    vault_root: &Path,
    root_dir: &str,
    chat_id: &str,
    messages: &[ChatMessage],
) -> Result<(), DuskError> {
    let dir = chat_dir_path(vault_root, root_dir, chat_id)?;
    let mut buf = Vec::new();
    for msg in messages {
        validate_safe_id(&msg.id, "message_id")?;
        let line = serde_json::to_string(msg).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.storage.serialize_failed",
                format!("failed to serialize chat message '{}': {err}", msg.id),
                false,
            )
        })?;
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
    }
    atomic_write_bytes(
        &dir.join(FILE_CHAT_MESSAGES),
        &buf,
        &format!("{root_dir}/{chat_id}/messages.jsonl"),
    )
}

fn load_jsonl_messages(
    vault_root: &Path,
    root_dir: &str,
    chat_id: &str,
) -> Result<Vec<ChatMessage>, DuskError> {
    let dir = chat_dir_path(vault_root, root_dir, chat_id)?;
    if !dir.is_dir() {
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.storage.chat_not_found",
            format!("{root_dir}/{chat_id} directory does not exist"),
            false,
        ));
    }

    let path = dir.join(FILE_CHAT_MESSAGES);
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!("failed to open {root_dir}/{chat_id}/messages.jsonl: {err}"),
                false,
            ));
        }
    };

    let reader = BufReader::new(file);
    let mut ordered_ids: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, (ChatMessage, usize)> = HashMap::new();

    for (zero_idx, line_res) in reader.lines().enumerate() {
        let line_no = zero_idx + 1;
        let line = line_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.read_failed",
                format!(
                    "failed to read line {line_no} of {root_dir}/{chat_id}/messages.jsonl: {err}"
                ),
                false,
            )
        })?;

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parsed: ChatMessage = serde_json::from_str(trimmed).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.corrupted_jsonl",
                format!(
                    "corrupted JSONL at {root_dir}/{chat_id}/messages.jsonl line {line_no}: {err}"
                ),
                false,
            )
        })?;

        if validate_safe_id(&parsed.id, "message_id").is_err() {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.storage.corrupted_jsonl",
                format!(
                    "invalid message_id '{}' at {root_dir}/{chat_id}/messages.jsonl line {line_no}",
                    parsed.id
                ),
                false,
            ));
        }

        match by_id.get(&parsed.id) {
            None => {
                ordered_ids.push(parsed.id.clone());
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

    let mut result = Vec::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if let Some((msg, _)) = by_id.remove(&id) {
            result.push(msg);
        }
    }
    Ok(result)
}

/// Lists all valid regular entity IDs (`<id>.json`) in a flat entity directory under `vault/`.
///
/// Explicitly skips symlinks to prevent directory escape during scans.
fn list_json_entity_ids(vault_root: &Path, dir: &str) -> Result<Vec<String>, DuskError> {
    let target_dir = vault_root.join(dir);
    let entries = match fs::read_dir(&target_dir) {
        Ok(it) => it,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to list vault/{dir}: {err}"),
                false,
            ));
        }
    };

    let mut ids = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to read directory entry in vault/{dir}: {err}"),
                false,
            )
        })?;
        let file_type = entry.file_type().map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to inspect entry type in vault/{dir}: {err}"),
                false,
            )
        })?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let file_name_os = entry.file_name();
        let Some(file_name) = file_name_os.to_str() else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let Some(id) = file_name.strip_suffix(".json") else {
            continue;
        };
        if validate_safe_id(id, dir).is_ok() {
            ids.push(id.to_string());
        }
    }

    ids.sort();
    Ok(ids)
}

/// Lists all regular subdirectory IDs under `vault/chats/` or `vault/group_chats/`.
///
/// Explicitly skips symlinks to prevent directory escape during scans.
fn list_subdir_ids(vault_root: &Path, dir: &str) -> Result<Vec<String>, DuskError> {
    let target_dir = vault_root.join(dir);
    let entries = match fs::read_dir(&target_dir) {
        Ok(it) => it,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to list vault/{dir}: {err}"),
                false,
            ));
        }
    };

    let mut ids = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to read directory entry in vault/{dir}: {err}"),
                false,
            )
        })?;
        let file_type = entry.file_type().map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to inspect entry type in vault/{dir}: {err}"),
                false,
            )
        })?;
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if validate_safe_id(name, dir).is_ok() {
            ids.push(name.to_string());
        }
    }

    ids.sort();
    Ok(ids)
}

pub fn list_character_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_json_entity_ids(vault_root, DIR_CHARACTERS)
}

pub fn list_persona_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_json_entity_ids(vault_root, DIR_PERSONAS)
}

pub fn list_world_info_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_json_entity_ids(vault_root, DIR_WORLD_INFO)
}

pub fn list_preset_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_json_entity_ids(vault_root, DIR_PRESETS)
}

pub fn list_memory_backend_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_json_entity_ids(vault_root, DIR_MEMORY_BACKENDS)
}

pub fn list_memory_bank_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_subdir_ids(vault_root, DIR_MEMORY_BANKS)
}

pub fn list_chat_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_subdir_ids(vault_root, DIR_CHATS)
}

pub fn list_group_chat_ids(vault_root: &Path) -> Result<Vec<String>, DuskError> {
    list_subdir_ids(vault_root, DIR_GROUP_CHATS)
}

/// Scans `vault/conflicts/` for regular archived conflict files (`*.json` / `*.jsonl`),
/// skipping symlinks and hidden temporary files.
pub fn list_conflict_files(vault_root: &Path) -> Result<Vec<ConflictFileEntry>, DuskError> {
    let target_dir = vault_root.join(DIR_CONFLICTS);
    let entries = match fs::read_dir(&target_dir) {
        Ok(it) => it,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to list vault/{DIR_CONFLICTS}: {err}"),
                false,
            ));
        }
    };

    let mut conflicts = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to read directory entry in vault/{DIR_CONFLICTS}: {err}"),
                false,
            )
        })?;
        let file_type = entry.file_type().map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.list_failed",
                format!("failed to inspect entry type in vault/{DIR_CONFLICTS}: {err}"),
                false,
            )
        })?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let file_name_os = entry.file_name();
        let Some(file_name) = file_name_os.to_str() else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        if !(file_name.ends_with(".json") || file_name.ends_with(".jsonl")) {
            continue;
        }

        let (entity_type, entity_id) = parse_conflict_filename(file_name);
        conflicts.push(ConflictFileEntry {
            file_name: file_name.to_string(),
            entity_type,
            entity_id,
            rel_path: format!("{DIR_CONFLICTS}/{file_name}"),
        });
    }

    conflicts.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(conflicts)
}

/// Parses `<entity_type>_<entity_id>.conflict...` into `(entity_type, entity_id)`.
pub fn parse_conflict_filename(file_name: &str) -> (String, String) {
    let without_ext = file_name
        .strip_suffix(".jsonl")
        .or_else(|| file_name.strip_suffix(".json"))
        .unwrap_or(file_name);

    let prefix = without_ext
        .split_once(".conflict.")
        .map_or(without_ext, |(head, _)| head);

    const KNOWN_TYPES: &[&str] = &[
        "memory_bank_meta",
        "memory_bank_core",
        "memory_episodes",
        "memory_backend",
        "world_info",
        "group_chat",
        "groupmeta",
        "groupmsg",
        "chatmeta",
        "chatmsg",
        "character",
        "persona",
        "preset",
        "chat",
    ];
    for ty in KNOWN_TYPES {
        if let Some(rest) = prefix.strip_prefix(&format!("{ty}_")) {
            if !rest.is_empty() {
                return ((*ty).to_string(), rest.to_string());
            }
        }
    }

    if let Some((ty, id)) = prefix.rsplit_once('_') {
        if !ty.is_empty() && !id.is_empty() {
            return (ty.to_string(), id.to_string());
        }
    }

    ("unknown".to_string(), prefix.to_string())
}
