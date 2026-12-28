//! FFI APIs for local storage breakdown, cache cleanup, index vacuuming, and orphan blob GC.

use crate::api::lifecycle::global_state;
use crate::api::types::{CacheKindDto, GcReportDto, StorageReportDto};
use crate::domain::DuskError;
use crate::storage::storage_report::{
    clear_cache as storage_clear_cache, gc_orphan_blobs as storage_gc_orphan_blobs,
    get_storage_report as storage_get_report, vacuum_index as storage_vacuum_index,
};

pub async fn get_storage_report() -> Result<StorageReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    storage_get_report(&runtime.storage).map(Into::into)
}

pub async fn clear_storage_cache(kind: CacheKindDto) -> Result<u64, DuskError> {
    let runtime = global_state().runtime()?;
    storage_clear_cache(runtime.storage.local_root(), kind.into())
}

pub async fn vacuum_local_index() -> Result<u64, DuskError> {
    let runtime = global_state().runtime()?;
    storage_vacuum_index(&runtime.storage)
}

pub async fn gc_orphan_blobs(dry_run: bool) -> Result<GcReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    storage_gc_orphan_blobs(&runtime.storage, dry_run).map(Into::into)
}
