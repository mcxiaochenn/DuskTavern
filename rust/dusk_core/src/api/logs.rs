//! FFI APIs for the sanitized local audit/change log stored under `local/logs/`.

use crate::api::lifecycle::{global_state, CoreState};
use crate::api::types::{
    AuditLogPageDto, AuditLogPolicyDto, AuditLogPruneResultDto, ClientAuditLogInputDto,
};
use crate::domain::DuskError;
use crate::storage::AuditRecordInput;

/// Returns the current audit log enable switch and retention pruning policy.
pub async fn get_audit_log_policy() -> Result<AuditLogPolicyDto, DuskError> {
    get_audit_log_policy_in(global_state())
}

/// Updates the audit log switch and age/count retention policy, pruning existing logs immediately.
pub async fn update_audit_log_policy(
    policy: AuditLogPolicyDto,
) -> Result<AuditLogPolicyDto, DuskError> {
    update_audit_log_policy_in(global_state(), policy)
}

/// Lists sanitized audit log entries in reverse chronological order with optional category filter.
pub async fn list_audit_logs(
    category: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<AuditLogPageDto, DuskError> {
    list_audit_logs_in(global_state(), category, limit, offset)
}

/// Appends a sanitized client-side change log entry (e.g., appearance or provider profile edits).
///
/// Returns `Ok(false)` when audit logging is disabled.
pub async fn append_client_audit_log(entry: ClientAuditLogInputDto) -> Result<bool, DuskError> {
    append_client_audit_log_in(global_state(), entry)
}

/// Triggers an immediate age/count retention prune pass on `local/logs/audit_log.jsonl`.
pub async fn prune_audit_logs() -> Result<AuditLogPruneResultDto, DuskError> {
    prune_audit_logs_in(global_state())
}

/// Clears all stored audit log entries and returns the count removed.
pub async fn clear_audit_logs() -> Result<u32, DuskError> {
    clear_audit_logs_in(global_state())
}

/// Exports all retained sanitized audit log entries as a JSONL string.
pub async fn export_audit_logs_jsonl() -> Result<String, DuskError> {
    export_audit_logs_jsonl_in(global_state())
}

// ============================================================================
// Internal Implementations (testable with isolated CoreState)
// ============================================================================

pub(crate) fn get_audit_log_policy_in(state: &CoreState) -> Result<AuditLogPolicyDto, DuskError> {
    let runtime = state.runtime()?;
    runtime.audit_log.get_policy().map(Into::into)
}

pub(crate) fn update_audit_log_policy_in(
    state: &CoreState,
    policy: AuditLogPolicyDto,
) -> Result<AuditLogPolicyDto, DuskError> {
    let runtime = state.runtime()?;
    runtime
        .audit_log
        .update_policy(policy.into())
        .map(Into::into)
}

pub(crate) fn list_audit_logs_in(
    state: &CoreState,
    category: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<AuditLogPageDto, DuskError> {
    let runtime = state.runtime()?;
    let page = runtime.audit_log.list_logs(
        category.as_deref(),
        usize::try_from(limit).unwrap_or(100),
        usize::try_from(offset).unwrap_or(0),
    )?;
    Ok(page.into())
}

pub(crate) fn append_client_audit_log_in(
    state: &CoreState,
    entry: ClientAuditLogInputDto,
) -> Result<bool, DuskError> {
    let runtime = state.runtime()?;
    runtime.audit_log.record(AuditRecordInput {
        category: entry.category,
        action: entry.action,
        target_id: entry.target_id,
        summary: entry.summary,
        changed_fields: entry.changed_fields,
        outcome: entry.outcome,
        error_code: entry.error_code,
    })
}

pub(crate) fn prune_audit_logs_in(state: &CoreState) -> Result<AuditLogPruneResultDto, DuskError> {
    let runtime = state.runtime()?;
    runtime.audit_log.prune_now().map(Into::into)
}

pub(crate) fn clear_audit_logs_in(state: &CoreState) -> Result<u32, DuskError> {
    let runtime = state.runtime()?;
    runtime.audit_log.clear_logs()
}

pub(crate) fn export_audit_logs_jsonl_in(state: &CoreState) -> Result<String, DuskError> {
    let runtime = state.runtime()?;
    runtime.audit_log.export_jsonl()
}
