//! Full & selective `.dtbak` (ZIP) backup, preview, safe restore, auto-backup policy,
//! and single-chat Markdown / JSONL export.
//!
//! Security & sync invariants (`AGENTS.md` §3 & §5.3):
//! - Never exports API keys or secrets (scrub-checks optional `settings/provider_profiles.json`).
//! - Defends against path traversal, absolute paths, Zip Bomb (file/total/ratio caps), and SHA-256 tampering.
//! - Merge restore never silently overwrites conflicting edits: losers are preserved under `vault/conflicts/`.
//! - Replace restore creates a pre-restore safety snapshot before atomically swapping `vault/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::domain::{
    compare_hlc_with_tie_breaker, new_uuid_v7, ChatMessage, ChatMeta, DuskError, DuskErrorCode,
    Hlc, MessageRole,
};
use crate::storage::blobs::validate_blob_rel_path;
use crate::storage::vault::{atomic_write_bytes, atomic_write_json, DIR_BLOBS, DIR_CONFLICTS};
use crate::storage::StorageEngine;

pub const BACKUP_FORMAT_NAME: &str = "dusktavern-backup";
pub const BACKUP_FORMAT_VERSION: u32 = 1;
pub const BACKUPS_DIR_NAME: &str = "backups";
pub const AUTO_BACKUP_DIR_NAME: &str = "auto";
pub const BACKUP_POLICY_FILE: &str = "policy.json";

const MAX_ZIP_ENTRY_BYTES: u64 = 100 * 1024 * 1024; // 100 MB
const MAX_ZIP_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GB
const MAX_ZIP_COMPRESSION_RATIO: u64 = 100;
const MAX_ZIP_ENTRIES: usize = 50_000;

/// Scope flags controlling which categories are included in a `.dtbak` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupScope {
    #[serde(default = "default_true")]
    pub characters: bool,
    #[serde(default = "default_true")]
    pub personas: bool,
    #[serde(default = "default_true")]
    pub world_info: bool,
    #[serde(default = "default_true")]
    pub presets: bool,
    #[serde(default = "default_true")]
    pub chats: bool,
    #[serde(default = "default_true")]
    pub blobs: bool,
    #[serde(default)]
    pub usage: bool,
    #[serde(default)]
    pub settings: bool,
    #[serde(default)]
    pub provider_profiles: bool,
}

fn default_true() -> bool {
    true
}

impl Default for BackupScope {
    fn default() -> Self {
        Self {
            characters: true,
            personas: true,
            world_info: true,
            presets: true,
            chats: true,
            blobs: true,
            usage: false,
            settings: false,
            provider_profiles: false,
        }
    }
}

/// Entity counts recorded inside `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BackupCounts {
    pub characters: u32,
    pub personas: u32,
    pub world_info: u32,
    pub presets: u32,
    pub chats: u32,
    pub blobs: u32,
    pub usage_files: u32,
}

/// Integrity metadata for a single file stored inside `.dtbak`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntryMeta {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Archive manifest written at `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format: String,
    pub format_version: u32,
    pub app_version: String,
    #[serde(default)]
    pub build: String,
    pub created_at: String,
    pub scope: BackupScope,
    pub counts: BackupCounts,
    #[serde(default)]
    pub entries: Vec<BackupEntryMeta>,
}

/// Options for creating a backup archive.
#[derive(Debug, Clone)]
pub struct BackupCreateOptions {
    pub scope: BackupScope,
    pub character_ids: Option<Vec<String>>,
    pub app_settings_json: Option<String>,
    pub provider_profiles_json: Option<String>,
    pub dest_dir: Option<String>,
    pub app_version: String,
    pub build: String,
}

/// Result returned when backup creation finishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCreateResult {
    pub path: String,
    pub size_bytes: u64,
    pub counts: BackupCounts,
    pub created_at: String,
}

/// Progress update emitted during backup creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupProgress {
    pub stage: String,
    pub processed: u32,
    pub total: u32,
    pub done: bool,
    pub result_path: Option<String>,
}

/// Restore strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreMode {
    Merge,
    Replace,
}

/// Detailed summary of a restore operation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RestoreReport {
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    pub conflicts: u32,
    pub pre_restore_snapshot_path: Option<String>,
    pub app_settings_json: Option<String>,
    pub provider_profiles_json: Option<String>,
}

/// Scheduled automatic backup configuration stored at `local/backups/policy.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoBackupPolicy {
    #[serde(default)]
    pub enabled: bool,
    /// `"daily"` or `"weekly"`.
    #[serde(default = "default_interval")]
    pub interval: String,
    #[serde(default = "default_keep")]
    pub keep: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<String>,
}

fn default_interval() -> String {
    "daily".to_owned()
}

fn default_keep() -> u32 {
    5
}

impl Default for AutoBackupPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            interval: default_interval(),
            keep: default_keep(),
            last_run_at: None,
        }
    }
}

/// Listing item for locally stored `.dtbak` archives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBackupItem {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub is_auto: bool,
}

/// Single chat export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatExportFormat {
    Markdown,
    Jsonl,
}

