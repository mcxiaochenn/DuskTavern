//! Core lifecycle, StorageEngine/HLC runtime session, cooperative cancellation,
//! and heartbeat stream APIs.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use uuid::Uuid;

use crate::api::types::{CoreHeartbeat, CoreInitConfig, CoreStatus};
use crate::domain::common::{DuskError, DuskErrorCode};
use crate::domain::{rfc3339_ms, HlcClock, Timestamp, MAX_CLOCK_DRIFT_MS, MAX_HLC_COUNTER};
use crate::frb_generated::StreamSink;
use crate::memory::MemoryRuntime;
use crate::storage::vault::atomic_write_bytes;
use crate::storage::{AuditLogStore, AuditRecordInput, StorageEngine};

const DEVICE_FILE_NAME: &str = "device.json";

#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct CoreRuntime {
    #[allow(dead_code)]
    pub(crate) vault_dir: PathBuf,
    #[allow(dead_code)]
    pub(crate) local_dir: PathBuf,
    pub(crate) device_id: String,
    #[allow(dead_code)]
    pub(crate) app_version: String,
    pub(crate) storage: Arc<StorageEngine>,
    pub(crate) audit_log: AuditLogStore,
    hlc: Arc<Mutex<HlcClock>>,
    pub(crate) memory: Arc<MemoryRuntime>,
    pub(crate) persona_default_lock: Mutex<()>,
}

impl CoreRuntime {
    pub(crate) fn next_hlc_and_now(&self) -> Result<(String, Timestamp), DuskError> {
        let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
        let mut clock = self.hlc.lock().map_err(|_| lock_error("hlc"))?;
        let hlc = clock.tick_local(now.as_millisecond())?;
        Ok((hlc, now))
    }

    /// Re-seeds the in-memory HLC after a backup restore so subsequent local edits stay
    /// strictly newer than any restored entities within the allowed future drift window.
    pub(crate) fn reseed_hlc_from_storage(&self) -> Result<(), DuskError> {
        let Some(max_hlc) = self.storage.max_persisted_hlc()? else {
            return Ok(());
        };
        let now_ms = current_timestamp_ms();
        let max_allowed = now_ms.saturating_add(MAX_CLOCK_DRIFT_MS);
        let exceeds_drift = max_hlc.wall_ms() > max_allowed
            || (max_hlc.wall_ms() == max_allowed && max_hlc.counter() >= MAX_HLC_COUNTER);
        if exceeds_drift {
            warn!(
                persisted_wall_ms = max_hlc.wall_ms(),
                persisted_counter = max_hlc.counter(),
                local_now_ms = now_ms,
                max_drift_ms = MAX_CLOCK_DRIFT_MS,
                "restored HLC exceeds allowed future drift; keeping existing local HLC"
            );
            return Ok(());
        }
        let mut clock = self.hlc.lock().map_err(|_| lock_error("hlc"))?;
        let current_pair = (clock.last_wall_ms(), clock.last_counter());
        let restored_pair = (max_hlc.wall_ms(), max_hlc.counter());
        if restored_pair > current_pair {
            *clock =
                HlcClock::from_state(self.device_id.clone(), max_hlc.wall_ms(), max_hlc.counter())?;
        }
        Ok(())
    }

    /// Best-effort sanitized audit log write that never interrupts the primary operation.
    pub(crate) fn record_audit(&self, input: AuditRecordInput) {
        if let Err(err) = self.audit_log.record(input) {
            warn!(error = %err, "failed to append sanitized audit log entry");
        }
    }
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct CoreState {
    session: Mutex<Option<Arc<CoreRuntime>>>,
    jobs: Mutex<HashMap<String, CancellationToken>>,
}

impl CoreState {
    pub(crate) fn new() -> Self {
        Self {
            session: Mutex::new(None),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn runtime(&self) -> Result<Arc<CoreRuntime>, DuskError> {
        let guard = self.session.lock().map_err(|_| lock_error("session"))?;
        guard.as_ref().cloned().ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.core.not_initialized",
                "dusk_core must be initialized via init_core before calling business APIs",
                false,
            )
        })
    }

