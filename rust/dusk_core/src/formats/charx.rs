//! Clean-room `.charx` (ZIP + `card.json` + `assets/`) character card importer and exporter.
//!
//! Aligned with Character Card V3 CharX container specification and `docs/ST_COMPAT_SPEC.md` §2.2:
//! - Enforces a raw archive size ceiling (`128 MiB`) before opening the ZIP container.
//! - Validates **every** archive entry with `entry.enclosed_name()`, rejecting `../` path traversal,
//!   backslashes, NUL bytes, absolute/drive paths, symlinks, and duplicate entry names.
//! - Protects against Zip Bombs using `std::io::Read::take(max_bytes + 1)` streaming bounds
//!   (never trusting declared ZIP header `uncompressed_size`), enforcing both per-file (`32 MiB`)
//!   and total archive (`128 MiB`) limits across `card.json`, referenced assets, and unreferenced
//!   entries (using a zero-heap-allocation 8 KiB stack buffer for unreferenced entries).
//! - Extracts binary assets into deterministic `ImportedBlob` entries matching `vault/blobs/` paths.
//! - Exports Character Card V3 `card.json` + sanitized, deduplicated `assets/<type>/<name>.<ext>`
//!   entries (with embedded lorebook and lossless unknown `extensions`) back into `.charx` archives
//!   that pass [`import_charx_bytes`] validation.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path};

use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::domain::{CharacterAsset, CharacterData, DuskError, DuskErrorCode, WorldInfoData};
use crate::formats::card_v3::{build_v3_card_value, parse_card_json_value_internal};
use crate::formats::{
    compute_canonical_blob_path, normalize_asset_ext, sniff_media_ext, ImportedBlob,
    ImportedCharacterBundle,
};

/// Default raw compressed `.charx` archive size limit (`128 MiB`).
pub const DEFAULT_MAX_CHARX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

/// Default per-file uncompressed size limit for `.charx` imports (`32 MiB`).
pub const DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Default total uncompressed size limit across an entire `.charx` import (`128 MiB`).
pub const DEFAULT_MAX_CHARX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;

/// Default size limit for `card.json` inside a `.charx` archive (`16 MiB`).
pub const DEFAULT_MAX_CHARX_CARD_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// Default maximum number of ZIP entries allowed in a `.charx` archive.
pub const DEFAULT_MAX_CHARX_ENTRIES: usize = 2_048;

const UNIX_MODE_FILE_TYPE_MASK: u32 = 0o170_000;
const UNIX_MODE_SYMLINK: u32 = 0o120_000;

/// Configurable resource limits for `.charx` archive extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharxImportLimits {
    pub max_archive_bytes: u64,
    pub max_single_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_card_json_bytes: u64,
    pub max_entries: usize,
}

impl Default for CharxImportLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: DEFAULT_MAX_CHARX_ARCHIVE_BYTES,
            max_single_file_bytes: DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES,
            max_total_bytes: DEFAULT_MAX_CHARX_TOTAL_BYTES,
            max_card_json_bytes: DEFAULT_MAX_CHARX_CARD_JSON_BYTES,
            max_entries: DEFAULT_MAX_CHARX_ENTRIES,
        }
    }
}

fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Validates and canonicalizes a relative path inside a `.charx` ZIP archive.
/// Rejects path traversal (`..`), absolute paths, backslashes, NUL bytes, and Windows drive prefixes.
fn canonicalize_archive_rel_path(raw: &str) -> Result<String, DuskError> {
    if raw.is_empty()
        || raw.contains('\\')
        || raw.contains('\0')
        || raw.starts_with('/')
        || has_windows_drive_prefix(raw)
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.charx_path_traversal",
            format!("disallowed archive path '{raw}' in .charx container"),
            false,
        ));
    }

    let mut segments = Vec::new();
    for component in Path::new(raw).components() {
        match component {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.formats.charx_path_traversal",
                        format!("non-UTF-8 path segment in '{raw}'"),
                        false,
                    )
                })?;
                if s.is_empty() || s == "." || s == ".." {
                    return Err(DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.formats.charx_path_traversal",
                        format!("path traversal segment detected in '{raw}'"),
                        false,
                    ));
                }
                segments.push(s);
            }
            Component::CurDir => {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.formats.charx_path_traversal",
                    format!("non-canonical path component '.' in '{raw}'"),
                    false,
                ));
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.formats.charx_path_traversal",
                    format!("path traversal or absolute path detected in '{raw}'"),
                    false,
                ));
            }
        }
    }

    if segments.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.charx_path_traversal",
            "empty path inside .charx archive",
            false,
        ));
    }

    Ok(segments.join("/"))
}

