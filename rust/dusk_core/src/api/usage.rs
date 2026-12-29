//! FFI APIs for model catalog, pricing rules, monthly budget, and usage analytics.

use crate::api::lifecycle::global_state;
use crate::api::types::{
    ChatUsageReportDto, ModelCatalogEntryDto, UsageBudgetConfigDto, UsageBudgetStatusDto,
    UsageGroupByDto, UsageSummaryReportDto,
};
use crate::domain::{DuskError, DuskErrorCode};
use crate::engine::model_catalog::{
    delete_or_disable_rule, load_user_catalog_overrides, match_model_profile, merged_model_catalog,
    save_user_catalog_overrides, set_builtin_rule_enabled, upsert_pricing_rule,
    validate_model_regex,
};
use crate::storage::usage_ledger::{
    clear_usage as ledger_clear_usage, export_usage_csv as ledger_export_usage_csv,
    get_chat_usage as ledger_get_chat_usage, load_usage_budget,
    query_usage_summary as ledger_query_summary, save_usage_budget,
};

async fn run_blocking_usage<T, F>(f: F) -> Result<T, DuskError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DuskError> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.usage.task_join_failed",
            format!("usage worker task failed: {err}"),
            false,
        )
    })?
}

pub async fn list_model_catalog() -> Result<Vec<ModelCatalogEntryDto>, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let overrides = load_user_catalog_overrides(&local_root)?;
        Ok(merged_model_catalog(&overrides)
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

pub async fn match_model_profile_api(
    model_id: String,
    base_url: String,
) -> Result<Option<ModelCatalogEntryDto>, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let overrides = load_user_catalog_overrides(&local_root)?;
        let catalog = merged_model_catalog(&overrides);
        Ok(match_model_profile(&catalog, &model_id, &base_url)
            .cloned()
            .map(Into::into))
    })
    .await
}

pub async fn upsert_model_pricing_rule(
    dto: ModelCatalogEntryDto,
) -> Result<ModelCatalogEntryDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let mut overrides = load_user_catalog_overrides(&local_root)?;
        let saved = upsert_pricing_rule(&mut overrides, dto.into())?;
        save_user_catalog_overrides(&local_root, &overrides)?;
        Ok(saved.into())
    })
    .await
}

pub async fn delete_model_pricing_rule(id: String) -> Result<bool, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let mut overrides = load_user_catalog_overrides(&local_root)?;
        let changed = delete_or_disable_rule(&mut overrides, &id);
        if changed {
            save_user_catalog_overrides(&local_root, &overrides)?;
        }
        Ok(changed)
    })
    .await
}

pub async fn set_builtin_model_rule_enabled(id: String, enabled: bool) -> Result<(), DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let mut overrides = load_user_catalog_overrides(&local_root)?;
        set_builtin_rule_enabled(&mut overrides, &id, enabled);
        save_user_catalog_overrides(&local_root, &overrides)
    })
    .await
}

pub async fn validate_model_regex_api(pattern: String) -> Result<(), DuskError> {
    let _ = validate_model_regex(&pattern)?;
    Ok(())
}

pub async fn query_usage_summary(
    start_ts: Option<String>,
    end_ts: Option<String>,
    group_by: UsageGroupByDto,
) -> Result<UsageSummaryReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let report = ledger_query_summary(
            &local_root,
            start_ts.as_deref(),
            end_ts.as_deref(),
            group_by.into(),
        )?;
        Ok(report.into())
    })
    .await
}

pub async fn get_chat_usage(
    chat_id: String,
    recent_limit: u32,
) -> Result<ChatUsageReportDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let report = ledger_get_chat_usage(&local_root, &chat_id, recent_limit.min(200) as usize)?;
        Ok(report.into())
    })
    .await
}

pub async fn clear_usage_records(before_ts: Option<String>) -> Result<u64, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || ledger_clear_usage(&local_root, before_ts.as_deref())).await
}

pub async fn export_usage_csv(
    start_ts: Option<String>,
    end_ts: Option<String>,
) -> Result<String, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        ledger_export_usage_csv(&local_root, start_ts.as_deref(), end_ts.as_deref())
    })
    .await
}

pub async fn get_usage_budget() -> Result<UsageBudgetConfigDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || load_usage_budget(&local_root).map(Into::into)).await
}

pub async fn set_usage_budget(
    dto: UsageBudgetConfigDto,
) -> Result<UsageBudgetStatusDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_usage(move || {
        let _ = save_usage_budget(&local_root, &dto.into())?;
        let overrides = load_user_catalog_overrides(&local_root)?;
        let catalog = merged_model_catalog(&overrides);
        let status = crate::storage::usage_ledger::compute_current_month_budget_status(
            &local_root,
            &catalog,
        )?;
        Ok(status.into())
    })
    .await
}
