//! Clean-room Character Card (PNG V2/V3, JSON, CharX) and Lorebook codecs.
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §2 and `AGENTS.md` §1 & §5.4:
//! - Pure Rust codecs depending only on `domain/` (no filesystem or network IO).
//! - PNG `tEXt` (with bounded `iTXt` fallback) precedence `ccv3 > chara`.
//! - Dual-chunk PNG export with strict V2 projection backfill and structured downgrade warnings.
//! - `.charx` ZIP import/export with strict path-traversal, symlink, and streaming Zip Bomb guards.
//! - Lossless round-trip preservation of unknown `extensions` and V3 metadata fields.

pub mod card_v2;
pub mod card_v3;
pub mod charx;
pub mod lorebook;
pub mod png_chunk;
pub mod preset_compat;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::domain::{CharacterAsset, CharacterData, DuskError, DuskErrorCode, WorldInfoData};

pub use charx::{
    export_character_to_charx, import_charx_bytes, import_charx_bytes_with_limits,
    CharxExportResult, CharxImportLimits, DEFAULT_MAX_CHARX_ARCHIVE_BYTES,
    DEFAULT_MAX_CHARX_CARD_JSON_BYTES, DEFAULT_MAX_CHARX_ENTRIES,
    DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES, DEFAULT_MAX_CHARX_TOTAL_BYTES,
};
pub use lorebook::{export_lorebook_to_json, import_lorebook_from_json_str};
pub use preset_compat::{
    export_external_preset_json, import_external_preset_json, ImportedPresetBundle,
};

/// Maximum accepted raw PNG input size (64 MiB) to guard against memory exhaustion.
pub const MAX_PNG_INPUT_BYTES: usize = 64 * 1024 * 1024;

/// Maximum accepted raw JSON card / lorebook input size (32 MiB).
pub const MAX_JSON_INPUT_BYTES: usize = 32 * 1024 * 1024;

/// Reserved prefix for internal round-trip staging envelopes inside `extensions`.
pub(crate) const DUSK_INTERNAL_EXT_PREFIX: &str = "__dusk_internal_";

/// Internal staging key that safely escapes untrusted external extension keys colliding with
/// `DUSK_INTERNAL_EXT_PREFIX` so they are never interpreted as trusted internal metadata while
/// still round-tripping losslessly.
pub(crate) const DUSK_ESCAPED_EXT_KEY: &str = "__dusk_internal_escaped_ext_v1";

/// Internal extension namespace used to preserve V3 top-level fields not yet modeled as
/// first-class `CharacterData` fields (e.g. `creation_date`, `modification_date`,
/// `creator_notes_multilingual`, `source`) across round-trips without altering the
/// canonical `CharacterData` schema. Always stripped before serializing `data.extensions`.
pub const DUSK_CCV3_META_EXT_KEY: &str = "__dusk_internal_ccv3_meta_v1";

const MAX_BLOB_EXT_LEN: usize = 16;

/// Sanitizes an untrusted `extensions` map imported from external JSON/PNG/CharX input.
///
/// Any keys colliding with `DUSK_INTERNAL_EXT_PREFIX` are moved into [`DUSK_ESCAPED_EXT_KEY`]
/// so internal readers never mistake untrusted external fields for trusted DuskTavern envelopes,
/// while [`restore_clean_extensions`] restores them byte-for-byte on export.
pub(crate) fn sanitize_untrusted_extensions(raw: &Map<String, Value>) -> Map<String, Value> {
    let mut clean = Map::with_capacity(raw.len());
    let mut escaped = Map::new();
    for (k, v) in raw {
        if k.starts_with(DUSK_INTERNAL_EXT_PREFIX) {
            escaped.insert(k.clone(), v.clone());
        } else {
            clean.insert(k.clone(), v.clone());
        }
    }
    if !escaped.is_empty() {
        clean.insert(DUSK_ESCAPED_EXT_KEY.to_string(), Value::Object(escaped));
    }
    clean
}

