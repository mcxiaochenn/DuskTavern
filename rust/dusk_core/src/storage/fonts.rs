//! Cross-platform system font scanning and user font import (`local/fonts/`).
//!
//! Uses `skrifa` (MIT/Apache-2.0) to inspect SFNT name tables safely without executing
//! any native font APIs or risking arbitrary filesystem reads.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use skrifa::{string::StringId, FontRef, MetadataProvider};

use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::vault::atomic_write_json;

static FONTS_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock_fonts_io() -> std::sync::MutexGuard<'static, ()> {
    FONTS_IO_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_valid_stored_font_name(name: &str) -> bool {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return false;
    }
    let Some((stem, ext)) = name.split_once('.') else {
        return false;
    };
    stem.len() == 64
        && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && matches!(ext, "ttf" | "otf" | "ttc")
}

pub const FONTS_DIR_NAME: &str = "fonts";
pub const FONTS_INDEX_FILE: &str = "fonts.json";
pub const MAX_FONT_BYTES: usize = 40 * 1024 * 1024; // 40 MB

/// Metadata for a discoverable system font or user-imported font file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontFaceInfo {
    /// Stable ID: `"sys:<hash>"` for system fonts, `"user:<sha256>"` for imported fonts.
    pub id: String,
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub localized_family: Option<String>,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub file_name: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub is_user: bool,
    #[serde(default)]
    pub is_collection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct UserFontIndex {
    #[serde(default)]
    fonts: Vec<FontFaceInfo>,
}

pub fn fonts_dir(local_root: &Path) -> PathBuf {
    local_root.join(FONTS_DIR_NAME)
}

fn fonts_index_path(local_root: &Path) -> PathBuf {
    fonts_dir(local_root).join(FONTS_INDEX_FILE)
}

/// Returns platform-appropriate system font search directories.
pub fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "android")]
    {
        dirs.push(PathBuf::from("/system/fonts"));
        dirs.push(PathBuf::from("/product/fonts"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(win_dir) = std::env::var("WINDIR") {
            dirs.push(PathBuf::from(win_dir).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local_app_data)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".local/share/fonts"));
            dirs.push(PathBuf::from(home).join(".fonts"));
        }
    }
    dirs
}

fn has_supported_font_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 4 {
        return None;
    }
    match &bytes[0..4] {
        [0x00, 0x01, 0x00, 0x00] | b"true" => Some("ttf"),
        b"OTTO" => Some("otf"),
        b"ttcf" => Some("ttc"),
        _ => None,
    }
}

fn is_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
        .unwrap_or(false)
}

fn collect_font_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_font_files(&path, depth + 1, out);
        } else if ft.is_file() && is_font_extension(&path) {
            out.push(path);
        }
    }
}

fn parse_face_names(bytes: &[u8], fallback_name: &str) -> (String, Option<String>, String, bool) {
    let is_collection = bytes.len() >= 4 && &bytes[0..4] == b"ttcf";
    let font = match FontRef::from_index(bytes, 0) {
        Ok(f) => f,
        Err(_) => {
            return (
                fallback_name.to_owned(),
                None,
                "Regular".to_owned(),
                is_collection,
            )
        }
    };

    let mut family: Option<String> = None;
    let mut family_is_en = false;
    let mut localized_zh: Option<String> = None;
    let mut style: Option<String> = None;

    for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        for s in font.localized_strings(id) {
            let text = s.to_string();
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lang = s.language().map(|l| l.to_ascii_lowercase());
            let is_zh = lang.as_deref().is_some_and(|l| l.starts_with("zh"));
            let is_en = lang.as_deref().is_some_and(|l| l.starts_with("en"));
            if is_zh {
                if localized_zh.is_none() {
                    localized_zh = Some(trimmed.to_owned());
                }
            } else if (is_en && !family_is_en) || family.is_none() {
                family = Some(trimmed.to_owned());
                if is_en {
                    family_is_en = true;
                }
            }
        }
        if family_is_en && localized_zh.is_some() {
            break;
        }
    }

    for id in [
        StringId::TYPOGRAPHIC_SUBFAMILY_NAME,
        StringId::SUBFAMILY_NAME,
    ] {
        for s in font.localized_strings(id) {
            let text = s.to_string();
            let trimmed = text.trim();
            if !trimmed.is_empty() && style.is_none() {
                style = Some(trimmed.to_owned());
                break;
            }
        }
    }

    let resolved_family = family
        .or_else(|| localized_zh.clone())
        .unwrap_or_else(|| fallback_name.to_owned());
    let resolved_style = style.unwrap_or_else(|| "Regular".to_owned());
    (resolved_family, localized_zh, resolved_style, is_collection)
}

fn system_font_id(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("sys:{}", &digest[..16])
}

