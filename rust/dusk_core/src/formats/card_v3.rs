//! Clean-room Character Card V3 (`chara_card_v3`) mapper, unified JSON dispatcher, and V3 exporter.
//!
//! Aligned with Character Card V3 public specification and `docs/ST_COMPAT_SPEC.md` §2:
//! - Routes V3, V2, and legacy V1 flat JSON payloads through [`parse_card_json_value`].
//! - Preserves all community `data.extensions` and V3-specific metadata fields (`creation_date`,
//!   `modification_date`, `creator_notes_multilingual`, `source`, external asset URIs) losslessly
//!   across round-trips without polluting exported `data.extensions`.
//! - Decodes inline `data:` URI assets with strict byte-size limits and never performs network IO
//!   for external `http(s)://` URIs.
//! - Avoids forging dangling or path-injectable `embeded://` URIs during single-file PNG export.

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use serde_json::{Map, Value};

use crate::domain::{CharacterAsset, CharacterData, DuskError, DuskErrorCode, WorldInfoData};
use crate::formats::card_v2;
use crate::formats::charx::{DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES, DEFAULT_MAX_CHARX_TOTAL_BYTES};
use crate::formats::lorebook;
use crate::formats::{
    compute_canonical_blob_path, normalize_asset_ext, restore_clean_extensions, sniff_media_ext,
    ExportWarning, ExportWarningCode, ImportedBlob, ImportedCharacterBundle,
    DUSK_CCV3_META_EXT_KEY,
};

/// Parsed asset entry from a CCv3 `data.assets` array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct V3RawAssetDecl {
    pub asset_type: String,
    pub uri: String,
    pub name: String,
    pub ext: String,
}

fn parse_string_vec(val: Option<&Value>) -> Vec<String> {
    match val.and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

/// Parses a Unix timestamp integer, also tolerating exact integral JSON floats (e.g. `1735000000.0`)
/// within the IEEE-754 exact integer range (`±2^53`).
fn value_as_i64_tolerant(val: Option<&Value>) -> Option<i64> {
    let v = val?;
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    if let Some(f) = v.as_f64() {
        const MAX_SAFE_INT: f64 = 9_007_199_254_740_992.0;
        if f.is_finite() && f.fract() == 0.0 && (-MAX_SAFE_INT..=MAX_SAFE_INT).contains(&f) {
            return Some(f as i64);
        }
    }
    None
}

/// Sanitizes an asset path segment for container URIs (`embeded://assets/<type>/images/<name>.<ext>`),
/// preventing path traversal (`..`, `/`, `\`, NUL) injection into generated URIs.
fn sanitize_uri_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn mime_to_ext(mime: &str) -> Option<&'static str> {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/ogg" => Some("ogg"),
        "audio/wav" => Some("wav"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        _ => None,
    }
}

pub(crate) fn decode_data_uri_blob(
    uri: &str,
    max_single_bytes: u64,
    remaining_total: &mut u64,
) -> Result<(Vec<u8>, Option<&'static str>), DuskError> {
    let rest = uri.strip_prefix("data:").ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_data_uri",
            "expected data: URI scheme",
            false,
        )
    })?;
    let (meta, payload) = rest.split_once(',').ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_data_uri",
            "data: URI is missing comma separator",
            false,
        )
    })?;

    let mut is_base64 = false;
    let mut mime: Option<&str> = None;
    for (idx, part) in meta.split(';').enumerate() {
        let trimmed = part.trim();
        if idx == 0 && !trimmed.is_empty() && trimmed.contains('/') {
            mime = Some(trimmed);
        } else if trimmed.eq_ignore_ascii_case("base64") {
            is_base64 = true;
        }
    }
    if !is_base64 {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.formats.unsupported_data_uri",
            "only base64-encoded data: URIs are supported for embedded assets",
            false,
        ));
    }

    let cleaned: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let max_allowed = max_single_bytes.min(*remaining_total);
    let unpadded = cleaned.trim_end_matches('=');
    let est_decoded = (unpadded.len() as u64)
        .saturating_mul(3)
        .checked_div(4)
        .unwrap_or(u64::MAX);
    if est_decoded > max_allowed {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.asset_size_limit_exceeded",
            format!("inline data: URI asset exceeds allowed byte limit ({max_allowed} bytes)"),
            false,
        ));
    }

    let bytes = STANDARD
        .decode(cleaned.as_bytes())
        .or_else(|_| STANDARD_NO_PAD.decode(unpadded.as_bytes()))
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.invalid_data_uri_base64",
                format!("failed to Base64-decode inline data: URI asset: {err}"),
                false,
            )
        })?;

    let actual_len = bytes.len() as u64;
    if actual_len > max_allowed {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.asset_size_limit_exceeded",
            format!(
                "inline data: URI asset ({actual_len} bytes) exceeds allowed limit ({max_allowed} bytes)"
            ),
            false,
        ));
    }
    *remaining_total = remaining_total.saturating_sub(actual_len);

    Ok((bytes, mime.and_then(mime_to_ext)))
}

