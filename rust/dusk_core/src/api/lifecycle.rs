//! Core lifecycle, cooperative cancellation, and heartbeat stream APIs.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;
use tracing::info;
use uuid::Uuid;

use crate::api::types::{CoreHeartbeat, CoreInitConfig, CoreStatus};
use crate::domain::common::{DuskError, DuskErrorCode};
use crate::frb_generated::StreamSink;

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct CoreSession {
    vault_dir: String,
    local_dir: String,
    device_id: String,
    app_version: String,
}

#[flutter_rust_bridge::frb(ignore)]
struct CoreState {
    session: Mutex<Option<CoreSession>>,
    jobs: Mutex<HashMap<String, CancellationToken>>,
}

impl CoreState {
    fn new() -> Self {
        Self {
            session: Mutex::new(None),
            jobs: Mutex::new(HashMap::new()),
        }
    }
}

fn global_state() -> &'static CoreState {
    static STATE: OnceLock<CoreState> = OnceLock::new();
    STATE.get_or_init(CoreState::new)
}

fn lock_error(context: &str) -> DuskError {
    DuskError::new(
        DuskErrorCode::InternalError,
        "error.core.lock_poisoned",
        format!("internal mutex poisoned while accessing {context}"),
        false,
    )
}

fn build_status(session: Option<&CoreSession>, active_jobs: usize) -> CoreStatus {
    let active_jobs = u32::try_from(active_jobs).unwrap_or(u32::MAX);
    match session {
        Some(sess) => CoreStatus {
            initialized: true,
            core_version: env!("CARGO_PKG_VERSION").to_string(),
            device_id: sess.device_id.clone(),
            active_jobs,
        },
        None => CoreStatus {
            initialized: false,
            core_version: env!("CARGO_PKG_VERSION").to_string(),
            device_id: String::new(),
            active_jobs,
        },
    }
}

fn current_timestamp_ms() -> i64 {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

struct JobGuard<'a> {
    state: &'a CoreState,
    job_id: String,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.state.jobs.lock() {
            jobs.remove(&self.job_id);
        }
    }
}

fn init_core_in(state: &CoreState, config: CoreInitConfig) -> Result<CoreStatus, DuskError> {
    if config.vault_dir.trim().is_empty() || config.local_dir.trim().is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.core.invalid_config",
            "vault_dir and local_dir must not be empty",
            false,
        ));
    }

    let mut session_guard = state.session.lock().map_err(|_| lock_error("session"))?;
    let active_jobs = state.jobs.lock().map_err(|_| lock_error("jobs"))?.len();

    if let Some(existing) = session_guard.as_ref() {
        return Ok(build_status(Some(existing), active_jobs));
    }

    let device_id = if config.device_id.trim().is_empty() {
        Uuid::new_v4().to_string()
    } else {
        config.device_id.trim().to_string()
    };

    let session = CoreSession {
        vault_dir: config.vault_dir.trim().to_string(),
        local_dir: config.local_dir.trim().to_string(),
        device_id,
        app_version: config.app_version.trim().to_string(),
    };

    info!(
        core_version = env!("CARGO_PKG_VERSION"),
        device_id = %session.device_id,
        "dusk_core initialized"
    );

    let status = build_status(Some(&session), active_jobs);
    *session_guard = Some(session);
    Ok(status)
}

fn get_core_status_in(state: &CoreState) -> Result<CoreStatus, DuskError> {
    let session_guard = state.session.lock().map_err(|_| lock_error("session"))?;
    let active_jobs = state.jobs.lock().map_err(|_| lock_error("jobs"))?.len();
    Ok(build_status(session_guard.as_ref(), active_jobs))
}

