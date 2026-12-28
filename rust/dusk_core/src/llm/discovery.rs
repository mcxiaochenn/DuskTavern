//! LLM provider discovery (model listing) and API key / connectivity verification.
//!
//! Covers OpenAI-compatible (`/v1/models`, `/v1/chat/completions`), Google Gemini
//! (`/v1beta/models`, `:generateContent`), and Anthropic Claude (`/v1/models`, `/v1/messages`)
//! while strictly upholding `AGENTS.md` §3:
//! - Uses `reqwest` with `rustls-tls-webpki-roots` and `redirect(Policy::none())`.
//! - Never embeds API keys in URL queries or persists them to disk/logs.
//! - Redacts every error detail via [`sanitize_secret_text`].

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use zeroize::Zeroize;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::llm::claude::{normalize_claude_messages_url, DEFAULT_ANTHROPIC_VERSION};
use crate::llm::openai::normalize_openai_chat_completions_url;
use crate::llm::provider::{
    map_http_status_error, map_reqwest_error, sanitize_secret_text, LlmProviderKind, SecretApiKey,
};
use crate::llm::{
    build_http_client, build_secret_header_value, map_inline_error_value, parse_base_http_url,
};

/// Connect timeout for lightweight discovery / verification probes.
pub const DEFAULT_PROBE_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Total request/body timeout for discovery / verification probes.
pub const DEFAULT_PROBE_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Upper bound on JSON body read from `/models` or verify endpoints (4 MiB).
const MAX_PROBE_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum pagination hops when fetching model listings.
const MAX_MODEL_LIST_PAGES: usize = 5;

/// Tunable configuration for discovery/verify HTTP probes.
#[derive(Debug, Clone)]
pub struct DiscoveryClientConfig {
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub anthropic_version: String,
    pub no_proxy: bool,
}

impl Default for DiscoveryClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_PROBE_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_PROBE_REQUEST_TIMEOUT,
            anthropic_version: DEFAULT_ANTHROPIC_VERSION.to_owned(),
            no_proxy: false,
        }
    }
}

/// Request parameters for model listing and API key verification.
#[derive(Clone)]
pub struct ProviderProbeRequest {
    pub provider: LlmProviderKind,
    pub base_url: String,
    pub api_key: SecretApiKey,
    pub model_id: Option<String>,
}

impl fmt::Debug for ProviderProbeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderProbeRequest")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .finish()
    }
}

/// Single model entry discovered from an upstream provider endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderModelInfo {
    pub id: String,
    pub display_name: Option<String>,
    pub owned_by: Option<String>,
}

/// Result of listing available models from an upstream provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListModelsResult {
    pub models: Vec<ProviderModelInfo>,
    pub latency_ms: u32,
}

/// Mode executed during connectivity / API key verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderVerifyMode {
    ChatCompletion,
    ModelsEndpoint,
}

/// Result of verifying an LLM provider endpoint and API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderVerifyResult {
    pub ok: bool,
    pub latency_ms: u32,
    pub check_mode: ProviderVerifyMode,
    pub detected_model_count: Option<u32>,
    pub message: String,
}

/// Lists available models using default client settings.
pub async fn list_provider_models(
    req: &ProviderProbeRequest,
) -> Result<ListModelsResult, DuskError> {
    list_provider_models_with_config(req, &DiscoveryClientConfig::default()).await
}

/// Lists available models using explicit [`DiscoveryClientConfig`] (testable with `no_proxy`).
pub async fn list_provider_models_with_config(
    req: &ProviderProbeRequest,
    config: &DiscoveryClientConfig,
) -> Result<ListModelsResult, DuskError> {
    let client = build_http_client(config.connect_timeout, config.no_proxy)?;
    let started = Instant::now();

    let models = match req.provider {
        LlmProviderKind::OpenAiCompatible => {
            fetch_openai_models(&client, req, config.request_timeout).await?
        }
        LlmProviderKind::Gemini => {
            fetch_gemini_models(&client, req, config.request_timeout).await?
        }
        LlmProviderKind::Claude => fetch_claude_models(&client, req, config).await?,
    };

    let latency_ms = elapsed_ms_u32(started);
    Ok(ListModelsResult { models, latency_ms })
}

