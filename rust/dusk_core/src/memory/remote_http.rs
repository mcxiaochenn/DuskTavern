//! Generic self-hosted HTTP memory backend adapter (`http_custom`).
//!
//! Strictly implements `docs/MEMORY_HTTP_PROTOCOL.md`:
//! - 6 minimal REST endpoints (`GET /health`, `GET /banks/{ns}/core`, `POST /banks/{ns}/recall`,
//!   `POST /banks/{ns}/ingest`, `GET /banks/{ns}/entries`, `POST /banks/{ns}/entries/mutate`).
//! - Disables HTTP redirects (`Policy::none()`) so bearer credentials can never leak cross-origin.
//! - Sanitizes all transport/HTTP errors via `sanitize_secret_text`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{redirect::Policy, Client, StatusCode};
use serde::{Deserialize, Serialize};

use crate::domain::{
    rfc3339_ms, CoreFact, DuskError, DuskErrorCode, ExtractionMode, MemoryBackendProfileData,
    MemoryBankMeta,
};
use crate::engine::tokenizer::estimate_tokens;
use crate::llm::{sanitize_secret_text, SecretApiKey};
use crate::memory::backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, BoxFuture, EntryFilter, EntryKind,
    EntryListPage, EntryMutation, ExtractedBatch, IngestBatch, MemoryBackend, RecallRequest,
    RecalledMemory,
};

const MAX_RESPONSE_BODY_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_WRITE_TIMEOUT_MS: u64 = 15_000;

/// HTTP driver implementing `docs/MEMORY_HTTP_PROTOCOL.md` for self-hosted memory servers.
pub struct HttpCustomBackend {
    client: Client,
    base_url: String,
    api_key: Option<SecretApiKey>,
    extra_headers: BTreeMap<String, String>,
    timeout: Duration,
}

impl HttpCustomBackend {
    /// Creates a new `http_custom` driver from a validated profile and optional runtime secret.
    pub fn new(
        profile: &MemoryBackendProfileData,
        api_key: Option<SecretApiKey>,
    ) -> Result<Self, DuskError> {
        profile.validate()?;
        let base_url = profile
            .base_url
            .as_deref()
            .unwrap_or("")
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let timeout = Duration::from_millis(profile.timeout_ms.max(200));
        let client = build_memory_http_client(timeout)?;
        Ok(Self {
            client,
            base_url,
            api_key,
            extra_headers: profile.extra_headers.clone(),
            timeout,
        })
    }

    fn secret_key(&self) -> Option<&SecretApiKey> {
        self.api_key.as_ref()
    }

    fn build_headers(&self, idempotency_key: Option<&str>) -> Result<HeaderMap, DuskError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(ref secret) = self.api_key {
            let trimmed = secret.expose_secret().trim();
            if !trimmed.is_empty() {
                let val = HeaderValue::from_str(&format!("Bearer {trimmed}")).map_err(|_| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.memory.invalid_secret_header",
                        "memory backend API key contains invalid HTTP header characters",
                        false,
                    )
                })?;
                headers.insert(AUTHORIZATION, val);
            }
        }
        if let Some(idem) = idempotency_key.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(val) = HeaderValue::from_str(idem) {
                headers.insert(HeaderName::from_static("idempotency-key"), val);
            }
        }
        for (k, v) in &self.extra_headers {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.invalid_header",
                    format!("invalid extra header name '{k}': {err}"),
                    false,
                )
            })?;
            let val = HeaderValue::from_str(v).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.invalid_header",
                    format!("invalid extra header value for '{k}': {err}"),
                    false,
                )
            })?;
            headers.insert(name, val);
        }
        Ok(headers)
    }

    fn write_timeout(&self) -> Duration {
        self.timeout
            .max(Duration::from_millis(DEFAULT_WRITE_TIMEOUT_MS))
    }
}

