//! Zep REST API v2 memory backend adapter (`ZepBackend`).
//!
//! Operates in `ExtractionMode::ServerSide`: pushes finalized dialogue turns to Zep
//! (`/api/v2/sessions/{ns}/memory`), maps session facts/context to Core Memory, and
//! searches session memory via `/api/v2/sessions/{ns}/search`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};

use crate::domain::{
    rfc3339_ms, CoreFact, DuskError, DuskErrorCode, ExtractionMode, MemoryBackendProfileData,
    MemoryBankMeta, MemoryEpisode, MessageRole, CURRENT_SCHEMA_VERSION,
};
use crate::llm::SecretApiKey;
use crate::memory::backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, BoxFuture, EntryFilter, EntryKind,
    EntryListPage, EntryMutation, ExtractedBatch, IngestBatch, MemoryBackend, RecallRequest,
    RecalledMemory,
};
use crate::memory::remote_http::{
    build_memory_http_client, encode_path_segment, map_remote_status, map_remote_transport_error,
    read_bounded_bytes, truncate_recalled_to_budget,
};

const DEFAULT_WRITE_TIMEOUT_MS: u64 = 15_000;

/// Zep API v2 adapter (Zep Cloud or self-hosted Zep server).
pub struct ZepBackend {
    client: Client,
    base_url: String,
    api_key: Option<SecretApiKey>,
    extra_headers: BTreeMap<String, String>,
    timeout: Duration,
}

