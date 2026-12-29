//! Built-in & user-customizable model catalog for pricing, reasoning dialects, and context limits.
//!
//! Matches models by compiled regex + optional `host_hint` + `priority`, ensuring a single
//! source of truth shared across prompt building, reasoning parameter injection, and usage billing.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::domain::{DuskError, DuskErrorCode, ReasoningDialect};
use crate::storage::vault::atomic_write_json;

/// Embedded built-in catalog compiled into `dusk_core`.
const BUILTIN_CATALOG_JSON: &str = include_str!("model_catalog_builtin.json");

/// Maximum allowed length for a user-supplied regular expression pattern.
pub const MAX_MODEL_REGEX_LEN: usize = 512;

/// Reasoning capability metadata for a model profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModelReasoningSpec {
    #[serde(default)]
    pub supported: bool,
    #[serde(default)]
    pub dialect: ReasoningDialect,
    #[serde(default)]
    pub toggleable: bool,
}

/// Token pricing specification (per 1M tokens) in the vendor's billing currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPricingSpec {
    pub currency: String,
    pub input_per_mtok: f64,
    #[serde(default)]
    pub cached_input_per_mtok: f64,
    pub output_per_mtok: f64,
    #[serde(default)]
    pub effective_date: String,
    #[serde(default)]
    pub source_url: String,
}

/// Single model catalog profile (built-in or user-defined override).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCatalogEntry {
    pub id: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub display_name: String,
    pub model_regex: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_hint: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default)]
    pub context_window: u32,
    #[serde(default)]
    pub max_output: u32,
    #[serde(default)]
    pub reasoning: ModelReasoningSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<ModelPricingSpec>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_builtin: bool,
}

fn default_priority() -> i32 {
    100
}

fn default_true() -> bool {
    true
}

/// User overrides stored at `local/usage/pricing_rules.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UserCatalogOverrides {
    #[serde(default)]
    pub disabled_builtin_ids: Vec<String>,
    #[serde(default)]
    pub custom_rules: Vec<ModelCatalogEntry>,
}

/// Validates a model regex pattern for length and compilation safety.
pub fn validate_model_regex(pattern: &str) -> Result<Regex, DuskError> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.catalog.empty_regex",
            "model regex must not be empty",
            false,
        ));
    }
    if trimmed.len() > MAX_MODEL_REGEX_LEN {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.catalog.regex_too_long",
            format!("model regex exceeds {MAX_MODEL_REGEX_LEN} characters"),
            false,
        ));
    }
    RegexBuilder::new(trimmed)
        .size_limit(256 * 1024)
        .build()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.catalog.invalid_regex",
                format!("invalid model regex '{trimmed}': {err}"),
                false,
            )
        })
}

static BUILTIN_CATALOG_CACHE: OnceLock<Vec<ModelCatalogEntry>> = OnceLock::new();

/// Returns the embedded built-in catalog entries (parsed once and cached).
pub fn builtin_model_catalog() -> Vec<ModelCatalogEntry> {
    BUILTIN_CATALOG_CACHE
        .get_or_init(|| {
            let mut entries: Vec<ModelCatalogEntry> =
                serde_json::from_str(BUILTIN_CATALOG_JSON).unwrap_or_default();
            for entry in &mut entries {
                entry.is_builtin = true;
                entry.enabled = true;
            }
            entries
        })
        .clone()
}

/// Returns the path to `local/usage/pricing_rules.json`.
pub fn pricing_rules_path(local_root: &Path) -> PathBuf {
    local_root.join("usage").join("pricing_rules.json")
}

/// Loads user overrides from `local/usage/pricing_rules.json` (empty default if missing).
pub fn load_user_catalog_overrides(local_root: &Path) -> Result<UserCatalogOverrides, DuskError> {
    let path = pricing_rules_path(local_root);
    let raw = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UserCatalogOverrides::default());
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.catalog.read_failed",
                format!("failed to read pricing_rules.json: {err}"),
                false,
            ));
        }
    };
    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.catalog.corrupted",
            format!("failed to parse pricing_rules.json: {err}"),
            false,
        )
    })
}

