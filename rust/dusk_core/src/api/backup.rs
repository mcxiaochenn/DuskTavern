//! FFI APIs for `.dtbak` backup creation, preview, restore, auto-backup policy,
//! and single-chat Markdown / JSONL export.

use tokio::sync::mpsc;

use crate::api::lifecycle::global_state;
use crate::api::types::{
    AutoBackupPolicyDto, BackupCreateResultDto, BackupManifestDto, BackupOptionsDto,
    BackupProgressDto, ChatExportFormatDto, LocalBackupItemDto, RestoreModeDto, RestoreReportDto,
};
use crate::domain::{DuskError, DuskErrorCode};
use crate::frb_generated::StreamSink;
use crate::storage::backup::{
    create_backup as storage_create_backup, delete_local_backups as storage_delete_local_backups,
    export_chat_branch, inspect_backup as storage_inspect_backup,
    list_local_backups as storage_list_local_backups, load_auto_backup_policy,
    restore_backup as storage_restore_backup, run_auto_backup_if_due as storage_run_auto_backup,
    save_auto_backup_policy, BackupCreateOptions,
};

async fn run_blocking_backup<T, F>(f: F) -> Result<T, DuskError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DuskError> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.backup.task_join_failed",
            format!("backup worker task failed: {err}"),
            false,
        )
    })?
}

pub async fn create_backup(opts: BackupOptionsDto) -> Result<BackupCreateResultDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        let res = storage_create_backup(
            &runtime.storage,
            BackupCreateOptions {
                scope: opts.scope.into(),
                character_ids: opts.character_ids,
                app_settings_json: opts.app_settings_json,
                provider_profiles_json: opts.provider_profiles_json,
                dest_dir: opts.dest_dir,
                app_version: runtime.app_version.clone(),
                build: String::new(),
            },
            None,
            None,
        )?;
        Ok(res.into())
    })
    .await
}

pub async fn stream_create_backup(
    opts: BackupOptionsDto,
    sink: StreamSink<BackupProgressDto>,
) -> Result<(), DuskError> {
    let state = global_state();
    let runtime = match state.runtime() {
        Ok(rt) => rt,
        Err(err) => {
            let _ = sink.add(BackupProgressDto {
                stage: "error".to_owned(),
                processed: 0,
                total: 0,
                done: true,
                result_path: None,
                error: Some(err),
            });
            return Ok(());
        }
    };
    let (_job_id, cancel, _guard) = match state.register_job() {
        Ok(job) => job,
        Err(err) => {
            let _ = sink.add(BackupProgressDto {
                stage: "error".to_owned(),
                processed: 0,
                total: 0,
                done: true,
                result_path: None,
                error: Some(err),
            });
            return Ok(());
        }
    };
    let (tx, mut rx) = mpsc::channel(32);

    let runtime_bg = runtime.clone();
    let app_version = runtime.app_version.clone();
    let cancel_for_task = cancel.clone();
    let handle = tokio::task::spawn_blocking(move || {
        storage_create_backup(
            &runtime_bg.storage,
            BackupCreateOptions {
                scope: opts.scope.into(),
                character_ids: opts.character_ids,
                app_settings_json: opts.app_settings_json,
                provider_profiles_json: opts.provider_profiles_json,
                dest_dir: opts.dest_dir,
                app_version,
                build: String::new(),
            },
            Some(&cancel_for_task),
            Some(&tx),
        )
    });

    let mut last_total = 0u32;
    let mut sink_disconnected = false;
    while let Some(ev) = rx.recv().await {
        last_total = ev.total;
        if sink.add(ev.into()).is_err() {
            sink_disconnected = true;
            cancel.cancel();
            break;
        }
    }

    match handle.await {
        Ok(Ok(res)) => {
            if !sink_disconnected {
                let _ = sink.add(BackupProgressDto {
                    stage: "done".to_owned(),
                    processed: last_total,
                    total: last_total,
                    done: true,
                    result_path: Some(res.path),
                    error: None,
                });
            }
        }
        Ok(Err(err)) => {
            if !sink_disconnected {
                let _ = sink.add(BackupProgressDto {
                    stage: "error".to_owned(),
                    processed: 0,
                    total: last_total,
                    done: true,
                    result_path: None,
                    error: Some(err),
                });
            }
        }
        Err(join_err) => {
            if !sink_disconnected {
                let _ = sink.add(BackupProgressDto {
                    stage: "error".to_owned(),
                    processed: 0,
                    total: last_total,
                    done: true,
                    result_path: None,
                    error: Some(DuskError::new(
                        DuskErrorCode::InternalError,
                        "error.backup.task_join_failed",
                        format!("backup task failed unexpectedly: {join_err}"),
                        false,
                    )),
                });
            }
        }
    }
    Ok(())
}

pub async fn inspect_backup(path: String) -> Result<BackupManifestDto, DuskError> {
    run_blocking_backup(move || storage_inspect_backup(&path).map(Into::into)).await
}

pub async fn restore_backup(
    path: String,
    mode: RestoreModeDto,
) -> Result<RestoreReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        let report =
            storage_restore_backup(&runtime.storage, &path, mode.into(), &runtime.app_version)?;
        runtime.reseed_hlc_from_storage()?;
        Ok(report.into())
    })
    .await
}

pub async fn get_auto_backup_policy() -> Result<AutoBackupPolicyDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        load_auto_backup_policy(runtime.storage.local_root()).map(Into::into)
    })
    .await
}

pub async fn set_auto_backup_policy(
    policy: AutoBackupPolicyDto,
) -> Result<AutoBackupPolicyDto, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        save_auto_backup_policy(runtime.storage.local_root(), &policy.into()).map(Into::into)
    })
    .await
}

pub async fn run_auto_backup_if_due() -> Result<Option<BackupCreateResultDto>, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        storage_run_auto_backup(&runtime.storage, &runtime.app_version)
            .map(|opt| opt.map(Into::into))
    })
    .await
}

pub async fn list_local_backups() -> Result<Vec<LocalBackupItemDto>, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        Ok(storage_list_local_backups(runtime.storage.local_root())
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

pub async fn delete_local_backups(paths: Vec<String>) -> Result<u32, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || {
        Ok(storage_delete_local_backups(
            runtime.storage.local_root(),
            &paths,
        ))
    })
    .await
}

pub async fn export_chat(
    chat_id: String,
    format: ChatExportFormatDto,
) -> Result<String, DuskError> {
    let runtime = global_state().runtime()?;
    run_blocking_backup(move || export_chat_branch(&runtime.storage, &chat_id, format.into())).await
}
