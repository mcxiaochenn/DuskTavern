//! Sanitized local audit/change log persisted exclusively under `local/logs/` (never synced).
//!
//! Security & privacy invariants:
//! - Disabled by default (`enabled = false`); when disabled, writes are O(1) no-ops and
//!   never create or mutate log files.
//! - NEVER accepts or stores conversation message bodies, reasoning traces, prompt contents,
//!   or API keys / credentials.
//! - Every string written to disk passes through [`sanitize_audit_text`], stripping Bearer
//!   tokens, auth headers, URL userinfo, credential query params, and common API key prefixes.
//! - Supports automatic pruning by retention age (`retention_days`) and/or entry count
//!   (`max_entries`, including custom positive integers) with atomic temp-file replacement.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::domain::{new_uuid_v7, rfc3339_ms, DuskError, DuskErrorCode, Timestamp};
use crate::llm::provider::{sanitize_secret_text, SecretApiKey};
use crate::storage::vault::atomic_write_bytes;

const LOGS_SUBDIR: &str = "logs";
const POLICY_FILE_NAME: &str = "config.json";
const LOG_FILE_NAME: &str = "audit_log.jsonl";
const POLICY_SCHEMA_VERSION: u32 = 1;
const ENTRY_SCHEMA_VERSION: u32 = 1;

/// Maximum retention days accepted by policy validation (10 years).
pub const MAX_RETENTION_DAYS: u32 = 3650;

/// Maximum retention entry count accepted by policy validation.
pub const MAX_AUDIT_ENTRIES: u32 = 100_000;

/// Default retention age when the user enables logging (30 days / ~1 month).
pub const DEFAULT_RETENTION_DAYS: u32 = 30;

/// Default retention entry cap when the user enables logging (1000 entries).
pub const DEFAULT_MAX_ENTRIES: u32 = 1000;

const MAX_SUMMARY_CHARS: usize = 240;
const MAX_FIELD_CHARS: usize = 64;
const MAX_CHANGED_FIELDS: usize = 32;
const MS_PER_DAY: i64 = 86_400_000;

/// User-configurable audit log switch and automatic pruning policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogPolicy {
    #[serde(default = "default_policy_schema_version")]
    pub schema_version: u32,
    /// Disabled by default until explicitly enabled by the user.
    #[serde(default)]
    pub enabled: bool,
    /// Optional retention window in days (`None` = no age limit; e.g., 7, 30, 90).
    #[serde(default)]
    pub retention_days: Option<u32>,
    /// Optional maximum retained entry count (`None` = no count limit; e.g., 50, 100, 1000, custom).
    #[serde(default)]
    pub max_entries: Option<u32>,
}

fn default_policy_schema_version() -> u32 {
    POLICY_SCHEMA_VERSION
}

impl Default for AuditLogPolicy {
    fn default() -> Self {
        Self {
            schema_version: POLICY_SCHEMA_VERSION,
            enabled: false,
            retention_days: Some(DEFAULT_RETENTION_DAYS),
            max_entries: Some(DEFAULT_MAX_ENTRIES),
        }
    }
}

/// Single sanitized audit log record persisted as one JSONL line in `local/logs/audit_log.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub schema_version: u32,
    pub id: String,
    pub timestamp: String,
    pub timestamp_ms: i64,
    pub category: String,
    pub action: String,
    pub target_id: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub changed_fields: Vec<String>,
    pub outcome: String,
    pub error_code: Option<String>,
}

/// Input payload passed by Rust core modules or Flutter UI to record a sanitized change event.
#[derive(Debug, Clone)]
pub struct AuditRecordInput {
    pub category: String,
    pub action: String,
    pub target_id: Option<String>,
    pub summary: String,
    pub changed_fields: Vec<String>,
    pub outcome: String,
    pub error_code: Option<String>,
}

/// Paginated audit log query result (newest entries first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLogPage {
    pub entries: Vec<AuditLogEntry>,
    pub total_count: u32,
}

/// Result summary returned after pruning expired or excess audit log entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLogPruneResult {
    pub removed_count: u32,
    pub remaining_count: u32,
}