fn extract_v3_raw_asset_decls(data: &Map<String, Value>) -> Vec<V3RawAssetDecl> {
    let Some(items) = data.get("assets").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut decls = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let asset_type = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("x_unknown")
            .to_string();
        let uri = obj
            .get("uri")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let ext = obj
            .get("ext")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        decls.push(V3RawAssetDecl {
            asset_type,
            uri,
            name,
            ext,
        });
    }
    decls
}

/// Internal parser shared by JSON/PNG import and `.charx` import.
/// When `defer_embedded_uris` is `true`, `embeded://` / `embedded://` asset URIs are returned in
/// the second tuple element for `.charx` ZIP resolution instead of emitting warnings.
pub(crate) fn parse_card_json_value_internal(
    root: &Value,
    defer_embedded_uris: bool,
    max_single_asset_bytes: u64,
    remaining_total_bytes: &mut u64,
) -> Result<(ImportedCharacterBundle, Vec<V3RawAssetDecl>), DuskError> {
    let obj = root.as_object().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.card_not_object",
            "character card JSON root must be an object",
            false,
        )
    })?;

    match obj.get("spec").and_then(Value::as_str) {
        Some("chara_card_v3") => parse_v3_card_value_internal(
            obj,
            defer_embedded_uris,
            max_single_asset_bytes,
            remaining_total_bytes,
        ),
        Some("chara_card_v2") => {
            let (character, embedded_world_info, warnings) = card_v2::parse_v2_card_value(root)?;
            Ok((
                ImportedCharacterBundle {
                    character,
                    embedded_world_info,
                    raw_blobs: Vec::new(),
                    warnings,
                },
                Vec::new(),
            ))
        }
        Some(other) => Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.formats.unsupported_spec",
            format!("unsupported character card spec '{other}'"),
            false,
        )),
        None => {
            if obj.get("spec").is_some_and(|v| !v.is_null()) {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.invalid_spec_type",
                    "character card 'spec' field must be a string",
                    false,
                ));
            }
            let (character, warnings) = card_v2::parse_v1_card_value(root)?;
            Ok((
                ImportedCharacterBundle {
                    character,
                    embedded_world_info: None,
                    raw_blobs: Vec::new(),
                    warnings,
                },
                Vec::new(),
            ))
        }
    }
}