fn cancel_job_in(state: &CoreState, job_id: &str) -> Result<bool, DuskError> {
    let normalized = job_id.trim();
    if normalized.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.job.invalid_id",
            "job_id must not be empty",
            false,
        ));
    }

    let token = state
        .jobs
        .lock()
        .map_err(|_| lock_error("jobs"))?
        .remove(normalized);

    match token {
        Some(t) => {
            t.cancel();
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Initializes the Rust core runtime idempotently.
///
/// Repeated calls return the existing [`CoreStatus`] without panicking.
pub async fn init_core(config: CoreInitConfig) -> Result<CoreStatus, DuskError> {
    init_core_in(global_state(), config)
}

/// Returns the current initialization status and active job count.
pub async fn get_core_status() -> Result<CoreStatus, DuskError> {
    get_core_status_in(global_state())
}

/// Streams periodic heartbeat events until `max_ticks` is reached, cancelled,
/// or the Dart stream listener disconnects.
pub async fn heartbeat_stream(
    interval_ms: u64,
    max_ticks: u32,
    sink: StreamSink<CoreHeartbeat>,
) -> Result<(), DuskError> {
    if interval_ms == 0 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.heartbeat.invalid_interval",
            "interval_ms must be greater than 0",
            false,
        ));
    }

    let state = global_state();
    let job_id = Uuid::new_v4().to_string();
    let token = CancellationToken::new();

    {
        let mut jobs = state.jobs.lock().map_err(|_| lock_error("jobs"))?;
        jobs.insert(job_id.clone(), token.clone());
    }

    let _guard = JobGuard {
        state,
        job_id: job_id.clone(),
    };

    let mut ticker = tokio::time::interval(Duration::from_millis(interval_ms));
    let mut seq: u64 = 0;

    loop {
        tokio::select! {
            _ = token.cancelled() => {
                break;
            }
            _ = ticker.tick() => {
                seq += 1;
                let beat = CoreHeartbeat {
                    job_id: job_id.clone(),
                    seq,
                    timestamp_ms: current_timestamp_ms(),
                };
                if sink.add(beat).is_err() {
                    break;
                }
                if max_ticks > 0 && seq >= u64::from(max_ticks) {
                    break;
                }
            }
        }
    }

    Ok(())
}

/// Cooperatively cancels an active background job by `job_id`.
///
/// Returns `Ok(true)` if the job was found and cancelled, or `Ok(false)` if not active.
pub async fn cancel_job(job_id: String) -> Result<bool, DuskError> {
    cancel_job_in(global_state(), &job_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config(device_id: &str) -> CoreInitConfig {
        CoreInitConfig {
            vault_dir: "/tmp/dusk_vault".to_string(),
            local_dir: "/tmp/dusk_local".to_string(),
            device_id: device_id.to_string(),
            app_version: "0.1.0".to_string(),
        }
    }

    #[test]
    fn get_core_status_reports_uninitialized_before_init() {
        let state = CoreState::new();
        let status = get_core_status_in(&state).expect("status query should succeed");
        assert!(!status.initialized);
        assert_eq!(status.core_version, env!("CARGO_PKG_VERSION"));
        assert!(status.device_id.is_empty());
        assert_eq!(status.active_jobs, 0);
    }

    #[test]
    fn init_core_is_idempotent() {
        let state = CoreState::new();
        let first =
            init_core_in(&state, sample_config("device-alpha")).expect("first init should succeed");
        assert!(first.initialized);
        assert_eq!(first.device_id, "device-alpha");

        let second = init_core_in(&state, sample_config("device-beta"))
            .expect("second init must be idempotent");
        assert!(second.initialized);
        assert_eq!(second.device_id, "device-alpha");
    }

    #[test]
    fn init_core_rejects_empty_dirs() {
        let state = CoreState::new();
        let mut cfg = sample_config("device-1");
        cfg.vault_dir = "   ".to_string();

        let err = init_core_in(&state, cfg).expect_err("empty vault_dir must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }

    #[test]
    fn init_core_generates_device_id_when_empty() {
        let state = CoreState::new();
        let status = init_core_in(&state, sample_config("")).expect("init should succeed");
        assert!(status.initialized);
        assert!(!status.device_id.is_empty());
    }

    #[test]
    fn cancel_job_cancels_registered_token_and_is_idempotent() {
        let state = CoreState::new();
        let token = CancellationToken::new();
        {
            let mut jobs = state.jobs.lock().expect("jobs lock should succeed");
            jobs.insert("job-123".to_string(), token.clone());
        }

        let cancelled = cancel_job_in(&state, "job-123").expect("cancel should succeed");
        assert!(cancelled);
        assert!(token.is_cancelled());

        let second = cancel_job_in(&state, "job-123").expect("repeat cancel should succeed");
        assert!(!second);
    }

    #[test]
    fn cancel_job_rejects_empty_id() {
        let state = CoreState::new();
        let err = cancel_job_in(&state, "  ").expect_err("empty job_id must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }
}