/// Atomically persists user catalog overrides.
pub fn save_user_catalog_overrides(
    local_root: &Path,
    overrides: &UserCatalogOverrides,
) -> Result<(), DuskError> {
    let path = pricing_rules_path(local_root);
    atomic_write_json(&path, overrides, "local/usage/pricing_rules.json")
}

/// Returns the merged model catalog (user custom rules + built-in entries with disabled flags applied).
pub fn merged_model_catalog(overrides: &UserCatalogOverrides) -> Vec<ModelCatalogEntry> {
    let mut out = Vec::new();
    let custom_ids: Vec<&str> = overrides
        .custom_rules
        .iter()
        .map(|r| r.id.as_str())
        .collect();

    for rule in &overrides.custom_rules {
        let mut copy = rule.clone();
        copy.is_builtin = false;
        out.push(copy);
    }

    for mut builtin in builtin_model_catalog() {
        if custom_ids.contains(&builtin.id.as_str()) {
            continue;
        }
        if overrides
            .disabled_builtin_ids
            .iter()
            .any(|id| id == &builtin.id)
        {
            builtin.enabled = false;
        }
        out.push(builtin);
    }

    out.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| b.priority.cmp(&a.priority))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Extracts the normalized lowercase host from a URL or raw host string.
pub fn extract_host_lowercase(base_url_or_host: &str) -> String {
    let trimmed = base_url_or_host.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        if let Ok(url) = reqwest::Url::parse(trimmed) {
            if let Some(host) = url.host_str() {
                return host.to_ascii_lowercase();
            }
        }
    } else if let Ok(url) = reqwest::Url::parse(&format!("https://{trimmed}")) {
        if let Some(host) = url.host_str() {
            return host.to_ascii_lowercase();
        }
    }

    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if let Some(rest) = host_port.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return format!("[{}]", &rest[..end]).to_ascii_lowercase();
        }
    }
    host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn entry_matches_host(entry: &ModelCatalogEntry, host: &str) -> bool {
    entry
        .host_hint
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .is_some_and(|hint| {
            let h = hint.to_ascii_lowercase();
            !host.is_empty() && (host == h || host.ends_with(&format!(".{h}")))
        })
}

/// Pre-compiled view of a merged model catalog to avoid recompiling regexes in tight loops.
pub struct CompiledModelCatalog<'a> {
    entries: Vec<(&'a ModelCatalogEntry, Regex)>,
}

impl<'a> CompiledModelCatalog<'a> {
    pub fn compile(catalog: &'a [ModelCatalogEntry]) -> Self {
        let mut entries = Vec::with_capacity(catalog.len());
        for entry in catalog {
            if !entry.enabled {
                continue;
            }
            if let Ok(re) = validate_model_regex(&entry.model_regex) {
                entries.push((entry, re));
            }
        }
        Self { entries }
    }

    pub fn match_profile(
        &self,
        model_id: &str,
        base_url_or_host: &str,
    ) -> Option<&'a ModelCatalogEntry> {
        let model = model_id.trim().to_ascii_lowercase();
        if model.is_empty() {
            return None;
        }
        let host = extract_host_lowercase(base_url_or_host);

        let mut best: Option<(bool, bool, i32, &'a ModelCatalogEntry)> = None;
        for (entry, re) in &self.entries {
            if !re.is_match(&model) {
                continue;
            }
            let host_matched = entry_matches_host(entry, &host);
            let rank = (!entry.is_builtin, host_matched, entry.priority);
            let replace = match best {
                None => true,
                Some((prev_user, prev_host, prev_prio, _)) => {
                    rank > (prev_user, prev_host, prev_prio)
                }
            };
            if replace {
                best = Some((rank.0, rank.1, rank.2, *entry));
            }
        }

        best.map(|(_, _, _, entry)| entry)
    }
}