struct AuditLogInner {
    policy: AuditLogPolicy,
}

/// Thread-safe local audit log store backed by `local/logs/`.
///
/// Uses a dedicated self-contained mutex that is never nested with `StorageEngine` locks.
pub struct AuditLogStore {
    logs_dir: PathBuf,
    inner: Mutex<AuditLogInner>,
}

impl AuditLogStore {
    /// Opens the local audit log store under `<local_dir>/logs/`.
    ///
    /// Does not create `audit_log.jsonl` unless logging is enabled and an event is written.
    /// When an existing log file is present and pruning is configured, automatically runs a
    /// startup prune pass so expired entries never linger across sessions.
    pub fn open(local_dir: &Path) -> Result<Self, DuskError> {
        let logs_dir = local_dir.join(LOGS_SUBDIR);
        let policy_path = logs_dir.join(POLICY_FILE_NAME);
        let policy = if policy_path.is_file() {
            match fs::read_to_string(&policy_path) {
                Ok(raw) => match serde_json::from_str::<AuditLogPolicy>(&raw) {
                    Ok(mut parsed) => {
                        parsed.schema_version = POLICY_SCHEMA_VERSION;
                        normalize_loaded_policy(parsed)
                    }
                    Err(err) => {
                        warn!(error = %err, "corrupted local/logs/config.json; falling back to default disabled policy");
                        AuditLogPolicy::default()
                    }
                },
                Err(err) => {
                    warn!(error = %err, "failed to read local/logs/config.json; falling back to default disabled policy");
                    AuditLogPolicy::default()
                }
            }
        } else {
            AuditLogPolicy::default()
        };

        let store = Self {
            logs_dir,
            inner: Mutex::new(AuditLogInner { policy }),
        };

        if store.log_file_path().is_file() {
            let _ = store.prune_now();
        }

        Ok(store)
    }

    fn policy_file_path(&self) -> PathBuf {
        self.logs_dir.join(POLICY_FILE_NAME)
    }

    fn log_file_path(&self) -> PathBuf {
        self.logs_dir.join(LOG_FILE_NAME)
    }

    /// Returns a snapshot of the current audit log policy.
    pub fn get_policy(&self) -> Result<AuditLogPolicy, DuskError> {
        let guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        Ok(guard.policy.clone())
    }

