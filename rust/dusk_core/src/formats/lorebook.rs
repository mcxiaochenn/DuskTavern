//! Clean-room Lorebook / World Info (`character_book` & standalone JSON) codec.
//!
//! Aligned with Character Card V2/V3 public Lorebook specifications and `docs/ST_COMPAT_SPEC.md` §2–§3:
//! - Supports both array-form `entries: [...]` (CCv2/CCv3 `character_book`) and object-map
//!   `entries: { "0": {...} }` standalone community lorebook JSONs.
//! - Preserves unknown `extensions` on both book and entry levels losslessly, safely escaping
//!   any external keys colliding with DuskTavern's internal staging prefix.
//! - Preserves extended World Info attributes (`max_recursion_steps`, `selective_logic`,
//!   `match_whole_words`, `depth`, `role`, `probability`, `exclude_recursion`, `prevent_recursion`,
//!   `sticky`, `cooldown`, `delay`, non-V2 `position`, and non-integer `uid`) across embedded
//!   `character_book` round-trips while keeping V2 `chara` projections strictly spec-compliant.
//! - Detects V3 Lorebook decorators (`@@...` / `@@@...`) and `use_regex` flags to emit accurate
//!   V3 -> V2 downgrade warnings during dual-chunk PNG export.

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::domain::{
    DuskError, DuskErrorCode, MessageRole, SelectiveLogic, WorldInfoData, WorldInfoEntry,
    WorldInfoPosition,
};
use crate::formats::{
    restore_clean_extensions, sanitize_untrusted_extensions, ExportWarning, ExportWarningCode,
    MAX_JSON_INPUT_BYTES,
};

/// Internal entry extension key used to preserve an original `name` field when both `comment`
/// and `name` were set to distinct values in a CCv2/CCv3 `character_book`.
const DUSK_LORE_NAME_EXT_KEY: &str = "__dusk_internal_lore_name_v1";

/// Internal entry extension key used to preserve explicit `selective: false` when `secondary_keys`
/// is non-empty.
pub(crate) const DUSK_LORE_SELECTIVE_EXT_KEY: &str = "__dusk_internal_lore_selective_v1";

/// Standard DuskTavern extension sub-object emitted inside `character_book` / entry `extensions`
/// **only** when non-default extended attributes are present that CCv2/CCv3 top-level schema
/// does not define (e.g. `at_depth`, `depth`, `role`, `selective_logic`, `sticky`, etc.).
const DUSK_LORE_EXT_NAMESPACE: &str = "dusk_world_info";

/// Detects CCv3 top-of-content decorators (`@@decorator` / `@@@fallback`) in a Lorebook entry.
///
/// Per the Character Card V3 specification, decorators are lines beginning with `@@` at the
/// start of an entry's content (prior to the first non-decorator line), preserving the original
/// `@@` or `@@@` prefix.
pub fn detect_v3_decorators(content: &str) -> Vec<String> {
    let mut decorators = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("@@") {
            let token = trimmed.split_whitespace().next().unwrap_or("@@");
            decorators.push(token.to_string());
        } else if !trimmed.is_empty() {
            break;
        }
    }
    decorators
}

fn value_as_string(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(|s| s.to_string())
}

fn value_as_bool(v: Option<&Value>) -> Option<bool> {
    v.and_then(Value::as_bool)
}