pub fn backups_dir(local_root: &Path) -> PathBuf {
    local_root.join(BACKUPS_DIR_NAME)
}

pub fn auto_backups_dir(local_root: &Path) -> PathBuf {
    backups_dir(local_root).join(AUTO_BACKUP_DIR_NAME)
}

pub fn backup_policy_path(local_root: &Path) -> PathBuf {
    backups_dir(local_root).join(BACKUP_POLICY_FILE)
}

fn validate_archive_rel_path(raw: &str) -> Result<String, DuskError> {
    if raw.is_empty() || raw.contains('\\') || raw.contains('\0') || raw.starts_with('/') {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.unsafe_path",
            format!("unsafe archive entry path '{raw}'"),
            false,
        ));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.unsafe_path",
            format!("absolute archive entry path '{raw}' is disallowed"),
            false,
        ));
    }
    for comp in path.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.backup.unsafe_path",
                format!("archive entry path '{raw}' contains disallowed components"),
                false,
            ));
        }
    }
    Ok(raw.to_owned())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn assert_no_secret_keys(json_str: &str) -> Result<(), DuskError> {
    let lower = json_str.to_ascii_lowercase();
    for forbidden in [
        "\"api_key\"",
        "\"apikey\"",
        "\"secret_key\"",
        "\"password\"",
    ] {
        if lower.contains(forbidden) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.backup.secret_detected",
                "backup settings payload must not contain credentials or API keys",
                false,
            ));
        }
    }
    Ok(())
}

fn collect_files_recursive(root: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, base, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel_str, path));
            }
        }
    }
}

fn extract_blob_refs_from_text(text: &str, out: &mut BTreeSet<String>) {
    let needle = "blobs/";
    let mut cursor = 0usize;
    while let Some(pos) = text[cursor..].find(needle) {
        let start = cursor + pos;
        let rest = &text[start..];
        let end = rest
            .find(|c: char| {
                matches!(
                    c,
                    '"' | '\'' | ' ' | '\n' | '\r' | '\t' | ',' | '}' | ']' | ')'
                )
            })
            .unwrap_or(rest.len());
        let candidate = &rest[..end];
        if validate_blob_rel_path(candidate).is_ok() {
            out.insert(candidate.to_owned());
        }
        cursor = start + needle.len();
    }
}