/// Matches a `model_id` (and optional `base_url`/host) against the merged catalog.
///
/// Order: enabled user rules first, then enabled built-in rules; within each tier explicit
/// `host_hint` match wins first, then `priority` DESC.
pub fn match_model_profile<'a>(
    catalog: &'a [ModelCatalogEntry],
    model_id: &str,
    base_url_or_host: &str,
) -> Option<&'a ModelCatalogEntry> {
    CompiledModelCatalog::compile(catalog).match_profile(model_id, base_url_or_host)
}

/// Upserts a custom pricing/catalog rule in `overrides`.
pub fn upsert_pricing_rule(
    overrides: &mut UserCatalogOverrides,
    mut rule: ModelCatalogEntry,
) -> Result<ModelCatalogEntry, DuskError> {
    let trimmed_id = rule.id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.catalog.empty_id",
            "rule id must not be empty",
            false,
        ));
    }
    let _ = validate_model_regex(&rule.model_regex)?;
    if let Some(ref mut pricing) = rule.pricing {
        let normalized_currency = pricing.currency.trim().to_ascii_uppercase();
        if normalized_currency.is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.catalog.invalid_pricing",
                "pricing currency must not be empty",
                false,
            ));
        }
        pricing.currency = normalized_currency;
        if !pricing.input_per_mtok.is_finite()
            || !pricing.cached_input_per_mtok.is_finite()
            || !pricing.output_per_mtok.is_finite()
            || pricing.input_per_mtok < 0.0
            || pricing.cached_input_per_mtok < 0.0
            || pricing.output_per_mtok < 0.0
        {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.catalog.invalid_pricing",
                "pricing rates must be finite non-negative numbers",
                false,
            ));
        }
    }

    rule.id = trimmed_id.clone();
    rule.is_builtin = false;
    overrides
        .disabled_builtin_ids
        .retain(|id| id != &trimmed_id);
    if let Some(pos) = overrides
        .custom_rules
        .iter()
        .position(|r| r.id == trimmed_id)
    {
        overrides.custom_rules[pos] = rule.clone();
    } else {
        overrides.custom_rules.push(rule.clone());
    }
    Ok(rule)
}

/// Deletes a custom rule or toggles a built-in rule's enabled flag.
pub fn delete_or_disable_rule(overrides: &mut UserCatalogOverrides, id: &str) -> bool {
    let before = overrides.custom_rules.len();
    overrides.custom_rules.retain(|r| r.id != id);
    if overrides.custom_rules.len() != before {
        return true;
    }
    let is_builtin = builtin_model_catalog().iter().any(|b| b.id == id);
    if is_builtin && !overrides.disabled_builtin_ids.iter().any(|d| d == id) {
        overrides.disabled_builtin_ids.push(id.to_owned());
        return true;
    }
    false
}

