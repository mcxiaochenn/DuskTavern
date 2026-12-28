//! Monthly-sharded local token & cost usage ledger (`local/usage/ledger-YYYY-MM.jsonl`).
//!
//! Strictly metadata-only: never stores prompt text, response content, reasoning text, or API keys.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::{new_uuid_v7, DuskError, DuskErrorCode};
use crate::engine::model_catalog::{
    extract_host_lowercase, load_user_catalog_overrides, match_model_profile, merged_model_catalog,
    ModelCatalogEntry,
};
use crate::storage::vault::atomic_write_json;

pub const USAGE_DIR_NAME: &str = "usage";
pub const BUDGET_FILE_NAME: &str = "budget.json";

/// Grouping dimension for aggregated usage queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageGroupBy {
    #[default]
    Day,
    Model,
    Provider,
    Character,
    Chat,
}

/// Single metadata-only usage entry appended to `local/usage/ledger-YYYY-MM.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageEntry {
    pub v: u32,
    pub id: String,
    pub ts: String,
    pub chat_id: String,
    pub character_id: String,
    pub message_id: String,
    #[serde(default)]
    pub swipe_id: String,
    pub kind: String,
    pub provider: String,
    #[serde(default)]
    pub provider_profile_id: String,
    #[serde(default)]
    pub base_host: String,
    pub model_id: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    #[serde(default)]
    pub cached_prompt_tokens: u32,
    #[serde(default)]
    pub reasoning_tokens: u32,
    #[serde(default)]
    pub estimated: bool,
    pub outcome: String,
    #[serde(default)]
    pub latency_ms: u64,
}

/// Input parameters for recording one generation usage event.
#[derive(Debug, Clone)]
pub struct UsageRecordInput {
    pub chat_id: String,
    pub character_id: String,
    pub message_id: String,
    pub swipe_id: String,
    pub kind: String,
    pub provider: String,
    pub provider_profile_id: String,
    pub base_url: String,
    pub model_id: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub cached_prompt_tokens: u32,
    pub reasoning_tokens: u32,
    pub estimated: bool,
    pub outcome: String,
    pub latency_ms: u64,
}

/// Aggregated token & request totals.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UsageTotals {
    pub request_count: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_prompt_tokens: u64,
    pub reasoning_tokens: u64,
    pub estimated_count: u64,
    pub cost_by_currency: BTreeMap<String, f64>,
}

/// Single bucket in an aggregated usage report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBucket {
    pub key: String,
    pub label: String,
    pub totals: UsageTotals,
}

/// Monthly budget configuration stored at `local/usage/budget.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBudgetConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub monthly_limit: f64,
}

fn default_currency() -> String {
    "USD".to_owned()
}

impl Default for UsageBudgetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            currency: default_currency(),
            monthly_limit: 0.0,
        }
    }
}

/// Monthly budget status returned after recording or querying usage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBudgetStatus {
    pub enabled: bool,
    pub currency: String,
    pub monthly_limit: f64,
    pub spent: f64,
    pub ratio: f64,
    /// `"none"`, `"warn_80"`, or `"exceeded_100"`.
    pub alert_level: String,
}

/// Full usage query result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSummaryReport {
    pub totals: UsageTotals,
    pub buckets: Vec<UsageBucket>,
    pub budget: UsageBudgetStatus,
}

/// Per-chat usage report including recent entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatUsageReport {
    pub chat_id: String,
    pub totals: UsageTotals,
    pub recent_entries: Vec<UsageEntry>,
}

pub fn usage_dir(local_root: &Path) -> PathBuf {
    local_root.join(USAGE_DIR_NAME)
}

pub fn budget_path(local_root: &Path) -> PathBuf {
    usage_dir(local_root).join(BUDGET_FILE_NAME)
}

fn ledger_file_for_month(local_root: &Path, year_month: &str) -> PathBuf {
    usage_dir(local_root).join(format!("ledger-{year_month}.jsonl"))
}