    /// Updates and atomically persists the audit log policy, immediately applying any
    /// newly configured age/count retention rules to existing log entries.
    pub fn update_policy(&self, mut next: AuditLogPolicy) -> Result<AuditLogPolicy, DuskError> {
        validate_policy(&next)?;
        next.schema_version = POLICY_SCHEMA_VERSION;

        let mut guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        let prev = guard.policy.clone();

        fs::create_dir_all(&self.logs_dir).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.audit_log.create_dir_failed",
                format!("failed to create local/logs directory: {err}"),
                false,
            )
        })?;

        let serialized = serde_json::to_vec_pretty(&next).map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.audit_log.serialize_policy_failed",
                format!("failed to serialize audit log policy: {err}"),
                false,
            )
        })?;
        atomic_write_bytes(&self.policy_file_path(), &serialized, POLICY_FILE_NAME)?;
        guard.policy = next.clone();

        if self.log_file_path().is_file() {
            let now_ms = current_now_ms();
            let _ = prune_log_file_locked(&self.log_file_path(), &guard.policy, now_ms)?;
        }

        // Record the policy change itself if logging is enabled after the update.
        if next.enabled {
            let mut changed = Vec::new();
            if prev.enabled != next.enabled {
                changed.push("enabled".to_owned());
            }
            if prev.retention_days != next.retention_days {
                changed.push("retention_days".to_owned());
            }
            if prev.max_entries != next.max_entries {
                changed.push("max_entries".to_owned());
            }
            if !changed.is_empty() {
                let summary = format!(
                    "更新日志设置（保留天数：{}，保留条数：{}）",
                    next.retention_days
                        .map_or_else(|| "不限".to_owned(), |d| format!("{d}天")),
                    next.max_entries
                        .map_or_else(|| "不限".to_owned(), |n| format!("{n}条")),
                );
                let _ = append_entry_locked(
                    &self.logs_dir,
                    &guard.policy,
                    AuditRecordInput {
                        category: "log_policy".to_owned(),
                        action: "update_policy".to_owned(),
                        target_id: None,
                        summary,
                        changed_fields: changed,
                        outcome: "success".to_owned(),
                        error_code: None,
                    },
                    current_now_ms(),
                );
            }
        }

        Ok(next)
    }

    /// Records a sanitized change event when logging is enabled.
    ///
    /// Returns `Ok(false)` without touching the filesystem when logging is disabled.
    pub fn record(&self, input: AuditRecordInput) -> Result<bool, DuskError> {
        self.record_at(input, current_now_ms())
    }

    /// Records a sanitized change event at an explicit UTC millisecond timestamp (for deterministic tests).
    pub fn record_at(&self, input: AuditRecordInput, now_ms: i64) -> Result<bool, DuskError> {
        let guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        if !guard.policy.enabled {
            return Ok(false);
        }
        append_entry_locked(&self.logs_dir, &guard.policy, input, now_ms)?;
        Ok(true)
    }

    /// Queries audit log entries in reverse chronological order (newest first).
    pub fn list_logs(
        &self,
        category: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<AuditLogPage, DuskError> {
        let _guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        let all = load_entries_locked(&self.log_file_path())?;
        let filter_cat = category
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(str::to_ascii_lowercase);

        let filtered: Vec<AuditLogEntry> = all
            .into_iter()
            .rev()
            .filter(|entry| match &filter_cat {
                Some(cat) => entry.category.eq_ignore_ascii_case(cat),
                None => true,
            })
            .collect();

        let total_count = u32::try_from(filtered.len()).unwrap_or(u32::MAX);
        let safe_limit = limit.clamp(1, 1000);
        let entries = filtered.into_iter().skip(offset).take(safe_limit).collect();

        Ok(AuditLogPage {
            entries,
            total_count,
        })
    }

    /// Runs retention pruning immediately against `local/logs/audit_log.jsonl`.
    pub fn prune_now(&self) -> Result<AuditLogPruneResult, DuskError> {
        self.prune_at(current_now_ms())
    }

    /// Runs retention pruning against a deterministic reference clock (used by tests).
    pub fn prune_at(&self, now_ms: i64) -> Result<AuditLogPruneResult, DuskError> {
        let guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        prune_log_file_locked(&self.log_file_path(), &guard.policy, now_ms)
    }

    /// Clears all persisted audit log entries and returns the number of removed entries.
    pub fn clear_logs(&self) -> Result<u32, DuskError> {
        let _guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        let path = self.log_file_path();
        if !path.is_file() {
            return Ok(0);
        }
        let existing_count = u32::try_from(load_entries_locked(&path)?.len()).unwrap_or(u32::MAX);
        atomic_write_bytes(&path, b"", LOG_FILE_NAME)?;
        Ok(existing_count)
    }

    /// Exports all retained sanitized entries as a JSONL string.
    pub fn export_jsonl(&self) -> Result<String, DuskError> {
        let _guard = self.inner.lock().map_err(|_| audit_lock_error())?;
        let entries = load_entries_locked(&self.log_file_path())?;
        let mut out = String::new();
        for entry in entries {
            let line = serde_json::to_string(&entry).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.audit_log.export_failed",
                    format!("failed to serialize audit log entry: {err}"),
                    false,
                )
            })?;
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }
}

/// Redacts credentials, bearer tokens, auth headers, URL userinfo/query secrets, and common
/// API key patterns from arbitrary audit text, collapses line breaks, and truncates safely.
pub fn sanitize_audit_text(raw: &str, max_chars: usize) -> String {
    let empty_key = SecretApiKey::new("");
    let stage1 = sanitize_secret_text(raw, &empty_key);
    let stage2 = redact_known_key_tokens(&stage1);
    let collapsed: String = stage2
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&trimmed, max_chars)
}