fn parse_v3_card_value_internal(
    root_obj: &Map<String, Value>,
    defer_embedded_uris: bool,
    max_single_asset_bytes: u64,
    remaining_total_bytes: &mut u64,
) -> Result<(ImportedCharacterBundle, Vec<V3RawAssetDecl>), DuskError> {
    if let Some(version) = root_obj.get("spec_version").and_then(Value::as_str) {
        if !version.starts_with("3.") && version != "3" {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.formats.unsupported_spec_version",
                format!("unsupported chara_card_v3 spec_version '{version}'"),
                false,
            ));
        }
    }

    let data = root_obj
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.card_missing_data",
                "chara_card_v3 JSON must contain an object 'data' field",
                false,
            )
        })?;

    let (mut character, embedded_world_info, mut warnings) =
        card_v2::extract_v2_common_fields(data, "chara_card_v3")?;

    if let Some(nickname) = data.get("nickname").and_then(Value::as_str) {
        character.nickname = Some(nickname.to_string());
    }

    character.group_only_greetings = parse_string_vec(data.get("group_only_greetings"));

    // Preserve V3-only top-level metadata fields losslessly in an internal extension envelope
    // that is stripped and restored upon V3/V2 export.
    let mut v3_meta = Map::new();
    if let Some(creation_date) = value_as_i64_tolerant(data.get("creation_date")) {
        v3_meta.insert("creation_date".to_string(), Value::from(creation_date));
    }
    if let Some(modification_date) = value_as_i64_tolerant(data.get("modification_date")) {
        v3_meta.insert(
            "modification_date".to_string(),
            Value::from(modification_date),
        );
    }
    if let Some(Value::Object(multilingual)) = data.get("creator_notes_multilingual") {
        if !multilingual.is_empty() {
            v3_meta.insert(
                "creator_notes_multilingual".to_string(),
                Value::Object(multilingual.clone()),
            );
        }
    }
    let sources = parse_string_vec(data.get("source"));
    if !sources.is_empty() {
        v3_meta.insert("source".to_string(), Value::from(sources));
    }

    let asset_decls = extract_v3_raw_asset_decls(data);
    let mut raw_blobs: Vec<ImportedBlob> = Vec::new();
    let mut deferred_embedded = Vec::new();
    let mut external_assets: Vec<Value> = Vec::new();

    for decl in asset_decls {
        if decl.uri.starts_with("embeded://") || decl.uri.starts_with("embedded://") {
            if defer_embedded_uris {
                deferred_embedded.push(decl);
            } else {
                warnings.push(format!(
                    "Asset '{}' ({}) references container URI '{}' outside a .charx archive and could not be extracted.",
                    decl.name, decl.asset_type, decl.uri
                ));
            }
        } else if decl.uri.starts_with("data:") {
            let (bytes, mime_ext) =
                decode_data_uri_blob(&decl.uri, max_single_asset_bytes, remaining_total_bytes)?;
            let chosen_ext = normalize_asset_ext(&decl.ext)
                .or_else(|| mime_ext.map(|s| s.to_string()))
                .or_else(|| sniff_media_ext(&bytes).map(|s| s.to_string()))
                .unwrap_or_else(|| "bin".to_string());
            let (norm_ext, blob_path) = compute_canonical_blob_path(&bytes, &chosen_ext)?;

            if !raw_blobs.iter().any(|b| b.blob_path == blob_path) {
                raw_blobs.push(ImportedBlob {
                    asset_type: decl.asset_type.clone(),
                    logical_name: decl.name.clone(),
                    ext: norm_ext.clone(),
                    blob_path: blob_path.clone(),
                    bytes,
                });
            }
            if decl.asset_type == "icon" && decl.name == "main" && character.avatar_blob.is_none() {
                character.avatar_blob = Some(blob_path.clone());
            }
            character.assets.push(CharacterAsset {
                asset_type: decl.asset_type,
                name: decl.name,
                blob_path,
                ext: norm_ext,
            });
        } else if decl.uri == "ccdefault:" {
            // Resolved by PNG import wrapper when embedded in a PNG; no warning needed.
        } else if decl.uri.starts_with("http://") || decl.uri.starts_with("https://") {
            warnings.push(format!(
                "External asset '{}' ({}) with URL '{}' was not fetched automatically for security.",
                decl.name, decl.asset_type, decl.uri
            ));
            let mut ext_entry = Map::new();
            ext_entry.insert("type".to_string(), Value::String(decl.asset_type));
            ext_entry.insert("uri".to_string(), Value::String(decl.uri));
            ext_entry.insert("name".to_string(), Value::String(decl.name));
            ext_entry.insert("ext".to_string(), Value::String(decl.ext));
            external_assets.push(Value::Object(ext_entry));
        } else if !decl.uri.is_empty() {
            warnings.push(format!(
                "Skipped asset '{}' with unsupported URI scheme '{}'.",
                decl.name, decl.uri
            ));
        }
    }

    if !external_assets.is_empty() {
        v3_meta.insert("external_assets".to_string(), Value::Array(external_assets));
    }

    if !v3_meta.is_empty() {
        character
            .extensions
            .insert(DUSK_CCV3_META_EXT_KEY.to_string(), Value::Object(v3_meta));
    }

    Ok((
        ImportedCharacterBundle {
            character,
            embedded_world_info,
            raw_blobs,
            warnings,
        },
        deferred_embedded,
    ))
}