pub(crate) fn build_memory_http_client(timeout: Duration) -> Result<Client, DuskError> {
    Client::builder()
        .connect_timeout(timeout.min(Duration::from_secs(5)))
        .redirect(Policy::none())
        .build()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.client_init_failed",
                format!("failed to initialize memory HTTP client: {err}"),
                false,
            )
        })
}

/// Percent-encodes a single URL path segment (RFC 3986 unreserved characters kept raw).
pub(crate) fn encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

pub(crate) fn sanitize_memory_secret_text(text: &str, secret: Option<&SecretApiKey>) -> String {
    match secret {
        Some(key) => sanitize_secret_text(text, key),
        None => sanitize_secret_text(text, &SecretApiKey::new(String::new())),
    }
}

pub(crate) fn map_remote_status(
    status: StatusCode,
    body_preview: &str,
    secret: Option<&SecretApiKey>,
    context: &str,
) -> DuskError {
    let safe_body = sanitize_memory_secret_text(body_preview, secret);
    let snippet: String = safe_body.chars().take(240).collect();
    match status.as_u16() {
        401 | 403 => DuskError::new(
            DuskErrorCode::AuthFailed,
            "error.memory.auth_failed",
            format!("{context}: HTTP {} ({snippet})", status.as_u16()),
            false,
        ),
        404 => DuskError::new(
            DuskErrorCode::NotFound,
            "error.memory.not_found",
            format!("{context}: HTTP 404 ({snippet})"),
            false,
        ),
        429 => DuskError::new(
            DuskErrorCode::RateLimited,
            "error.memory.rate_limited",
            format!("{context}: HTTP 429 ({snippet})"),
            true,
        ),
        500..=599 => DuskError::new(
            DuskErrorCode::ProviderError,
            "error.memory.server_error",
            format!("{context}: HTTP {} ({snippet})", status.as_u16()),
            true,
        ),
        _ => DuskError::new(
            DuskErrorCode::ProviderError,
            "error.memory.http_error",
            format!("{context}: HTTP {} ({snippet})", status.as_u16()),
            false,
        ),
    }
}

pub(crate) fn map_remote_transport_error(
    err: &reqwest::Error,
    secret: Option<&SecretApiKey>,
    context: &str,
) -> DuskError {
    let safe = sanitize_memory_secret_text(&err.to_string(), secret);
    if err.is_timeout() {
        DuskError::new(
            DuskErrorCode::NetworkTimeout,
            "error.memory.timeout",
            format!("{context}: request timed out ({safe})"),
            true,
        )
    } else {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.memory.network_error",
            format!("{context}: {safe}"),
            true,
        )
    }
}

pub(crate) async fn read_bounded_bytes(
    res: reqwest::Response,
    secret: Option<&SecretApiKey>,
    context: &str,
) -> Result<Vec<u8>, DuskError> {
    if let Some(len) = res.content_length() {
        if len as usize > MAX_RESPONSE_BODY_BYTES {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.memory.response_too_large",
                format!("{context}: response body exceeds maximum allowed size"),
                false,
            ));
        }
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|err| map_remote_transport_error(&err, secret, context))?;
    if bytes.len() > MAX_RESPONSE_BODY_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.memory.response_too_large",
            format!("{context}: response body exceeds maximum allowed size"),
            false,
        ));
    }
    Ok(bytes.to_vec())
}

pub(crate) fn truncate_recalled_to_budget(
    mut items: Vec<RecalledMemory>,
    token_budget: u32,
    max_items: usize,
) -> Vec<RecalledMemory> {
    if token_budget == 0 || max_items == 0 {
        return Vec::new();
    }
    items.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut out = Vec::new();
    let mut used = 0u32;
    for item in items {
        if out.len() >= max_items {
            break;
        }
        let cost = estimate_tokens(&item.content).max(1);
        if used.saturating_add(cost) > token_budget {
            continue;
        }
        used = used.saturating_add(cost);
        out.push(item);
    }
    out
}