    pub(crate) fn register_job(
        &self,
    ) -> Result<(String, CancellationToken, JobGuard<'_>), DuskError> {
        let job_id = Uuid::new_v4().to_string();
        let token = CancellationToken::new();
        {
            let mut jobs = self.jobs.lock().map_err(|_| lock_error("jobs"))?;
            jobs.insert(job_id.clone(), token.clone());
        }
        let guard = JobGuard {
            state: self,
            job_id: job_id.clone(),
        };
        Ok((job_id, token, guard))
    }
}

pub(crate) fn global_state() -> &'static CoreState {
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

fn build_status(session: Option<&Arc<CoreRuntime>>, active_jobs: usize) -> CoreStatus {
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

fn ensure_writable_dir(dir_path: &Path, label: &str) -> Result<(), DuskError> {
    if dir_path.exists() && !dir_path.is_dir() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.core.invalid_directory",
            format!("{label} path exists and is not a directory"),
            false,
        ));
    }

    fs::create_dir_all(dir_path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.core.create_dir_failed",
            format!("failed to create {label} directory: {err}"),
            false,
        )
    })?;

    if !dir_path.is_dir() {
        return Err(DuskError::new(
            DuskErrorCode::IoFailure,
            "error.core.invalid_directory",
            format!("{label} is not a directory after creation"),
            false,
        ));
    }

    let probe_path = dir_path.join(format!(".dusk_write_probe.{}", Uuid::new_v4()));
    let mut probe = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.core.dir_not_writable",
                format!("{label} directory is not writable: {err}"),
                false,
            )
        })?;

    let write_res = probe.write_all(b"ok").and_then(|()| probe.sync_all());
    drop(probe);
    let _ = fs::remove_file(&probe_path);

    write_res.map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.core.dir_not_writable",
            format!("failed to verify writability of {label} directory: {err}"),
            false,
        )
    })
}

fn parse_device_id_json(raw: &str) -> Result<String, DuskError> {
    let parsed: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.core.device_file_corrupted",
            format!("local/device.json is not valid JSON: {err}"),
            false,
        )
    })?;
    let candidate = parsed
        .get("device_id")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.core.device_file_corrupted",
                "local/device.json is missing string device_id field",
                false,
            )
        })?
        .trim();
    Uuid::parse_str(candidate).map_err(|_| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.core.device_file_corrupted",
            "local/device.json contains an invalid UUID device_id",
            false,
        )
    })?;
    Ok(candidate.to_string())
}

fn resolve_or_persist_device_id(local_dir: &Path, requested: &str) -> Result<String, DuskError> {
    let trimmed = requested.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_string());
    }

    let device_file = local_dir.join(DEVICE_FILE_NAME);
    if device_file.exists() {
        let raw = fs::read_to_string(&device_file).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.core.read_device_failed",
                format!("failed to read local/device.json: {err}"),
                false,
            )
        })?;
        return parse_device_id_json(&raw);
    }

    let generated = Uuid::new_v4().to_string();
    let payload = format!("{{\n  \"schema_version\": 1,\n  \"device_id\": \"{generated}\"\n}}\n");
    atomic_write_bytes(&device_file, payload.as_bytes(), DEVICE_FILE_NAME)?;
    Ok(generated)
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct JobGuard<'a> {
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

