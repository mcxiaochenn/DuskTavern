//! FFI APIs for local storage breakdown, cache cleanup, index vacuuming, and orphan blob GC.

use crate::api::lifecycle::global_state;
use crate::api::types::{CacheKindDto, GcReportDto, StorageReportDto};
use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::storage_report::{
    clear_cache as storage_clear_cache, gc_orphan_blobs as storage_gc_orphan_blobs,
    get_storage_report as storage_get_report, vacuum_index as storage_vacuum_index,
};

async fn run_blocking_storage<T, F>(f: F) -> Result<T, DuskError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DuskError> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.storage.task_join_failed",
            format!("storage worker task failed: {err}"),
            false,
        )
    })?
}

pub async fn get_storage_report() -> Result<StorageReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_storage(move || storage_get_report(&runtime.storage).map(Into::into)).await
}

pub async fn clear_storage_cache(kind: CacheKindDto) -> Result<u64, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_storage(move || storage_clear_cache(runtime.storage.local_root(), kind.into()))
        .await
}

pub async fn vacuum_local_index() -> Result<u64, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_storage(move || storage_vacuum_index(&runtime.storage)).await
}

pub async fn gc_orphan_blobs(dry_run: bool) -> Result<GcReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_storage(move || storage_gc_orphan_blobs(&runtime.storage, dry_run).map(Into::into))
        .await
}