/// Scans platform font directories and returns deduplicated Regular representative faces.
pub fn list_system_fonts() -> Vec<FontFaceInfo> {
    let mut files = Vec::new();
    for dir in system_font_dirs() {
        collect_font_files(&dir, 0, &mut files);
    }
    files.sort();

    let mut by_family: BTreeMap<String, (bool, FontFaceInfo)> = BTreeMap::new();
    for path in files {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > (MAX_FONT_BYTES as u64) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if has_supported_font_magic(&bytes).is_none() {
            continue;
        }
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| file_name.clone());
        let (family, localized_family, style, is_collection) = parse_face_names(&bytes, &stem);
        let is_regular =
            style.eq_ignore_ascii_case("regular") || style.eq_ignore_ascii_case("normal");

        let info = FontFaceInfo {
            id: system_font_id(&path),
            family: family.clone(),
            localized_family,
            style,
            file_name,
            size_bytes: meta.len(),
            is_user: false,
            is_collection,
        };

        let key = family.to_ascii_lowercase();
        match by_family.get(&key) {
            None => {
                by_family.insert(key, (is_regular, info));
            }
            Some((existing_is_reg, _)) if !*existing_is_reg && is_regular => {
                by_family.insert(key, (true, info));
            }
            _ => {}
        }
    }

    by_family.into_values().map(|(_, info)| info).collect()
}

fn load_user_font_index(local_root: &Path) -> Result<UserFontIndex, DuskError> {
    let path = fonts_index_path(local_root);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UserFontIndex::default());
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.fonts.read_failed",
                format!("failed to read local/fonts/fonts.json: {err}"),
                false,
            ));
        }
    };
    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.fonts.index_corrupted",
            format!("failed to parse local/fonts/fonts.json: {err}"),
            false,
        )
    })
}

fn save_user_font_index(local_root: &Path, index: &UserFontIndex) -> Result<(), DuskError> {
    atomic_write_json(
        &fonts_index_path(local_root),
        index,
        "local/fonts/fonts.json",
    )
}

/// Lists user-imported fonts stored in `local/fonts/`.
pub fn list_user_fonts(local_root: &Path) -> Result<Vec<FontFaceInfo>, DuskError> {
    let _guard = lock_fonts_io();
    Ok(load_user_font_index(local_root)?.fonts)
}

/// Validates and imports a TTF/OTF/TTC font file into `local/fonts/<sha256>.<ext>`.
pub fn import_font(
    local_root: &Path,
    bytes: &[u8],
    file_name: &str,
) -> Result<FontFaceInfo, DuskError> {
    if bytes.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.fonts.empty_file",
            "font file is empty",
            false,
        ));
    }
    if bytes.len() > MAX_FONT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.fonts.too_large",
            format!(
                "font file exceeds maximum allowed size ({} MB)",
                MAX_FONT_BYTES / (1024 * 1024)
            ),
            false,
        ));
    }
    let ext = has_supported_font_magic(bytes).ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.fonts.unsupported_format",
            "only valid TTF, OTF, and TTC font files are supported",
            false,
        )
    })?;
    if FontRef::from_index(bytes, 0).is_err() {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.fonts.invalid_sfnt",
            "font file header or SFNT tables are corrupted",
            false,
        ));
    }

    let _guard = lock_fonts_io();
    let sha_hex = hex::encode(Sha256::digest(bytes));
    let dir = fonts_dir(local_root);
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.fonts.dir_create_failed",
            format!("failed to create local/fonts/: {err}"),
            false,
        )
    })?;

    let stored_name = format!("{sha_hex}.{ext}");
    let target = dir.join(&stored_name);
    if !target.exists() {
        crate::storage::vault::atomic_write_bytes(&target, bytes, "local/fonts/<font>")?;
    }

    let safe_name = Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| stored_name.clone());
    let fallback_stem = Path::new(&safe_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| sha_hex[..8].to_owned());

    let (family, localized_family, style, is_collection) = parse_face_names(bytes, &fallback_stem);
    let info = FontFaceInfo {
        id: format!("user:{sha_hex}"),
        family,
        localized_family,
        style,
        file_name: stored_name,
        size_bytes: bytes.len() as u64,
        is_user: true,
        is_collection,
    };

    let mut index = load_user_font_index(local_root)?;
    if let Some(pos) = index.fonts.iter().position(|f| f.id == info.id) {
        index.fonts[pos] = info.clone();
    } else {
        index.fonts.push(info.clone());
    }
    save_user_font_index(local_root, &index)?;
    Ok(info)
}