fn value_as_u32(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

fn value_as_i32(v: Option<&Value>) -> Option<i32> {
    v.and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
}

fn value_as_string_vec(v: Option<&Value>) -> Vec<String> {
    match v.and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(|item| item.as_str().map(|s| s.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

fn parse_position(v: Option<&Value>) -> WorldInfoPosition {
    match v {
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "before_char" | "before_character" => WorldInfoPosition::BeforeChar,
            "after_char" | "after_character" => WorldInfoPosition::AfterChar,
            "before_an" | "before_author_note" => WorldInfoPosition::BeforeAn,
            "after_an" | "after_author_note" => WorldInfoPosition::AfterAn,
            "at_depth" | "depth" => WorldInfoPosition::AtDepth,
            _ => WorldInfoPosition::BeforeChar,
        },
        Some(Value::Number(n)) => match n.as_u64() {
            Some(0) => WorldInfoPosition::BeforeChar,
            Some(1) => WorldInfoPosition::AfterChar,
            Some(2) => WorldInfoPosition::BeforeAn,
            Some(3) => WorldInfoPosition::AfterAn,
            Some(4) => WorldInfoPosition::AtDepth,
            _ => WorldInfoPosition::BeforeChar,
        },
        _ => WorldInfoPosition::BeforeChar,
    }
}

fn position_to_spec_str(pos: WorldInfoPosition) -> &'static str {
    match pos {
        WorldInfoPosition::BeforeChar => "before_char",
        WorldInfoPosition::AfterChar => "after_char",
        WorldInfoPosition::BeforeAn => "before_an",
        WorldInfoPosition::AfterAn => "after_an",
        WorldInfoPosition::AtDepth => "at_depth",
    }
}

fn parse_selective_logic(v: Option<&Value>) -> SelectiveLogic {
    match v {
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "and_any" | "andany" => SelectiveLogic::AndAny,
            "and_all" | "andall" => SelectiveLogic::AndAll,
            "not_any" | "notany" => SelectiveLogic::NotAny,
            "not_all" | "notall" => SelectiveLogic::NotAll,
            _ => SelectiveLogic::AndAny,
        },
        Some(Value::Number(n)) => match n.as_u64() {
            Some(0) => SelectiveLogic::AndAny,
            Some(1) => SelectiveLogic::NotAll,
            Some(2) => SelectiveLogic::NotAny,
            Some(3) => SelectiveLogic::AndAll,
            _ => SelectiveLogic::AndAny,
        },
        _ => SelectiveLogic::AndAny,
    }
}

fn parse_role(v: Option<&Value>) -> MessageRole {
    match v {
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "system" => MessageRole::System,
            "user" => MessageRole::User,
            "assistant" => MessageRole::Assistant,
            _ => MessageRole::System,
        },
        Some(Value::Number(n)) => match n.as_u64() {
            Some(0) => MessageRole::System,
            Some(1) => MessageRole::User,
            Some(2) => MessageRole::Assistant,
            _ => MessageRole::System,
        },
        _ => MessageRole::System,
    }
}