#[derive(Deserialize)]
struct HealthResponse {
    #[serde(default)]
    status: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct CoreResponse {
    #[serde(default)]
    facts: Vec<CoreFact>,
}

#[derive(Serialize)]
struct RecallBody<'a> {
    query: &'a str,
    recent_messages: &'a [String],
    token_budget: u32,
    max_items: usize,
}

#[derive(Deserialize)]
struct RecallItemRaw {
    id: String,
    content: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default = "default_imp")]
    importance: u8,
    #[serde(default)]
    score: f64,
    #[serde(default, with = "rfc3339_ms::option")]
    created_at: Option<Timestamp>,
    #[serde(default)]
    source_chat_id: Option<String>,
}

fn default_imp() -> u8 {
    5
}

#[derive(Deserialize)]
struct RecallResponse {
    #[serde(default)]
    items: Vec<RecallItemRaw>,
}

#[derive(Serialize)]
struct IngestExtractedBody<'a> {
    mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    idempotency_key: Option<&'a str>,
    core_ops: &'a [crate::memory::backend::CoreFactOp],
    episodes: &'a [crate::memory::backend::NewEpisodeInput],
}

#[derive(Serialize)]
struct IngestMessagesBody<'a> {
    mode: &'static str,
    idempotency_key: &'a str,
    session_id: &'a str,
    msg_range: &'a str,
    messages: &'a [crate::memory::backend::IngestMessage],
}

