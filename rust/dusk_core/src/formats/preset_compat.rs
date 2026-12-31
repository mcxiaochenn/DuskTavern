//! Clean-room external OpenAI Chat Completion style preset JSON importer & exporter.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §3.4, `docs/ST_COMPAT_SPEC.md` §6, and
//! `docs/plans/v0.3-execution-plan.md` TASK 5:
//! - Maps public OpenAI-style sampling & context parameters (`temperature`, `top_p`, `top_k`,
//!   `min_p`, `frequency_penalty`, `presence_penalty`, `repetition_penalty`, `stop`/`stop_sequences`,
//!   `openai_max_context`/`max_context`, `openai_max_tokens`/`max_tokens`).
//! - Maps public `prompts` + `prompt_order` (both nested `character_id` grouped form and flat
//!   form) onto canonical DuskTavern [`PromptOrderItem`] entries while preserving custom blocks.
//! - Recursively scrubs sensitive credential keys (`api_key`, `secret`, `authorization`,
//!   `secret_key`, auth tokens, etc.) without ever storing secret values or falsely stripping
//!   legitimate token-limit keys (`openai_max_tokens`, `max_tokens`, `max_context`, `token_budget`).
//! - Preserves all remaining unrecognized top-level fields losslessly inside `PresetData.extensions`
//!   across round-trip exports.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::domain::preset::{PresetData, PromptBlockKind, PromptOrderItem, SamplingParams};
use crate::domain::MessageRole;
use crate::formats::{
    restore_clean_extensions, sanitize_untrusted_extensions, MAX_JSON_INPUT_BYTES,
};

/// Default fallback name when an imported preset omits `name` and no `fallback_name` is supplied.
const DEFAULT_IMPORTED_PRESET_NAME: &str = "导入的预设";

/// Canonical global group ID used in public OpenAI Chat Completion `prompt_order` arrays.
const GLOBAL_PROMPT_ORDER_GROUP_ID: u64 = 100_001;

/// Top-level keys modeled explicitly on [`PresetData`] and excluded from `PresetData.extensions`.
const MODELED_TOP_LEVEL_KEYS: &[&str] = &[
    "name",
    "openai_max_context",
    "max_context",
    "max_context_tokens",
    "openai_max_tokens",
    "max_tokens",
    "max_response_tokens",
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "frequency_penalty",
    "presence_penalty",
    "repetition_penalty",
    "stop",
    "stop_sequences",
    "prompts",
    "prompt_order",
];

/// Result of importing an external community preset JSON document.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPresetBundle {
    pub preset: PresetData,
    pub warnings: Vec<String>,
    /// Dotted key paths stripped because they matched credential/secret patterns.
    pub scrubbed_secret_keys: Vec<String>,
}

struct RawPromptDef {
    role: Option<MessageRole>,
    content: Option<String>,
}