/// Parses any supported Character Card JSON payload (V3, V2, or legacy flat V1).
pub fn parse_card_json_value(root: &Value) -> Result<ImportedCharacterBundle, DuskError> {
    let mut remaining_total = DEFAULT_MAX_CHARX_TOTAL_BYTES;
    let (bundle, _deferred) = parse_card_json_value_internal(
        root,
        false,
        DEFAULT_MAX_CHARX_SINGLE_FILE_BYTES,
        &mut remaining_total,
    )?;
    Ok(bundle)
}

fn build_v3_card_value_inner(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
    for_single_png: bool,
    warnings: Option<&mut Vec<ExportWarning>>,
) -> Result<Value, DuskError> {
    let v3_meta = character.extensions.get(DUSK_CCV3_META_EXT_KEY);
    let clean_extensions = restore_clean_extensions(&character.extensions);

    let mut data_map = Map::new();
    data_map.insert("name".to_string(), Value::String(character.name.clone()));
    data_map.insert(
        "description".to_string(),
        Value::String(character.description.clone()),
    );
    data_map.insert("tags".to_string(), Value::from(character.tags.clone()));
    data_map.insert(
        "creator".to_string(),
        Value::String(character.creator.clone()),
    );
    data_map.insert(
        "character_version".to_string(),
        Value::String(character.character_version.clone()),
    );
    data_map.insert(
        "mes_example".to_string(),
        Value::String(character.mes_example.clone()),
    );
    data_map.insert("extensions".to_string(), Value::Object(clean_extensions));
    data_map.insert(
        "system_prompt".to_string(),
        Value::String(character.system_prompt.clone()),
    );
    data_map.insert(
        "post_history_instructions".to_string(),
        Value::String(character.post_history_instructions.clone()),
    );
    data_map.insert(
        "first_mes".to_string(),
        Value::String(character.first_mes.clone()),
    );
    data_map.insert(
        "alternate_greetings".to_string(),
        Value::from(character.alternate_greetings.clone()),
    );
    data_map.insert(
        "personality".to_string(),
        Value::String(character.personality.clone()),
    );
    data_map.insert(
        "scenario".to_string(),
        Value::String(character.scenario.clone()),
    );
    data_map.insert(
        "creator_notes".to_string(),
        Value::String(character.creator_notes.clone()),
    );
    data_map.insert(
        "group_only_greetings".to_string(),
        Value::from(character.group_only_greetings.clone()),
    );

    if let Some(nickname) = &character.nickname {
        data_map.insert("nickname".to_string(), Value::String(nickname.clone()));
    }

    if let Some(wi) = embedded_wi {
        data_map.insert(
            "character_book".to_string(),
            lorebook::to_v3_character_book_value(wi),
        );
    }

    let mut v3_assets: Vec<Value> = Vec::new();
    let mut omitted_local_assets = 0usize;
    for asset in &character.assets {
        let is_main_icon = asset.asset_type == "icon" && asset.name == "main";
        if is_main_icon {
            let safe_ext = normalize_asset_ext(&asset.ext).unwrap_or_else(|| "png".to_string());
            let mut entry = Map::new();
            entry.insert("type".to_string(), Value::String("icon".to_string()));
            entry.insert("uri".to_string(), Value::String("ccdefault:".to_string()));
            entry.insert("name".to_string(), Value::String("main".to_string()));
            entry.insert("ext".to_string(), Value::String(safe_ext));
            v3_assets.push(Value::Object(entry));
        } else if for_single_png {
            // Single-file PNG has no `.charx` ZIP container; do not forge dangling `embeded://` URIs.
            omitted_local_assets = omitted_local_assets.saturating_add(1);
        } else {
            let safe_type = sanitize_uri_segment(&asset.asset_type, "x_custom");
            let safe_name = sanitize_uri_segment(&asset.name, "asset");
            let safe_ext = normalize_asset_ext(&asset.ext).unwrap_or_else(|| "bin".to_string());
            let uri = format!("embeded://assets/{safe_type}/images/{safe_name}.{safe_ext}");
            let mut entry = Map::new();
            entry.insert("type".to_string(), Value::String(asset.asset_type.clone()));
            entry.insert("uri".to_string(), Value::String(uri));
            entry.insert("name".to_string(), Value::String(asset.name.clone()));
            entry.insert("ext".to_string(), Value::String(safe_ext));
            v3_assets.push(Value::Object(entry));
        }
    }

    if omitted_local_assets > 0 {
        if let Some(warn_list) = warnings {
            warn_list.push(ExportWarning::new(
                ExportWarningCode::V3LocalAssetsOmittedInPng,
                "data.assets",
                format!(
                    "Single-file PNG export omits {omitted_local_assets} additional local asset(s) beyond the primary avatar (use .charx export in v0.2 to bundle multi-asset packages)."
                ),
            ));
        }
    }

    if let Some(meta_obj) = v3_meta.and_then(Value::as_object) {
        if let Some(creation_date) = value_as_i64_tolerant(meta_obj.get("creation_date")) {
            data_map.insert("creation_date".to_string(), Value::from(creation_date));
        }
        if let Some(modification_date) = value_as_i64_tolerant(meta_obj.get("modification_date")) {
            data_map.insert(
                "modification_date".to_string(),
                Value::from(modification_date),
            );
        }
        if let Some(multilingual @ Value::Object(_)) = meta_obj.get("creator_notes_multilingual") {
            data_map.insert(
                "creator_notes_multilingual".to_string(),
                multilingual.clone(),
            );
        }
        if let Some(sources @ Value::Array(_)) = meta_obj.get("source") {
            data_map.insert("source".to_string(), sources.clone());
        }
        if let Some(Value::Array(ext_assets)) = meta_obj.get("external_assets") {
            for ext_asset in ext_assets {
                v3_assets.push(ext_asset.clone());
            }
        }
    }

    if !v3_assets.is_empty() {
        data_map.insert("assets".to_string(), Value::Array(v3_assets));
    }

    let mut root = Map::new();
    root.insert(
        "spec".to_string(),
        Value::String("chara_card_v3".to_string()),
    );
    root.insert("spec_version".to_string(), Value::String("3.0".to_string()));
    root.insert("data".to_string(), Value::Object(data_map));

    Ok(Value::Object(root))
}

/// Builds a canonical Character Card V3 JSON value (`spec: "chara_card_v3"`, `spec_version: "3.0"`),
/// restoring any preserved V3 metadata fields and guaranteeing lossless `data.extensions`.
pub fn build_v3_card_value(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
) -> Result<Value, DuskError> {
    build_v3_card_value_inner(character, embedded_wi, false, None)
}

/// Builds a Character Card V3 JSON value specifically for single-file PNG export:
/// keeps the primary avatar (`ccdefault:`) and preserved external `http(s)://` asset references,
/// and omits unbundleable extra local assets with an explicit [`ExportWarning`] instead of
/// emitting dangling `embeded://` URIs.
pub(crate) fn build_v3_card_value_for_png(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
    warnings: &mut Vec<ExportWarning>,
) -> Result<Value, DuskError> {
    build_v3_card_value_inner(character, embedded_wi, true, Some(warnings))
}