impl MemoryBackend for HttpCustomBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            extraction_mode: ExtractionMode::ClientSide,
            supports_core_memory: true,
            supports_manual_edit: true,
            supports_batch_sync: true,
        }
    }

    fn health_check(&self) -> BoxFuture<'_, Result<BackendHealthStatus, DuskError>> {
        Box::pin(async move {
            let started = Instant::now();
            let url = format!("{}/health", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom health")
                })?;
            let status = res.status();
            let bytes = read_bounded_bytes(res, self.secret_key(), "http_custom health").await?;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom health",
                ));
            }
            let parsed: HealthResponse = serde_json::from_slice(&bytes).unwrap_or(HealthResponse {
                status: "ok".to_owned(),
                version: None,
                message: None,
            });
            let healthy = parsed.status.is_empty()
                || parsed.status.eq_ignore_ascii_case("ok")
                || parsed.status.eq_ignore_ascii_case("healthy");
            Ok(BackendHealthStatus {
                healthy,
                latency_ms,
                message: parsed
                    .message
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "连接正常".to_owned()),
                server_version: parsed.version,
            })
        })
    }

    fn get_core<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
    ) -> BoxFuture<'a, Result<Vec<CoreFact>, DuskError>> {
        Box::pin(async move {
            if bank.meta.deleted {
                return Ok(Vec::new());
            }
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/core", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom get_core")
                })?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let bytes = read_bounded_bytes(res, self.secret_key(), "http_custom get_core").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom get_core",
                ));
            }
            let parsed: CoreResponse = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("http_custom get_core invalid JSON: {err}"),
                    false,
                )
            })?;
            Ok(parsed.facts.into_iter().filter(|f| !f.deleted).collect())
        })
    }

    fn recall<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        req: RecallRequest,
    ) -> BoxFuture<'a, Result<Vec<RecalledMemory>, DuskError>> {
        Box::pin(async move {
            if bank.meta.deleted || req.max_items == 0 || req.token_budget == 0 {
                return Ok(Vec::new());
            }
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/recall", self.base_url);
            let headers = self.build_headers(None)?;
            let body = RecallBody {
                query: &req.query,
                recent_messages: &req.recent_messages,
                token_budget: req.token_budget,
                max_items: req.max_items,
            };
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.timeout)
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom recall")
                })?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let bytes = read_bounded_bytes(res, self.secret_key(), "http_custom recall").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom recall",
                ));
            }
            let parsed: RecallResponse = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("http_custom recall invalid JSON: {err}"),
                    false,
                )
            })?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            let items = parsed
                .items
                .into_iter()
                .filter(|item| !item.content.trim().is_empty())
                .map(|item| RecalledMemory {
                    id: item.id,
                    content: item.content,
                    tags: item.tags,
                    importance: item.importance.clamp(1, 10),
                    score: if item.score.is_nan() { 0.0 } else { item.score },
                    created_at: item.created_at.unwrap_or(now),
                    source_chat_id: item.source_chat_id,
                })
                .collect();
            Ok(truncate_recalled_to_budget(
                items,
                req.token_budget,
                req.max_items,
            ))
        })
    }

    fn apply_extracted<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: ExtractedBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/ingest", self.base_url);
            let headers = self.build_headers(batch.idempotency_key.as_deref())?;
            let body = IngestExtractedBody {
                mode: "extracted",
                idempotency_key: batch.idempotency_key.as_deref(),
                core_ops: &batch.core_ops,
                episodes: &batch.episodes,
            };
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom apply_extracted")
                })?;
            let status = res.status();
            let bytes =
                read_bounded_bytes(res, self.secret_key(), "http_custom apply_extracted").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom apply_extracted",
                ));
            }
            Ok(serde_json::from_slice::<ApplyResult>(&bytes).unwrap_or_default())
        })
    }

    fn ingest_messages<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: IngestBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/ingest", self.base_url);
            let headers = self.build_headers(Some(&batch.idempotency_key))?;
            let body = IngestMessagesBody {
                mode: "messages",
                idempotency_key: &batch.idempotency_key,
                session_id: &batch.session_id,
                msg_range: &batch.msg_range,
                messages: &batch.messages,
            };
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom ingest_messages")
                })?;
            let status = res.status();
            let bytes =
                read_bounded_bytes(res, self.secret_key(), "http_custom ingest_messages").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom ingest_messages",
                ));
            }
            Ok(
                serde_json::from_slice::<ApplyResult>(&bytes).unwrap_or(ApplyResult {
                    messages_ingested: u32::try_from(batch.messages.len()).unwrap_or(u32::MAX),
                    ..ApplyResult::default()
                }),
            )
        })
    }

    fn list_entries<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        filter: EntryFilter,
    ) -> BoxFuture<'a, Result<EntryListPage, DuskError>> {
        Box::pin(async move {
            if bank.meta.deleted {
                return Ok(EntryListPage::default());
            }
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/entries", self.base_url);
            let headers = self.build_headers(None)?;
            let mut query_pairs: Vec<(&str, String)> = vec![
                ("limit", filter.limit.to_string()),
                ("offset", filter.offset.to_string()),
            ];
            if let Some(kind) = filter.kind {
                query_pairs.push((
                    "kind",
                    match kind {
                        EntryKind::Core => "core".to_owned(),
                        EntryKind::Episode => "episode".to_owned(),
                    },
                ));
            }
            if let Some(q) = filter
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                query_pairs.push(("q", q.to_owned()));
            }
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .query(&query_pairs)
                .timeout(self.write_timeout())
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom list_entries")
                })?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(EntryListPage::default());
            }
            let bytes =
                read_bounded_bytes(res, self.secret_key(), "http_custom list_entries").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom list_entries",
                ));
            }
            serde_json::from_slice::<EntryListPage>(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("http_custom list_entries invalid JSON: {err}"),
                    false,
                )
            })
        })
    }

    fn mutate_entry<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        op: EntryMutation,
    ) -> BoxFuture<'a, Result<(), DuskError>> {
        Box::pin(async move {
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/banks/{ns}/entries/mutate", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .json(&op)
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_key(), "http_custom mutate_entry")
                })?;
            let status = res.status();
            let bytes =
                read_bounded_bytes(res, self.secret_key(), "http_custom mutate_entry").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_key(),
                    "http_custom mutate_entry",
                ));
            }
            Ok(())
        })
    }
}