fn month_key_from_ts(ts: &str) -> String {
    if ts.len() >= 7 && ts.as_bytes()[4] == b'-' {
        ts[..7].to_owned()
    } else {
        let now = Timestamp::now().to_string();
        now[..7].to_owned()
    }
}

fn day_key_from_ts(ts: &str) -> String {
    if ts.len() >= 10 {
        ts[..10].to_owned()
    } else {
        ts.to_owned()
    }
}

/// Computes the estimated monetary cost of one usage entry using a matched catalog rule.
pub fn compute_entry_cost(
    entry: &UsageEntry,
    rule: Option<&ModelCatalogEntry>,
) -> Option<(String, f64)> {
    let pricing = rule?.pricing.as_ref()?;
    let cached = entry.cached_prompt_tokens.min(entry.prompt_tokens) as f64;
    let non_cached = (entry
        .prompt_tokens
        .saturating_sub(entry.cached_prompt_tokens)) as f64;
    let output = entry.completion_tokens as f64;

    let cost = (non_cached * pricing.input_per_mtok
        + cached * pricing.cached_input_per_mtok
        + output * pricing.output_per_mtok)
        / 1_000_000.0;
    if cost.is_finite() {
        Some((pricing.currency.clone(), cost))
    } else {
        None
    }
}

fn accumulate_entry(totals: &mut UsageTotals, entry: &UsageEntry, catalog: &[ModelCatalogEntry]) {
    totals.request_count = totals.request_count.saturating_add(1);
    totals.prompt_tokens = totals
        .prompt_tokens
        .saturating_add(u64::from(entry.prompt_tokens));
    totals.completion_tokens = totals
        .completion_tokens
        .saturating_add(u64::from(entry.completion_tokens));
    totals.cached_prompt_tokens = totals
        .cached_prompt_tokens
        .saturating_add(u64::from(entry.cached_prompt_tokens));
    totals.reasoning_tokens = totals
        .reasoning_tokens
        .saturating_add(u64::from(entry.reasoning_tokens));
    if entry.estimated {
        totals.estimated_count = totals.estimated_count.saturating_add(1);
    }

    let matched = match_model_profile(catalog, &entry.model_id, &entry.base_host);
    if let Some((currency, cost)) = compute_entry_cost(entry, matched) {
        *totals.cost_by_currency.entry(currency).or_insert(0.0) += cost;
    }
}

/// Appends one metadata-only usage entry to the current month's shard.
pub fn record_usage(local_root: &Path, input: UsageRecordInput) -> Result<UsageEntry, DuskError> {
    let dir = usage_dir(local_root);
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.usage.dir_create_failed",
            format!("failed to create local/usage/: {err}"),
            false,
        )
    })?;

    let now_str = crate::domain::rfc3339_ms::format_rfc3339_ms(Timestamp::now());
    let month = month_key_from_ts(&now_str);
    let entry = UsageEntry {
        v: 1,
        id: new_uuid_v7(),
        ts: now_str,
        chat_id: input.chat_id,
        character_id: input.character_id,
        message_id: input.message_id,
        swipe_id: input.swipe_id,
        kind: input.kind,
        provider: input.provider,
        provider_profile_id: input.provider_profile_id,
        base_host: extract_host_lowercase(&input.base_url),
        model_id: input.model_id,
        prompt_tokens: input.prompt_tokens,
        completion_tokens: input.completion_tokens,
        cached_prompt_tokens: input.cached_prompt_tokens,
        reasoning_tokens: input.reasoning_tokens,
        estimated: input.estimated,
        outcome: input.outcome,
        latency_ms: input.latency_ms,
    };

    let line = serde_json::to_string(&entry).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.usage.serialize_failed",
            format!("failed to serialize usage entry: {err}"),
            false,
        )
    })?;

    let path = ledger_file_for_month(local_root, &month);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.usage.write_failed",
                format!("failed to open usage shard: {err}"),
                false,
            )
        })?;
    writeln!(file, "{line}").map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.usage.write_failed",
            format!("failed to append usage entry: {err}"),
            false,
        )
    })?;
    let _ = file.flush();
    Ok(entry)
}