fn parse_entry_uid(
    obj: &Map<String, Value>,
    dusk_ext: Option<&Map<String, Value>>,
    fallback_key: Option<&str>,
    index: usize,
    used_uids: &mut HashSet<String>,
) -> String {
    let raw = dusk_ext
        .and_then(|m| m.get("uid"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .or_else(|| {
            obj.get("uid")
                .or_else(|| obj.get("id"))
                .and_then(|v| match v {
                    Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
        })
        .or_else(|| {
            fallback_key
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        });

    let candidate = raw.unwrap_or_else(|| index.to_string());
    if used_uids.insert(candidate.clone()) {
        return candidate;
    }

    let mut suffix = 1usize;
    loop {
        let dedup = format!("{candidate}-{suffix}");
        if used_uids.insert(dedup.clone()) {
            return dedup;
        }
        suffix = suffix.saturating_add(1);
    }
}

fn parse_lorebook_entry(
    obj: &Map<String, Value>,
    fallback_key: Option<&str>,
    index: usize,
    used_uids: &mut HashSet<String>,
) -> WorldInfoEntry {
    // Sanitize untrusted extensions first and pop optional DuskTavern extended metadata block.
    let mut sanitized_ext = match obj.get("extensions") {
        Some(Value::Object(ext)) => sanitize_untrusted_extensions(ext),
        _ => Map::new(),
    };
    let dusk_ext_val = sanitized_ext.remove(DUSK_LORE_EXT_NAMESPACE);
    let dusk_ext = dusk_ext_val.as_ref().and_then(Value::as_object);

    let mut entry = WorldInfoEntry {
        uid: parse_entry_uid(obj, dusk_ext, fallback_key, index, used_uids),
        ..WorldInfoEntry::default()
    };

    let comment = value_as_string(obj.get("comment")).unwrap_or_default();
    let name = value_as_string(obj.get("name")).unwrap_or_default();
    if !comment.is_empty() {
        entry.comment = comment;
    } else if !name.is_empty() {
        entry.comment = name.clone();
    }

    if let Some(enabled) = value_as_bool(obj.get("enabled")) {
        entry.enabled = enabled;
    } else if let Some(disabled) =
        value_as_bool(obj.get("disable")).or_else(|| value_as_bool(obj.get("disabled")))
    {
        entry.enabled = !disabled;
    }

    if let Some(constant) = value_as_bool(obj.get("constant")) {
        entry.constant = constant;
    }

    entry.keys = value_as_string_vec(obj.get("keys").or_else(|| obj.get("key")));
    entry.secondary_keys = value_as_string_vec(
        obj.get("secondary_keys")
            .or_else(|| obj.get("keysecondary"))
            .or_else(|| obj.get("secondaryKeys")),
    );

    if let Some(logic) = obj
        .get("selective_logic")
        .or_else(|| obj.get("selectiveLogic"))
        .or_else(|| dusk_ext.and_then(|m| m.get("selective_logic")))
    {
        entry.selective_logic = parse_selective_logic(Some(logic));
    }

    if let Some(use_regex) =
        value_as_bool(obj.get("use_regex")).or_else(|| value_as_bool(obj.get("useRegex")))
    {
        entry.use_regex = use_regex;
    }

    if let Some(cs) =
        value_as_bool(obj.get("case_sensitive")).or_else(|| value_as_bool(obj.get("caseSensitive")))
    {
        entry.case_sensitive = cs;
    }

    if let Some(mww) = value_as_bool(obj.get("match_whole_words"))
        .or_else(|| value_as_bool(obj.get("matchWholeWords")))
        .or_else(|| value_as_bool(dusk_ext.and_then(|m| m.get("match_whole_words"))))
    {
        entry.match_whole_words = mww;
    }

    if let Some(content) = value_as_string(obj.get("content")) {
        entry.content = content;
    }

    if let Some(pos) = dusk_ext
        .and_then(|m| m.get("position"))
        .or_else(|| obj.get("position"))
    {
        entry.position = parse_position(Some(pos));
    }

    if let Some(depth) = value_as_u32(obj.get("depth"))
        .or_else(|| value_as_u32(dusk_ext.and_then(|m| m.get("depth"))))
    {
        entry.depth = depth;
    }

    if let Some(role) = obj
        .get("role")
        .or_else(|| dusk_ext.and_then(|m| m.get("role")))
    {
        entry.role = parse_role(Some(role));
    }

    if let Some(order) = value_as_i32(
        obj.get("order")
            .or_else(|| obj.get("insertion_order"))
            .or_else(|| obj.get("insertionOrder")),
    ) {
        entry.order = order;
    }

    if let Some(priority) = value_as_i32(obj.get("priority")) {
        entry.priority = priority;
    }

    if let Some(prob) = value_as_u32(obj.get("probability"))
        .or_else(|| value_as_u32(dusk_ext.and_then(|m| m.get("probability"))))
    {
        entry.probability = prob.min(100) as u8;
    }

    if let Some(er) = value_as_bool(obj.get("exclude_recursion"))
        .or_else(|| value_as_bool(obj.get("excludeRecursion")))
        .or_else(|| value_as_bool(dusk_ext.and_then(|m| m.get("exclude_recursion"))))
    {
        entry.exclude_recursion = er;
    }

    if let Some(pr) = value_as_bool(obj.get("prevent_recursion"))
        .or_else(|| value_as_bool(obj.get("preventRecursion")))
        .or_else(|| value_as_bool(dusk_ext.and_then(|m| m.get("prevent_recursion"))))
    {
        entry.prevent_recursion = pr;
    }

    if let Some(sticky) = value_as_u32(obj.get("sticky"))
        .or_else(|| value_as_u32(dusk_ext.and_then(|m| m.get("sticky"))))
    {
        entry.sticky = sticky;
    }
    if let Some(cooldown) = value_as_u32(obj.get("cooldown"))
        .or_else(|| value_as_u32(dusk_ext.and_then(|m| m.get("cooldown"))))
    {
        entry.cooldown = cooldown;
    }
    if let Some(delay) = value_as_u32(obj.get("delay"))
        .or_else(|| value_as_u32(dusk_ext.and_then(|m| m.get("delay"))))
    {
        entry.delay = delay;
    }

    entry.extensions = sanitized_ext;

    // Preserve distinct `name` and explicit `selective: false` for lossless round-trip.
    if !name.is_empty() && name != entry.comment {
        entry
            .extensions
            .insert(DUSK_LORE_NAME_EXT_KEY.to_string(), Value::String(name));
    }
    if let Some(false) = value_as_bool(obj.get("selective")) {
        if !entry.secondary_keys.is_empty() {
            entry
                .extensions
                .insert(DUSK_LORE_SELECTIVE_EXT_KEY.to_string(), Value::Bool(false));
        }
    }

    entry
}

/// Parses a Character Card `character_book` object or standalone Lorebook JSON value into
/// [`WorldInfoData`].
pub fn parse_lorebook_value(
    value: &Value,
    fallback_name: &str,
) -> Result<(WorldInfoData, Vec<String>), DuskError> {
    let obj = value.as_object().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.lorebook_not_object",
            "lorebook JSON root must be an object",
            false,
        )
    })?;

    let mut book = WorldInfoData::default();
    let mut warnings = Vec::new();

    let mut sanitized_ext = match obj.get("extensions") {
        Some(Value::Object(ext)) => sanitize_untrusted_extensions(ext),
        _ => Map::new(),
    };
    let dusk_book_ext_val = sanitized_ext.remove(DUSK_LORE_EXT_NAMESPACE);
    let dusk_book_ext = dusk_book_ext_val.as_ref().and_then(Value::as_object);

    book.name = value_as_string(obj.get("name"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_name.trim().is_empty() {
                "Imported World Info".to_string()
            } else {
                fallback_name.to_string()
            }
        });
    book.description = value_as_string(obj.get("description")).unwrap_or_default();

    if let Some(depth) = value_as_u32(obj.get("scan_depth").or_else(|| obj.get("scanDepth"))) {
        book.scan_depth = depth;
    }
    if let Some(budget) = value_as_u32(obj.get("token_budget").or_else(|| obj.get("tokenBudget"))) {
        book.token_budget = budget;
    }
    if let Some(rec) = value_as_bool(
        obj.get("recursive_scanning")
            .or_else(|| obj.get("recursiveScanning")),
    ) {
        book.recursive_scanning = rec;
    }
    if let Some(steps) = value_as_u32(
        obj.get("max_recursion_steps")
            .or_else(|| obj.get("maxRecursionSteps"))
            .or_else(|| dusk_book_ext.and_then(|m| m.get("max_recursion_steps"))),
    ) {
        book.max_recursion_steps = steps;
    }

    book.extensions = sanitized_ext;

    let mut used_uids = HashSet::new();
    match obj.get("entries") {
        Some(Value::Array(items)) => {
            for (idx, item) in items.iter().enumerate() {
                if let Some(entry_obj) = item.as_object() {
                    book.entries
                        .push(parse_lorebook_entry(entry_obj, None, idx, &mut used_uids));
                } else {
                    warnings.push(format!("Skipped non-object lorebook entry at index {idx}."));
                }
            }
        }
        Some(Value::Object(map)) => {
            let mut sorted_keys: Vec<&String> = map.keys().collect();
            sorted_keys.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(na), Ok(nb)) => na.cmp(&nb).then_with(|| a.cmp(b)),
                (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                (Err(_), Err(_)) => a.cmp(b),
            });

            for (idx, key) in sorted_keys.into_iter().enumerate() {
                if let Some(entry_obj) = map.get(key).and_then(Value::as_object) {
                    book.entries.push(parse_lorebook_entry(
                        entry_obj,
                        Some(key.as_str()),
                        idx,
                        &mut used_uids,
                    ));
                } else {
                    warnings.push(format!("Skipped non-object lorebook entry '{key}'."));
                }
            }
        }
        Some(Value::Null) | None => {}
        _ => {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.lorebook_invalid_entries",
                "lorebook 'entries' field must be an array or object map",
                false,
            ));
        }
    }

    Ok((book, warnings))
}