fn strip_embedded_uri_scheme(uri: &str) -> Option<&str> {
    uri.strip_prefix("embeded://")
        .or_else(|| uri.strip_prefix("embedded://"))
}

fn normalize_embedded_asset_uri(uri: &str) -> Result<String, DuskError> {
    let raw_target = strip_embedded_uri_scheme(uri).ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.charx_invalid_asset_uri",
            format!("expected embeded:// or embedded:// URI, got '{uri}'"),
            false,
        )
    })?;
    canonicalize_archive_rel_path(raw_target)
}

fn make_size_limit_error(
    entry_label: &str,
    read_so_far: u64,
    max_file_bytes: u64,
    remaining_total: u64,
) -> DuskError {
    let reason = if read_so_far > max_file_bytes {
        format!(
            ".charx entry '{entry_label}' exceeded single-file decompression limit of {max_file_bytes} bytes"
        )
    } else {
        format!(
            ".charx archive exceeded total decompression limit while reading '{entry_label}' (remaining budget: {remaining_total} bytes)"
        )
    };
    DuskError::new(
        DuskErrorCode::FormatCorrupted,
        "error.formats.charx_size_limit_exceeded",
        reason,
        false,
    )
}

/// Streams at most `min(max_file_bytes, *remaining_total)` bytes from `reader` using
/// `Read::take(limit + 1)`, guaranteeing immunity to falsified ZIP header sizes (Zip Bombs).
fn read_entry_bounded<R: Read>(
    reader: R,
    entry_label: &str,
    max_file_bytes: u64,
    remaining_total: &mut u64,
) -> Result<Vec<u8>, DuskError> {
    let effective_limit = max_file_bytes.min(*remaining_total);
    let take_limit = effective_limit.saturating_add(1);
    let mut limited = reader.take(take_limit);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];

    loop {
        let n = limited.read(&mut chunk).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_decompress_failed",
                format!("failed to decompress .charx entry '{entry_label}': {err}"),
                false,
            )
        })?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
        if (out.len() as u64) > effective_limit {
            return Err(make_size_limit_error(
                entry_label,
                out.len() as u64,
                max_file_bytes,
                *remaining_total,
            ));
        }
    }

    *remaining_total = remaining_total.saturating_sub(out.len() as u64);
    Ok(out)
}

/// Zero-heap-allocation streaming size guard for unreferenced archive entries.
/// Reads into an 8 KiB stack buffer while enforcing the exact same per-file and total budgets.
fn verify_entry_bounded<R: Read>(
    reader: R,
    entry_label: &str,
    max_file_bytes: u64,
    remaining_total: &mut u64,
) -> Result<(), DuskError> {
    let effective_limit = max_file_bytes.min(*remaining_total);
    let take_limit = effective_limit.saturating_add(1);
    let mut limited = reader.take(take_limit);
    let mut chunk = [0u8; 8192];
    let mut total_read = 0u64;

    loop {
        let n = limited.read(&mut chunk).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_decompress_failed",
                format!("failed to decompress .charx entry '{entry_label}': {err}"),
                false,
            )
        })?;
        if n == 0 {
            break;
        }
        total_read = total_read.saturating_add(n as u64);
        if total_read > effective_limit {
            return Err(make_size_limit_error(
                entry_label,
                total_read,
                max_file_bytes,
                *remaining_total,
            ));
        }
    }

    *remaining_total = remaining_total.saturating_sub(total_read);
    Ok(())
}

