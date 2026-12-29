//! FFI APIs for dual-channel, dual-route auto-update checking and SHA-256 verified downloads.

use tokio::sync::mpsc;

use crate::api::lifecycle::global_state;
use crate::api::types::{
    UpdateAssetDto, UpdateCheckRequestDto, UpdateCheckResultDto, UpdateDownloadProgressDto,
};
use crate::domain::DuskError;
use crate::frb_generated::StreamSink;
use crate::update::{check_update as core_check_update, download_update as core_download_update};

pub async fn check_for_update(
    req: UpdateCheckRequestDto,
) -> Result<UpdateCheckResultDto, DuskError> {
    core_check_update(&req.into()).await.map(Into::into)
}

pub async fn stream_download_update(
    asset: UpdateAssetDto,
    allowed_mirror_base: Option<String>,
    sink: StreamSink<UpdateDownloadProgressDto>,
) -> Result<(), DuskError> {
    let state = global_state();
    let runtime = match state.runtime() {
        Ok(rt) => rt,
        Err(err) => {
            let _ = sink.add(UpdateDownloadProgressDto {
                received_bytes: 0,
                total_bytes: 0,
                done: true,
                file_path: None,
                error: Some(err),
            });
            return Ok(());
        }
    };
    let (_job_id, cancel, _guard) = match state.register_job() {
        Ok(job) => job,
        Err(err) => {
            let _ = sink.add(UpdateDownloadProgressDto {
                received_bytes: 0,
                total_bytes: 0,
                done: true,
                file_path: None,
                error: Some(err),
            });
            return Ok(());
        }
    };
    let (tx, mut rx) = mpsc::channel(32);

    let local_root = runtime.storage.local_root().to_path_buf();
    let app_version = runtime.app_version.clone();
    let asset_core = asset.into();
    let cancel_for_task = cancel.clone();
    let handle = tokio::spawn(async move {
        core_download_update(
            &local_root,
            &asset_core,
            &app_version,
            cancel_for_task,
            Some(tx),
            true,
            allowed_mirror_base.as_deref(),
        )
        .await
    });

    let mut last_received = 0u64;
    let mut last_total = 0u64;
    let mut sink_disconnected = false;
    while let Some(ev) = rx.recv().await {
        last_received = ev.received_bytes;
        last_total = ev.total_bytes;
        if sink.add(ev.into()).is_err() {
            sink_disconnected = true;
            cancel.cancel();
            break;
        }
    }

    match handle.await {
        Ok(Ok(final_path)) => {
            if !sink_disconnected {
                let final_size = std::fs::metadata(&final_path)
                    .map(|m| m.len())
                    .unwrap_or(last_received);
                let _ = sink.add(UpdateDownloadProgressDto {
                    received_bytes: final_size,
                    total_bytes: final_size.max(last_total),
                    done: true,
                    file_path: Some(final_path),
                    error: None,
                });
            }
        }
        Ok(Err(err)) => {
            if !sink_disconnected {
                let _ = sink.add(UpdateDownloadProgressDto {
                    received_bytes: last_received,
                    total_bytes: last_total,
                    done: true,
                    file_path: None,
                    error: Some(err),
                });
            }
        }
        Err(join_err) => {
            if !sink_disconnected {
                let _ = sink.add(UpdateDownloadProgressDto {
                    received_bytes: last_received,
                    total_bytes: last_total,
                    done: true,
                    file_path: None,
                    error: Some(DuskError::new(
                        crate::domain::DuskErrorCode::InternalError,
                        "error.update.task_join_failed",
                        format!("update download task failed unexpectedly: {join_err}"),
                        false,
                    )),
                });
            }
        }
    }
    Ok(())
}

pub async fn download_update_asset(
    asset: UpdateAssetDto,
    allowed_mirror_base: Option<String>,
) -> Result<String, DuskError> {
    let state = global_state();
    let runtime = state.runtime()?;
    let (_job_id, cancel, _guard) = state.register_job()?;
    core_download_update(
        runtime.storage.local_root(),
        &asset.into(),
        &runtime.app_version,
        cancel,
        None,
        true,
        allowed_mirror_base.as_deref(),
    )
    .await
}