/// Builds an optional `dusk_world_info` extension sub-object containing only non-default
/// extended entry properties not modeled in CCv2/CCv3 top-level schema.
fn build_extended_entry_meta(entry: &WorldInfoEntry, uid_is_integer: bool) -> Option<Value> {
    let defaults = WorldInfoEntry::default();
    let mut meta = Map::new();

    if !uid_is_integer && !entry.uid.is_empty() {
        meta.insert("uid".to_string(), Value::String(entry.uid.clone()));
    }
    if entry.selective_logic != defaults.selective_logic {
        meta.insert(
            "selective_logic".to_string(),
            serde_json::to_value(entry.selective_logic)
                .unwrap_or_else(|_| Value::String("and_any".to_string())),
        );
    }
    if entry.match_whole_words != defaults.match_whole_words {
        meta.insert(
            "match_whole_words".to_string(),
            Value::Bool(entry.match_whole_words),
        );
    }
    if !matches!(
        entry.position,
        WorldInfoPosition::BeforeChar | WorldInfoPosition::AfterChar
    ) {
        meta.insert(
            "position".to_string(),
            Value::String(position_to_spec_str(entry.position).to_string()),
        );
    }
    if entry.depth != defaults.depth {
        meta.insert("depth".to_string(), Value::from(entry.depth));
    }
    if entry.role != defaults.role {
        meta.insert(
            "role".to_string(),
            serde_json::to_value(entry.role)
                .unwrap_or_else(|_| Value::String("system".to_string())),
        );
    }
    if entry.probability != defaults.probability {
        meta.insert("probability".to_string(), Value::from(entry.probability));
    }
    if entry.exclude_recursion != defaults.exclude_recursion {
        meta.insert(
            "exclude_recursion".to_string(),
            Value::Bool(entry.exclude_recursion),
        );
    }
    if entry.prevent_recursion != defaults.prevent_recursion {
        meta.insert(
            "prevent_recursion".to_string(),
            Value::Bool(entry.prevent_recursion),
        );
    }
    if entry.sticky != defaults.sticky {
        meta.insert("sticky".to_string(), Value::from(entry.sticky));
    }
    if entry.cooldown != defaults.cooldown {
        meta.insert("cooldown".to_string(), Value::from(entry.cooldown));
    }
    if entry.delay != defaults.delay {
        meta.insert("delay".to_string(), Value::from(entry.delay));
    }

    if meta.is_empty() {
        None
    } else {
        Some(Value::Object(meta))
    }
}