fn extension_from_path(rel_path: &str) -> Option<String> {
    let base = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let (_, ext) = base.rsplit_once('.')?;
    normalize_asset_ext(ext)
}

/// Imports a `.charx` character card archive using the default security limits
/// (`128 MiB` archive, `32 MiB` single file, `128 MiB` total uncompressed, `2048` max entries).
pub fn import_charx_bytes(bytes: &[u8]) -> Result<ImportedCharacterBundle, DuskError> {
    import_charx_bytes_with_limits(bytes, CharxImportLimits::default())
}

/// Imports a `.charx` character card archive with explicit resource limits (primarily for testing).
pub fn import_charx_bytes_with_limits(
    bytes: &[u8],
    limits: CharxImportLimits,
) -> Result<ImportedCharacterBundle, DuskError> {
    if (bytes.len() as u64) > limits.max_archive_bytes {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_archive_too_large",
            format!(
                ".charx archive size ({} bytes) exceeds limit of {} bytes",
                bytes.len(),
                limits.max_archive_bytes
            ),
            false,
        ));
    }

    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_invalid_zip",
            format!("failed to open .charx ZIP archive: {err}"),
            false,
        )
    })?;

    if archive.len() > limits.max_entries {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_too_many_entries",
            format!(
                ".charx archive contains {} entries, exceeding limit of {}",
                archive.len(),
                limits.max_entries
            ),
            false,
        ));
    }

    // Security pass: validate every entry's path, type, and uniqueness before reading any payload.
    let mut file_index_by_path: BTreeMap<String, usize> = BTreeMap::new();
    for idx in 0..archive.len() {
        let entry = archive.by_index(idx).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_entry_corrupted",
                format!("failed to inspect .charx entry #{idx}: {err}"),
                false,
            )
        })?;

        let raw_name = entry
            .name()
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.formats.charx_path_traversal",
                    format!("invalid or non-UTF-8 entry name in .charx entry #{idx}: {err}"),
                    false,
                )
            })?
            .into_owned();
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|m| (m & UNIX_MODE_FILE_TYPE_MASK) == UNIX_MODE_SYMLINK);

        if is_symlink {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.formats.charx_symlink_forbidden",
                format!("symlink entry '{raw_name}' is forbidden inside .charx archives"),
                false,
            ));
        }

        // Mandatory `zip::read::ZipFile::enclosed_name()` check.
        if entry.enclosed_name().is_none() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.formats.charx_path_traversal",
                format!("path traversal or unsafe entry name '{raw_name}' rejected"),
                false,
            ));
        }

        // Strip trailing `/` on directory entries before strict canonical path check.
        let path_for_check = if is_dir {
            raw_name.trim_end_matches('/')
        } else {
            raw_name.as_str()
        };
        let canonical = canonicalize_archive_rel_path(path_for_check)?;

        if !is_dir {
            // Fast-fail if header honestly declares a size already above the archive/file cap.
            // (We NEVER trust header size alone; `read_entry_bounded` enforces actual decoded bytes.)
            let max_allowed_for_entry = if canonical == "card.json" {
                limits.max_card_json_bytes.min(limits.max_single_file_bytes)
            } else {
                limits.max_single_file_bytes
            };
            if entry.size() > max_allowed_for_entry || entry.size() > limits.max_total_bytes {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.charx_size_limit_exceeded",
                    format!(
                        ".charx entry '{canonical}' declares {} bytes, exceeding limit",
                        entry.size()
                    ),
                    false,
                ));
            }

            if file_index_by_path.insert(canonical.clone(), idx).is_some() {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.charx_duplicate_entry",
                    format!("duplicate entry path '{canonical}' in .charx archive"),
                    false,
                ));
            }
        }
    }

    // 1. Read and parse mandatory root `card.json` with strict streaming bounds.
    let card_json_idx = *file_index_by_path.get("card.json").ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_missing_card_json",
            ".charx archive is missing required root 'card.json'",
            false,
        )
    })?;

    let mut remaining_total = limits.max_total_bytes;
    let card_json_bytes = {
        let entry = archive.by_index(card_json_idx).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_entry_corrupted",
                format!("failed to open card.json in .charx: {err}"),
                false,
            )
        })?;
        let cap = limits.max_card_json_bytes.min(limits.max_single_file_bytes);
        read_entry_bounded(entry, "card.json", cap, &mut remaining_total)?
    };

    let stripped_json = card_json_bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&card_json_bytes);
    let card_json_str = std::str::from_utf8(stripped_json).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_utf8",
            format!("card.json inside .charx is not valid UTF-8: {err}"),
            false,
        )
    })?;
    let root_value: serde_json::Value = serde_json::from_str(card_json_str).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_json",
            format!("failed to parse card.json inside .charx: {err}"),
            false,
        )
    })?;

    let (mut bundle, deferred_assets) = parse_card_json_value_internal(
        &root_value,
        true,
        limits.max_single_file_bytes,
        &mut remaining_total,
    )?;

    // 2. Extract all `embeded://` / `embedded://` assets declared in `card.json`.
    let mut extracted_by_zip_path: HashMap<String, (String, String)> = HashMap::new();
    let mut seen_blob_paths: HashSet<String> = bundle
        .raw_blobs
        .iter()
        .map(|b| b.blob_path.clone())
        .collect();
    let mut fallback_icon_blob: Option<String> = None;

    for decl in deferred_assets {
        let canonical_target = normalize_embedded_asset_uri(&decl.uri)?;

        if let Some((cached_ext, cached_blob_path)) = extracted_by_zip_path.get(&canonical_target) {
            if decl.asset_type == "icon" {
                if decl.name == "main" {
                    bundle.character.avatar_blob = Some(cached_blob_path.clone());
                } else if fallback_icon_blob.is_none() {
                    fallback_icon_blob = Some(cached_blob_path.clone());
                }
            }
            bundle.character.assets.push(CharacterAsset {
                asset_type: decl.asset_type,
                name: decl.name,
                blob_path: cached_blob_path.clone(),
                ext: cached_ext.clone(),
            });
            continue;
        }

        let Some(&entry_idx) = file_index_by_path.get(&canonical_target) else {
            bundle.warnings.push(format!(
                "Declared .charx asset '{}' ({}) references missing entry '{}'.",
                decl.name, decl.asset_type, canonical_target
            ));
            continue;
        };

        let asset_bytes = {
            let entry = archive.by_index(entry_idx).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.charx_entry_corrupted",
                    format!("failed to open .charx asset '{canonical_target}': {err}"),
                    false,
                )
            })?;
            read_entry_bounded(
                entry,
                &canonical_target,
                limits.max_single_file_bytes,
                &mut remaining_total,
            )?
        };

        let chosen_ext = normalize_asset_ext(&decl.ext)
            .or_else(|| extension_from_path(&canonical_target))
            .or_else(|| sniff_media_ext(&asset_bytes).map(|s| s.to_string()))
            .unwrap_or_else(|| "bin".to_string());
        let (norm_ext, blob_path) = compute_canonical_blob_path(&asset_bytes, &chosen_ext)?;

        extracted_by_zip_path.insert(canonical_target, (norm_ext.clone(), blob_path.clone()));

        if seen_blob_paths.insert(blob_path.clone()) {
            bundle.raw_blobs.push(ImportedBlob {
                asset_type: decl.asset_type.clone(),
                logical_name: decl.name.clone(),
                ext: norm_ext.clone(),
                blob_path: blob_path.clone(),
                bytes: asset_bytes,
            });
        }

        if decl.asset_type == "icon" {
            if decl.name == "main" {
                bundle.character.avatar_blob = Some(blob_path.clone());
            } else if fallback_icon_blob.is_none() {
                fallback_icon_blob = Some(blob_path.clone());
            }
        }

        bundle.character.assets.push(CharacterAsset {
            asset_type: decl.asset_type,
            name: decl.name,
            blob_path,
            ext: norm_ext,
        });
    }

    // 3. Defense-in-depth: stream-verify any remaining unreferenced entries using an 8 KiB stack
    // buffer (zero heap allocation) so hidden Zip Bombs cannot slip past validation.
    for (rel_path, &entry_idx) in &file_index_by_path {
        if rel_path == "card.json" || extracted_by_zip_path.contains_key(rel_path) {
            continue;
        }
        let entry = archive.by_index(entry_idx).map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_entry_corrupted",
                format!("failed to open .charx entry '{rel_path}': {err}"),
                false,
            )
        })?;
        verify_entry_bounded(
            entry,
            rel_path,
            limits.max_single_file_bytes,
            &mut remaining_total,
        )?;
    }

    if bundle.character.avatar_blob.is_none() {
        bundle.character.avatar_blob = fallback_icon_blob;
    }

    Ok(bundle)
}