/// Loads all usage entries falling within optional `[start_ts, end_ts]` ISO timestamp bounds.
pub fn load_usage_entries(
    local_root: &Path,
    start_ts: Option<&str>,
    end_ts: Option<&str>,
) -> Result<Vec<UsageEntry>, DuskError> {
    let dir = usage_dir(local_root);
    let read_dir = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.usage.read_failed",
                format!("failed to read local/usage/: {err}"),
                false,
            ));
        }
    };

    let start_month = start_ts.map(month_key_from_ts);
    let end_month = end_ts.map(month_key_from_ts);
    let mut files = Vec::new();
    for item in read_dir.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if let Some(month) = name
            .strip_prefix("ledger-")
            .and_then(|s| s.strip_suffix(".jsonl"))
        {
            if let Some(ref sm) = start_month {
                if month < sm.as_str() {
                    continue;
                }
            }
            if let Some(ref em) = end_month {
                if month > em.as_str() {
                    continue;
                }
            }
            files.push(item.path());
        }
    }
    files.sort();

    let mut entries = Vec::new();
    for file_path in files {
        let Ok(file) = fs::File::open(&file_path) else {
            continue;
        };
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(entry) = serde_json::from_str::<UsageEntry>(trimmed) else {
                continue;
            };
            if let Some(s) = start_ts {
                if entry.ts.as_str() < s {
                    continue;
                }
            }
            if let Some(e) = end_ts {
                if entry.ts.as_str() > e {
                    continue;
                }
            }
            entries.push(entry);
        }
    }

    Ok(entries)
}

pub fn load_usage_budget(local_root: &Path) -> Result<UsageBudgetConfig, DuskError> {
    let path = budget_path(local_root);
    let raw = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UsageBudgetConfig::default());
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.usage.budget_read_failed",
                format!("failed to read budget.json: {err}"),
                false,
            ));
        }
    };
    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.usage.budget_corrupted",
            format!("failed to parse budget.json: {err}"),
            false,
        )
    })
}

pub fn save_usage_budget(
    local_root: &Path,
    config: &UsageBudgetConfig,
) -> Result<UsageBudgetConfig, DuskError> {
    if !config.monthly_limit.is_finite() || config.monthly_limit < 0.0 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.usage.invalid_budget",
            "monthly_limit must be a finite non-negative number",
            false,
        ));
    }
    let path = budget_path(local_root);
    atomic_write_json(&path, config, "local/usage/budget.json")?;
    Ok(config.clone())
}

pub fn compute_current_month_budget_status(
    local_root: &Path,
    catalog: &[ModelCatalogEntry],
) -> Result<UsageBudgetStatus, DuskError> {
    let config = load_usage_budget(local_root)?;
    let now_str = crate::domain::rfc3339_ms::format_rfc3339_ms(Timestamp::now());
    let month = month_key_from_ts(&now_str);
    let month_start = format!("{month}-01T00:00:00.000Z");
    let entries = load_usage_entries(local_root, Some(&month_start), None)?;

    let mut totals = UsageTotals::default();
    for entry in &entries {
        accumulate_entry(&mut totals, entry, catalog);
    }

    let spent = totals
        .cost_by_currency
        .get(&config.currency)
        .copied()
        .unwrap_or(0.0);
    let ratio = if config.enabled && config.monthly_limit > 0.0 {
        spent / config.monthly_limit
    } else {
        0.0
    };
    let alert_level = if !config.enabled || config.monthly_limit <= 0.0 {
        "none"
    } else if ratio >= 1.0 {
        "exceeded_100"
    } else if ratio >= 0.8 {
        "warn_80"
    } else {
        "none"
    };

    Ok(UsageBudgetStatus {
        enabled: config.enabled,
        currency: config.currency,
        monthly_limit: config.monthly_limit,
        spent,
        ratio,
        alert_level: alert_level.to_owned(),
    })
}