/// Strips all internal staging keys (`DUSK_INTERNAL_EXT_PREFIX`) and restores any escaped
/// external extension keys so exported `extensions` are 100% lossless and unpolluted.
pub(crate) fn restore_clean_extensions(internal_ext: &Map<String, Value>) -> Map<String, Value> {
    let mut clean = Map::with_capacity(internal_ext.len());
    for (k, v) in internal_ext {
        if !k.starts_with(DUSK_INTERNAL_EXT_PREFIX) {
            clean.insert(k.clone(), v.clone());
        }
    }
    if let Some(Value::Object(escaped)) = internal_ext.get(DUSK_ESCAPED_EXT_KEY) {
        for (k, v) in escaped {
            clean.insert(k.clone(), v.clone());
        }
    }
    clean
}

/// Binary asset extracted during PNG, JSON (`data:` URI), or `.charx` import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedBlob {
    /// Asset category per CCv3 spec (e.g. `"icon"`, `"background"`, `"emotion"`).
    pub asset_type: String,
    /// Logical asset name (e.g. `"main"`, `"happy"`).
    pub logical_name: String,
    /// Normalized lowercase alphanumeric extension (e.g. `"png"`, `"webp"`).
    pub ext: String,
    /// Deterministic content-addressed relative path matching `StorageEngine::put_blob`
    /// (`"blobs/<sha256[0..2]>/<sha256>.<ext>"`).
    pub blob_path: String,
    /// Raw immutable asset bytes ready to be stored via `StorageEngine::put_blob`.
    pub bytes: Vec<u8>,
}

/// Complete decoded result of importing a character card from PNG, JSON, or `.charx`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedCharacterBundle {
    pub character: CharacterData,
    pub embedded_world_info: Option<WorldInfoData>,
    pub raw_blobs: Vec<ImportedBlob>,
    pub warnings: Vec<String>,
}

/// Machine-readable category for export downgrade & omission warnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportWarningCode {
    V3NicknameDropped,
    V3GroupOnlyGreetingsDropped,
    V3AssetsDropped,
    V3LocalAssetsOmittedInPng,
    V3TimestampsDropped,
    V3MultilingualNotesDropped,
    V3SourceDropped,
    V3WorldInfoDecoratorsDropped,
    V3WorldInfoUseRegexDropped,
    V2BackfillOmitted,
}

/// Structured non-blocking downgrade warning emitted when exporting character cards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportWarning {
    pub code: ExportWarningCode,
    pub field: String,
    pub message: String,
}

impl ExportWarning {
    pub fn new(
        code: ExportWarningCode,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            field: field.into(),
            message: message.into(),
        }
    }
}

/// Options controlling PNG character card export behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PngExportOptions {
    /// When `true` (default), writes a strict Character Card V2 projection to the `chara`
    /// chunk alongside the full V3 payload in `ccv3`, collecting downgrade warnings.
    /// When `false`, writes only the `ccv3` chunk.
    pub write_v2_backfill_chunk: bool,
}

impl Default for PngExportOptions {
    fn default() -> Self {
        Self {
            write_v2_backfill_chunk: true,
        }
    }
}

/// Result of exporting a character card to PNG bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PngExportResult {
    pub png_bytes: Vec<u8>,
    /// Human-readable V3 -> V2 downgrade & PNG export warnings (aligned with `docs/ST_COMPAT_SPEC.md` §2.1).
    pub warnings: Vec<String>,
    /// Machine-readable structured downgrade warnings.
    pub structured_warnings: Vec<ExportWarning>,
    /// Indicates whether a V2 `chara` backfill chunk was actually written.
    pub wrote_v2_backfill: bool,
}

/// Normalizes a file extension for blob storage (e.g. `".PNG"` -> `Some("png")`).
pub fn normalize_asset_ext(ext: &str) -> Option<String> {
    let trimmed = ext.trim();
    let without_dot = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if without_dot.is_empty() || without_dot.len() > MAX_BLOB_EXT_LEN {
        return None;
    }
    let normalized = without_dot.to_ascii_lowercase();
    if normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        Some(normalized)
    } else {
        None
    }
}

