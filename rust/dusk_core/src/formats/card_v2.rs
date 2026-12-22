//! Clean-room Character Card V1 (flat promotion) & V2 (`chara_card_v2`) mapper and strict V2 backfill exporter.
//!
//! Aligned with Character Card V2 public specification and `docs/ST_COMPAT_SPEC.md` §2.1 & §2.3:
//! - Promotes legacy V1 flat JSON cards into [`CharacterData`].
//! - Preserves all unknown `data.extensions` losslessly without mutating nested JSON values.
//! - Projects [`CharacterData`] into a strictly valid V2 payload (`spec: "chara_card_v2"`,
//!   `spec_version: "2.0"`) while stripping all V3-only keys and returning structured downgrade warnings.

use serde_json::{Map, Value};

use crate::domain::{CharacterData, DuskError, DuskErrorCode, WorldInfoData};
use crate::formats::lorebook;
use crate::formats::{ExportWarning, ExportWarningCode, DUSK_CCV3_META_EXT_KEY};

fn get_str(obj: &Map<String, Value>, key: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn get_string_vec(obj: &Map<String, Value>, key: &str) -> Vec<String> {
    match obj.get(key).and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

/// Shared extraction of all Character Card V2 common fields from a `data` JSON object.
pub(crate) fn extract_v2_common_fields(
    data: &Map<String, Value>,
    source_spec: &str,
) -> Result<(CharacterData, Option<WorldInfoData>, Vec<String>), DuskError> {
    let mut warnings = Vec::new();
    let name = get_str(data, "name");

    let mut character = CharacterData {
        name: name.clone(),
        description: get_str(data, "description"),
        personality: get_str(data, "personality"),
        scenario: get_str(data, "scenario"),
        first_mes: get_str(data, "first_mes"),
        mes_example: get_str(data, "mes_example"),
        creator_notes: get_str(data, "creator_notes"),
        system_prompt: get_str(data, "system_prompt"),
        post_history_instructions: get_str(data, "post_history_instructions"),
        alternate_greetings: get_string_vec(data, "alternate_greetings"),
        tags: get_string_vec(data, "tags"),
        creator: get_str(data, "creator"),
        character_version: get_str(data, "character_version"),
        source_spec: source_spec.to_string(),
        ..CharacterData::default()
    };

    if let Some(ext_val) = data.get("extensions") {
        match ext_val {
            Value::Object(map) => {
                character.extensions = map.clone();
            }
            Value::Null => {}
            _ => {
                warnings.push(
                    "Ignored non-object `data.extensions` field during character card import."
                        .to_string(),
                );
            }
        }
    }

    let embedded_world_info = match data.get("character_book") {
        Some(Value::Object(_)) => {
            let book_val = data.get("character_book").ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.formats.internal",
                    "character_book lookup failed unexpectedly",
                    false,
                )
            })?;
            let fallback = if name.trim().is_empty() {
                "Character World Info".to_string()
            } else {
                format!("{name} Lorebook")
            };
            let (book, mut book_warnings) = lorebook::parse_lorebook_value(book_val, &fallback)?;
            warnings.append(&mut book_warnings);
            Some(book)
        }
        Some(Value::Null) | None => None,
        _ => {
            warnings.push(
                "Ignored non-object `data.character_book` field during character card import."
                    .to_string(),
            );
            None
        }
    };

    Ok((character, embedded_world_info, warnings))
}

/// Parses a Character Card V2 JSON object (`spec: "chara_card_v2"`).
pub fn parse_v2_card_value(
    root: &Value,
) -> Result<(CharacterData, Option<WorldInfoData>, Vec<String>), DuskError> {
    let obj = root.as_object().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.card_not_object",
            "character card JSON root must be an object",
            false,
        )
    })?;

    let spec = obj.get("spec").and_then(Value::as_str).unwrap_or_default();
    if spec != "chara_card_v2" {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.formats.unsupported_spec",
            format!("expected spec 'chara_card_v2', got '{spec}'"),
            false,
        ));
    }

    if let Some(version) = obj.get("spec_version").and_then(Value::as_str) {
        if !version.starts_with("2.") && version != "2" {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.formats.unsupported_spec_version",
                format!("unsupported chara_card_v2 spec_version '{version}'"),
                false,
            ));
        }
    }

    let data = obj
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.card_missing_data",
                "chara_card_v2 JSON must contain an object 'data' field",
                false,
            )
        })?;

    extract_v2_common_fields(data, "chara_card_v2")
}

/// Promotes a legacy flat Character Card V1 JSON object (no `spec` wrapper) into [`CharacterData`].
pub fn parse_v1_card_value(root: &Value) -> Result<(CharacterData, Vec<String>), DuskError> {
    let obj = root.as_object().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.card_not_object",
            "character card JSON root must be an object",
            false,
        )
    })?;

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.v1_missing_name",
                "legacy V1 character card JSON must contain a string 'name' field",
                false,
            )
        })?
        .to_string();

    let has_v1_marker = ["description", "personality", "scenario", "first_mes", "mes_example"]
        .iter()
        .any(|key| obj.contains_key(*key));
    if !has_v1_marker {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.unrecognized_card_json",
            "JSON object lacks 'spec' and does not contain standard V1 character card fields",
            false,
        ));
    }

    let mut character = CharacterData {
        name,
        description: get_str(obj, "description"),
        personality: get_str(obj, "personality"),
        scenario: get_str(obj, "scenario"),
        first_mes: get_str(obj, "first_mes"),
        mes_example: get_str(obj, "mes_example"),
        creator_notes: get_str(obj, "creator_notes"),
        system_prompt: get_str(obj, "system_prompt"),
        post_history_instructions: get_str(obj, "post_history_instructions"),
        alternate_greetings: get_string_vec(obj, "alternate_greetings"),
        tags: get_string_vec(obj, "tags"),
        creator: get_str(obj, "creator"),
        character_version: get_str(obj, "character_version"),
        source_spec: "chara_card_v1".to_string(),
        ..CharacterData::default()
    };

    if let Some(Value::Object(ext)) = obj.get("extensions") {
        character.extensions = ext.clone();
    }

    Ok((character, Vec::new()))
}