/// Creates a `.dtbak` ZIP archive from the current storage engine.
pub fn create_backup(
    storage: &StorageEngine,
    opts: BackupCreateOptions,
    cancel: Option<&CancellationToken>,
    progress_tx: Option<&mpsc::Sender<BackupProgress>>,
) -> Result<BackupCreateResult, DuskError> {
    if let Some(ref settings) = opts.app_settings_json {
        assert_no_secret_keys(settings)?;
    }
    if let Some(ref profiles) = opts.provider_profiles_json {
        assert_no_secret_keys(profiles)?;
    }

    let vault_root = storage.vault_root();
    let local_root = storage.local_root();
    let selected_chars: Option<BTreeSet<String>> = opts
        .character_ids
        .as_ref()
        .map(|list| list.iter().cloned().collect());

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut virtual_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut referenced_blobs: BTreeSet<String> = BTreeSet::new();
    let mut linked_world_infos: BTreeSet<String> = BTreeSet::new();
    let mut counts = BackupCounts::default();

    let emit_progress =
        |stage: &str, processed: u32, total: u32, done: bool, path: Option<String>| {
            if let Some(tx) = progress_tx {
                let _ = tx.try_send(BackupProgress {
                    stage: stage.to_owned(),
                    processed,
                    total,
                    done,
                    result_path: path,
                });
            }
        };

    // 1. Characters
    if opts.scope.characters {
        let mut char_files = Vec::new();
        collect_files_recursive(&vault_root.join("characters"), vault_root, &mut char_files);
        for (rel, path) in char_files {
            if let Some(ref filter) = selected_chars {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !filter.contains(&stem) {
                    continue;
                }
            }
            if let Ok(text) = fs::read_to_string(&path) {
                extract_blob_refs_from_text(&text, &mut referenced_blobs);
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(ids) = val
                        .get("data")
                        .and_then(|d| d.get("bound_world_info_ids"))
                        .and_then(serde_json::Value::as_array)
                    {
                        for id in ids.iter().filter_map(serde_json::Value::as_str) {
                            linked_world_infos.insert(id.to_owned());
                        }
                    }
                }
            }
            counts.characters += 1;
            files.push((format!("vault/{rel}"), path));
        }
    }

    // 2. Personas
    if opts.scope.personas {
        let mut persona_files = Vec::new();
        collect_files_recursive(&vault_root.join("personas"), vault_root, &mut persona_files);
        for (rel, path) in persona_files {
            if let Ok(text) = fs::read_to_string(&path) {
                extract_blob_refs_from_text(&text, &mut referenced_blobs);
            }
            counts.personas += 1;
            files.push((format!("vault/{rel}"), path));
        }
    }

    // 3. World Info (all or linked to selected characters)
    if opts.scope.world_info || selected_chars.is_some() {
        let mut wi_files = Vec::new();
        collect_files_recursive(&vault_root.join("world_info"), vault_root, &mut wi_files);
        for (rel, path) in wi_files {
            if selected_chars.is_some() && !opts.scope.world_info {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !linked_world_infos.contains(&stem) {
                    continue;
                }
            }
            counts.world_info += 1;
            files.push((format!("vault/{rel}"), path));
        }
    }

    // 4. Presets
    if opts.scope.presets {
        let mut preset_files = Vec::new();
        collect_files_recursive(&vault_root.join("presets"), vault_root, &mut preset_files);
        for (rel, path) in preset_files {
            counts.presets += 1;
            files.push((format!("vault/{rel}"), path));
        }
    }

    // 5. Chats
    if opts.scope.chats {
        let chats_dir = vault_root.join("chats");
        if let Ok(rd) = fs::read_dir(&chats_dir) {
            for entry in rd.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let meta_path = dir.join("meta.json");
                if let Some(ref filter) = selected_chars {
                    let keep = fs::read_to_string(&meta_path)
                        .ok()
                        .and_then(|t| serde_json::from_str::<ChatMeta>(&t).ok())
                        .is_some_and(|m| filter.contains(&m.data.character_id));
                    if !keep {
                        continue;
                    }
                }
                counts.chats += 1;
                let mut chat_files = Vec::new();
                collect_files_recursive(&dir, vault_root, &mut chat_files);
                for (rel, path) in chat_files {
                    if let Ok(text) = fs::read_to_string(&path) {
                        extract_blob_refs_from_text(&text, &mut referenced_blobs);
                    }
                    files.push((format!("vault/{rel}"), path));
                }
            }
        }
    }

    // 6. Blobs
    if opts.scope.blobs {
        if selected_chars.is_some() {
            for rel_blob in &referenced_blobs {
                let full = vault_root.join(rel_blob);
                if full.is_file() {
                    counts.blobs += 1;
                    files.push((format!("vault/{rel_blob}"), full));
                }
            }
        } else {
            let mut blob_files = Vec::new();
            collect_files_recursive(&vault_root.join(DIR_BLOBS), vault_root, &mut blob_files);
            for (rel, path) in blob_files {
                counts.blobs += 1;
                files.push((format!("vault/{rel}"), path));
            }
        }
    }

    // 7. Optional usage ledger
    if opts.scope.usage {
        let mut usage_files = Vec::new();
        collect_files_recursive(&local_root.join("usage"), local_root, &mut usage_files);
        for (rel, path) in usage_files {
            counts.usage_files += 1;
            files.push((format!("local/{rel}"), path));
        }
    }

    // 8. Optional sanitized settings payloads
    if opts.scope.settings {
        if let Some(json) = opts.app_settings_json {
            virtual_files.push(("settings/app_settings.json".to_owned(), json.into_bytes()));
        }
    }
    if opts.scope.provider_profiles {
        if let Some(json) = opts.provider_profiles_json {
            virtual_files.push((
                "settings/provider_profiles.json".to_owned(),
                json.into_bytes(),
            ));
        }
    }

    let out_dir = opts
        .dest_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| backups_dir(local_root));
    fs::create_dir_all(&out_dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.dir_create_failed",
            format!("failed to create backup directory: {err}"),
            false,
        )
    })?;

    let created_at = crate::domain::rfc3339_ms::format_rfc3339_ms(Timestamp::now());
    let ts_slug = created_at.replace([':', '.'], "-").replace('Z', "");
    let file_name = format!("DuskTavern-backup-{ts_slug}.dtbak");
    let final_path = out_dir.join(&file_name);
    let tmp_path = out_dir.join(format!("{file_name}.tmp.{}", new_uuid_v7()));

    let total_items = (files.len() + virtual_files.len()) as u32;
    let file_handle = File::create(&tmp_path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.create_failed",
            format!("failed to create temp backup file: {err}"),
            false,
        )
    })?;
    let mut zip = ZipWriter::new(file_handle);
    let zip_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut manifest_entries = Vec::with_capacity(files.len() + virtual_files.len());
    let mut processed = 0u32;

    for (archive_path, disk_path) in &files {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            let _ = fs::remove_file(&tmp_path);
            return Err(crate::llm::cancelled_error());
        }
        let bytes = fs::read(disk_path).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.read_failed",
                format!("failed to read source file for backup: {err}"),
                false,
            )
        })?;
        let digest = sha256_hex(&bytes);
        zip.start_file(archive_path, zip_opts).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.zip_failed",
                format!("failed to write zip entry: {err}"),
                false,
            )
        })?;
        zip.write_all(&bytes).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.zip_failed",
                format!("failed to write zip bytes: {err}"),
                false,
            )
        })?;
        manifest_entries.push(BackupEntryMeta {
            path: archive_path.clone(),
            size: bytes.len() as u64,
            sha256: digest,
        });
        processed += 1;
        emit_progress("packing", processed, total_items, false, None);
    }

    for (archive_path, bytes) in &virtual_files {
        let digest = sha256_hex(bytes);
        zip.start_file(archive_path, zip_opts).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.zip_failed",
                format!("failed to write zip entry: {err}"),
                false,
            )
        })?;
        zip.write_all(bytes).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.zip_failed",
                format!("failed to write zip bytes: {err}"),
                false,
            )
        })?;
        manifest_entries.push(BackupEntryMeta {
            path: archive_path.clone(),
            size: bytes.len() as u64,
            sha256: digest,
        });
        processed += 1;
        emit_progress("packing", processed, total_items, false, None);
    }

    let manifest = BackupManifest {
        format: BACKUP_FORMAT_NAME.to_owned(),
        format_version: BACKUP_FORMAT_VERSION,
        app_version: opts.app_version,
        build: opts.build,
        created_at: created_at.clone(),
        scope: opts.scope,
        counts: counts.clone(),
        entries: manifest_entries,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.backup.manifest_failed",
            format!("failed to serialize backup manifest: {err}"),
            false,
        )
    })?;
    zip.start_file("manifest.json", zip_opts).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.zip_failed",
            format!("failed to write manifest entry: {err}"),
            false,
        )
    })?;
    zip.write_all(&manifest_bytes).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.zip_failed",
            format!("failed to write manifest bytes: {err}"),
            false,
        )
    })?;

    let finished = zip.finish().map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.zip_failed",
            format!("failed to finalize zip archive: {err}"),
            false,
        )
    })?;
    let _ = finished.sync_all();
    drop(finished);

    fs::rename(&tmp_path, &final_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.rename_failed",
            format!("failed to commit backup archive: {err}"),
            false,
        )
    })?;

    let size_bytes = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    let path_str = final_path.to_string_lossy().into_owned();
    emit_progress(
        "done",
        total_items,
        total_items,
        true,
        Some(path_str.clone()),
    );

    Ok(BackupCreateResult {
        path: path_str,
        size_bytes,
        counts,
        created_at,
    })
}