/// Queries aggregated usage over `[start_ts, end_ts]` grouped by `group_by`.
pub fn query_usage_summary(
    local_root: &Path,
    start_ts: Option<&str>,
    end_ts: Option<&str>,
    group_by: UsageGroupBy,
) -> Result<UsageSummaryReport, DuskError> {
    let overrides = load_user_catalog_overrides(local_root)?;
    let catalog = merged_model_catalog(&overrides);
    let entries = load_usage_entries(local_root, start_ts, end_ts)?;

    let mut totals = UsageTotals::default();
    let mut map: BTreeMap<String, (String, UsageTotals)> = BTreeMap::new();

    for entry in &entries {
        accumulate_entry(&mut totals, entry, &catalog);
        let (key, label) = match group_by {
            UsageGroupBy::Day => {
                let day = day_key_from_ts(&entry.ts);
                (day.clone(), day)
            }
            UsageGroupBy::Model => (entry.model_id.clone(), entry.model_id.clone()),
            UsageGroupBy::Provider => {
                let key = if !entry.provider_profile_id.is_empty() {
                    entry.provider_profile_id.clone()
                } else if !entry.base_host.is_empty() {
                    entry.base_host.clone()
                } else {
                    entry.provider.clone()
                };
                let label = if !entry.base_host.is_empty() {
                    entry.base_host.clone()
                } else {
                    key.clone()
                };
                (key, label)
            }
            UsageGroupBy::Character => (entry.character_id.clone(), entry.character_id.clone()),
            UsageGroupBy::Chat => (entry.chat_id.clone(), entry.chat_id.clone()),
        };
        let slot = map
            .entry(key)
            .or_insert_with(|| (label, UsageTotals::default()));
        accumulate_entry(&mut slot.1, entry, &catalog);
    }

    let mut buckets: Vec<UsageBucket> = map
        .into_iter()
        .map(|(key, (label, b_totals))| UsageBucket {
            key,
            label,
            totals: b_totals,
        })
        .collect();

    if group_by == UsageGroupBy::Day {
        buckets.sort_by(|a, b| a.key.cmp(&b.key));
    } else {
        buckets.sort_by(|a, b| {
            let ta = a.totals.prompt_tokens + a.totals.completion_tokens;
            let tb = b.totals.prompt_tokens + b.totals.completion_tokens;
            tb.cmp(&ta)
        });
    }

    let budget = compute_current_month_budget_status(local_root, &catalog)?;
    Ok(UsageSummaryReport {
        totals,
        buckets,
        budget,
    })
}

/// Returns usage statistics and the latest `recent_limit` entries for a single chat.
pub fn get_chat_usage(
    local_root: &Path,
    chat_id: &str,
    recent_limit: usize,
) -> Result<ChatUsageReport, DuskError> {
    let overrides = load_user_catalog_overrides(local_root)?;
    let catalog = merged_model_catalog(&overrides);
    let entries = load_usage_entries(local_root, None, None)?;

    let mut totals = UsageTotals::default();
    let mut matched = Vec::new();
    for entry in entries {
        if entry.chat_id != chat_id {
            continue;
        }
        accumulate_entry(&mut totals, &entry, &catalog);
        matched.push(entry);
    }
    matched.reverse();
    matched.truncate(recent_limit);

    Ok(ChatUsageReport {
        chat_id: chat_id.to_owned(),
        totals,
        recent_entries: matched,
    })
}