/// Imports a public OpenAI Chat Completion style community preset JSON string.
///
/// Tolerates a leading UTF-8 BOM, strips any embedded sensitive credential keys recursively,
/// preserves all remaining unrecognized top-level keys inside `preset.extensions`, and falls
/// back to [`PresetData::default_prompt_order`] when `prompt_order` is absent or empty.
pub fn import_external_preset_json(
    json_str: &str,
    fallback_name: Option<&str>,
) -> Result<ImportedPresetBundle, DuskError> {
    if json_str.len() > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!("preset JSON exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"),
            false,
        ));
    }

    let stripped = json_str.strip_prefix('\u{FEFF}').unwrap_or(json_str);
    let mut root_val: Value = serde_json::from_str(stripped).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.invalid_json",
            format!("failed to parse external preset JSON: {err}"),
            false,
        )
    })?;

    let Some(root_obj) = root_val.as_object_mut() else {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.preset_not_object",
            "external preset JSON root must be an object",
            false,
        ));
    };

    let mut warnings = Vec::new();
    let mut scrubbed_secret_keys = Vec::new();
    scrub_secret_keys_in_object(root_obj, "", Some(&mut scrubbed_secret_keys));
    for key_path in &scrubbed_secret_keys {
        warnings.push(format!(
            "Stripped sensitive credential field '{key_path}' during preset import."
        ));
    }

    let name = root_obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| fallback_name.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(DEFAULT_IMPORTED_PRESET_NAME)
        .to_string();

    let default_preset = PresetData::default();
    let max_context_tokens = value_as_u32_tolerant(
        root_obj
            .get("openai_max_context")
            .filter(|v| !v.is_null())
            .or_else(|| root_obj.get("max_context").filter(|v| !v.is_null()))
            .or_else(|| {
                root_obj
                    .get("max_context_tokens")
                    .filter(|v| !v.is_null())
            }),
    )
    .filter(|&v| v > 0)
    .unwrap_or(default_preset.max_context_tokens);

    let max_response_tokens = value_as_u32_tolerant(
        root_obj
            .get("openai_max_tokens")
            .filter(|v| !v.is_null())
            .or_else(|| root_obj.get("max_tokens").filter(|v| !v.is_null()))
            .or_else(|| {
                root_obj
                    .get("max_response_tokens")
                    .filter(|v| !v.is_null())
            }),
    )
    .filter(|&v| v > 0)
    .unwrap_or(default_preset.max_response_tokens);

    let sampling = SamplingParams {
        temperature: value_as_finite_f64(root_obj.get("temperature")),
        top_p: value_as_finite_f64(root_obj.get("top_p")),
        top_k: value_as_u32_tolerant(root_obj.get("top_k")),
        min_p: value_as_finite_f64(root_obj.get("min_p")),
        frequency_penalty: value_as_finite_f64(root_obj.get("frequency_penalty")),
        presence_penalty: value_as_finite_f64(root_obj.get("presence_penalty")),
        repetition_penalty: value_as_finite_f64(root_obj.get("repetition_penalty")),
        stop_sequences: parse_stop_sequences(
            root_obj
                .get("stop_sequences")
                .filter(|v| !v.is_null())
                .or_else(|| root_obj.get("stop").filter(|v| !v.is_null())),
        ),
    };

    let prompt_defs = parse_prompt_definitions(root_obj.get("prompts"));
    let prompt_order = match parse_prompt_order(root_obj.get("prompt_order"), &prompt_defs) {
        Some(order) if !order.is_empty() => order,
        _ => {
            let mut fallback = PresetData::default_prompt_order();
            if let Some(main_def) = prompt_defs
                .get("main")
                .or_else(|| prompt_defs.get("main_system"))
            {
                if let Some(first) = fallback.iter_mut().find(|item| item.id == "main_system") {
                    if let Some(role) = main_def.role {
                        first.role = Some(role);
                    }
                    if main_def.content.is_some() {
                        first.content = main_def.content.clone();
                    }
                }
            }
            fallback
        }
    };

    let mut raw_extensions = Map::new();
    for (key, value) in root_obj.iter() {
        if !MODELED_TOP_LEVEL_KEYS.contains(&key.as_str()) {
            raw_extensions.insert(key.clone(), value.clone());
        }
    }
    let extensions = sanitize_untrusted_extensions(&raw_extensions);

    let preset = PresetData {
        name,
        provider_profile_ref: String::new(),
        model_id: String::new(),
        max_context_tokens,
        max_response_tokens,
        sampling,
        prompt_order,
        reasoning: None,
        context: None,
        regex_scripts: Vec::new(),
        extensions,
    };

    Ok(ImportedPresetBundle {
        preset,
        warnings,
        scrubbed_secret_keys,
    })
}

