//! FFI APIs for dual-channel auto-update checking and SHA-256 verified downloads.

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
    sink: StreamSink<UpdateDownloadProgressDto>,
) -> Result<(), DuskError> {
    let state = global_state();
    let runtime = state.runtime()?;
    let (_job_id, cancel, _guard) = state.register_job()?;
    let (tx, mut rx) = mpsc::channel(32);

    let local_root = runtime.storage.local_root().to_path_buf();
    let app_version = runtime.app_version.clone();
    let asset_core = asset.into();
    let handle = tokio::spawn(async move {
        core_download_update(
            &local_root,
            &asset_core,
            &app_version,
            cancel,
            Some(tx),
            true,
        )
        .await
    });

    while let Some(ev) = rx.recv().await {
        let _ = sink.add(ev.into());
    }

    match handle.await {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            let _ = sink.add(UpdateDownloadProgressDto {
                received_bytes: 0,
                total_bytes: 0,
                done: true,
                file_path: None,
                error: Some(err),
            });
        }
        Err(join_err) => {
            let _ = sink.add(UpdateDownloadProgressDto {
                received_bytes: 0,
                total_bytes: 0,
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
    Ok(())
}

pub async fn download_update_asset(asset: UpdateAssetDto) -> Result<String, DuskError> {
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
    )
    .await
}