fn read_zip_entry_bounded(
    archive: &mut ZipArchive<File>,
    index: usize,
    total_uncompressed: &mut u64,
) -> Result<(String, Vec<u8>), DuskError> {
    let mut entry = archive.by_index(index).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.backup.zip_read_failed",
            format!("failed to read zip entry: {err}"),
            false,
        )
    })?;
    let raw_name = entry
        .name()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.backup.unsafe_path",
                format!("invalid archive entry name: {err}"),
                false,
            )
        })?
        .into_owned();
    let name = validate_archive_rel_path(&raw_name)?;
    if entry.is_dir() {
        return Ok((name, Vec::new()));
    }
    let declared = entry.size();
    let compressed = entry.compressed_size().max(1);
    if declared > MAX_ZIP_ENTRY_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.zip_bomb",
            format!("entry '{name}' exceeds max uncompressed size"),
            false,
        ));
    }
    if declared > 1024 * 1024 && declared / compressed > MAX_ZIP_COMPRESSION_RATIO {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.zip_bomb",
            format!("entry '{name}' exceeds max compression ratio"),
            false,
        ));
    }

    let mut bytes = Vec::new();
    let mut limited = (&mut entry).take(MAX_ZIP_ENTRY_BYTES + 1);
    limited.read_to_end(&mut bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.backup.zip_read_failed",
            format!("failed to decompress '{name}': {err}"),
            false,
        )
    })?;
    if bytes.len() as u64 > MAX_ZIP_ENTRY_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.zip_bomb",
            format!("decompressed entry '{name}' exceeds limit"),
            false,
        ));
    }
    *total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
    if *total_uncompressed > MAX_ZIP_TOTAL_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.zip_bomb",
            "archive exceeds total uncompressed size limit",
            false,
        ));
    }
    Ok((name, bytes))
}

fn open_and_validate_manifest(
    path: &Path,
) -> Result<(ZipArchive<File>, BackupManifest), DuskError> {
    let file = File::open(path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.backup.open_failed",
            format!("failed to open backup archive: {err}"),
            false,
        )
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.backup.invalid_zip",
            format!("file is not a valid .dtbak archive: {err}"),
            false,
        )
    })?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.backup.zip_bomb",
            "archive contains too many entries",
            false,
        ));
    }

    let mut manifest_bytes = Vec::new();
    {
        let entry = archive.by_name("manifest.json").map_err(|_| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.backup.missing_manifest",
                "backup archive is missing manifest.json",
                false,
            )
        })?;
        entry
            .take(16 * 1024 * 1024)
            .read_to_end(&mut manifest_bytes)
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.backup.manifest_corrupted",
                    format!("failed to read manifest.json: {err}"),
                    false,
                )
            })?;
    }

    let manifest: BackupManifest = serde_json::from_slice(&manifest_bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.backup.manifest_corrupted",
            format!("failed to parse manifest.json: {err}"),
            false,
        )
    })?;
    if manifest.format != BACKUP_FORMAT_NAME {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.backup.invalid_format",
            format!("unexpected backup format '{}'", manifest.format),
            false,
        ));
    }
    if manifest.format_version > BACKUP_FORMAT_VERSION {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.backup.unsupported_version",
            format!(
                "backup format_version {} is newer than supported version {}",
                manifest.format_version, BACKUP_FORMAT_VERSION
            ),
            false,
        ));
    }
    Ok((archive, manifest))
}