/// Exports a [`PresetData`] back to a pretty-printed OpenAI Chat Completion style JSON string.
///
/// Restores all preserved unknown fields from `preset.extensions`, applies a defensive secret-key
/// scrub pass prior to serialization, and maps canonical DuskTavern marker IDs back to standard
/// public identifiers.
pub fn export_external_preset_json(preset: &PresetData) -> Result<String, DuskError> {
    let mut root = restore_clean_extensions(&preset.extensions);
    scrub_secret_keys_in_object(&mut root, "", None);

    root.insert("name".to_string(), Value::String(preset.name.clone()));
    root.insert(
        "openai_max_context".to_string(),
        Value::from(preset.max_context_tokens),
    );
    root.insert(
        "openai_max_tokens".to_string(),
        Value::from(preset.max_response_tokens),
    );

    insert_opt_f64(&mut root, "temperature", preset.sampling.temperature);
    insert_opt_f64(&mut root, "top_p", preset.sampling.top_p);
    if let Some(top_k) = preset.sampling.top_k {
        root.insert("top_k".to_string(), Value::from(top_k));
    }
    insert_opt_f64(&mut root, "min_p", preset.sampling.min_p);
    insert_opt_f64(
        &mut root,
        "frequency_penalty",
        preset.sampling.frequency_penalty,
    );
    insert_opt_f64(
        &mut root,
        "presence_penalty",
        preset.sampling.presence_penalty,
    );
    insert_opt_f64(
        &mut root,
        "repetition_penalty",
        preset.sampling.repetition_penalty,
    );
    if !preset.sampling.stop_sequences.is_empty() {
        root.insert(
            "stop_sequences".to_string(),
            Value::from(preset.sampling.stop_sequences.clone()),
        );
    }

    let mut prompts_arr = Vec::with_capacity(preset.prompt_order.len());
    let mut order_arr = Vec::with_capacity(preset.prompt_order.len());

    for item in &preset.prompt_order {
        let external_id = canonical_to_external_id(&item.id);
        let is_marker = item.kind == PromptBlockKind::Marker;
        let is_system_prompt = item.kind == PromptBlockKind::System;

        let mut p_obj = Map::new();
        p_obj.insert(
            "identifier".to_string(),
            Value::String(external_id.to_string()),
        );
        p_obj.insert("name".to_string(), Value::String(external_id.to_string()));
        if let Some(role) = item.role {
            p_obj.insert(
                "role".to_string(),
                Value::String(role_to_str(role).to_string()),
            );
        }
        if let Some(content) = &item.content {
            p_obj.insert("content".to_string(), Value::String(content.clone()));
        }
        p_obj.insert("system_prompt".to_string(), Value::Bool(is_system_prompt));
        p_obj.insert("marker".to_string(), Value::Bool(is_marker));
        p_obj.insert("enabled".to_string(), Value::Bool(item.enabled));
        prompts_arr.push(Value::Object(p_obj));

        let mut o_obj = Map::new();
        o_obj.insert(
            "identifier".to_string(),
            Value::String(external_id.to_string()),
        );
        o_obj.insert("enabled".to_string(), Value::Bool(item.enabled));
        order_arr.push(Value::Object(o_obj));
    }

    root.insert("prompts".to_string(), Value::Array(prompts_arr));

    let mut group_obj = Map::new();
    group_obj.insert(
        "character_id".to_string(),
        Value::from(GLOBAL_PROMPT_ORDER_GROUP_ID),
    );
    group_obj.insert("order".to_string(), Value::Array(order_arr));
    root.insert(
        "prompt_order".to_string(),
        Value::Array(vec![Value::Object(group_obj)]),
    );

    serde_json::to_string_pretty(&Value::Object(root)).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.formats.json_serialize_failed",
            format!("failed to serialize external preset JSON: {err}"),
            false,
        )
    })
}

/// Folds full-width ASCII forms (`ＡＰＩ＿ＫＥＹ`) and the ideographic space onto their plain
/// ASCII counterparts so credential detection cannot be bypassed with Unicode look-alikes.
fn fold_fullwidth_ascii(c: char) -> char {
    match c {
        '\u{3000}' => ' ',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
        _ => c,
    }
}

