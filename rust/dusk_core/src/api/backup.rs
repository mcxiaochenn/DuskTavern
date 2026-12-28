//! FFI APIs for `.dtbak` backup creation, preview, restore, auto-backup policy,
//! and single-chat Markdown / JSONL export.

use tokio::sync::mpsc;

use crate::api::lifecycle::global_state;
use crate::api::types::{
    AutoBackupPolicyDto, BackupCreateResultDto, BackupManifestDto, BackupOptionsDto,
    BackupProgressDto, ChatExportFormatDto, LocalBackupItemDto, RestoreModeDto, RestoreReportDto,
};
use crate::domain::DuskError;
use crate::frb_generated::StreamSink;
use crate::storage::backup::{
    create_backup as storage_create_backup, delete_local_backups as storage_delete_local_backups,
    export_chat_branch, inspect_backup as storage_inspect_backup,
    list_local_backups as storage_list_local_backups, load_auto_backup_policy,
    restore_backup as storage_restore_backup, run_auto_backup_if_due as storage_run_auto_backup,
    save_auto_backup_policy, BackupCreateOptions,
};

pub async fn create_backup(opts: BackupOptionsDto) -> Result<BackupCreateResultDto, DuskError> {
    let runtime = global_state().runtime()?;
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
}

pub async fn stream_create_backup(
    opts: BackupOptionsDto,
    sink: StreamSink<BackupProgressDto>,
) -> Result<(), DuskError> {
    let state = global_state();
    let runtime = state.runtime()?;
    let (_job_id, cancel, _guard) = state.register_job()?;
    let (tx, mut rx) = mpsc::channel(32);

    let runtime_bg = runtime.clone();
    let app_version = runtime.app_version.clone();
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
            Some(&cancel),
            Some(&tx),
        )
    });

    while let Some(ev) = rx.recv().await {
        let _ = sink.add(ev.into());
    }

    match handle.await {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            let _ = sink.add(BackupProgressDto {
                stage: "error".to_owned(),
                processed: 0,
                total: 0,
                done: true,
                result_path: None,
                error: Some(err),
            });
        }
        Err(join_err) => {
            let _ = sink.add(BackupProgressDto {
                stage: "error".to_owned(),
                processed: 0,
                total: 0,
                done: true,
                result_path: None,
                error: Some(DuskError::new(
                    crate::domain::DuskErrorCode::InternalError,
                    "error.backup.task_join_failed",
                    format!("backup task failed unexpectedly: {join_err}"),
                    false,
                )),
            });
        }
    }
    Ok(())
}

pub async fn inspect_backup(path: String) -> Result<BackupManifestDto, DuskError> {
    storage_inspect_backup(&path).map(Into::into)
}

pub async fn restore_backup(
    path: String,
    mode: RestoreModeDto,
) -> Result<RestoreReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    storage_restore_backup(&runtime.storage, &path, mode.into(), &runtime.app_version)
        .map(Into::into)
}

pub async fn get_auto_backup_policy() -> Result<AutoBackupPolicyDto, DuskError> {
    let runtime = global_state().runtime()?;
    load_auto_backup_policy(runtime.storage.local_root()).map(Into::into)
}

pub async fn set_auto_backup_policy(
    policy: AutoBackupPolicyDto,
) -> Result<AutoBackupPolicyDto, DuskError> {
    let runtime = global_state().runtime()?;
    save_auto_backup_policy(runtime.storage.local_root(), &policy.into()).map(Into::into)
}

pub async fn run_auto_backup_if_due() -> Result<Option<BackupCreateResultDto>, DuskError> {
    let runtime = global_state().runtime()?;
    storage_run_auto_backup(&runtime.storage, &runtime.app_version).map(|opt| opt.map(Into::into))
}

pub async fn list_local_backups() -> Result<Vec<LocalBackupItemDto>, DuskError> {
    let runtime = global_state().runtime()?;
    Ok(storage_list_local_backups(runtime.storage.local_root())
        .into_iter()
        .map(Into::into)
        .collect())
}

pub async fn delete_local_backups(paths: Vec<String>) -> Result<u32, DuskError> {
    let runtime = global_state().runtime()?;
    Ok(storage_delete_local_backups(
        runtime.storage.local_root(),
        &paths,
    ))
}

pub async fn export_chat(
    chat_id: String,
    format: ChatExportFormatDto,
) -> Result<String, DuskError> {
    let runtime = global_state().runtime()?;
    export_chat_branch(&runtime.storage, &chat_id, format.into())
}