/// Verifies endpoint connectivity and API key validity using default client settings.
pub async fn verify_provider_connection(
    req: &ProviderProbeRequest,
) -> Result<ProviderVerifyResult, DuskError> {
    verify_provider_connection_with_config(req, &DiscoveryClientConfig::default()).await
}

/// Verifies endpoint connectivity and API key validity using explicit [`DiscoveryClientConfig`].
///
/// - When `req.model_id` is non-empty, sends a minimal non-streaming completion probe
///   (`max_tokens: 16`) so both API key auth and model availability are genuinely verified
///   (even on relays whose `/models` endpoint skips auth).
/// - When `req.model_id` is omitted/empty, falls back to the provider's `/models` endpoint.
pub async fn verify_provider_connection_with_config(
    req: &ProviderProbeRequest,
    config: &DiscoveryClientConfig,
) -> Result<ProviderVerifyResult, DuskError> {
    let trimmed_model = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let Some(model_id) = trimmed_model else {
        let listed = list_provider_models_with_config(req, config).await?;
        let count = u32::try_from(listed.models.len()).unwrap_or(u32::MAX);
        return Ok(ProviderVerifyResult {
            ok: true,
            latency_ms: listed.latency_ms,
            check_mode: ProviderVerifyMode::ModelsEndpoint,
            detected_model_count: Some(count),
            message: format!("端点连接成功，检测到 {count} 个可用模型"),
        });
    };

    let client = build_http_client(config.connect_timeout, config.no_proxy)?;
    let started = Instant::now();

    match req.provider {
        LlmProviderKind::OpenAiCompatible => {
            verify_openai_completion(&client, req, model_id, config.request_timeout).await?;
        }
        LlmProviderKind::Gemini => {
            verify_gemini_completion(&client, req, model_id, config.request_timeout).await?;
        }
        LlmProviderKind::Claude => {
            verify_claude_completion(&client, req, model_id, config).await?;
        }
    }

    let latency_ms = elapsed_ms_u32(started);
    Ok(ProviderVerifyResult {
        ok: true,
        latency_ms,
        check_mode: ProviderVerifyMode::ChatCompletion,
        detected_model_count: None,
        message: format!("API Key 与模型 {model_id} 验证通过"),
    })
}

// ============================================================================
// URL Normalization
// ============================================================================

/// Normalizes an OpenAI-compatible `base_url` into `/models`.
pub fn normalize_openai_models_url(raw_base_url: &str) -> Result<Url, DuskError> {
    let mut url = parse_base_http_url(raw_base_url)?;
    let clean_path = url.path().trim_end_matches('/');

    let new_path = if clean_path.ends_with("/models") {
        clean_path.to_owned()
    } else if let Some(prefix) = clean_path.strip_suffix("/chat/completions") {
        let base = prefix.trim_end_matches('/');
        if base.is_empty() {
            "/models".to_owned()
        } else {
            format!("{base}/models")
        }
    } else if has_trailing_version_segment(clean_path) {
        format!("{clean_path}/models")
    } else if clean_path.is_empty() {
        "/v1/models".to_owned()
    } else {
        format!("{clean_path}/v1/models")
    };

    url.set_path(&new_path);
    url.set_fragment(None);
    Ok(url)
}

/// Normalizes a Google Gemini `base_url` into `/v1beta/models?pageSize=200`.
pub fn normalize_gemini_models_url(
    raw_base_url: &str,
    page_token: Option<&str>,
) -> Result<Url, DuskError> {
    let mut url = parse_gemini_safe_base_url(raw_base_url)?;
    let clean_path = url.path().trim_end_matches('/');

    let base_models_path = if clean_path.ends_with("/models") {
        clean_path.to_owned()
    } else if let Some(idx) = clean_path.rfind("/models/") {
        format!("{}/models", &clean_path[..idx])
    } else if has_gemini_version_segment(clean_path) {
        format!("{clean_path}/models")
    } else if clean_path.is_empty() {
        "/v1beta/models".to_owned()
    } else {
        format!("{clean_path}/v1beta/models")
    };

    let preserved_pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| {
            !k.eq_ignore_ascii_case("pageSize")
                && !k.eq_ignore_ascii_case("pageToken")
                && !k.eq_ignore_ascii_case("alt")
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    url.set_path(&base_models_path);
    url.set_fragment(None);
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        for (k, v) in preserved_pairs {
            query.append_pair(&k, &v);
        }
        query.append_pair("pageSize", "200");
        if let Some(tok) = page_token.filter(|s| !s.is_empty()) {
            query.append_pair("pageToken", tok);
        }
    }

    Ok(url)
}

