//! Mandatory 4-step live CAS capability probe for remote sync backends.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5.1–§5.2 and `docs/plans/v0.3-execution-plan.md` TASK 6:
//! 1. `PUT (If-None-Match: *)` -> verify returned ETag is non-empty and strong (not `W/`).
//!    If the server rejects conditional headers (`FormatUnsupported`, e.g., OSS 400), confirm
//!    basic connectivity via an unconditional write and explicitly downgrade.
//! 2. Repeat `PUT (If-None-Match: *)` -> must fail with `SyncConflict` (412/409).
//! 3. `PUT (If-Match: "dusk-stale-etag")` -> must fail with `SyncConflict` (412/409) so servers
//!    that silently accept and ignore `If-Match` are caught and downgraded.
//! 4. `PUT (If-Match: <current_etag>)` -> must succeed and return a strong ETag.
//!
//! Best-effort cleanup deletes the temporary probe object regardless of which step fails without
//! masking the underlying probe outcome.

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::sync::backend::{PutCondition, SyncBackend, SyncConcurrencyMode};

const PROBE_PREFIX: &str = "vault/meta/.cas_probe.";
const STALE_PROBE_ETAG: &str = "\"dusk-stale-etag\"";

/// Result of probing a remote backend's optimistic concurrency guarantees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendCapabilityReport {
    pub supports_strong_etag: bool,
    pub supports_if_none_match: bool,
    pub supports_if_match: bool,
    pub recommended_mode: SyncConcurrencyMode,
    pub detail: String,
}

/// Returns `true` when `etag` is non-empty and not a weak HTTP ETag (`W/` or `w/` prefix).
pub fn is_strong_etag(etag: &str) -> bool {
    let trimmed = etag.trim();
    !trimmed.is_empty() && !trimmed.starts_with("W/") && !trimmed.starts_with("w/")
}

fn validate_device_short(device_short: &str) -> Result<&str, DuskError> {
    let trimmed = device_short.trim();
    if trimmed.is_empty()
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_probe_device",
            format!("invalid device_short '{device_short}' for CAS probe path"),
            false,
        ));
    }
    Ok(trimmed)
}

/// Executes the mandatory 4-step live CAS capability probe against `backend`.
///
/// Always performs best-effort deletion of `vault/meta/.cas_probe.<device_short>` after probing,
/// never letting cleanup errors mask the actual probe result or error.
pub async fn probe_backend_capabilities(
    backend: &dyn SyncBackend,
    device_short: &str,
) -> Result<BackendCapabilityReport, DuskError> {
    let safe_device = validate_device_short(device_short)?;
    let probe_path = format!("{PROBE_PREFIX}{safe_device}");

    // Best-effort cleanup of any leftover probe artifact from an interrupted run.
    let _ = backend.delete(&probe_path, None).await;

    let result = run_probe_steps(backend, &probe_path).await;

    // Guaranteed best-effort cleanup on both success and failure paths.
    let _ = backend.delete(&probe_path, None).await;

    result
}

async fn classify_write_auth_error(
    backend: &dyn SyncBackend,
    err: DuskError,
) -> Result<BackendCapabilityReport, DuskError> {
    if err.message_key == "error.sync.read_only" {
        return Ok(BackendCapabilityReport {
            supports_strong_etag: false,
            supports_if_none_match: false,
            supports_if_match: false,
            recommended_mode: SyncConcurrencyMode::SingleWriterReadOnly,
            detail: format!("backend is read-only: {}", err.detail),
        });
    }
    if err.code == DuskErrorCode::AuthFailed && backend.list("vault/meta").await.is_ok() {
        return Ok(BackendCapabilityReport {
            supports_strong_etag: false,
            supports_if_none_match: false,
            supports_if_match: false,
            recommended_mode: SyncConcurrencyMode::SingleWriterReadOnly,
            detail: format!("backend allows listing but denies writes: {}", err.detail),
        });
    }
    Err(err)
}