fn normalize_key_for_secret_check(raw: &str) -> String {
    raw.chars()
        .map(fold_fullwidth_ascii)
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_safe_token_parameter_key(norm: &str) -> bool {
    matches!(
        norm,
        "maxtokens"
            | "openaimaxtokens"
            | "maxresponsetokens"
            | "maxcompletiontokens"
            | "maxoutputtokens"
            | "maxcontext"
            | "openaimaxcontext"
            | "maxcontexttokens"
            | "tokenbudget"
            | "budgettokens"
            | "prompttokens"
            | "completiontokens"
            | "contexttokens"
    ) || norm.ends_with("tokenlimit")
        || norm.ends_with("tokencount")
        || norm.ends_with("tokenbudget")
}

/// Unambiguous credential stems: a key whose normalized form contains any of these is always
/// stripped, and neither the token-parameter allowlist nor the benign-word exemption may
/// shadow them.
const STRONG_SECRET_SUBSTRINGS: &[&str] = &[
    "apikey",
    "secret",
    "authorization",
    "authentication",
    "bearer",
    "password",
    "passwd",
    "passphrase",
    "privatekey",
    "accesskey",
    "authkey",
    "authtoken",
    "accesstoken",
    "refreshtoken",
    "bearertoken",
    "sessiontoken",
    "apitoken",
    "idtoken",
    "credential",
];

/// Generic credential stems, decisive once a key is read as delimited words (`snake_case`,
/// `kebab-case`, `camelCase`, dot paths) or as a concatenated compound, so compound names such
/// as `token_value`, `proxy_key`, `key_id` or `auth_header` can no longer slip through.
const GENERIC_SECRET_STEMS: &[&str] = &["key", "token", "auth", "pwd"];

/// Words that merely embed a generic stem and can never denote a credential on their own.
/// The exemption applies to an exact whole word only, so compounds such as `author_token`
/// or `keyword_api_key` are still stripped.
const BENIGN_KEY_WORDS: &[&str] = &[
    "author",
    "authors",
    "authored",
    "authorship",
    "authority",
    "authorities",
    "authoritative",
    "keyword",
    "keywords",
    "keyframe",
    "keyframes",
    "tokenizer",
    "tokenizers",
    "tokenize",
    "tokenized",
    "tokenization",
];

/// Splits a raw key into lowercase words on non-alphanumeric separators and on camelCase /
/// acronym boundaries (`apiKey` → `api`, `key`; `APIKey` → `api`, `key`; `auth-header` →
/// `auth`, `header`).
fn split_key_words(raw: &str) -> Vec<String> {
    let mut words = Vec::new();
    let folded: String = raw.chars().map(fold_fullwidth_ascii).collect();
    for segment in folded.split(|c: char| !c.is_alphanumeric()) {
        if segment.is_empty() {
            continue;
        }
        let chars: Vec<char> = segment.chars().collect();
        let mut current = String::new();
        for (idx, &ch) in chars.iter().enumerate() {
            let starts_new_word = if idx == 0 {
                false
            } else {
                let prev = chars[idx - 1];
                let next_is_lowercase = chars.get(idx + 1).is_some_and(|c| c.is_lowercase());
                ((prev.is_lowercase() || prev.is_numeric()) && ch.is_uppercase())
                    || (prev.is_uppercase() && ch.is_uppercase() && next_is_lowercase)
            };
            if starts_new_word && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            current.extend(ch.to_lowercase());
        }
        if !current.is_empty() {
            words.push(current);
        }
    }
    words
}

/// Returns `true` when a single delimited word carries a generic credential stem.
fn word_carries_credential_stem(word: &str) -> bool {
    !BENIGN_KEY_WORDS.contains(&word) && GENERIC_SECRET_STEMS.iter().any(|stem| word.contains(stem))
}

/// Returns `true` when `raw` looks like a credential/secret key.
///
/// Evaluation stays fail-closed: exact credential names and unambiguous credential stems are
/// checked FIRST so no safe token-parameter pattern can ever bypass scrubbing (e.g.
/// `token_budget_api_key` or `my_token_budget_secret` are always stripped). Only afterwards is
/// the documented token-parameter allowlist honoured, and the generic `key` / `token` / `auth`
/// stems are then applied per delimited word so compound names (`token_value`, `my_token_here`,
/// `proxy_key`, `key_id`, `auth_header`, `authentication`, ...) are stripped instead of being
/// silently kept in `PresetData.extensions`.
fn is_sensitive_secret_key(raw: &str) -> bool {
    let norm = normalize_key_for_secret_check(raw);

    // 1. High-risk exact credential names (fail-closed: includes bare `key` across nested objects).
    if matches!(
        norm.as_str(),
        "apikey"
            | "key"
            | "secret"
            | "secretkey"
            | "accesskey"
            | "accesssecret"
            | "secretaccesskey"
            | "authorization"
            | "auth"
            | "authkey"
            | "clientauth"
            | "proxyauth"
            | "bearer"
            | "password"
            | "passwd"
            | "pwd"
            | "privatekey"
            | "clientsecret"
            | "xapikey"
            | "token"
            | "authtoken"
            | "accesstoken"
            | "refreshtoken"
            | "bearertoken"
            | "sessiontoken"
            | "idtoken"
            | "apitoken"
    ) {
        return true;
    }

    // 2. Unambiguous credential stems (cannot be shadowed by any parameter allowlist).
    if STRONG_SECRET_SUBSTRINGS
        .iter()
        .any(|stem| norm.contains(stem))
    {
        return true;
    }

    // 3. Explicit safe token-parameter names/suffixes before any generic stem check, so
    //    `max_tokens` / `openai_max_tokens` / `budget_tokens` / `token_budget` survive intact.
    if is_safe_token_parameter_key(&norm) {
        return false;
    }

    // 4. Generic `key` / `token` / `auth` stems, evaluated per delimited word.
    if split_key_words(raw)
        .iter()
        .any(|word| word_carries_credential_stem(word))
    {
        return true;
    }

    // 5. Trailing `token` catch-all (defense in depth for concatenated names).
    norm.ends_with("token")
}

fn scrub_secret_keys_in_object(
    obj: &mut Map<String, Value>,
    prefix: &str,
    mut scrubbed: Option<&mut Vec<String>>,
) {
    let keys_to_remove: Vec<String> = obj
        .keys()
        .filter(|k| is_sensitive_secret_key(k))
        .cloned()
        .collect();
    for key in keys_to_remove {
        obj.remove(&key);
        if let Some(list) = scrubbed.as_deref_mut() {
            let path = if prefix.is_empty() {
                key
            } else {
                format!("{prefix}.{key}")
            };
            list.push(path);
        }
    }

    for (key, value) in obj.iter_mut() {
        let next_prefix = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        scrub_secret_keys_in_value(value, &next_prefix, scrubbed.as_deref_mut());
    }
}

fn scrub_secret_keys_in_value(
    value: &mut Value,
    prefix: &str,
    mut scrubbed: Option<&mut Vec<String>>,
) {
    match value {
        Value::Object(map) => scrub_secret_keys_in_object(map, prefix, scrubbed),
        Value::Array(items) => {
            for (idx, item) in items.iter_mut().enumerate() {
                let item_prefix = format!("{prefix}[{idx}]");
                scrub_secret_keys_in_value(item, &item_prefix, scrubbed.as_deref_mut());
            }
        }
        _ => {}
    }
}

fn external_to_canonical_id(id: &str) -> Option<(&'static str, PromptBlockKind)> {
    match id {
        "main" | "main_system" => Some(("main_system", PromptBlockKind::System)),
        "worldInfoBefore" | "world_info_before" => {
            Some(("world_info_before", PromptBlockKind::Marker))
        }
        "personaDescription" | "persona" => Some(("persona", PromptBlockKind::Marker)),
        "charDescription" | "char_description" => {
            Some(("char_description", PromptBlockKind::Marker))
        }
        "charPersonality" | "char_personality" => {
            Some(("char_personality", PromptBlockKind::Marker))
        }
        "scenario" => Some(("scenario", PromptBlockKind::Marker)),
        "worldInfoAfter" | "world_info_after" => {
            Some(("world_info_after", PromptBlockKind::Marker))
        }
        "dialogueExamples" | "dialogue_examples" => {
            Some(("dialogue_examples", PromptBlockKind::Marker))
        }
        "chatHistory" | "chat_history" => Some(("chat_history", PromptBlockKind::Marker)),
        "jailbreak" | "postHistoryInstructions" | "post_history" => {
            Some(("post_history", PromptBlockKind::Marker))
        }
        _ => None,
    }
}

fn canonical_to_external_id(id: &str) -> &str {
    match id {
        "main_system" => "main",
        "world_info_before" => "worldInfoBefore",
        "persona" => "personaDescription",
        "char_description" => "charDescription",
        "char_personality" => "charPersonality",
        "scenario" => "scenario",
        "world_info_after" => "worldInfoAfter",
        "dialogue_examples" => "dialogueExamples",
        "chat_history" => "chatHistory",
        "post_history" => "postHistoryInstructions",
        other => other,
    }
}

fn parse_prompt_definitions(val: Option<&Value>) -> HashMap<String, RawPromptDef> {
    let mut map = HashMap::new();
    let Some(items) = val.and_then(Value::as_array) else {
        return map;
    };
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(id) = obj
            .get("identifier")
            .or_else(|| obj.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let role = obj
            .get("role")
            .and_then(Value::as_str)
            .and_then(parse_role_str);
        let content = obj
            .get("content")
            .and_then(Value::as_str)
            .map(str::to_string);
        map.insert(id.to_string(), RawPromptDef { role, content });
    }
    map
}

fn parse_prompt_order(
    val: Option<&Value>,
    defs: &HashMap<String, RawPromptDef>,
) -> Option<Vec<PromptOrderItem>> {
    let arr = val.and_then(Value::as_array)?;
    if arr.is_empty() {
        return None;
    }

    // Detect grouped form (`[{ "character_id": 100001, "order": [...] }]`) vs flat list.
    let order_slice: &[Value] = if arr
        .iter()
        .any(|v| v.get("order").is_some_and(Value::is_array))
    {
        let preferred = arr
            .iter()
            .find(|v| {
                is_global_prompt_order_group(v.get("character_id"))
                    && v.get("order").is_some_and(Value::is_array)
            })
            .or_else(|| {
                arr.iter()
                    .find(|v| v.get("order").is_some_and(Value::is_array))
            })?;
        preferred.get("order")?.as_array()?
    } else {
        arr.as_slice()
    };

    let mut out = Vec::with_capacity(order_slice.len());
    for entry in order_slice {
        let (raw_id, enabled) = match entry {
            Value::String(s) => (s.trim(), true),
            Value::Object(obj) => {
                let Some(id) = obj
                    .get("identifier")
                    .or_else(|| obj.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                (id, enabled)
            }
            _ => continue,
        };
        if raw_id.is_empty() {
            continue;
        }

        let def = defs.get(raw_id);
        let item = if let Some((canonical_id, kind)) = external_to_canonical_id(raw_id) {
            PromptOrderItem {
                id: canonical_id.to_string(),
                kind,
                enabled,
                role: if kind == PromptBlockKind::System {
                    Some(def.and_then(|d| d.role).unwrap_or(MessageRole::System))
                } else {
                    def.and_then(|d| d.role)
                },
                content: if kind == PromptBlockKind::System {
                    Some(def.and_then(|d| d.content.clone()).unwrap_or_default())
                } else {
                    def.and_then(|d| d.content.clone())
                        .filter(|s| !s.is_empty())
                },
            }
        } else {
            PromptOrderItem {
                id: raw_id.to_string(),
                kind: PromptBlockKind::Custom,
                enabled,
                role: Some(def.and_then(|d| d.role).unwrap_or(MessageRole::System)),
                content: def.and_then(|d| d.content.clone()),
            }
        };
        if out.iter().any(|existing| existing.id == item.id) {
            // Two external identifiers can map onto the same canonical block (e.g. `jailbreak` +
            // `postHistoryInstructions`). Keeping both would assemble the block twice.
            continue;
        }
        out.push(item);
    }

    Some(out)
}

/// Matches a grouped `prompt_order` entry against the canonical global group id, accepting both
/// JSON numbers and numeric strings (some community presets quote `character_id`).
fn is_global_prompt_order_group(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Number(num)) => num.as_u64() == Some(GLOBAL_PROMPT_ORDER_GROUP_ID),
        Some(Value::String(raw)) => {
            raw.trim().parse::<u64>().ok() == Some(GLOBAL_PROMPT_ORDER_GROUP_ID)
        }
        _ => false,
    }
}