/// Normalizes a Google Gemini `base_url` and `model_id` into `/v1beta/models/{model}:generateContent`.
pub fn normalize_gemini_generate_url(raw_base_url: &str, model_id: &str) -> Result<Url, DuskError> {
    let mut url = parse_gemini_safe_base_url(raw_base_url)?;
    let clean_model = sanitize_gemini_model_id(model_id)?;
    let clean_path = url.path().trim_end_matches('/');

    let new_path = if clean_path.ends_with(":generateContent") {
        clean_path.to_owned()
    } else if let Some(prefix) = clean_path.strip_suffix(":streamGenerateContent") {
        format!("{prefix}:generateContent")
    } else if clean_path.ends_with("/models") {
        format!("{clean_path}/{clean_model}:generateContent")
    } else if has_gemini_version_segment(clean_path) {
        format!("{clean_path}/models/{clean_model}:generateContent")
    } else if clean_path.is_empty() {
        format!("/v1beta/models/{clean_model}:generateContent")
    } else {
        format!("{clean_path}/v1beta/models/{clean_model}:generateContent")
    };

    let preserved_pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("alt"))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    url.set_path(&new_path);
    url.set_fragment(None);
    if preserved_pairs.is_empty() {
        url.set_query(None);
    } else {
        let mut query = url.query_pairs_mut();
        query.clear();
        for (k, v) in preserved_pairs {
            query.append_pair(&k, &v);
        }
    }

    Ok(url)
}

/// Normalizes an Anthropic Claude `base_url` into `/v1/models?limit=100`.
pub fn normalize_claude_models_url(
    raw_base_url: &str,
    after_id: Option<&str>,
) -> Result<Url, DuskError> {
    let mut url = parse_base_http_url(raw_base_url)?;
    let clean_path = url.path().trim_end_matches('/');

    let new_path = if clean_path.ends_with("/models") {
        clean_path.to_owned()
    } else if let Some(prefix) = clean_path.strip_suffix("/messages") {
        let base = prefix.trim_end_matches('/');
        if base.is_empty() {
            "/models".to_owned()
        } else {
            format!("{base}/models")
        }
    } else if has_trailing_version_segment(clean_path) {
        format!("{clean_path}/models")
    } else if clean_path.is_empty() {
        "/v1/models".to_owned()
    } else {
        format!("{clean_path}/v1/models")
    };

    let preserved_pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("limit") && !k.eq_ignore_ascii_case("after_id"))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    url.set_path(&new_path);
    url.set_fragment(None);
    {
        let mut query = url.query_pairs_mut();
        query.clear();
        for (k, v) in preserved_pairs {
            query.append_pair(&k, &v);
        }
        query.append_pair("limit", "100");
        if let Some(cursor) = after_id.filter(|s| !s.is_empty()) {
            query.append_pair("after_id", cursor);
        }
    }

    Ok(url)
}

fn parse_gemini_safe_base_url(raw_base_url: &str) -> Result<Url, DuskError> {
    let url = parse_base_http_url(raw_base_url)?;
    for (key, _) in url.query_pairs() {
        let lower = key.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "key" | "api_key" | "api-key" | "apikey" | "x-goog-api-key" | "access_token" | "token"
        ) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.llm.invalid_base_url",
                "Gemini API key must be passed via x-goog-api-key header, not URL query parameters",
                false,
            ));
        }
    }
    Ok(url)
}

fn sanitize_gemini_model_id(raw_model_id: &str) -> Result<&str, DuskError> {
    let trimmed = raw_model_id.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed);
    let valid = !stripped.is_empty()
        && !stripped.starts_with('.')
        && !stripped.contains("..")
        && stripped
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));

    if !valid {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_model_id",
            "Gemini model_id contains invalid URL path characters",
            false,
        ));
    }

    Ok(stripped)
}