/// Re-enables a previously disabled built-in rule.
pub fn set_builtin_rule_enabled(overrides: &mut UserCatalogOverrides, id: &str, enabled: bool) {
    overrides.disabled_builtin_ids.retain(|d| d != id);
    if !enabled {
        overrides.disabled_builtin_ids.push(id.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalog_all_regexes_compile() {
        let builtins = builtin_model_catalog();
        assert!(builtins.len() >= 15);
        for entry in &builtins {
            assert!(
                validate_model_regex(&entry.model_regex).is_ok(),
                "invalid builtin regex for {}: {}",
                entry.id,
                entry.model_regex
            );
        }
    }

    #[test]
    fn matching_prefers_user_rules_and_host_hints() {
        let mut overrides = UserCatalogOverrides::default();
        let catalog = merged_model_catalog(&overrides);

        let ds = match_model_profile(&catalog, "deepseek-flash", "https://api.deepseek.com/v1")
            .expect("deepseek-flash should match");
        assert_eq!(ds.id, "deepseek-flash");

        let ds_chat = match_model_profile(&catalog, "deepseek-chat", "https://api.deepseek.com/v1")
            .expect("deepseek-chat should match official legacy rule");
        assert_eq!(ds_chat.id, "deepseek-chat-legacy");

        let ds_reasoner =
            match_model_profile(&catalog, "deepseek-reasoner", "https://api.deepseek.com/v1")
                .expect("deepseek-reasoner should match official legacy rule");
        assert_eq!(ds_reasoner.id, "deepseek-reasoner-legacy");

        let or_ds = match_model_profile(
            &catalog,
            "deepseek/deepseek-chat",
            "https://openrouter.ai/api/v1",
        )
        .expect("openrouter deepseek should match official USD rule rather than siliconflow CNY");
        assert_eq!(or_ds.id, "deepseek-chat-legacy");

        let or_gpt6 = match_model_profile(
            &catalog,
            "openai/gpt-6-astra",
            "https://openrouter.ai/api/v1",
        )
        .expect("provider-prefixed gpt-6-astra should match");
        assert_eq!(or_gpt6.id, "openai-gpt-6-astra");

        let sf = match_model_profile(
            &catalog,
            "deepseek-ai/DeepSeek-V3",
            "https://api.siliconflow.cn/v1",
        )
        .expect("siliconflow deepseek should match");
        assert_eq!(sf.id, "siliconflow-deepseek");

        assert_eq!(
            extract_host_lowercase("api.deepseek.com:443/v1"),
            "api.deepseek.com"
        );
        assert_eq!(extract_host_lowercase("localhost:11434/v1"), "localhost");
        assert_eq!(extract_host_lowercase("secret@bad host/v1"), "bad host");

        upsert_pricing_rule(
            &mut overrides,
            ModelCatalogEntry {
                id: "my-custom-ds".to_owned(),
                vendor: "Custom".to_owned(),
                display_name: "My DeepSeek".to_owned(),
                model_regex: "^deepseek-flash$".to_owned(),
                host_hint: None,
                priority: 1,
                context_window: 65536,
                max_output: 8192,
                reasoning: ModelReasoningSpec::default(),
                pricing: Some(ModelPricingSpec {
                    currency: "CNY".to_owned(),
                    input_per_mtok: 1.0,
                    cached_input_per_mtok: 0.2,
                    output_per_mtok: 2.0,
                    effective_date: "2026-12-28".to_owned(),
                    source_url: String::new(),
                }),
                enabled: true,
                is_builtin: false,
            },
        )
        .expect("upsert succeeds");

        let merged = merged_model_catalog(&overrides);
        let matched = match_model_profile(&merged, "deepseek-flash", "https://api.deepseek.com")
            .expect("user rule should win");
        assert_eq!(matched.id, "my-custom-ds");
    }

    #[test]
    fn invalid_and_overlong_regexes_are_rejected() {
        assert!(validate_model_regex("[unclosed").is_err());
        assert!(validate_model_regex("").is_err());
        assert!(validate_model_regex(&"a".repeat(MAX_MODEL_REGEX_LEN + 1)).is_err());
    }

    #[test]
    fn disabling_builtin_excludes_it_from_matching() {
        let mut overrides = UserCatalogOverrides::default();
        set_builtin_rule_enabled(&mut overrides, "deepseek-flash", false);
        let merged = merged_model_catalog(&overrides);
        let matched = match_model_profile(&merged, "deepseek-flash", "https://api.deepseek.com");
        assert_ne!(matched.map(|m| m.id.as_str()), Some("deepseek-flash"));
        set_builtin_rule_enabled(&mut overrides, "siliconflow-deepseek", false);
        let merged = merged_model_catalog(&overrides);
        assert!(
            match_model_profile(&merged, "deepseek-flash", "https://api.deepseek.com").is_none()
        );
    }
}