fn entry_to_character_book_value(
    entry: &WorldInfoEntry,
    index: usize,
    is_v3: bool,
    warnings: Option<&mut Vec<ExportWarning>>,
) -> Value {
    let saved_name = entry
        .extensions
        .get(DUSK_LORE_NAME_EXT_KEY)
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let saved_selective = entry
        .extensions
        .get(DUSK_LORE_SELECTIVE_EXT_KEY)
        .and_then(Value::as_bool);
    let mut clean_ext = restore_clean_extensions(&entry.extensions);

    let selective = saved_selective.unwrap_or(!entry.secondary_keys.is_empty());
    let name_value = saved_name.unwrap_or_else(|| entry.comment.clone());

    let parsed_int_id = entry.uid.parse::<i64>().ok();
    if let Some(ext_meta) = build_extended_entry_meta(entry, parsed_int_id.is_some()) {
        clean_ext.insert(DUSK_LORE_EXT_NAMESPACE.to_string(), ext_meta);
    }

    let mut map = Map::new();
    if let Some(num) = parsed_int_id {
        map.insert("id".to_string(), Value::from(num));
    } else if is_v3 {
        map.insert("id".to_string(), Value::String(entry.uid.clone()));
    } else {
        // Strict CCv2 spec requires `id?: number`; use deterministic numeric index in V2 while
        // preserving the string `uid` inside `extensions.dusk_world_info`.
        map.insert("id".to_string(), Value::from(index as u64));
    }

    map.insert("keys".to_string(), Value::from(entry.keys.clone()));
    map.insert(
        "secondary_keys".to_string(),
        Value::from(entry.secondary_keys.clone()),
    );
    map.insert("comment".to_string(), Value::String(entry.comment.clone()));
    map.insert("name".to_string(), Value::String(name_value));
    map.insert("content".to_string(), Value::String(entry.content.clone()));
    map.insert("constant".to_string(), Value::Bool(entry.constant));
    map.insert("selective".to_string(), Value::Bool(selective));
    map.insert("insertion_order".to_string(), Value::from(entry.order));
    map.insert("enabled".to_string(), Value::Bool(entry.enabled));

    // CCv2/CCv3 top-level `position` enum only permits `"before_char"` or `"after_char"`.
    // Extended positions (`before_an` / `after_an` / `at_depth`) are preserved losslessly in
    // `extensions.dusk_world_info.position` and omitted from strict top-level `position`.
    match entry.position {
        WorldInfoPosition::BeforeChar => {
            map.insert(
                "position".to_string(),
                Value::String("before_char".to_string()),
            );
        }
        WorldInfoPosition::AfterChar => {
            map.insert(
                "position".to_string(),
                Value::String("after_char".to_string()),
            );
        }
        WorldInfoPosition::BeforeAn | WorldInfoPosition::AfterAn | WorldInfoPosition::AtDepth => {}
    }

    map.insert(
        "case_sensitive".to_string(),
        Value::Bool(entry.case_sensitive),
    );
    map.insert("priority".to_string(), Value::from(entry.priority));

    if is_v3 {
        map.insert("use_regex".to_string(), Value::Bool(entry.use_regex));
    } else if let Some(warn_list) = warnings {
        if entry.use_regex {
            warn_list.push(ExportWarning::new(
                ExportWarningCode::V3WorldInfoUseRegexDropped,
                format!("data.character_book.entries[uid={}].use_regex", entry.uid),
                format!(
                    "World Info entry '{}' has V3 `use_regex: true`, which is omitted in the V2 `chara` backfill chunk.",
                    entry.uid
                ),
            ));
        }
        let decorators = detect_v3_decorators(&entry.content);
        if !decorators.is_empty() {
            warn_list.push(ExportWarning::new(
                ExportWarningCode::V3WorldInfoDecoratorsDropped,
                format!("data.character_book.entries[uid={}].content", entry.uid),
                format!(
                    "World Info entry '{}' contains V3 decorators ({}) which V2 clients do not support.",
                    entry.uid,
                    decorators.join(", ")
                ),
            ));
        }
    }

    map.insert("extensions".to_string(), Value::Object(clean_ext));
    Value::Object(map)
}