/// Computes the deterministic canonical blob path `"blobs/<sha256[0..2]>/<sha256>.<ext>"`
/// matching `storage::blobs::put_blob`.
pub fn compute_canonical_blob_path(bytes: &[u8], ext: &str) -> Result<(String, String), DuskError> {
    let normalized_ext = normalize_asset_ext(ext).ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.invalid_asset_ext",
            format!(
                "asset extension '{ext}' must be 1..={MAX_BLOB_EXT_LEN} ASCII alphanumeric chars"
            ),
            false,
        )
    })?;
    let digest = hex::encode(Sha256::digest(bytes));
    let shard = &digest[..2];
    let rel_path = format!("blobs/{shard}/{digest}.{normalized_ext}");
    Ok((normalized_ext, rel_path))
}

/// Best-effort magic-byte media extension sniffer for untyped assets.
pub fn sniff_media_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&png_chunk::PNG_SIGNATURE) {
        return Some("png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some("gif");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        if &bytes[8..12] == b"avif" || &bytes[8..12] == b"avis" {
            return Some("avif");
        }
        return Some("mp4");
    }
    None
}

fn is_zip_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && (&bytes[..4] == b"PK\x03\x04"
            || &bytes[..4] == b"PK\x05\x06"
            || &bytes[..4] == b"PK\x07\x08")
}

fn looks_like_json_object(bytes: &[u8]) -> bool {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    stripped
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'{')
}

fn lowercase_extension(filename: &str) -> Option<String> {
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    let (_, ext) = base.rsplit_once('.')?;
    let trimmed = ext.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

/// Imports a character card from raw file bytes, auto-detecting PNG, `.charx` (ZIP), or JSON.
pub fn import_character_from_bytes(
    filename: &str,
    bytes: &[u8],
) -> Result<ImportedCharacterBundle, DuskError> {
    if bytes.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.empty_input",
            format!("character card input '{filename}' is empty"),
            false,
        ));
    }

    if bytes.starts_with(&png_chunk::PNG_SIGNATURE) {
        return import_character_from_png(bytes);
    }

    if is_zip_magic(bytes) {
        return charx::import_charx_bytes(bytes);
    }

    if looks_like_json_object(bytes) {
        return import_character_from_json_bytes(bytes);
    }

    match lowercase_extension(filename).as_deref() {
        Some("png") => import_character_from_png(bytes),
        Some("charx") | Some("zip") => charx::import_charx_bytes(bytes),
        Some("json") => import_character_from_json_bytes(bytes),
        other => Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.formats.unsupported_card_format",
            format!(
                "unsupported character card format for '{}' (extension: {:?}); expected .png, .json, or .charx",
                filename, other
            ),
            false,
        )),
    }
}

/// Imports a character card embedded in a PNG (`ccv3` takes precedence over `chara`).
pub fn import_character_from_png(png_bytes: &[u8]) -> Result<ImportedCharacterBundle, DuskError> {
    let extracted = png_chunk::extract_card_json_from_png(png_bytes)?;
    let mut bundle = import_character_from_json_str(&extracted.decoded_json)?;

    // Attach the PNG itself as the canonical primary avatar blob.
    let (ext, blob_path) = compute_canonical_blob_path(png_bytes, "png")?;
    if !bundle.raw_blobs.iter().any(|b| b.blob_path == blob_path) {
        bundle.raw_blobs.insert(
            0,
            ImportedBlob {
                asset_type: "icon".to_string(),
                logical_name: "main".to_string(),
                ext: ext.clone(),
                blob_path: blob_path.clone(),
                bytes: png_bytes.to_vec(),
            },
        );
    }
    if bundle.character.avatar_blob.is_none() {
        bundle.character.avatar_blob = Some(blob_path.clone());
    }
    if !bundle
        .character
        .assets
        .iter()
        .any(|a| a.asset_type == "icon" && a.name == "main")
    {
        bundle.character.assets.insert(
            0,
            CharacterAsset {
                asset_type: "icon".to_string(),
                name: "main".to_string(),
                blob_path,
                ext,
            },
        );
    }

    Ok(bundle)
}

/// Imports a character card from raw UTF-8 JSON bytes (supporting V1, V2, and V3).
pub fn import_character_from_json_bytes(
    json_bytes: &[u8],
) -> Result<ImportedCharacterBundle, DuskError> {
    if json_bytes.len() > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!("character JSON exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"),
            false,
        ));
    }
    let stripped = json_bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(json_bytes);
    let json_str = std::str::from_utf8(stripped).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_utf8",
            format!("character JSON is not valid UTF-8: {err}"),
            false,
        )
    })?;
    import_character_from_json_str(json_str)
}