impl ZepBackend {
    pub fn new(
        profile: &MemoryBackendProfileData,
        api_key: Option<SecretApiKey>,
    ) -> Result<Self, DuskError> {
        profile.validate()?;
        let base_url = profile
            .base_url
            .as_deref()
            .unwrap_or("https://api.getzep.com")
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

    fn secret_slice(&self) -> &str {
        self.api_key
            .as_ref()
            .map(SecretApiKey::expose_secret)
            .unwrap_or("")
    }

    fn build_headers(&self, idempotency_key: Option<&str>) -> Result<HeaderMap, DuskError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(ref secret) = self.api_key {
            let trimmed = secret.expose_secret().trim();
            if !trimmed.is_empty() {
                let val = HeaderValue::from_str(&format!("Api-Key {trimmed}")).map_err(|_| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.memory.invalid_secret_header",
                        "Zep API key contains invalid HTTP header characters",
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

fn parse_zep_facts(parsed: &Value, now: Timestamp) -> Vec<CoreFact> {
    let mut facts = Vec::new();
    if let Some(arr) = parsed.get("facts").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let content = item
                .as_str()
                .or_else(|| item.get("fact").and_then(Value::as_str))
                .or_else(|| item.get("content").and_then(Value::as_str))
                .unwrap_or("")
                .trim();
            if content.is_empty() {
                continue;
            }
            let id = item
                .get("uuid")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("zep-fact-{idx}"));
            facts.push(CoreFact {
                id,
                key: format!("fact_{}", idx + 1),
                content: content.to_owned(),
                category: "zep".to_owned(),
                updated_at: now,
                deleted: false,
            });
        }
    }
    if facts.is_empty() {
        if let Some(ctx) = parsed
            .get("context")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            facts.push(CoreFact {
                id: "zep-context".to_owned(),
                key: "session_context".to_owned(),
                content: ctx.to_owned(),
                category: "zep".to_owned(),
                updated_at: now,
                deleted: false,
            });
        }
    }
    facts
}

impl MemoryBackend for ZepBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            extraction_mode: ExtractionMode::ServerSide,
            supports_core_memory: true,
            supports_manual_edit: false,
            supports_batch_sync: false,
        }
    }

    fn health_check(&self) -> BoxFuture<'_, Result<BackendHealthStatus, DuskError>> {
        Box::pin(async move {
            let started = Instant::now();
            let url = format!("{}/api/v2/sessions", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .query(&[("limit", "1")])
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "zep health"))?;
            let status = res.status();
            let bytes = read_bounded_bytes(res, self.secret_slice(), "zep health").await?;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            if status.is_success() || status == StatusCode::NOT_FOUND {
                return Ok(BackendHealthStatus {
                    healthy: true,
                    latency_ms,
                    message: "Zep 连接正常".to_owned(),
                    server_version: Some("zep-v2".to_owned()),
                });
            }
            let preview = String::from_utf8_lossy(&bytes);
            Err(map_remote_status(
                status,
                &preview,
                self.secret_slice(),
                "zep health",
            ))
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
            let url = format!("{}/api/v2/sessions/{ns}/memory", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "zep get_core"))?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let bytes = read_bounded_bytes(res, self.secret_slice(), "zep get_core").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "zep get_core",
                ));
            }
            let parsed: Value = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("zep get_core invalid JSON: {err}"),
                    false,
                )
            })?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            Ok(parse_zep_facts(&parsed, now))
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
            let query_text = if req.query.trim().is_empty() {
                req.recent_messages.last().cloned().unwrap_or_default()
            } else {
                req.query.clone()
            };
            if query_text.trim().is_empty() {
                return Ok(Vec::new());
            }
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/api/v2/sessions/{ns}/search", self.base_url);
            let headers = self.build_headers(None)?;
            let payload = json!({
                "text": query_text,
                "limit": req.max_items,
            });
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.timeout)
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "zep recall"))?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let bytes = read_bounded_bytes(res, self.secret_slice(), "zep recall").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "zep recall",
                ));
            }
            let parsed: Value = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("zep recall invalid JSON: {err}"),
                    false,
                )
            })?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            let arr = parsed
                .as_array()
                .or_else(|| parsed.get("results").and_then(Value::as_array))
                .cloned()
                .unwrap_or_default();
            let mut items = Vec::new();
            for (idx, entry) in arr.iter().enumerate() {
                let content = entry
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_str)
                    .or_else(|| {
                        entry
                            .get("summary")
                            .and_then(|s| s.get("content"))
                            .and_then(Value::as_str)
                    })
                    .or_else(|| entry.get("fact").and_then(Value::as_str))
                    .or_else(|| entry.get("content").and_then(Value::as_str))
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                if content.is_empty() {
                    continue;
                }
                let id = entry
                    .get("message")
                    .and_then(|m| m.get("uuid"))
                    .and_then(Value::as_str)
                    .or_else(|| entry.get("uuid").and_then(Value::as_str))
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("zep-hit-{idx}"));
                let score = entry
                    .get("score")
                    .or_else(|| entry.get("dist"))
                    .and_then(Value::as_f64)
                    .filter(|s| !s.is_nan())
                    .unwrap_or(0.5);
                items.push(RecalledMemory {
                    id,
                    content,
                    tags: Vec::new(),
                    importance: 5,
                    score,
                    created_at: now,
                    source_chat_id: None,
                });
            }
            Ok(truncate_recalled_to_budget(
                items,
                req.token_budget,
                req.max_items,
            ))
        })
    }

    fn apply_extracted<'a>(
        &'a self,
        _bank: &'a MemoryBankMeta,
        _batch: ExtractedBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.memory.client_extract_unsupported",
                "Zep uses server_side extraction; call ingest_messages instead",
                false,
            ))
        })
    }

    fn ingest_messages<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: IngestBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            let ns = encode_path_segment(bank.effective_namespace());
            let url = format!("{}/api/v2/sessions/{ns}/memory", self.base_url);
            let headers = self.build_headers(Some(&batch.idempotency_key))?;
            let messages: Vec<Value> = batch
                .messages
                .iter()
                .map(|m| {
                    let role_type = match m.role {
                        MessageRole::User => "user",
                        MessageRole::Assistant => "assistant",
                        MessageRole::System => "system",
                    };
                    json!({
                        "role": m.speaker_name,
                        "role_type": role_type,
                        "content": m.content,
                        "metadata": {
                            "msg_id": m.id,
                            "session_id": batch.session_id,
                            "idempotency_key": batch.idempotency_key,
                        }
                    })
                })
                .collect();
            let payload = json!({ "messages": messages });
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "zep ingest"))?;
            let status = res.status();
            let bytes = read_bounded_bytes(res, self.secret_slice(), "zep ingest").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "zep ingest",
                ));
            }
            Ok(ApplyResult {
                messages_ingested: u32::try_from(batch.messages.len()).unwrap_or(u32::MAX),
                ..ApplyResult::default()
            })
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
            let url = format!("{}/api/v2/sessions/{ns}/memory", self.base_url);
            let headers = self.build_headers(None)?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_slice(), "zep list_entries")
                })?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(EntryListPage::default());
            }
            let bytes = read_bounded_bytes(res, self.secret_slice(), "zep list_entries").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "zep list_entries",
                ));
            }
            let parsed: Value = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("zep list_entries invalid JSON: {err}"),
                    false,
                )
            })?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            let q_lower = filter
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);

            let want_core = filter.kind.is_none() || filter.kind == Some(EntryKind::Core);
            let want_ep = filter.kind.is_none() || filter.kind == Some(EntryKind::Episode);

            let all_core: Vec<CoreFact> = if want_core {
                parse_zep_facts(&parsed, now)
                    .into_iter()
                    .filter(|f| match &q_lower {
                        None => true,
                        Some(q) => f.content.to_lowercase().contains(q),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let total_core = all_core.len();
            let core_facts = all_core
                .into_iter()
                .skip(filter.offset)
                .take(filter.limit)
                .collect();

            let mut all_eps = Vec::new();
            if want_ep {
                if let Some(msgs) = parsed.get("messages").and_then(Value::as_array) {
                    for (idx, m) in msgs.iter().enumerate() {
                        let content = m
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_owned();
                        if content.is_empty() {
                            continue;
                        }
                        if let Some(ref q) = q_lower {
                            if !content.to_lowercase().contains(q) {
                                continue;
                            }
                        }
                        let id = m
                            .get("uuid")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("zep-msg-{idx}"));
                        all_eps.push(MemoryEpisode {
                            schema_version: CURRENT_SCHEMA_VERSION,
                            id,
                            rev: 1,
                            hlc: String::new(),
                            created_at: now,
                            updated_at: now,
                            content_hash: String::new(),
                            deleted: false,
                            deleted_at: None,
                            content,
                            tags: Vec::new(),
                            importance: 5,
                            source_chat_id: None,
                            source_msg_id: None,
                        });
                    }
                }
            }
            let total_episodes = all_eps.len();
            let episodes = all_eps
                .into_iter()
                .skip(filter.offset)
                .take(filter.limit)
                .collect();

            Ok(EntryListPage {
                core_facts,
                episodes,
                total_core,
                total_episodes,
            })
        })
    }

    fn mutate_entry<'a>(
        &'a self,
        _bank: &'a MemoryBankMeta,
        _op: EntryMutation,
    ) -> BoxFuture<'a, Result<(), DuskError>> {
        Box::pin(async move {
            Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.memory.manual_edit_unsupported",
                "Zep backend does not support manual entry mutations",
                false,
            ))
        })
    }
}