fn build_clean_book_extensions(book: &WorldInfoData) -> Map<String, Value> {
    let mut clean_ext = restore_clean_extensions(&book.extensions);
    let default_steps = WorldInfoData::default().max_recursion_steps;
    if book.max_recursion_steps != default_steps {
        let mut meta = Map::new();
        meta.insert(
            "max_recursion_steps".to_string(),
            Value::from(book.max_recursion_steps),
        );
        clean_ext.insert(DUSK_LORE_EXT_NAMESPACE.to_string(), Value::Object(meta));
    }
    clean_ext
}

/// Converts a [`WorldInfoData`] into a CCv3-compliant `character_book` JSON value.
pub fn to_v3_character_book_value(book: &WorldInfoData) -> Value {
    let entries: Vec<Value> = book
        .entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| entry_to_character_book_value(entry, idx, true, None))
        .collect();

    let mut map = Map::new();
    map.insert("name".to_string(), Value::String(book.name.clone()));
    map.insert(
        "description".to_string(),
        Value::String(book.description.clone()),
    );
    map.insert("scan_depth".to_string(), Value::from(book.scan_depth));
    map.insert("token_budget".to_string(), Value::from(book.token_budget));
    map.insert(
        "recursive_scanning".to_string(),
        Value::Bool(book.recursive_scanning),
    );
    map.insert("entries".to_string(), Value::Array(entries));
    map.insert(
        "extensions".to_string(),
        Value::Object(build_clean_book_extensions(book)),
    );
    Value::Object(map)
}

/// Converts a [`WorldInfoData`] into a strict CCv2-compliant `character_book` JSON value,
/// appending V3 -> V2 downgrade warnings when V3-only features are detected.
pub fn to_v2_character_book_value(
    book: &WorldInfoData,
    warnings: &mut Vec<ExportWarning>,
) -> Value {
    let entries: Vec<Value> = book
        .entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| entry_to_character_book_value(entry, idx, false, Some(warnings)))
        .collect();

    let mut map = Map::new();
    map.insert("name".to_string(), Value::String(book.name.clone()));
    map.insert(
        "description".to_string(),
        Value::String(book.description.clone()),
    );
    map.insert("scan_depth".to_string(), Value::from(book.scan_depth));
    map.insert("token_budget".to_string(), Value::from(book.token_budget));
    map.insert(
        "recursive_scanning".to_string(),
        Value::Bool(book.recursive_scanning),
    );
    map.insert("entries".to_string(), Value::Array(entries));
    map.insert(
        "extensions".to_string(),
        Value::Object(build_clean_book_extensions(book)),
    );
    Value::Object(map)
}

/// Imports a standalone Lorebook JSON document into [`WorldInfoData`].
pub fn import_lorebook_from_json_str(json: &str) -> Result<WorldInfoData, DuskError> {
    if json.len() > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!("lorebook JSON exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"),
            false,
        ));
    }
    let stripped = json.strip_prefix('\u{FEFF}').unwrap_or(json);
    let root: Value = serde_json::from_str(stripped).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.lorebook_invalid_json",
            format!("failed to parse lorebook JSON: {err}"),
            false,
        )
    })?;
    let (book, _warnings) = parse_lorebook_value(&root, "Imported World Info")?;
    Ok(book)
}