/// Result of exporting a character card to a `.charx` ZIP container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharxExportResult {
    /// Complete `.charx` ZIP archive bytes (guaranteed to pass [`import_charx_bytes`]).
    pub bytes: Vec<u8>,
    /// Non-blocking informational warnings (e.g., external `http(s)://` URLs not bundled).
    pub warnings: Vec<String>,
    /// Number of embedded asset entries written under `assets/` inside the archive.
    pub asset_count: usize,
}

const MAX_CHARX_SEGMENT_LEN: usize = 64;

fn is_windows_reserved_name(segment: &str) -> bool {
    let upper = segment.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitizes an asset `type` or `name` segment for `.charx` ZIP paths:
/// - Keeps only ASCII alphanumeric characters, `-`, and `_`.
/// - Trims leading/trailing `_` and caps length at [`MAX_CHARX_SEGMENT_LEN`].
/// - Falls back to `fallback` (e.g. `"asset"`) when empty or sanitized to nothing.
/// - Neutralizes Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9`).
fn sanitize_charx_segment(raw: &str, fallback: &str) -> String {
    let mut cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.len() > MAX_CHARX_SEGMENT_LEN {
        cleaned.truncate(MAX_CHARX_SEGMENT_LEN);
    }
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    if is_windows_reserved_name(trimmed) {
        format!("{trimmed}_asset")
    } else {
        trimmed.to_string()
    }
}

fn compression_for_ext(ext: &str) -> CompressionMethod {
    match ext {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif" | "mp3" | "ogg" | "mp4" | "webm" => {
            CompressionMethod::Stored
        }
        _ => CompressionMethod::Deflated,
    }
}