/// Deletes a user-imported font by ID.
pub fn delete_user_font(local_root: &Path, id: &str) -> Result<bool, DuskError> {
    if !id.starts_with("user:") {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.fonts.invalid_id",
            "only user-imported fonts can be deleted",
            false,
        ));
    }
    let _guard = lock_fonts_io();
    let mut index = load_user_font_index(local_root)?;
    let Some(pos) = index.fonts.iter().position(|f| f.id == id) else {
        return Ok(false);
    };
    let removed = index.fonts.remove(pos);
    save_user_font_index(local_root, &index)?;
    if is_valid_stored_font_name(&removed.file_name) {
        let file_path = fonts_dir(local_root).join(&removed.file_name);
        if file_path.exists() {
            let _ = fs::remove_file(&file_path);
        }
    }
    Ok(true)
}

/// Reads raw font bytes by ID (`"user:<sha>"` or `"sys:<hash>"`), preventing arbitrary path reads.
pub fn get_font_bytes(local_root: &Path, id: &str) -> Result<Vec<u8>, DuskError> {
    if id.starts_with("user:") {
        let _guard = lock_fonts_io();
        let index = load_user_font_index(local_root)?;
        let info = index.fonts.iter().find(|f| f.id == id).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.fonts.not_found",
                "user font not found",
                false,
            )
        })?;
        if !is_valid_stored_font_name(&info.file_name) {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.fonts.invalid_file_name",
                "stored font filename in fonts.json is invalid",
                false,
            ));
        }
        let path = fonts_dir(local_root).join(&info.file_name);
        let meta = fs::metadata(&path).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.fonts.read_failed",
                format!("failed to stat font file: {err}"),
                false,
            )
        })?;
        if meta.len() > MAX_FONT_BYTES as u64 {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.fonts.too_large",
                "stored font file exceeds maximum size",
                false,
            ));
        }
        return fs::read(&path).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.fonts.read_failed",
                format!("failed to read font file: {err}"),
                false,
            )
        });
    }

    if id.starts_with("sys:") {
        let mut files = Vec::new();
        for dir in system_font_dirs() {
            collect_font_files(&dir, 0, &mut files);
        }
        for path in files {
            if system_font_id(&path) == id {
                let meta = fs::metadata(&path).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::IoFailure,
                        "error.fonts.read_failed",
                        format!("failed to stat system font file: {err}"),
                        false,
                    )
                })?;
                if meta.len() == 0 || meta.len() > MAX_FONT_BYTES as u64 {
                    return Err(DuskError::new(
                        DuskErrorCode::FormatUnsupported,
                        "error.fonts.too_large",
                        "system font file exceeds maximum allowed size",
                        false,
                    ));
                }
                let bytes = fs::read(&path).map_err(|err| {
                    DuskError::new(
                        DuskErrorCode::IoFailure,
                        "error.fonts.read_failed",
                        format!("failed to read system font file: {err}"),
                        false,
                    )
                })?;
                if has_supported_font_magic(&bytes).is_none() {
                    return Err(DuskError::new(
                        DuskErrorCode::FormatUnsupported,
                        "error.fonts.unsupported_format",
                        "system font file is not a valid TTF/OTF/TTC font",
                        false,
                    ));
                }
                return Ok(bytes);
            }
        }
        return Err(DuskError::new(
            DuskErrorCode::NotFound,
            "error.fonts.not_found",
            "system font not found",
            false,
        ));
    }

    Err(DuskError::new(
        DuskErrorCode::InvalidInput,
        "error.fonts.invalid_id",
        "font id must start with 'sys:' or 'user:'",
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_and_oversized_fonts() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(import_font(dir.path(), b"", "empty.ttf").is_err());
        assert!(import_font(dir.path(), b"not a font file", "bad.ttf").is_err());
        // Truncated magic-only garbage must now also be rejected by SFNT parser.
        let truncated_ttf = [0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x10];
        assert!(import_font(dir.path(), &truncated_ttf, "truncated.ttf").is_err());
        assert!(get_font_bytes(dir.path(), "../../etc/passwd").is_err());
    }

    #[test]
    fn imports_and_deletes_valid_sfnt_font() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Minimal valid 12-byte TrueType SFNT offset table with 0 tables.
        let minimal_sfnt: [u8; 12] = [
            0x00, 0x01, 0x00, 0x00, // sfntVersion (TrueType)
            0x00, 0x00, // numTables = 0
            0x00, 0x00, // searchRange
            0x00, 0x00, // entrySelector
            0x00, 0x00, // rangeShift
        ];
        let info = import_font(dir.path(), &minimal_sfnt, "TestFont.ttf").expect("import succeeds");
        assert!(info.id.starts_with("user:"));
        assert!(info.is_user);
        assert_eq!(get_font_bytes(dir.path(), &info.id).unwrap(), minimal_sfnt);
        assert!(delete_user_font(dir.path(), &info.id).unwrap());
        assert!(get_font_bytes(dir.path(), &info.id).is_err());
    }
}