/// Exports a standalone Lorebook JSON document preserving all DuskTavern fields and `extensions`.
pub fn export_lorebook_to_json(book: &WorldInfoData) -> Result<String, DuskError> {
    let entries: Vec<Value> = book
        .entries
        .iter()
        .map(|entry| {
            let saved_name = entry
                .extensions
                .get(DUSK_LORE_NAME_EXT_KEY)
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            let saved_selective = entry
                .extensions
                .get(DUSK_LORE_SELECTIVE_EXT_KEY)
                .and_then(Value::as_bool);
            let clean_ext = restore_clean_extensions(&entry.extensions);

            let selective = saved_selective.unwrap_or(!entry.secondary_keys.is_empty());
            let name_value = saved_name.unwrap_or_else(|| entry.comment.clone());

            let mut m = Map::new();
            m.insert("uid".to_string(), Value::String(entry.uid.clone()));
            m.insert("comment".to_string(), Value::String(entry.comment.clone()));
            m.insert("name".to_string(), Value::String(name_value));
            m.insert("enabled".to_string(), Value::Bool(entry.enabled));
            m.insert("constant".to_string(), Value::Bool(entry.constant));
            m.insert("keys".to_string(), Value::from(entry.keys.clone()));
            m.insert(
                "secondary_keys".to_string(),
                Value::from(entry.secondary_keys.clone()),
            );
            m.insert("selective".to_string(), Value::Bool(selective));
            m.insert(
                "selective_logic".to_string(),
                serde_json::to_value(entry.selective_logic)
                    .unwrap_or_else(|_| Value::String("and_any".to_string())),
            );
            m.insert("use_regex".to_string(), Value::Bool(entry.use_regex));
            m.insert(
                "case_sensitive".to_string(),
                Value::Bool(entry.case_sensitive),
            );
            m.insert(
                "match_whole_words".to_string(),
                Value::Bool(entry.match_whole_words),
            );
            m.insert("content".to_string(), Value::String(entry.content.clone()));
            m.insert(
                "position".to_string(),
                Value::String(position_to_spec_str(entry.position).to_string()),
            );
            m.insert("depth".to_string(), Value::from(entry.depth));
            m.insert(
                "role".to_string(),
                serde_json::to_value(entry.role)
                    .unwrap_or_else(|_| Value::String("system".to_string())),
            );
            m.insert("order".to_string(), Value::from(entry.order));
            m.insert("insertion_order".to_string(), Value::from(entry.order));
            m.insert("priority".to_string(), Value::from(entry.priority));
            m.insert("probability".to_string(), Value::from(entry.probability));
            m.insert(
                "exclude_recursion".to_string(),
                Value::Bool(entry.exclude_recursion),
            );
            m.insert(
                "prevent_recursion".to_string(),
                Value::Bool(entry.prevent_recursion),
            );
            m.insert("sticky".to_string(), Value::from(entry.sticky));
            m.insert("cooldown".to_string(), Value::from(entry.cooldown));
            m.insert("delay".to_string(), Value::from(entry.delay));
            m.insert("extensions".to_string(), Value::Object(clean_ext));
            Value::Object(m)
        })
        .collect();

    let mut root = Map::new();
    root.insert("name".to_string(), Value::String(book.name.clone()));
    root.insert(
        "description".to_string(),
        Value::String(book.description.clone()),
    );
    root.insert("scan_depth".to_string(), Value::from(book.scan_depth));
    root.insert("token_budget".to_string(), Value::from(book.token_budget));
    root.insert(
        "recursive_scanning".to_string(),
        Value::Bool(book.recursive_scanning),
    );
    root.insert(
        "max_recursion_steps".to_string(),
        Value::from(book.max_recursion_steps),
    );
    root.insert("entries".to_string(), Value::Array(entries));
    root.insert(
        "extensions".to_string(),
        Value::Object(restore_clean_extensions(&book.extensions)),
    );

    serde_json::to_string_pretty(&Value::Object(root)).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.lorebook_serialize_failed",
            format!("failed to serialize lorebook JSON: {err}"),
            false,
        )
    })
}