fn parse_role_str(raw: &str) -> Option<MessageRole> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "system" => Some(MessageRole::System),
        "user" => Some(MessageRole::User),
        "assistant" => Some(MessageRole::Assistant),
        _ => None,
    }
}

fn role_to_str(role: MessageRole) -> &'static str {
    match role {
        MessageRole::System => "system",
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
    }
}

fn value_as_finite_f64(val: Option<&Value>) -> Option<f64> {
    val.and_then(Value::as_f64).filter(|f| f.is_finite())
}

fn value_as_u32_tolerant(val: Option<&Value>) -> Option<u32> {
    let v = val?;
    if let Some(u) = v.as_u64() {
        return u32::try_from(u).ok();
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f.fract() == 0.0 && f >= 0.0 && f <= f64::from(u32::MAX) {
            return Some(f as u32);
        }
    }
    None
}

fn parse_stop_sequences(val: Option<&Value>) -> Vec<String> {
    match val {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn insert_opt_f64(map: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    if let Some(f) = value {
        if let Some(num) = serde_json::Number::from_f64(f) {
            map.insert(key.to_string(), Value::Number(num));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_sensitive_secret_key, split_key_words};

    #[test]
    fn split_key_words_handles_separators_and_camel_case() {
        assert_eq!(split_key_words("token_value"), vec!["token", "value"]);
        assert_eq!(split_key_words("auth-header"), vec!["auth", "header"]);
        assert_eq!(split_key_words("apiKey"), vec!["api", "key"]);
        assert_eq!(split_key_words("APIKey"), vec!["api", "key"]);
        assert_eq!(
            split_key_words("my_token_here"),
            vec!["my", "token", "here"]
        );
        assert_eq!(
            split_key_words("openai_max_tokens"),
            vec!["openai", "max", "tokens"]
        );
    }

    #[test]
    fn compound_credential_key_names_are_sensitive() {
        for key in [
            "token_value",
            "token_id",
            "my_token_here",
            "proxy_key",
            "my_key",
            "key_value",
            "key_id",
            "auth_header",
            "authentication",
            "tokenValue",
            "proxyKey",
            "authHeader",
            "keyValue",
        ] {
            assert!(
                is_sensitive_secret_key(key),
                "compound credential key '{key}' must be scrubbed"
            );
        }
    }

    #[test]
    fn fullwidth_lookalike_credential_key_names_are_sensitive() {
        for key in [
            "\u{FF21}\u{FF30}\u{FF29}\u{FF3F}\u{FF2B}\u{FF25}\u{FF39}",
            "\u{FF54}\u{FF4F}\u{FF4B}\u{FF45}\u{FF4E}\u{FF3F}\u{FF56}\u{FF41}\u{FF4C}\u{FF55}\u{FF45}",
        ] {
            assert!(
                is_sensitive_secret_key(key),
                "full-width credential key must be scrubbed"
            );
        }
    }

    #[test]
    fn legitimate_token_parameters_are_not_sensitive() {
        for key in [
            "max_tokens",
            "openai_max_tokens",
            "budget_tokens",
            "token_budget",
            "max_context",
            "max_context_tokens",
            "openai_max_context",
            "max_response_tokens",
            "max_completion_tokens",
            "max_output_tokens",
            "prompt_tokens",
            "completion_tokens",
            "context_tokens",
            "custom_token_budget",
            "token_limit",
            "token_count",
            "author",
            "keywords",
            "tokenizer",
            "temperature",
            "top_p",
            "stop_sequences",
            "prompt_order",
        ] {
            assert!(
                !is_sensitive_secret_key(key),
                "legitimate parameter key '{key}' must be preserved"
            );
        }
    }

    #[test]
    fn allowlist_cannot_shadow_credential_stems() {
        for key in [
            "token_budget_api_key",
            "my_token_budget_secret",
            "token_limit_password",
            "token_count_authorization",
            "token_budget_access_token",
            "token_limit_bearer",
            "token_budget_key",
            "max_tokens_auth",
            "author_token",
        ] {
            assert!(
                is_sensitive_secret_key(key),
                "credential-bearing key '{key}' must never bypass scrubbing"
            );
        }
    }
}