fn build_unique_asset_zip_path(
    asset_type: &str,
    name: &str,
    ext: &str,
    used_lower: &mut HashSet<String>,
) -> String {
    let safe_type = sanitize_charx_segment(asset_type, "asset");
    let safe_name = sanitize_charx_segment(name, "asset");
    let base = format!("assets/{safe_type}/{safe_name}");
    let mut candidate = format!("{base}.{ext}");
    let mut suffix = 2usize;
    while used_lower.contains(&candidate.to_ascii_lowercase()) {
        candidate = format!("{base}_{suffix}.{ext}");
        suffix = suffix.saturating_add(1);
    }
    used_lower.insert(candidate.to_ascii_lowercase());
    candidate
}

/// Exports a [`CharacterData`] (with optional embedded [`WorldInfoData`] and binary blobs loaded
/// via `blob_loader`) into a standard Character Card V3 `.charx` ZIP container.
///
/// Guarantees:
/// - If `character.avatar_blob` is set and `character.assets` has no `icon/main`, synthesizes a
///   primary icon asset entry automatically.
/// - Sanitizes every `assets/<type>/<name>.<ext>` segment (blocking `/`, `\`, `..`, control chars,
///   and Windows reserved names) and deduplicates colliding paths deterministically with `_2`, `_3`
///   suffixes (case-insensitive).
/// - Rewrites `card.json`'s `data.assets[*].uri` to `embeded://assets/...` matching the exact
///   ZIP entry paths, preserves any external `http(s)://` asset references, embeds `embedded_wi`
///   into `data.character_book`, and preserves all unknown `data.extensions`.
/// - Propagates `blob_loader` errors cleanly (never panics or silently drops missing assets).
/// - Uses deterministic ZIP timestamps and enforces the same entry/size ceilings as
///   [`import_charx_bytes`].
pub fn export_character_to_charx<F>(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
    mut blob_loader: F,
) -> Result<CharxExportResult, DuskError>
where
    F: FnMut(&str) -> Result<Vec<u8>, DuskError>,
{
    // 1. Collect normalized asset declarations (inserting fallback `icon/main` when needed).
    let mut assets: Vec<CharacterAsset> = character.assets.clone();
    let has_main_icon = assets
        .iter()
        .any(|a| a.asset_type == "icon" && a.name == "main");
    if !has_main_icon {
        if let Some(avatar_blob) = character
            .avatar_blob
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ext = extension_from_path(avatar_blob).unwrap_or_default();
            assets.insert(
                0,
                CharacterAsset {
                    asset_type: "icon".to_string(),
                    name: "main".to_string(),
                    blob_path: avatar_blob.to_string(),
                    ext,
                },
            );
        }
    }

    if assets.len().saturating_add(1) > DEFAULT_MAX_CHARX_ENTRIES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.charx_too_many_entries",
            format!(
                ".charx export has {} entries (including card.json), exceeding limit of {}",
                assets.len().saturating_add(1),
                DEFAULT_MAX_CHARX_ENTRIES
            ),
            false,
        ));
    }

    // 2. Build base V3 card.json via the canonical V3 serializer (embeds lorebook, restores
    //    V3 metadata, strips internal staging keys, and keeps unknown `data.extensions`).
    let mut card_val = build_v3_card_value(character, embedded_wi)?;
    let external_assets: Vec<Value> = card_val
        .get("data")
        .and_then(|d| d.get("assets"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    item.get("uri")
                        .and_then(Value::as_str)
                        .is_some_and(|u| u.starts_with("http://") || u.starts_with("https://"))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    // 3. Load referenced blobs once per unique `blob_path`, assign sanitized unique ZIP paths,
    //    and construct matching `embeded://` asset descriptors.
    let mut warnings = Vec::new();
    let mut blob_cache: HashMap<String, Vec<u8>> = HashMap::new();
    let mut used_zip_paths_lower: HashSet<String> = HashSet::new();
    let mut zip_entries: Vec<(String, String, Vec<u8>)> = Vec::with_capacity(assets.len());
    let mut v3_assets: Vec<Value> = Vec::with_capacity(assets.len() + external_assets.len());
    let mut total_uncompressed: u64 = 0;

    for asset in &assets {
        let blob_path = asset.blob_path.trim();
        if blob_path.is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.formats.charx_missing_asset_blob",
                format!(
                    "asset '{}' ({}) has an empty blob_path",
                    asset.name, asset.asset_type
                ),
                false,
            ));
        }

        let bytes = if let Some(cached) = blob_cache.get(blob_path) {
            cached.clone()
        } else {
            let loaded = blob_loader(blob_path)?;
            if (loaded.len() as u64) > DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.charx_size_limit_exceeded",
                    format!(
                        ".charx export asset '{blob_path}' ({} bytes) exceeds single-file limit of {} bytes",
                        loaded.len(),
                        DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES
                    ),
                    false,
                ));
            }
            blob_cache.insert(blob_path.to_string(), loaded.clone());
            loaded
        };

        total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
        if total_uncompressed > DEFAULT_MAX_CHARX_TOTAL_BYTES {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.charx_size_limit_exceeded",
                format!(
                    ".charx export exceeded total uncompressed limit of {DEFAULT_MAX_CHARX_TOTAL_BYTES} bytes"
                ),
                false,
            ));
        }

        let safe_ext = normalize_asset_ext(&asset.ext)
            .or_else(|| extension_from_path(blob_path))
            .or_else(|| sniff_media_ext(&bytes).map(str::to_string))
            .unwrap_or_else(|| "bin".to_string());
        let zip_path = build_unique_asset_zip_path(
            &asset.asset_type,
            &asset.name,
            &safe_ext,
            &mut used_zip_paths_lower,
        );
        let uri = format!("embeded://{zip_path}");

        let mut entry = Map::new();
        entry.insert("type".to_string(), Value::String(asset.asset_type.clone()));
        entry.insert("uri".to_string(), Value::String(uri));
        entry.insert("name".to_string(), Value::String(asset.name.clone()));
        entry.insert("ext".to_string(), Value::String(safe_ext.clone()));
        v3_assets.push(Value::Object(entry));

        zip_entries.push((zip_path, safe_ext, bytes));
    }

    for ext_asset in external_assets {
        if let Some(uri) = ext_asset.get("uri").and_then(Value::as_str) {
            warnings.push(format!(
                "External asset URL '{uri}' was kept as a reference and not bundled into the .charx archive."
            ));
        }
        v3_assets.push(ext_asset);
    }

    if let Some(data_obj) = card_val.get_mut("data").and_then(Value::as_object_mut) {
        if v3_assets.is_empty() {
            data_obj.remove("assets");
        } else {
            data_obj.insert("assets".to_string(), Value::Array(v3_assets));
        }
    }

    let card_json_bytes = serde_json::to_vec(&card_val).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.json_serialize_failed",
            format!("failed to serialize .charx card.json: {err}"),
            false,
        )
    })?;
    if (card_json_bytes.len() as u64) > DEFAULT_MAX_CHARX_CARD_JSON_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_size_limit_exceeded",
            format!(
                ".charx export card.json ({} bytes) exceeds limit of {} bytes",
                card_json_bytes.len(),
                DEFAULT_MAX_CHARX_CARD_JSON_BYTES
            ),
            false,
        ));
    }
    total_uncompressed = total_uncompressed.saturating_add(card_json_bytes.len() as u64);
    if total_uncompressed > DEFAULT_MAX_CHARX_TOTAL_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_size_limit_exceeded",
            format!(
                ".charx export exceeded total uncompressed limit of {DEFAULT_MAX_CHARX_TOTAL_BYTES} bytes"
            ),
            false,
        ));
    }

    // 4. Write deterministic ZIP archive (`card.json` + all `assets/...`).
    let asset_count = zip_entries.len();
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let card_opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        writer.start_file("card.json", card_opts).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.formats.charx_write_failed",
                format!("failed to write card.json entry to .charx archive: {err}"),
                false,
            )
        })?;
        writer.write_all(&card_json_bytes).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.formats.charx_write_failed",
                format!("failed to write card.json bytes to .charx archive: {err}"),
                false,
            )
        })?;

        for (zip_path, ext, bytes) in zip_entries {
            let opts = SimpleFileOptions::default()
                .compression_method(compression_for_ext(&ext))
                .last_modified_time(zip::DateTime::default());
            writer.start_file(&zip_path, opts).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.formats.charx_write_failed",
                    format!("failed to write asset '{zip_path}' to .charx archive: {err}"),
                    false,
                )
            })?;
            writer.write_all(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.formats.charx_write_failed",
                    format!("failed to write asset bytes '{zip_path}' to .charx archive: {err}"),
                    false,
                )
            })?;
        }

        writer.finish().map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.formats.charx_write_failed",
                format!("failed to finalize .charx ZIP archive: {err}"),
                false,
            )
        })?;
    }

    let archive_bytes = cursor.into_inner();
    if (archive_bytes.len() as u64) > DEFAULT_MAX_CHARX_ARCHIVE_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.charx_archive_too_large",
            format!(
                ".charx exported archive ({} bytes) exceeds limit of {} bytes",
                archive_bytes.len(),
                DEFAULT_MAX_CHARX_ARCHIVE_BYTES
            ),
            false,
        ));
    }

    Ok(CharxExportResult {
        bytes: archive_bytes,
        warnings,
        asset_count,
    })
}