/// Clears usage entries strictly older than `before_ts` (or all entries when `None`).
pub fn clear_usage(local_root: &Path, before_ts: Option<&str>) -> Result<u64, DuskError> {
    let dir = usage_dir(local_root);
    let read_dir = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.usage.read_failed",
                format!("failed to read local/usage/: {err}"),
                false,
            ));
        }
    };

    let mut removed = 0u64;
    for item in read_dir.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if !name.starts_with("ledger-") || !name.ends_with(".jsonl") {
            continue;
        }
        let path = item.path();
        if before_ts.is_none() {
            if let Ok(content) = fs::read_to_string(&path) {
                removed += content.lines().filter(|l| !l.trim().is_empty()).count() as u64;
            }
            let _ = fs::remove_file(&path);
            continue;
        }

        let cutoff = before_ts.unwrap_or("");
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let mut kept = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let drop_it = serde_json::from_str::<UsageEntry>(trimmed)
                .map(|e| e.ts.as_str() < cutoff)
                .unwrap_or(false);
            if drop_it {
                removed += 1;
            } else {
                kept.push(trimmed.to_owned());
            }
        }
        if kept.is_empty() {
            let _ = fs::remove_file(&path);
        } else {
            let mut body = kept.join("\n");
            body.push('\n');
            let _ = fs::write(&path, body);
        }
    }

    Ok(removed)
}

/// Exports filtered usage records as RFC 4180 CSV text.
pub fn export_usage_csv(
    local_root: &Path,
    start_ts: Option<&str>,
    end_ts: Option<&str>,
) -> Result<String, DuskError> {
    let entries = load_usage_entries(local_root, start_ts, end_ts)?;
    let mut csv = String::from(
        "ts,chat_id,character_id,kind,provider,base_host,model_id,prompt_tokens,cached_prompt_tokens,completion_tokens,reasoning_tokens,estimated,outcome,latency_ms\n",
    );
    for e in entries {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&e.ts),
            csv_escape(&e.chat_id),
            csv_escape(&e.character_id),
            csv_escape(&e.kind),
            csv_escape(&e.provider),
            csv_escape(&e.base_host),
            csv_escape(&e.model_id),
            e.prompt_tokens,
            e.cached_prompt_tokens,
            e.completion_tokens,
            e.reasoning_tokens,
            e.estimated,
            csv_escape(&e.outcome),
            e.latency_ms,
        ));
    }
    Ok(csv)
}

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_query_cost_and_clear_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rec = record_usage(
            dir.path(),
            UsageRecordInput {
                chat_id: "chat-1".to_owned(),
                character_id: "char-1".to_owned(),
                message_id: "msg-1".to_owned(),
                swipe_id: "sw-1".to_owned(),
                kind: "send".to_owned(),
                provider: "open_ai_compatible".to_owned(),
                provider_profile_id: "prof-ds".to_owned(),
                base_url: "https://api.deepseek.com/v1".to_owned(),
                model_id: "deepseek-flash".to_owned(),
                prompt_tokens: 1_000_000,
                completion_tokens: 1_000_000,
                cached_prompt_tokens: 500_000,
                reasoning_tokens: 100_000,
                estimated: false,
                outcome: "success".to_owned(),
                latency_ms: 1200,
            },
        )
        .expect("record succeeds");

        assert_eq!(rec.base_host, "api.deepseek.com");

        let summary = query_usage_summary(dir.path(), None, None, UsageGroupBy::Model)
            .expect("query succeeds");
        assert_eq!(summary.totals.request_count, 1);
        assert_eq!(summary.buckets.len(), 1);
        let usd = summary
            .totals
            .cost_by_currency
            .get("USD")
            .copied()
            .unwrap_or(0.0);
        // 0.5M * 0.15 + 0.5M * 0.003 + 1M * 0.60 = 0.075 + 0.0015 + 0.60 = 0.6765
        assert!((usd - 0.6765).abs() < 1e-6, "unexpected USD cost: {usd}");

        let csv = export_usage_csv(dir.path(), None, None).expect("csv");
        assert!(csv.contains("deepseek-flash"));

        let removed = clear_usage(dir.path(), None).expect("clear");
        assert_eq!(removed, 1);
        assert_eq!(
            query_usage_summary(dir.path(), None, None, UsageGroupBy::Day)
                .unwrap()
                .totals
                .request_count,
            0
        );
    }
}