/// Returns only `<scheme>://<host>[:port]` for safe endpoint logging without paths/queries/creds.
pub fn sanitize_endpoint_host(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return "[invalid-url]".to_owned();
    };
    let Some(host) = parsed.host_str() else {
        return "[unknown-host]".to_owned();
    };
    match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    }
}

fn validate_policy(policy: &AuditLogPolicy) -> Result<(), DuskError> {
    if let Some(days) = policy.retention_days {
        if days == 0 || days > MAX_RETENTION_DAYS {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.audit_log.invalid_retention_days",
                format!("retention_days must be between 1 and {MAX_RETENTION_DAYS}"),
                false,
            ));
        }
    }
    if let Some(max_entries) = policy.max_entries {
        if max_entries == 0 || max_entries > MAX_AUDIT_ENTRIES {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.audit_log.invalid_max_entries",
                format!("max_entries must be between 1 and {MAX_AUDIT_ENTRIES}"),
                false,
            ));
        }
    }
    Ok(())
}

fn normalize_loaded_policy(mut policy: AuditLogPolicy) -> AuditLogPolicy {
    if let Some(days) = policy.retention_days {
        if days == 0 || days > MAX_RETENTION_DAYS {
            policy.retention_days = Some(DEFAULT_RETENTION_DAYS);
        }
    }
    if let Some(max_entries) = policy.max_entries {
        if max_entries == 0 || max_entries > MAX_AUDIT_ENTRIES {
            policy.max_entries = Some(DEFAULT_MAX_ENTRIES);
        }
    }
    policy
}

fn append_entry_locked(
    logs_dir: &Path,
    policy: &AuditLogPolicy,
    input: AuditRecordInput,
    now_ms: i64,
) -> Result<(), DuskError> {
    fs::create_dir_all(logs_dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.audit_log.create_dir_failed",
            format!("failed to create local/logs directory: {err}"),
            false,
        )
    })?;

    let ts = Timestamp::from_millisecond(now_ms).unwrap_or_else(|_| Timestamp::now());
    let timestamp = rfc3339_ms::format_rfc3339_ms(rfc3339_ms::truncate_to_millis(ts));

    let category = sanitize_identifier(&input.category, "system");
    let action = sanitize_identifier(&input.action, "change");
    let outcome = match input.outcome.trim().to_ascii_lowercase().as_str() {
        "error" | "failed" | "failure" => "error".to_owned(),
        "cancelled" | "canceled" => "cancelled".to_owned(),
        _ => "success".to_owned(),
    };
    let target_id = input
        .target_id
        .as_deref()
        .map(|s| sanitize_audit_text(s, MAX_FIELD_CHARS))
        .filter(|s| !s.is_empty());
    let summary = sanitize_audit_text(&input.summary, MAX_SUMMARY_CHARS);
    let error_code = input
        .error_code
        .as_deref()
        .map(|s| sanitize_audit_text(s, MAX_FIELD_CHARS))
        .filter(|s| !s.is_empty());
    let changed_fields: Vec<String> = input
        .changed_fields
        .into_iter()
        .take(MAX_CHANGED_FIELDS)
        .map(|f| sanitize_audit_text(&f, MAX_FIELD_CHARS))
        .filter(|f| !f.is_empty())
        .collect();

    let entry = AuditLogEntry {
        schema_version: ENTRY_SCHEMA_VERSION,
        id: new_uuid_v7(),
        timestamp,
        timestamp_ms: now_ms,
        category,
        action,
        target_id,
        summary,
        changed_fields,
        outcome,
        error_code,
    };

    let line = serde_json::to_string(&entry).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.audit_log.serialize_entry_failed",
            format!("failed to serialize audit log entry: {err}"),
            false,
        )
    })?;

    let path = logs_dir.join(LOG_FILE_NAME);
    {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|err| {
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.audit_log.write_failed",
                    format!("failed to open local/logs/audit_log.jsonl: {err}"),
                    false,
                )
            })?;
        writeln!(file, "{line}").map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.audit_log.write_failed",
                format!("failed to append audit log line: {err}"),
                false,
            )
        })?;
    }

    if policy.retention_days.is_some() || policy.max_entries.is_some() {
        let _ = prune_log_file_locked(&path, policy, now_ms)?;
    }

    Ok(())
}