async fn run_probe_steps(
    backend: &dyn SyncBackend,
    probe_path: &str,
) -> Result<BackendCapabilityReport, DuskError> {
    let mut notes: Vec<String> = Vec::new();

    // Step 1: Initial create with `If-None-Match: *`.
    let meta1 = match backend
        .put(
            probe_path,
            b"dusk-cas-probe-v1".to_vec(),
            PutCondition::IfNoneMatchAny,
        )
        .await
    {
        Ok(meta) => meta,
        Err(err) if err.code == DuskErrorCode::FormatUnsupported => {
            // Conditional headers rejected (e.g., OSS HTTP 400). Probe basic write capability.
            match backend
                .put(
                    probe_path,
                    b"dusk-cas-probe-v1".to_vec(),
                    PutCondition::Unconditional,
                )
                .await
            {
                Ok(uncond_meta) => {
                    let strong = uncond_meta.etag.as_deref().is_some_and(is_strong_etag);
                    return Ok(BackendCapabilityReport {
                        supports_strong_etag: strong,
                        supports_if_none_match: false,
                        supports_if_match: false,
                        recommended_mode: SyncConcurrencyMode::ImmutableManifestLog,
                        detail: format!(
                            "backend rejected conditional PutObject ({}); downgraded to immutable manifest log",
                            err.detail
                        ),
                    });
                }
                Err(put_err) => return classify_write_auth_error(backend, put_err).await,
            }
        }
        Err(err) if err.code == DuskErrorCode::AuthFailed => {
            return classify_write_auth_error(backend, err).await;
        }
        Err(err) => return Err(err),
    };

    let mut current_etag = meta1.etag.as_deref().unwrap_or("").trim().to_string();
    let supports_strong_etag = is_strong_etag(&current_etag);
    if !supports_strong_etag {
        notes.push(format!(
            "Step 1 returned missing or weak ETag '{current_etag}'"
        ));
    }

    // Step 2: Duplicate create with `If-None-Match: *` MUST fail with SyncConflict (412/409).
    let supports_if_none_match = match backend
        .put(
            probe_path,
            b"dusk-cas-probe-v2".to_vec(),
            PutCondition::IfNoneMatchAny,
        )
        .await
    {
        Err(err) if err.code == DuskErrorCode::SyncConflict => true,
        Ok(meta2) => {
            if let Some(new_etag) = meta2.etag.as_deref() {
                current_etag = new_etag.trim().to_string();
            }
            notes.push("Step 2 allowed duplicate create despite If-None-Match: *".to_string());
            false
        }
        Err(err) if err.code == DuskErrorCode::FormatUnsupported => {
            notes.push(format!("Step 2 rejected If-None-Match: * ({})", err.detail));
            false
        }
        Err(err) => return Err(err),
    };

    // Step 3: Update with deliberately stale `If-Match` MUST fail with SyncConflict (412/409).
    let stale_rejected = match backend
        .put(
            probe_path,
            b"dusk-cas-probe-v3".to_vec(),
            PutCondition::IfMatch(STALE_PROBE_ETAG.to_string()),
        )
        .await
    {
        Err(err) if err.code == DuskErrorCode::SyncConflict => true,
        Ok(meta3) => {
            if let Some(new_etag) = meta3.etag.as_deref() {
                current_etag = new_etag.trim().to_string();
            }
            notes.push("Step 3 allowed overwrite despite stale If-Match precondition".to_string());
            false
        }
        Err(err) if err.code == DuskErrorCode::FormatUnsupported => {
            notes.push(format!("Step 3 rejected If-Match header ({})", err.detail));
            false
        }
        Err(err) => return Err(err),
    };

    // Step 4: Update with matching strong ETag MUST succeed and return a new strong ETag.
    let supports_if_match = if supports_strong_etag && stale_rejected {
        let prev_etag = current_etag.clone();
        match backend
            .put(
                probe_path,
                b"dusk-cas-probe-v4".to_vec(),
                PutCondition::IfMatch(current_etag),
            )
            .await
        {
            Ok(meta4) => {
                let ok = meta4
                    .etag
                    .as_deref()
                    .is_some_and(|e| is_strong_etag(e) && e.trim() != prev_etag);
                if !ok {
                    notes.push(
                        "Step 4 succeeded but returned missing, weak, or unchanged ETag"
                            .to_string(),
                    );
                }
                ok
            }
            Err(err) if err.code == DuskErrorCode::FormatUnsupported => {
                notes.push(format!("Step 4 rejected If-Match header ({})", err.detail));
                false
            }
            Err(err) if err.code == DuskErrorCode::SyncConflict => {
                notes.push("Step 4 rejected valid matching ETag".to_string());
                false
            }
            Err(err) => return Err(err),
        }
    } else {
        false
    };

    let recommended_mode = if supports_strong_etag && supports_if_none_match && supports_if_match {
        SyncConcurrencyMode::NativeCas
    } else {
        SyncConcurrencyMode::ImmutableManifestLog
    };

    let detail = if notes.is_empty() {
        "all 4 CAS probe checks passed; native CAS enabled".to_string()
    } else {
        notes.join("; ")
    };

    Ok(BackendCapabilityReport {
        supports_strong_etag,
        supports_if_none_match,
        supports_if_match,
        recommended_mode,
        detail,
    })
}