fn has_trailing_version_segment(clean_path: &str) -> bool {
    let Some(last_seg) = clean_path.rsplit('/').next() else {
        return false;
    };
    let Some(digits) = last_seg
        .strip_prefix('v')
        .or_else(|| last_seg.strip_prefix('V'))
    else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn has_gemini_version_segment(clean_path: &str) -> bool {
    let Some(last_seg) = clean_path.rsplit('/').next() else {
        return false;
    };
    let lower = last_seg.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix('v') else {
        return false;
    };
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return false;
    }
    let suffix = &rest[digits_len..];
    if suffix.is_empty() {
        return true;
    }
    for stage in ["alpha", "beta"] {
        if let Some(stage_num) = suffix.strip_prefix(stage) {
            return stage_num.bytes().all(|b| b.is_ascii_digit());
        }
    }
    false
}

// ============================================================================
// Model Listing Implementations
// ============================================================================

async fn fetch_openai_models(
    client: &Client,
    req: &ProviderProbeRequest,
    timeout: Duration,
) -> Result<Vec<ProviderModelInfo>, DuskError> {
    let endpoint = normalize_openai_models_url(&req.base_url)?;
    let headers = build_openai_json_headers(&req.api_key)?;
    let body =
        send_and_read_json(client.get(endpoint).headers(headers), &req.api_key, timeout).await?;

    let parsed: Value = parse_json_payload(&body, &req.api_key)?;
    check_inline_json_error(&parsed, &req.api_key)?;

    let items = parsed
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| parsed.get("models").and_then(Value::as_array))
        .or_else(|| parsed.as_array())
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.llm.unexpected_models_payload",
                "models endpoint did not return a JSON list of models",
                false,
            )
        })?;

    let mut dedup: BTreeMap<String, ProviderModelInfo> = BTreeMap::new();
    for item in items {
        let Some(raw_id) = item
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| item.get("name").and_then(Value::as_str))
            .or_else(|| item.as_str())
        else {
            continue;
        };
        let id = raw_id.trim();
        if id.is_empty() {
            continue;
        }
        let display_name = item
            .get("display_name")
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != id)
            .map(ToOwned::to_owned);
        let owned_by = item
            .get("owned_by")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        dedup.entry(id.to_owned()).or_insert(ProviderModelInfo {
            id: id.to_owned(),
            display_name,
            owned_by,
        });
    }

    Ok(dedup.into_values().collect())
}

async fn fetch_gemini_models(
    client: &Client,
    req: &ProviderProbeRequest,
    timeout: Duration,
) -> Result<Vec<ProviderModelInfo>, DuskError> {
    let mut next_token: Option<String> = None;
    let mut chat_capable: BTreeMap<String, ProviderModelInfo> = BTreeMap::new();
    let mut all_models: BTreeMap<String, ProviderModelInfo> = BTreeMap::new();

    for _ in 0..MAX_MODEL_LIST_PAGES {
        let endpoint = normalize_gemini_models_url(&req.base_url, next_token.as_deref())?;
        let headers = build_gemini_json_headers(&req.api_key)?;
        let body = send_and_read_json(client.get(endpoint).headers(headers), &req.api_key, timeout)
            .await?;

        let parsed: Value = parse_json_payload(&body, &req.api_key)?;
        check_inline_json_error(&parsed, &req.api_key)?;

        if let Some(items) = parsed.get("models").and_then(Value::as_array) {
            for item in items {
                let Some(raw_name) = item.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let stripped = raw_name
                    .trim()
                    .strip_prefix("models/")
                    .unwrap_or(raw_name.trim());
                if stripped.is_empty() {
                    continue;
                }
                let display_name = item
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != stripped)
                    .map(ToOwned::to_owned);

                let info = ProviderModelInfo {
                    id: stripped.to_owned(),
                    display_name,
                    owned_by: Some("google".to_owned()),
                };

                all_models
                    .entry(info.id.clone())
                    .or_insert_with(|| info.clone());

                let supports_generate = match item
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_array)
                {
                    Some(methods) if !methods.is_empty() => methods
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|m| m == "generateContent" || m == "streamGenerateContent"),
                    _ => true,
                };
                if supports_generate {
                    chat_capable.entry(info.id.clone()).or_insert(info);
                }
            }
        }

        next_token = parsed
            .get("nextPageToken")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        if next_token.is_none() {
            break;
        }
    }

    let chosen = if chat_capable.is_empty() {
        all_models
    } else {
        chat_capable
    };
    Ok(chosen.into_values().collect())
}