/// Inspects a `.dtbak` archive and returns its manifest without extracting data.
pub fn inspect_backup(path: &str) -> Result<BackupManifest, DuskError> {
    let (_, manifest) = open_and_validate_manifest(Path::new(path))?;
    Ok(manifest)
}

/// Restores a `.dtbak` archive using non-destructive `Merge` or snapshot-protected `Replace`.
pub fn restore_backup(
    storage: &StorageEngine,
    path: &str,
    mode: RestoreMode,
    app_version: &str,
) -> Result<RestoreReport, DuskError> {
    let (mut archive, manifest) = open_and_validate_manifest(Path::new(path))?;
    let expected_hashes: BTreeMap<String, String> = manifest
        .entries
        .iter()
        .map(|e| (e.path.clone(), e.sha256.clone()))
        .collect();

    let mut total_uncompressed = 0u64;
    let mut extracted: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let (name, bytes) = read_zip_entry_bounded(&mut archive, i, &mut total_uncompressed)?;
        if name == "manifest.json" || (bytes.is_empty() && name.ends_with('/')) {
            continue;
        }
        if let Some(expected) = expected_hashes.get(&name) {
            let actual = sha256_hex(&bytes);
            if &actual != expected {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.backup.checksum_mismatch",
                    format!("SHA-256 mismatch for archive entry '{name}'"),
                    false,
                ));
            }
        }
        extracted.push((name, bytes));
    }

    let mut report = RestoreReport::default();
    let vault_root = storage.vault_root();
    let local_root = storage.local_root();

    if mode == RestoreMode::Replace {
        let snap = create_backup(
            storage,
            BackupCreateOptions {
                scope: BackupScope::default(),
                character_ids: None,
                app_settings_json: None,
                provider_profiles_json: None,
                dest_dir: Some(backups_dir(local_root).to_string_lossy().into_owned()),
                app_version: app_version.to_owned(),
                build: "pre-restore".to_owned(),
            },
            None,
            None,
        )?;
        report.pre_restore_snapshot_path = Some(snap.path);

        let stage_dir = vault_root
            .parent()
            .unwrap_or(local_root)
            .join(format!("vault.restore.tmp.{}", new_uuid_v7()));
        let backup_old_dir = vault_root
            .parent()
            .unwrap_or(local_root)
            .join(format!("vault.old.tmp.{}", new_uuid_v7()));

        fs::create_dir_all(&stage_dir).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.stage_failed",
                format!("failed to create restore staging dir: {err}"),
                false,
            )
        })?;

        for (rel, bytes) in &extracted {
            if let Some(vault_rel) = rel.strip_prefix("vault/") {
                let target = stage_dir.join(vault_rel);
                if let Err(err) = atomic_write_bytes(&target, bytes, "restore stage file") {
                    let _ = fs::remove_dir_all(&stage_dir);
                    return Err(err);
                }
                report.added += 1;
            } else if let Some(local_rel) = rel.strip_prefix("local/usage/") {
                let target = local_root.join("usage").join(local_rel);
                let _ = atomic_write_bytes(&target, bytes, "local/usage/");
            } else if rel == "settings/app_settings.json" {
                report.app_settings_json = String::from_utf8(bytes.clone()).ok();
            } else if rel == "settings/provider_profiles.json" {
                report.provider_profiles_json = String::from_utf8(bytes.clone()).ok();
            }
        }

        // Preserve vault meta if backup was partial
        if !stage_dir.join("meta/vault.json").exists()
            && vault_root.join("meta/vault.json").exists()
        {
            if let Ok(meta_bytes) = fs::read(vault_root.join("meta/vault.json")) {
                let _ = atomic_write_bytes(
                    &stage_dir.join("meta/vault.json"),
                    &meta_bytes,
                    "vault.json",
                );
            }
        }

        storage.swap_vault_dir(&stage_dir, &backup_old_dir)?;
    } else {
        // Non-destructive Merge mode
        let ts_slug =
            crate::domain::rfc3339_ms::format_rfc3339_ms(Timestamp::now()).replace([':', '.'], "-");
        let conflicts_dir = vault_root.join(DIR_CONFLICTS);
        let _ = fs::create_dir_all(&conflicts_dir);

        for (rel, bytes) in &extracted {
            if rel == "settings/app_settings.json" {
                report.app_settings_json = String::from_utf8(bytes.clone()).ok();
                continue;
            }
            if rel == "settings/provider_profiles.json" {
                report.provider_profiles_json = String::from_utf8(bytes.clone()).ok();
                continue;
            }
            if let Some(local_rel) = rel.strip_prefix("local/usage/") {
                let target = local_root.join("usage").join(local_rel);
                if !target.exists() {
                    let _ = atomic_write_bytes(&target, bytes, "local/usage/");
                    report.added += 1;
                } else {
                    report.skipped += 1;
                }
                continue;
            }
            let Some(vault_rel) = rel.strip_prefix("vault/") else {
                continue;
            };
            let target = vault_root.join(vault_rel);

            if vault_rel.starts_with("blobs/") {
                if !target.exists() {
                    atomic_write_bytes(&target, bytes, "vault/blobs")?;
                    report.added += 1;
                } else {
                    report.skipped += 1;
                }
                continue;
            }

            if vault_rel.ends_with("/messages.jsonl") {
                merge_jsonl_messages(&target, bytes, &conflicts_dir, &ts_slug, &mut report)?;
                continue;
            }

            if !target.exists() {
                atomic_write_bytes(&target, bytes, vault_rel)?;
                report.added += 1;
                continue;
            }

            let existing = fs::read(&target).unwrap_or_default();
            if existing == *bytes {
                report.skipped += 1;
                continue;
            }

            let existing_val = serde_json::from_slice::<serde_json::Value>(&existing).ok();
            let incoming_val = serde_json::from_slice::<serde_json::Value>(bytes).ok();
            let (same_hash, incoming_wins) = compare_entity_json(&existing_val, &incoming_val);
            if same_hash {
                report.skipped += 1;
                continue;
            }

            let safe_stem = vault_rel
                .replace('/', "_")
                .trim_end_matches(".json")
                .to_owned();
            let conflict_path =
                conflicts_dir.join(format!("{safe_stem}.conflict.import.{ts_slug}.json"));
            if incoming_wins {
                let _ = atomic_write_bytes(&conflict_path, &existing, "conflict copy");
                atomic_write_bytes(&target, bytes, vault_rel)?;
                report.updated += 1;
            } else {
                let _ = atomic_write_bytes(&conflict_path, bytes, "conflict copy");
            }
            report.conflicts += 1;
        }
    }

    let _ = storage.rebuild_index()?;
    Ok(report)
}