/// Imports a character card from a JSON string (supporting V1, V2, and V3, with optional UTF-8 BOM).
pub fn import_character_from_json_str(
    json_str: &str,
) -> Result<ImportedCharacterBundle, DuskError> {
    if json_str.len() > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!("character JSON exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"),
            false,
        ));
    }
    let stripped = json_str.strip_prefix('\u{FEFF}').unwrap_or(json_str);
    let root: Value = serde_json::from_str(stripped).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_json",
            format!("failed to parse character card JSON: {err}"),
            false,
        )
    })?;

    card_v3::parse_card_json_value(&root)
}

/// Serializes a character card to canonical Character Card V3 JSON (`spec: "chara_card_v3"`).
pub fn export_character_to_v3_json(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
) -> Result<String, DuskError> {
    let value = card_v3::build_v3_card_value(character, embedded_wi)?;
    serde_json::to_string(&value).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.json_serialize_failed",
            format!("failed to serialize V3 character card JSON: {err}"),
            false,
        )
    })
}

/// Serializes a character card to strict Character Card V2 projection JSON (`spec: "chara_card_v2"`),
/// returning any V3 -> V2 downgrade warnings.
pub fn export_character_to_v2_json(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
) -> Result<(String, Vec<ExportWarning>), DuskError> {
    let (value, warnings) = card_v2::build_v2_card_value(character, embedded_wi)?;
    let json = serde_json::to_string(&value).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.json_serialize_failed",
            format!("failed to serialize V2 character card JSON: {err}"),
            false,
        )
    })?;
    Ok((json, warnings))
}

/// Exports a character card into a PNG image:
/// - Always writes full V3 JSON to the `ccv3` `tEXt` chunk (omitting non-main local multi-assets
///   that cannot be packaged into a single PNG file, with a clear structured warning rather than
///   forging dangling `embeded://` container URIs).
/// - When `opts.write_v2_backfill_chunk` is `true` and the card can be meaningfully projected
///   to V2, also writes a strict V2 projection to the `chara` `tEXt` chunk and returns
///   non-blocking downgrade warnings for any V3-only fields lost in `chara`.
/// - Strips any pre-existing `ccv3`/`chara` chunks to prevent duplicate chunk stacking, while
///   preserving original PNG pixels and color metadata losslessly.
pub fn export_character_to_png(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
    avatar_png: &[u8],
    opts: PngExportOptions,
) -> Result<PngExportResult, DuskError> {
    let mut structured_warnings = Vec::new();
    let v3_val =
        card_v3::build_v3_card_value_for_png(character, embedded_wi, &mut structured_warnings)?;
    let v3_json = serde_json::to_string(&v3_val).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.json_serialize_failed",
            format!("failed to serialize V3 character card JSON: {err}"),
            false,
        )
    })?;

    let mut chunks: Vec<(&str, String)> = vec![(png_chunk::CHUNK_KEYWORD_CCV3, v3_json)];
    let mut wrote_v2_backfill = false;

    if opts.write_v2_backfill_chunk {
        if character.name.trim().is_empty() {
            structured_warnings.push(ExportWarning::new(
                ExportWarningCode::V2BackfillOmitted,
                "data.name",
                "V2 backfill chunk (`chara`) was omitted because character name is empty; only `ccv3` was written.",
            ));
        } else {
            let (v2_json, v2_warnings) = export_character_to_v2_json(character, embedded_wi)?;
            structured_warnings.extend(v2_warnings);
            chunks.push((png_chunk::CHUNK_KEYWORD_CHARA, v2_json));
            wrote_v2_backfill = true;
        }
    }

    let chunk_refs: Vec<(&str, &str)> = chunks.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let png_bytes = png_chunk::write_card_chunks_to_png(avatar_png, &chunk_refs)?;
    let warnings = structured_warnings
        .iter()
        .map(|w| w.message.clone())
        .collect();

    Ok(PngExportResult {
        png_bytes,
        warnings,
        structured_warnings,
        wrote_v2_backfill,
    })
}