async fn fetch_claude_models(
    client: &Client,
    req: &ProviderProbeRequest,
    config: &DiscoveryClientConfig,
) -> Result<Vec<ProviderModelInfo>, DuskError> {
    let mut after_id: Option<String> = None;
    let mut dedup: BTreeMap<String, ProviderModelInfo> = BTreeMap::new();

    for _ in 0..MAX_MODEL_LIST_PAGES {
        let endpoint = normalize_claude_models_url(&req.base_url, after_id.as_deref())?;
        let headers = build_claude_json_headers(&req.api_key, &config.anthropic_version)?;
        let body = send_and_read_json(
            client.get(endpoint).headers(headers),
            &req.api_key,
            config.request_timeout,
        )
        .await?;

        let parsed: Value = parse_json_payload(&body, &req.api_key)?;
        check_inline_json_error(&parsed, &req.api_key)?;

        if let Some(items) = parsed.get("data").and_then(Value::as_array) {
            for item in items {
                let Some(raw_id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let id = raw_id.trim();
                if id.is_empty() {
                    continue;
                }
                let display_name = item
                    .get("display_name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != id)
                    .map(ToOwned::to_owned);
                dedup.entry(id.to_owned()).or_insert(ProviderModelInfo {
                    id: id.to_owned(),
                    display_name,
                    owned_by: Some("anthropic".to_owned()),
                });
            }
        }

        let has_more = parsed
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let last_id = parsed
            .get("last_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        if !has_more || last_id.is_none() || last_id == after_id {
            break;
        }
        after_id = last_id;
    }

    Ok(dedup.into_values().collect())
}

// ============================================================================
// Verification Implementations
// ============================================================================

async fn verify_openai_completion(
    client: &Client,
    req: &ProviderProbeRequest,
    model_id: &str,
    timeout: Duration,
) -> Result<(), DuskError> {
    let endpoint = normalize_openai_chat_completions_url(&req.base_url)?;
    let headers = build_openai_json_headers(&req.api_key)?;
    let payload = json!({
        "model": model_id,
        "messages": [{"role": "user", "content": "ping"}],
        "max_tokens": 16,
        "stream": false
    });

    match send_and_read_json(
        client
            .post(endpoint.clone())
            .headers(headers.clone())
            .json(&payload),
        &req.api_key,
        timeout,
    )
    .await
    {
        Ok(body) => {
            if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                check_inline_json_error(&parsed, &req.api_key)?;
            }
            Ok(())
        }
        Err(err)
            if err.code == DuskErrorCode::ProviderError
                && err
                    .detail
                    .to_ascii_lowercase()
                    .contains("max_completion_tokens") =>
        {
            // Retry once for OpenAI reasoning models that require `max_completion_tokens`.
            let retry_payload = json!({
                "model": model_id,
                "messages": [{"role": "user", "content": "ping"}],
                "max_completion_tokens": 16,
                "stream": false
            });
            let body = send_and_read_json(
                client.post(endpoint).headers(headers).json(&retry_payload),
                &req.api_key,
                timeout,
            )
            .await?;
            if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                check_inline_json_error(&parsed, &req.api_key)?;
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

async fn verify_gemini_completion(
    client: &Client,
    req: &ProviderProbeRequest,
    model_id: &str,
    timeout: Duration,
) -> Result<(), DuskError> {
    let endpoint = normalize_gemini_generate_url(&req.base_url, model_id)?;
    let headers = build_gemini_json_headers(&req.api_key)?;
    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [{"text": "ping"}]
        }],
        "generationConfig": {
            "maxOutputTokens": 16
        }
    });

    let body = send_and_read_json(
        client.post(endpoint).headers(headers).json(&payload),
        &req.api_key,
        timeout,
    )
    .await?;
    if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
        check_inline_json_error(&parsed, &req.api_key)?;
    }
    Ok(())
}

async fn verify_claude_completion(
    client: &Client,
    req: &ProviderProbeRequest,
    model_id: &str,
    config: &DiscoveryClientConfig,
) -> Result<(), DuskError> {
    let endpoint = normalize_claude_messages_url(&req.base_url)?;
    let headers = build_claude_json_headers(&req.api_key, &config.anthropic_version)?;
    let payload = json!({
        "model": model_id,
        "max_tokens": 16,
        "stream": false,
        "messages": [{"role": "user", "content": "ping"}]
    });

    let body = send_and_read_json(
        client.post(endpoint).headers(headers).json(&payload),
        &req.api_key,
        config.request_timeout,
    )
    .await?;
    if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
        check_inline_json_error(&parsed, &req.api_key)?;
    }
    Ok(())
}