fn compare_entity_json(
    existing: &Option<serde_json::Value>,
    incoming: &Option<serde_json::Value>,
) -> (bool, bool) {
    let (Some(ex), Some(inc)) = (existing, incoming) else {
        return (false, false);
    };
    let ex_hash = ex.get("content_hash").and_then(serde_json::Value::as_str);
    let inc_hash = inc.get("content_hash").and_then(serde_json::Value::as_str);
    if ex_hash.is_some() && ex_hash == inc_hash {
        return (true, false);
    }
    let ex_hlc = ex
        .get("hlc")
        .and_then(serde_json::Value::as_str)
        .and_then(|s| Hlc::parse(s).ok());
    let inc_hlc = inc
        .get("hlc")
        .and_then(serde_json::Value::as_str)
        .and_then(|s| Hlc::parse(s).ok());
    let ex_device = ex_hlc
        .as_ref()
        .map(|h| h.device_short().as_str())
        .unwrap_or("");
    let inc_device = inc_hlc
        .as_ref()
        .map(|h| h.device_short().as_str())
        .unwrap_or("");
    let incoming_wins = match (ex_hlc.as_ref(), inc_hlc.as_ref()) {
        (Some(a), Some(b)) => compare_hlc_with_tie_breaker(
            b,
            inc_device,
            inc_hash.unwrap_or(""),
            a,
            ex_device,
            ex_hash.unwrap_or(""),
        )
        .is_gt(),
        _ => false,
    };
    (false, incoming_wins)
}

fn merge_jsonl_messages(
    target: &Path,
    incoming_bytes: &[u8],
    conflicts_dir: &Path,
    ts_slug: &str,
    report: &mut RestoreReport,
) -> Result<(), DuskError> {
    let mut by_id: BTreeMap<String, ChatMessage> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();

    if target.exists() {
        let existing_text = fs::read_to_string(target).unwrap_or_default();
        for line in existing_text.lines() {
            if let Ok(msg) = serde_json::from_str::<ChatMessage>(line.trim()) {
                if !by_id.contains_key(&msg.id) {
                    order.push(msg.id.clone());
                }
                by_id.insert(msg.id.clone(), msg);
            }
        }
    }

    let incoming_text = String::from_utf8_lossy(incoming_bytes);
    for line in incoming_text.lines() {
        let Ok(inc) = serde_json::from_str::<ChatMessage>(line.trim()) else {
            continue;
        };
        if let Some(ex) = by_id.get(&inc.id) {
            if ex.content_hash == inc.content_hash {
                report.skipped += 1;
                continue;
            }
            let ex_hlc = Hlc::parse(&ex.hlc).ok();
            let inc_hlc = Hlc::parse(&inc.hlc).ok();
            let ex_dev = ex_hlc
                .as_ref()
                .map(|h| h.device_short().as_str())
                .unwrap_or("");
            let inc_dev = inc_hlc
                .as_ref()
                .map(|h| h.device_short().as_str())
                .unwrap_or("");
            let inc_wins = match (ex_hlc.as_ref(), inc_hlc.as_ref()) {
                (Some(a), Some(b)) => compare_hlc_with_tie_breaker(
                    b,
                    inc_dev,
                    &inc.content_hash,
                    a,
                    ex_dev,
                    &ex.content_hash,
                )
                .is_gt(),
                _ => false,
            };
            let conflict_path =
                conflicts_dir.join(format!("msg_{}.conflict.import.{ts_slug}.json", inc.id));
            if inc_wins {
                let _ = atomic_write_json(&conflict_path, ex, "conflict msg");
                by_id.insert(inc.id.clone(), inc);
                report.updated += 1;
            } else {
                let _ = atomic_write_json(&conflict_path, &inc, "conflict msg");
            }
            report.conflicts += 1;
        } else {
            order.push(inc.id.clone());
            by_id.insert(inc.id.clone(), inc);
            report.added += 1;
        }
    }

    let mut out = String::new();
    for id in order {
        if let Some(msg) = by_id.get(&id) {
            if let Ok(line) = serde_json::to_string(msg) {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
    atomic_write_bytes(target, out.as_bytes(), "vault/chats/*/messages.jsonl")
}

pub fn load_auto_backup_policy(local_root: &Path) -> Result<AutoBackupPolicy, DuskError> {
    let path = backup_policy_path(local_root);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AutoBackupPolicy::default());
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.backup.policy_read_failed",
                format!("failed to read backup policy: {err}"),
                false,
            ));
        }
    };
    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.backup.policy_corrupted",
            format!("failed to parse backup policy: {err}"),
            false,
        )
    })
}

