//! FFI APIs for LLM model discovery, API key connectivity verification, and Hitokoto quote fetch.

use crate::api::lifecycle::global_state;
use crate::api::types::{
    HitokotoQuoteDto, ListModelsResultDto, ProviderProbeRequestDto, ProviderVerifyResultDto,
};
use crate::domain::DuskError;
use crate::llm::{
    fetch_hitokoto, list_provider_models as llm_list_models,
    verify_provider_connection as llm_verify_connection, ProviderProbeRequest, SecretApiKey,
};
use crate::storage::{sanitize_endpoint_host, AuditRecordInput};

/// Lists available model IDs from an OpenAI-compatible, Google Gemini, or Anthropic Claude endpoint.
pub async fn list_provider_models(
    mut req: ProviderProbeRequestDto,
) -> Result<ListModelsResultDto, DuskError> {
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let host_label = sanitize_endpoint_host(&req.base_url);
    let probe = ProviderProbeRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: req.model_id,
    };

    let res = llm_list_models(&probe).await;
    if let Ok(runtime) = global_state().runtime() {
        match &res {
            Ok(listed) => {
                runtime.record_audit(AuditRecordInput {
                    category: "provider".to_owned(),
                    action: "list_models".to_owned(),
                    target_id: None,
                    summary: format!(
                        "拉取模型列表（{host_label}），获取 {} 个模型（{}ms）",
                        listed.models.len(),
                        listed.latency_ms
                    ),
                    changed_fields: Vec::new(),
                    outcome: "success".to_owned(),
                    error_code: None,
                });
            }
            Err(err) => {
                runtime.record_audit(AuditRecordInput {
                    category: "provider".to_owned(),
                    action: "list_models".to_owned(),
                    target_id: None,
                    summary: format!("拉取模型列表失败（{host_label}）"),
                    changed_fields: Vec::new(),
                    outcome: "error".to_owned(),
                    error_code: Some(format!("{:?}", err.code)),
                });
            }
        }
    }

    let listed = res?;
    Ok(ListModelsResultDto {
        models: listed.models.into_iter().map(Into::into).collect(),
        latency_ms: listed.latency_ms,
    })
}

/// Verifies an LLM endpoint and API key validity (and model availability when `model_id` is provided).
pub async fn verify_provider_connection(
    mut req: ProviderProbeRequestDto,
) -> Result<ProviderVerifyResultDto, DuskError> {
    let secret_key = SecretApiKey::new(std::mem::take(&mut req.api_key));
    let host_label = sanitize_endpoint_host(&req.base_url);
    let model_label = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let probe = ProviderProbeRequest {
        provider: req.provider.into(),
        base_url: req.base_url,
        api_key: secret_key,
        model_id: req.model_id,
    };

    let res = llm_verify_connection(&probe).await;
    if let Ok(runtime) = global_state().runtime() {
        let target_desc = match &model_label {
            Some(m) => format!("{host_label} · {m}"),
            None => host_label,
        };
        match &res {
            Ok(verified) => {
                runtime.record_audit(AuditRecordInput {
                    category: "provider".to_owned(),
                    action: "verify_connection".to_owned(),
                    target_id: None,
                    summary: format!(
                        "验证模型端点通过（{target_desc}，{}ms）",
                        verified.latency_ms
                    ),
                    changed_fields: Vec::new(),
                    outcome: "success".to_owned(),
                    error_code: None,
                });
            }
            Err(err) => {
                runtime.record_audit(AuditRecordInput {
                    category: "provider".to_owned(),
                    action: "verify_connection".to_owned(),
                    target_id: None,
                    summary: format!("验证模型端点失败（{target_desc}）"),
                    changed_fields: Vec::new(),
                    outcome: "error".to_owned(),
                    error_code: Some(format!("{:?}", err.code)),
                });
            }
        }
    }

    res.map(Into::into)
}

/// Fetches a fresh quote from the public Hitokoto (一言) API for the About screen.
pub async fn fetch_hitokoto_quote() -> Result<HitokotoQuoteDto, DuskError> {
    fetch_hitokoto().await.map(Into::into)
}

/// Fetches a GitHub user's avatar PNG/JPEG with 7-day caching under `local/cache/avatars/`.
pub async fn fetch_github_avatar(login: String, size: u32) -> Result<Vec<u8>, DuskError> {
    let runtime = global_state().runtime()?;
    crate::llm::fetch_github_avatar(runtime.storage.local_root(), &login, size).await
}