// ============================================================================
// HTTP Helpers
// ============================================================================

fn build_openai_json_headers(api_key: &SecretApiKey) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));

    if !api_key.is_empty() {
        let mut bearer = format!("Bearer {}", api_key.expose_secret().trim());
        let header_res = HeaderValue::from_str(&bearer);
        bearer.zeroize();

        let mut auth_val = header_res.map_err(|_| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.llm.invalid_api_key",
                "API key contains invalid HTTP header characters",
                false,
            )
        })?;
        auth_val.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth_val);
    }
    Ok(headers)
}

fn build_gemini_json_headers(api_key: &SecretApiKey) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));

    if !api_key.is_empty() {
        let key_val = build_secret_header_value(api_key.expose_secret())?;
        headers.insert(HeaderName::from_static("x-goog-api-key"), key_val);
    }
    Ok(headers)
}

fn build_claude_json_headers(
    api_key: &SecretApiKey,
    anthropic_version: &str,
) -> Result<HeaderMap, DuskError> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));

    let version_val = HeaderValue::from_str(anthropic_version.trim()).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.llm.invalid_anthropic_version",
            "anthropic_version contains invalid HTTP header characters",
            false,
        )
    })?;
    headers.insert(HeaderName::from_static("anthropic-version"), version_val);

    if !api_key.is_empty() {
        let key_val = build_secret_header_value(api_key.expose_secret())?;
        headers.insert(HeaderName::from_static("x-api-key"), key_val);
    }
    Ok(headers)
}

async fn send_and_read_json(
    req_builder: reqwest::RequestBuilder,
    api_key: &SecretApiKey,
    timeout: Duration,
) -> Result<String, DuskError> {
    let deadline = tokio::time::Instant::now() + timeout;

    let response = tokio::time::timeout_at(deadline, req_builder.send())
        .await
        .map_err(|_| {
            DuskError::new(
                DuskErrorCode::NetworkTimeout,
                "error.llm.timeout",
                "timed out waiting for provider response",
                true,
            )
        })?
        .map_err(|err| map_reqwest_error(&err, api_key))?;

    let status = response.status();
    let mut stream = response.bytes_stream();
    let mut collected = Vec::new();

    loop {
        let next = tokio::time::timeout_at(deadline, stream.next()).await;
        let Some(chunk_res) = (match next {
            Ok(item) => item,
            Err(_) => {
                if !status.is_success() {
                    break;
                }
                return Err(DuskError::new(
                    DuskErrorCode::NetworkTimeout,
                    "error.llm.timeout",
                    "timed out reading provider response body",
                    true,
                ));
            }
        }) else {
            break;
        };

        let chunk = match chunk_res {
            Ok(bytes) => bytes,
            Err(err) => {
                if !status.is_success() {
                    break;
                }
                return Err(map_reqwest_error(&err, api_key));
            }
        };

        let remaining = MAX_PROBE_RESPONSE_BYTES.saturating_sub(collected.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        collected.extend_from_slice(&chunk[..take]);
        if collected.len() >= MAX_PROBE_RESPONSE_BYTES {
            break;
        }
    }

    let body = String::from_utf8_lossy(&collected).into_owned();
    if !status.is_success() {
        return Err(map_http_status_error(status.as_u16(), &body, api_key));
    }
    Ok(body)
}

fn parse_json_payload(body: &str, api_key: &SecretApiKey) -> Result<Value, DuskError> {
    serde_json::from_str::<Value>(body).map_err(|err| {
        let detail = sanitize_secret_text(&format!("invalid JSON response: {err}"), api_key);
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.llm.invalid_json_response",
            detail,
            false,
        )
    })
}

fn check_inline_json_error(parsed: &Value, api_key: &SecretApiKey) -> Result<(), DuskError> {
    if let Some(err_obj) = parsed.get("error").filter(|v| !v.is_null()) {
        return Err(map_inline_error_value(err_obj, api_key));
    }
    Ok(())
}

fn elapsed_ms_u32(started: Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}