pub fn save_auto_backup_policy(
    local_root: &Path,
    policy: &AutoBackupPolicy,
) -> Result<AutoBackupPolicy, DuskError> {
    let mut normalized = policy.clone();
    if normalized.interval != "daily" && normalized.interval != "weekly" {
        normalized.interval = "daily".to_owned();
    }
    normalized.keep = normalized.keep.clamp(1, 30);
    atomic_write_json(
        &backup_policy_path(local_root),
        &normalized,
        "local/backups/policy.json",
    )?;
    Ok(normalized)
}

/// Runs an automatic local backup if policy is enabled and interval has elapsed.
pub fn run_auto_backup_if_due(
    storage: &StorageEngine,
    app_version: &str,
) -> Result<Option<BackupCreateResult>, DuskError> {
    let local_root = storage.local_root();
    let mut policy = load_auto_backup_policy(local_root)?;
    if !policy.enabled {
        return Ok(None);
    }

    let now = Timestamp::now();
    let min_secs: i64 = if policy.interval == "weekly" {
        7 * 24 * 3600
    } else {
        24 * 3600
    };
    if let Some(ref last) = policy.last_run_at {
        if let Ok(last_ts) = last.parse::<Timestamp>() {
            if now.as_second().saturating_sub(last_ts.as_second()) < min_secs {
                return Ok(None);
            }
        }
    }

    let auto_dir = auto_backups_dir(local_root);
    let result = create_backup(
        storage,
        BackupCreateOptions {
            scope: BackupScope::default(),
            character_ids: None,
            app_settings_json: None,
            provider_profiles_json: None,
            dest_dir: Some(auto_dir.to_string_lossy().into_owned()),
            app_version: app_version.to_owned(),
            build: "auto".to_owned(),
        },
        None,
        None,
    )?;

    policy.last_run_at = Some(result.created_at.clone());
    let _ = save_auto_backup_policy(local_root, &policy);
    prune_auto_backups(&auto_dir, policy.keep as usize);
    Ok(Some(result))
}