fn load_entries_locked(path: &Path) -> Result<Vec<AuditLogEntry>, DuskError> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.audit_log.read_failed",
            format!("failed to read local/logs/audit_log.jsonl: {err}"),
            false,
        )
    })?;

    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<AuditLogEntry>(trimmed) {
            entries.push(parsed);
        }
    }
    Ok(entries)
}

fn prune_log_file_locked(
    path: &Path,
    policy: &AuditLogPolicy,
    now_ms: i64,
) -> Result<AuditLogPruneResult, DuskError> {
    if !path.is_file() {
        return Ok(AuditLogPruneResult {
            removed_count: 0,
            remaining_count: 0,
        });
    }

    let entries = load_entries_locked(path)?;
    let original_len = entries.len();

    let mut retained: Vec<AuditLogEntry> = if let Some(days) = policy.retention_days {
        let cutoff_ms = now_ms.saturating_sub(i64::from(days).saturating_mul(MS_PER_DAY));
        entries
            .into_iter()
            .filter(|e| e.timestamp_ms >= cutoff_ms)
            .collect()
    } else {
        entries
    };

    if let Some(max_entries) = policy.max_entries {
        let cap = usize::try_from(max_entries).unwrap_or(usize::MAX);
        if retained.len() > cap {
            let drop_count = retained.len() - cap;
            retained.drain(0..drop_count);
        }
    }

    let remaining_len = retained.len();
    let removed_len = original_len.saturating_sub(remaining_len);

    if removed_len > 0 {
        let mut buf = String::new();
        for entry in &retained {
            if let Ok(line) = serde_json::to_string(entry) {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        atomic_write_bytes(path, buf.as_bytes(), LOG_FILE_NAME)?;
    }

    Ok(AuditLogPruneResult {
        removed_count: u32::try_from(removed_len).unwrap_or(u32::MAX),
        remaining_count: u32::try_from(remaining_len).unwrap_or(u32::MAX),
    })
}

fn sanitize_identifier(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .take(32)
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn redact_known_key_tokens(input: &str) -> String {
    const PREFIXES: &[&str] = &[
        "sk-ant-", "sk-proj-", "sk-or-", "sk-", "aiza", "ghp_", "gho_", "xai-", "gsk_", "nvapi-",
    ];
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let mut next_hit: Option<(usize, usize)> = None;
        for prefix in PREFIXES {
            if let Some(rel) = lower[cursor..].find(prefix) {
                let start = cursor + rel;
                let left_ok = start == 0
                    || !matches!(
                        bytes[start - 1],
                        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'
                    );
                if !left_ok {
                    continue;
                }
                let end = start
                    + input[start..]
                        .bytes()
                        .take_while(|&b| {
                            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
                        })
                        .count();
                // Only redact realistic secret lengths (>= prefix + 10 chars) to avoid masking normal words.
                if end.saturating_sub(start) >= prefix.len() + 10 {
                    match next_hit {
                        None => next_hit = Some((start, end)),
                        Some((best_start, _)) if start < best_start => {
                            next_hit = Some((start, end));
                        }
                        _ => {}
                    }
                }
            }
        }

        let Some((hit_start, hit_end)) = next_hit else {
            out.push_str(&input[cursor..]);
            break;
        };
        out.push_str(&input[cursor..hit_start]);
        out.push_str("[REDACTED]");
        cursor = hit_end;
    }

    out
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_owned();
    }
    let truncated: String = input.chars().take(max_chars).collect();
    format!("{truncated}...")
}

fn current_now_ms() -> i64 {
    rfc3339_ms::truncate_to_millis(Timestamp::now()).as_millisecond()
}

fn audit_lock_error() -> DuskError {
    DuskError::new(
        DuskErrorCode::InternalError,
        "error.audit_log.lock_poisoned",
        "internal audit log mutex poisoned",
        false,
    )
}