/// Projects [`CharacterData`] and optional embedded [`WorldInfoData`] into a strictly valid
/// Character Card V2 JSON object (`spec: "chara_card_v2"`, `spec_version: "2.0"`).
///
/// Strips all V3-only fields and returns structured downgrade warnings for every non-empty
/// V3-only capability that cannot be represented in V2.
pub fn build_v2_card_value(
    character: &CharacterData,
    embedded_wi: Option<&WorldInfoData>,
) -> Result<(Value, Vec<ExportWarning>), DuskError> {
    let mut warnings = Vec::new();
    let mut clean_extensions = character.extensions.clone();
    let v3_meta = clean_extensions.remove(DUSK_CCV3_META_EXT_KEY);

    if character
        .nickname
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        warnings.push(ExportWarning::new(
            ExportWarningCode::V3NicknameDropped,
            "data.nickname",
            "V3 field `nickname` is not supported by V2 and is omitted from the `chara` backfill chunk (preserved losslessly in `ccv3`).",
        ));
    }

    if !character.group_only_greetings.is_empty() {
        warnings.push(ExportWarning::new(
            ExportWarningCode::V3GroupOnlyGreetingsDropped,
            "data.group_only_greetings",
            format!(
                "V3 field `group_only_greetings` ({} entries) is not supported by V2 and is omitted from the `chara` backfill chunk (preserved losslessly in `ccv3`).",
                character.group_only_greetings.len()
            ),
        ));
    }

    let extra_asset_count = character
        .assets
        .iter()
        .filter(|a| !(a.asset_type == "icon" && a.name == "main"))
        .count();
    let external_asset_count = v3_meta
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|m| m.get("external_assets"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let total_non_main_assets = extra_asset_count.saturating_add(external_asset_count);
    if total_non_main_assets > 0 {
        warnings.push(ExportWarning::new(
            ExportWarningCode::V3AssetsDropped,
            "data.assets",
            format!(
                "V3 multi-asset array ({total_non_main_assets} additional assets beyond primary avatar) is not supported by V2 and is omitted from the `chara` backfill chunk (preserved in `ccv3`)."
            ),
        ));
    }

    if let Some(meta_obj) = v3_meta.as_ref().and_then(Value::as_object) {
        let has_creation = meta_obj.get("creation_date").is_some_and(|v| !v.is_null());
        let has_modification = meta_obj
            .get("modification_date")
            .is_some_and(|v| !v.is_null());
        if has_creation || has_modification {
            warnings.push(ExportWarning::new(
                ExportWarningCode::V3TimestampsDropped,
                "data.creation_date/modification_date",
                "V3 fields `creation_date` / `modification_date` are not supported by V2 and are omitted from the `chara` backfill chunk (preserved losslessly in `ccv3`).",
            ));
        }

        if meta_obj
            .get("creator_notes_multilingual")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty())
        {
            warnings.push(ExportWarning::new(
                ExportWarningCode::V3MultilingualNotesDropped,
                "data.creator_notes_multilingual",
                "V3 field `creator_notes_multilingual` is not supported by V2 and is omitted from the `chara` backfill chunk (preserved losslessly in `ccv3`).",
            ));
        }

        if meta_obj
            .get("source")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
        {
            warnings.push(ExportWarning::new(
                ExportWarningCode::V3SourceDropped,
                "data.source",
                "V3 field `source` is not supported by V2 and is omitted from the `chara` backfill chunk (preserved losslessly in `ccv3`).",
            ));
        }
    }

    let mut data_map = Map::new();
    data_map.insert("name".to_string(), Value::String(character.name.clone()));
    data_map.insert(
        "description".to_string(),
        Value::String(character.description.clone()),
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
        "first_mes".to_string(),
        Value::String(character.first_mes.clone()),
    );
    data_map.insert(
        "mes_example".to_string(),
        Value::String(character.mes_example.clone()),
    );
    data_map.insert(
        "creator_notes".to_string(),
        Value::String(character.creator_notes.clone()),
    );
    data_map.insert(
        "system_prompt".to_string(),
        Value::String(character.system_prompt.clone()),
    );
    data_map.insert(
        "post_history_instructions".to_string(),
        Value::String(character.post_history_instructions.clone()),
    );
    data_map.insert(
        "alternate_greetings".to_string(),
        Value::from(character.alternate_greetings.clone()),
    );
    if let Some(wi) = embedded_wi {
        let book_val = lorebook::to_v2_character_book_value(wi, &mut warnings);
        data_map.insert("character_book".to_string(), book_val);
    }
    data_map.insert("tags".to_string(), Value::from(character.tags.clone()));
    data_map.insert(
        "creator".to_string(),
        Value::String(character.creator.clone()),
    );
    data_map.insert(
        "character_version".to_string(),
        Value::String(character.character_version.clone()),
    );
    data_map.insert("extensions".to_string(), Value::Object(clean_extensions));

    let mut root = Map::new();
    root.insert("spec".to_string(), Value::String("chara_card_v2".to_string()));
    root.insert(
        "spec_version".to_string(),
        Value::String("2.0".to_string()),
    );
    root.insert("data".to_string(), Value::Object(data_map));

    Ok((Value::Object(root), warnings))
}