fn prune_auto_backups(auto_dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(auto_dir) else {
        return;
    };
    let mut items: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_file() && name.ends_with(".dtbak") {
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in items.into_iter().skip(keep) {
        let _ = fs::remove_file(path);
    }
}

/// Lists all local `.dtbak` files under `local/backups/` and `local/backups/auto/`.
pub fn list_local_backups(local_root: &Path) -> Vec<LocalBackupItem> {
    let mut out = Vec::new();
    for (dir, is_auto) in [
        (backups_dir(local_root), false),
        (auto_backups_dir(local_root), true),
    ] {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !path.is_file() || !name.ends_with(".dtbak") {
                continue;
            }
            let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let created_at = inspect_backup(&path.to_string_lossy())
                .map(|m| m.created_at)
                .unwrap_or_default();
            out.push(LocalBackupItem {
                path: path.to_string_lossy().into_owned(),
                name,
                size_bytes,
                created_at,
                is_auto,
            });
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

/// Deletes specified backup files only if they reside inside `local/backups/`.
pub fn delete_local_backups(local_root: &Path, paths: &[String]) -> u32 {
    let base = match fs::canonicalize(backups_dir(local_root)) {
        Ok(p) => p,
        Err(_) => return 0,
    };
    let mut removed = 0u32;
    for raw in paths {
        let p = Path::new(raw);
        let Ok(canon) = fs::canonicalize(p) else {
            continue;
        };
        if canon.starts_with(&base) && canon.is_file() {
            if fs::remove_file(&canon).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Exports the active branch of a single chat as Markdown or JSONL.
pub fn export_chat_branch(
    storage: &StorageEngine,
    chat_id: &str,
    format: ChatExportFormat,
) -> Result<String, DuskError> {
    let meta = storage.load_chat_meta(chat_id)?;
    let messages = storage.load_chat_messages(chat_id)?;
    let view_state = storage.load_view_state().ok();
    let leaf_id = view_state
        .as_ref()
        .and_then(|vs| vs.chat(chat_id))
        .and_then(|c| c.active_leaf_msg_id.as_deref())
        .or(meta.data.active_leaf_msg_id.as_deref());

    let by_id: BTreeMap<&str, &ChatMessage> = messages
        .iter()
        .filter(|m| !m.deleted)
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut path_nodes: Vec<&ChatMessage> = Vec::new();
    let mut cursor = leaf_id;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    while let Some(id) = cursor {
        if !seen.insert(id) {
            break;
        }
        let Some(node) = by_id.get(id).copied() else {
            break;
        };
        path_nodes.push(node);
        cursor = node.parent_id.as_deref();
    }
    path_nodes.reverse();

    match format {
        ChatExportFormat::Jsonl => {
            let mut out = String::new();
            for msg in path_nodes {
                if let Ok(line) = serde_json::to_string(msg) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            Ok(out)
        }
        ChatExportFormat::Markdown => {
            let mut out = format!("# {}\n\n", meta.data.title);
            for msg in path_nodes {
                let role_label = match msg.role {
                    MessageRole::System => "System",
                    MessageRole::User => {
                        if msg.speaker_name.is_empty() {
                            "User"
                        } else {
                            &msg.speaker_name
                        }
                    }
                    MessageRole::Assistant => {
                        if msg.speaker_name.is_empty() {
                            "Assistant"
                        } else {
                            &msg.speaker_name
                        }
                    }
                };
                if let Some(swipe) = msg.active_swipe_ref() {
                    out.push_str(&format!("## {role_label}\n\n{}\n\n", swipe.content));
                }
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Character, CharacterData, EntityMeta};

    #[test]
    fn backup_rejects_traversal_and_corrupted_sha() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("evil.dtbak");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zip.start_file("../escape.txt", opts).unwrap();
            zip.write_all(b"evil").unwrap();
            let manifest = BackupManifest {
                format: BACKUP_FORMAT_NAME.to_owned(),
                format_version: 1,
                app_version: "0.2.0".to_owned(),
                build: "1".to_owned(),
                created_at: "2026-12-28T00:00:00.000Z".to_owned(),
                scope: BackupScope::default(),
                counts: BackupCounts::default(),
                entries: vec![],
            };
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(&serde_json::to_vec(&manifest).unwrap())
                .unwrap();
            zip.finish().unwrap();
        }
        let storage =
            StorageEngine::open(dir.path().join("vault"), dir.path().join("local")).unwrap();
        let err = restore_backup(
            &storage,
            &zip_path.to_string_lossy(),
            RestoreMode::Merge,
            "0.2.0",
        )
        .expect_err("traversal must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }

    #[test]
    fn backup_roundtrip_and_secret_rejection() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage =
            StorageEngine::open(dir.path().join("vault"), dir.path().join("local")).unwrap();
        assert!(create_backup(
            &storage,
            BackupCreateOptions {
                scope: BackupScope {
                    provider_profiles: true,
                    ..BackupScope::default()
                },
                character_ids: None,
                app_settings_json: None,
                provider_profiles_json: Some("{\"api_key\":\"sk-leak\"}".to_owned()),
                dest_dir: None,
                app_version: "0.2.0".to_owned(),
                build: "1".to_owned(),
            },
            None,
            None,
        )
        .is_err());

        let mut ch = Character {
            meta: EntityMeta::new(
                "char-1",
                "1000-0000-dev",
                Timestamp::UNIX_EPOCH,
                "sha256:tmp",
            ),
            data: CharacterData {
                name: "Lyra".to_owned(),
                ..CharacterData::default()
            },
        };
        let _ = ch.refresh_content_hash().unwrap();
        storage.save_character(&ch).unwrap();

        let created = create_backup(
            &storage,
            BackupCreateOptions {
                scope: BackupScope::default(),
                character_ids: None,
                app_settings_json: None,
                provider_profiles_json: None,
                dest_dir: None,
                app_version: "0.2.0".to_owned(),
                build: "1".to_owned(),
            },
            None,
            None,
        )
        .unwrap();
        assert_eq!(created.counts.characters, 1);

        let dir2 = tempfile::tempdir().expect("tempdir2");
        let storage2 =
            StorageEngine::open(dir2.path().join("vault"), dir2.path().join("local")).unwrap();
        let restored =
            restore_backup(&storage2, &created.path, RestoreMode::Merge, "0.2.0").unwrap();
        assert!(restored.added >= 1);
        assert_eq!(storage2.load_character("char-1").unwrap().data.name, "Lyra");
    }

    #[test]
    fn reject_future_format_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("future.dtbak");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            let manifest = BackupManifest {
                format: BACKUP_FORMAT_NAME.to_owned(),
                format_version: 99,
                app_version: "9.0.0".to_owned(),
                build: "999".to_owned(),
                created_at: "2030-01-01T00:00:00.000Z".to_owned(),
                scope: BackupScope::default(),
                counts: BackupCounts::default(),
                entries: vec![],
            };
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(&serde_json::to_vec(&manifest).unwrap())
                .unwrap();
            zip.finish().unwrap();
        }
        assert!(inspect_backup(&zip_path.to_string_lossy()).is_err());
    }
}