pub(crate) fn init_core_in(
    state: &CoreState,
    config: CoreInitConfig,
) -> Result<CoreStatus, DuskError> {
    let vault_dir = config.vault_dir.trim();
    let local_dir = config.local_dir.trim();
    if vault_dir.is_empty() || local_dir.is_empty() {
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

    let vault_path = PathBuf::from(vault_dir);
    let local_path = PathBuf::from(local_dir);
    ensure_writable_dir(&vault_path, "vault_dir")?;
    ensure_writable_dir(&local_path, "local_dir")?;

    let device_id = resolve_or_persist_device_id(&local_path, &config.device_id)?;
    let storage = Arc::new(StorageEngine::open(vault_path.clone(), local_path.clone())?);
    let audit_log = AuditLogStore::open(&local_path)?;
    let now_ms = current_timestamp_ms();
    let hlc = match storage.max_persisted_hlc()? {
        Some(max_hlc) => {
            let max_allowed = now_ms.saturating_add(MAX_CLOCK_DRIFT_MS);
            let exceeds_drift = max_hlc.wall_ms() > max_allowed
                || (max_hlc.wall_ms() == max_allowed && max_hlc.counter() >= MAX_HLC_COUNTER);
            if exceeds_drift {
                warn!(
                    persisted_wall_ms = max_hlc.wall_ms(),
                    persisted_counter = max_hlc.counter(),
                    local_now_ms = now_ms,
                    max_drift_ms = MAX_CLOCK_DRIFT_MS,
                    "persisted HLC exceeds allowed future clock drift; starting fresh local HLC"
                );
                HlcClock::try_new(device_id.clone())?
            } else {
                HlcClock::from_state(device_id.clone(), max_hlc.wall_ms(), max_hlc.counter())?
            }
        }
        None => HlcClock::try_new(device_id.clone())?,
    };
    let hlc_arc = Arc::new(Mutex::new(hlc));
    let memory = Arc::new(MemoryRuntime::new(
        Arc::clone(&storage),
        Arc::clone(&hlc_arc),
        local_path.clone(),
    ));

    let runtime = Arc::new(CoreRuntime {
        vault_dir: vault_path,
        local_dir: local_path,
        device_id,
        app_version: config.app_version.trim().to_string(),
        storage,
        audit_log,
        hlc: hlc_arc,
        memory,
        persona_default_lock: Mutex::new(()),
    });

    info!(
        core_version = env!("CARGO_PKG_VERSION"),
        device_id = %runtime.device_id,
        "dusk_core initialized with StorageEngine"
    );

    let status = build_status(Some(&runtime), active_jobs);
    *session_guard = Some(runtime);
    Ok(status)
}

fn get_core_status_in(state: &CoreState) -> Result<CoreStatus, DuskError> {
    let session_guard = state.session.lock().map_err(|_| lock_error("session"))?;
    let active_jobs = state.jobs.lock().map_err(|_| lock_error("jobs"))?.len();
    Ok(build_status(session_guard.as_ref(), active_jobs))
}

pub(crate) fn cancel_job_in(state: &CoreState, job_id: &str) -> Result<bool, DuskError> {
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

async fn run_heartbeat_loop<F>(
    state: &CoreState,
    interval_ms: u64,
    max_ticks: u32,
    mut emit: F,
) -> Result<(), DuskError>
where
    F: FnMut(CoreHeartbeat) -> bool,
{
    if interval_ms == 0 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.heartbeat.invalid_interval",
            "interval_ms must be greater than 0",
            false,
        ));
    }

    let (job_id, token, _guard) = state.register_job()?;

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
                if !emit(beat) {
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

/// Initializes the Rust core runtime idempotently.
///
/// Creates and verifies writable `vault_dir` / `local_dir` directories, loads
/// or atomically persists a stable UUIDv4 `device_id` at `local/device.json`
/// when `config.device_id` is empty, opens [`StorageEngine`] (automatically
/// rebuilding `local/index.db` when missing or corrupted), and returns the
/// existing [`CoreStatus`] on subsequent calls without panicking.
pub async fn init_core(config: CoreInitConfig) -> Result<CoreStatus, DuskError> {
    init_core_in(global_state(), config)
}

/// Returns the current initialization status and active job count.
pub async fn get_core_status() -> Result<CoreStatus, DuskError> {
    get_core_status_in(global_state())
}

/// Streams periodic heartbeat events until cancelled or the stream listener disconnects.
///
/// - `max_ticks == 0` emits indefinitely until cancelled via [`cancel_job`] or disconnect.
/// - `max_ticks > 0` stops cleanly after emitting `max_ticks` heartbeats.
/// - Because FRB v2.11.1 `StreamSink` wrappers discard the outer task `Future` via
///   `unawaited(...)`, Dart callers should use `watchHeartbeat(...)` so invalid
///   inputs (`intervalMs <= 0`) surface on the returned `Stream` error channel.
pub async fn heartbeat_stream(
    interval_ms: u64,
    max_ticks: u32,
    sink: StreamSink<CoreHeartbeat>,
) -> Result<(), DuskError> {
    run_heartbeat_loop(global_state(), interval_ms, max_ticks, |beat| {
        sink.add(beat).is_ok()
    })
    .await
}

/// Cooperatively cancels an active background job by `job_id`.
///
/// Returns `Ok(true)` if the job was found and cancelled, or `Ok(false)` if not active.
pub async fn cancel_job(job_id: String) -> Result<bool, DuskError> {
    cancel_job_in(global_state(), &job_id)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;

    struct TempDirGuard {
        root: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let root = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).expect("create temp test root");
            Self { root }
        }

        fn config(&self, device_id: &str) -> CoreInitConfig {
            CoreInitConfig {
                vault_dir: self.root.join("vault").to_string_lossy().to_string(),
                local_dir: self.root.join("local").to_string_lossy().to_string(),
                device_id: device_id.to_string(),
                app_version: "0.1.0".to_string(),
            }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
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
        let tmp = TempDirGuard::new("dusk-init-idem");
        let state = CoreState::new();
        let first =
            init_core_in(&state, tmp.config("device-alpha")).expect("first init should succeed");
        assert!(first.initialized);
        assert_eq!(first.device_id, "device-alpha");

        let second = init_core_in(&state, tmp.config("device-beta"))
            .expect("second init must be idempotent");
        assert!(second.initialized);
        assert_eq!(second.device_id, "device-alpha");
    }

    #[test]
    fn init_core_creates_dirs_storage_and_persists_stable_device_id() {
        let tmp = TempDirGuard::new("dusk-init-persist");
        let state_first = CoreState::new();
        let first = init_core_in(&state_first, tmp.config("")).expect("first init should succeed");
        assert!(first.initialized);
        assert!(Uuid::parse_str(&first.device_id).is_ok());
        assert!(tmp.root.join("vault").is_dir());
        assert!(tmp
            .root
            .join("vault")
            .join("meta")
            .join("vault.json")
            .is_file());
        assert!(tmp.root.join("local").is_dir());
        assert!(tmp.root.join("local").join(DEVICE_FILE_NAME).is_file());
        assert!(tmp.root.join("local").join("index.db").is_file());

        // Corrupt index.db and simulate restart: StorageEngine::open self-heals automatically.
        fs::write(tmp.root.join("local").join("index.db"), b"not-sqlite").expect("corrupt index");
        let state_second = CoreState::new();
        let second =
            init_core_in(&state_second, tmp.config("")).expect("restart init should self-heal");
        assert_eq!(second.device_id, first.device_id);
        assert!(state_second.runtime().is_ok());
    }

    #[test]
    fn init_core_seeds_hlc_from_persisted_entities_across_restart() {
        use crate::domain::{Character, CharacterData, EntityMeta, Hlc};

        let tmp = TempDirGuard::new("dusk-init-hlc-seed");
        let state_first = CoreState::new();
        let status = init_core_in(&state_first, tmp.config("")).expect("first init");
        let rt_first = state_first.runtime().expect("runtime");

        // Persist a soft-deleted tombstone whose HLC wall_ms is 10 seconds ahead of current wall
        // clock and at `MAX_HLC_COUNTER` (9999) to verify both backward drift resilience and carry.
        let now_ms = current_timestamp_ms();
        let future_wall_ms = now_ms + 10_000;
        let mut seeded_clock = HlcClock::from_state(
            status.device_id.clone(),
            future_wall_ms,
            MAX_HLC_COUNTER - 1,
        )
        .expect("clock");
        let persisted_hlc_str = seeded_clock
            .tick_local(future_wall_ms)
            .expect("future hlc tick at counter 9999");
        let persisted_hlc = Hlc::parse(&persisted_hlc_str).expect("parse persisted hlc");
        assert_eq!(persisted_hlc.counter(), MAX_HLC_COUNTER);

        let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
        let mut ch = Character {
            meta: EntityMeta::new(
                Uuid::now_v7().to_string(),
                persisted_hlc_str.clone(),
                now,
                String::new(),
            ),
            data: CharacterData {
                name: "Clock Test".to_owned(),
                ..CharacterData::default()
            },
        };
        ch.meta.deleted = true;
        ch.meta.deleted_at = Some(now);
        ch.refresh_content_hash().expect("hash");
        rt_first.storage.save_character(&ch).expect("save char");
        drop(rt_first);
        drop(state_first);

        // Restart into a fresh CoreState: HLC must seed from the tombstone and carry past 9999.
        let state_second = CoreState::new();
        init_core_in(&state_second, tmp.config("")).expect("restart init");
        let rt_second = state_second.runtime().expect("second runtime");
        let (next_hlc_str, _) = rt_second.next_hlc_and_now().expect("next hlc");
        let next_hlc = Hlc::parse(&next_hlc_str).expect("parse next hlc");
        assert!(
            next_hlc > persisted_hlc,
            "restarted HLC ({next_hlc_str}) must exceed persisted HLC ({persisted_hlc_str})"
        );
        assert_eq!(next_hlc.wall_ms(), future_wall_ms + 1);
        assert_eq!(next_hlc.counter(), 0);
    }

    #[test]
    fn init_core_falls_back_when_persisted_hlc_exceeds_drift_limit() {
        use crate::domain::{Character, CharacterData, EntityMeta, Hlc};

        let tmp = TempDirGuard::new("dusk-init-hlc-excessive-drift");
        let state_first = CoreState::new();
        let status = init_core_in(&state_first, tmp.config("")).expect("first init");
        let rt_first = state_first.runtime().expect("runtime");

        // Persist an entity with an anomalous HLC 5 minutes in the future at MAX_HLC_COUNTER.
        let now_ms = current_timestamp_ms();
        let far_future_ms = now_ms + MAX_CLOCK_DRIFT_MS + 300_000;
        let mut far_clock =
            HlcClock::from_state(status.device_id.clone(), far_future_ms, MAX_HLC_COUNTER - 1)
                .expect("far clock");
        let far_hlc_str = far_clock
            .tick_local(far_future_ms)
            .expect("far future tick");
        let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
        let mut ch = Character {
            meta: EntityMeta::new(Uuid::now_v7().to_string(), far_hlc_str, now, String::new()),
            data: CharacterData {
                name: "Far Future".to_owned(),
                ..CharacterData::default()
            },
        };
        ch.refresh_content_hash().expect("hash");
        rt_first.storage.save_character(&ch).expect("save char");
        drop(rt_first);
        drop(state_first);

        // Restart must not deadlock on `clock_overflow` or inherit the anomalous far-future wall_ms.
        let state_second = CoreState::new();
        init_core_in(&state_second, tmp.config("")).expect("restart init");
        let rt_second = state_second.runtime().expect("second runtime");
        let (next_hlc_str, _) = rt_second
            .next_hlc_and_now()
            .expect("local tick must succeed after fallback");
        let next_hlc = Hlc::parse(&next_hlc_str).expect("parse next hlc");
        assert!(
            next_hlc.wall_ms() < far_future_ms,
            "excessive drift HLC must fall back to local wall clock"
        );
    }

    #[test]
    fn init_core_rejects_empty_dirs() {
        let tmp = TempDirGuard::new("dusk-init-empty");
        let state = CoreState::new();
        let mut cfg = tmp.config("device-1");
        cfg.vault_dir = "   ".to_string();

        let err = init_core_in(&state, cfg).expect_err("empty vault_dir must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }

    #[test]
    fn init_core_rejects_file_path_as_directory() {
        let tmp = TempDirGuard::new("dusk-init-file");
        let file_path = tmp.root.join("not_a_dir");
        fs::write(&file_path, b"x").expect("create regular file");

        let state = CoreState::new();
        let cfg = CoreInitConfig {
            vault_dir: file_path.to_string_lossy().to_string(),
            local_dir: tmp.root.join("local").to_string_lossy().to_string(),
            device_id: "device-1".to_string(),
            app_version: "0.1.0".to_string(),
        };

        let err = init_core_in(&state, cfg).expect_err("file path must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }

    #[test]
    fn init_core_reports_corrupted_device_json_without_overwriting() {
        let tmp = TempDirGuard::new("dusk-init-corrupt");
        let local_dir = tmp.root.join("local");
        fs::create_dir_all(&local_dir).expect("create local dir");
        let device_file = local_dir.join(DEVICE_FILE_NAME);
        fs::write(&device_file, b"{corrupted").expect("write corrupted device.json");

        let state = CoreState::new();
        let err =
            init_core_in(&state, tmp.config("")).expect_err("corrupted device.json must fail");
        assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
        assert_eq!(
            fs::read_to_string(&device_file).expect("read back file"),
            "{corrupted"
        );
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

    #[tokio::test]
    async fn heartbeat_loop_rejects_zero_interval() {
        let state = CoreState::new();
        let err = run_heartbeat_loop(&state, 0, 1, |_| true)
            .await
            .expect_err("interval_ms == 0 must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
        assert_eq!(get_core_status_in(&state).expect("status").active_jobs, 0);
    }

    #[tokio::test]
    async fn heartbeat_loop_emits_max_ticks_and_cleans_job() {
        let state = CoreState::new();
        let mut seqs = Vec::new();
        run_heartbeat_loop(&state, 5, 3, |beat| {
            seqs.push(beat.seq);
            true
        })
        .await
        .expect("heartbeat loop should complete");

        assert_eq!(seqs, vec![1, 2, 3]);
        assert_eq!(get_core_status_in(&state).expect("status").active_jobs, 0);
    }

    #[tokio::test]
    async fn heartbeat_loop_stops_on_sink_disconnect_and_cleans_job() {
        let state = CoreState::new();
        let mut count = 0u32;
        run_heartbeat_loop(&state, 5, 0, |_| {
            count += 1;
            false
        })
        .await
        .expect("disconnect should stop cleanly");

        assert_eq!(count, 1);
        assert_eq!(get_core_status_in(&state).expect("status").active_jobs, 0);
    }

    #[tokio::test]
    async fn heartbeat_loop_stops_on_cancel_job_and_cleans_job() {
        let state = Arc::new(CoreState::new());
        let state_bg = Arc::clone(&state);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(1);

        let handle = tokio::spawn(async move {
            run_heartbeat_loop(&state_bg, 20, 0, |beat| {
                let _ = tx.try_send(beat.job_id);
                true
            })
            .await
        });

        let job_id = rx.recv().await.expect("receive active job_id");
        assert_eq!(get_core_status_in(&state).expect("status").active_jobs, 1);
        assert!(cancel_job_in(&state, &job_id).expect("cancel active job"));

        handle
            .await
            .expect("join heartbeat task")
            .expect("cancelled heartbeat returns Ok");
        assert_eq!(get_core_status_in(&state).expect("status").active_jobs, 0);
    }
}
