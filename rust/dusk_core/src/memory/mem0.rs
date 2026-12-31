//! Mem0 REST API v1 memory backend adapter (`Mem0Backend`).
//!
//! Operates in `ExtractionMode::ServerSide`: pushes finalized dialogue turns to Mem0
//! (`/v1/memories/`) and searches by user/namespace (`/v1/memories/search/`).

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

/// Mem0 REST API v1 adapter (cloud or self-hosted Mem0 server).
pub struct Mem0Backend {
    client: Client,
    base_url: String,
    api_key: Option<SecretApiKey>,
    extra_headers: BTreeMap<String, String>,
    timeout: Duration,
}

impl Mem0Backend {
    pub fn new(
        profile: &MemoryBackendProfileData,
        api_key: Option<SecretApiKey>,
    ) -> Result<Self, DuskError> {
        profile.validate()?;
        let base_url = profile
            .base_url
            .as_deref()
            .unwrap_or("https://api.mem0.ai")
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

    fn build_headers(&self) -> Result<HeaderMap, DuskError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if let Some(ref secret) = self.api_key {
            let trimmed = secret.expose_secret().trim();
            if !trimmed.is_empty() {
                let val = HeaderValue::from_str(&format!("Token {trimmed}")).map_err(|_| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.memory.invalid_secret_header",
                        "Mem0 API key contains invalid HTTP header characters",
                        false,
                    )
                })?;
                headers.insert(AUTHORIZATION, val);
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

fn extract_mem0_array(val: &Value) -> Vec<&Value> {
    if let Some(arr) = val.as_array() {
        return arr.iter().collect();
    }
    if let Some(arr) = val.get("results").and_then(Value::as_array) {
        return arr.iter().collect();
    }
    if let Some(arr) = val.get("memories").and_then(Value::as_array) {
        return arr.iter().collect();
    }
    Vec::new()
}

fn parse_ts_or_now(val: Option<&Value>, now: Timestamp) -> Timestamp {
    val.and_then(Value::as_str)
        .and_then(|s| s.parse::<Timestamp>().ok())
        .map(rfc3339_ms::truncate_to_millis)
        .unwrap_or(now)
}

impl MemoryBackend for Mem0Backend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            extraction_mode: ExtractionMode::ServerSide,
            supports_core_memory: false,
            supports_manual_edit: true,
            supports_batch_sync: false,
        }
    }

    fn health_check(&self) -> BoxFuture<'_, Result<BackendHealthStatus, DuskError>> {
        Box::pin(async move {
            let started = Instant::now();
            let url = format!("{}/v1/memories/", self.base_url);
            let headers = self.build_headers()?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .query(&[("user_id", "__dusk_health__"), ("limit", "1")])
                .timeout(self.timeout)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "mem0 health"))?;
            let status = res.status();
            let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 health").await?;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            if status.is_success() || status == StatusCode::NOT_FOUND {
                return Ok(BackendHealthStatus {
                    healthy: true,
                    latency_ms,
                    message: "Mem0 连接正常".to_owned(),
                    server_version: Some("mem0-v1".to_owned()),
                });
            }
            let preview = String::from_utf8_lossy(&bytes);
            Err(map_remote_status(
                status,
                &preview,
                self.secret_slice(),
                "mem0 health",
            ))
        })
    }

    fn get_core<'a>(
        &'a self,
        _bank: &'a MemoryBankMeta,
    ) -> BoxFuture<'a, Result<Vec<CoreFact>, DuskError>> {
        Box::pin(async move { Ok(Vec::new()) })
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
            let url = format!("{}/v1/memories/search/", self.base_url);
            let headers = self.build_headers()?;
            let query_text = if req.query.trim().is_empty() {
                req.recent_messages.last().cloned().unwrap_or_default()
            } else {
                req.query.clone()
            };
            if query_text.trim().is_empty() {
                return Ok(Vec::new());
            }
            let payload = json!({
                "query": query_text,
                "user_id": bank.effective_namespace(),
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
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "mem0 recall"))?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 recall").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "mem0 recall",
                ));
            }
            let parsed: Value = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("mem0 recall invalid JSON: {err}"),
                    false,
                )
            })?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            let mut items = Vec::new();
            for entry in extract_mem0_array(&parsed) {
                let content = entry
                    .get("memory")
                    .or_else(|| entry.get("text"))
                    .or_else(|| entry.get("content"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                if content.is_empty() {
                    continue;
                }
                let id = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let score = entry
                    .get("score")
                    .and_then(Value::as_f64)
                    .filter(|s| !s.is_nan())
                    .unwrap_or(0.5);
                let created_at = parse_ts_or_now(entry.get("created_at"), now);
                items.push(RecalledMemory {
                    id,
                    content,
                    tags: Vec::new(),
                    importance: 5,
                    score,
                    created_at,
                    source_chat_id: entry
                        .get("metadata")
                        .and_then(|m| m.get("session_id"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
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
                "Mem0 uses server_side extraction; call ingest_messages instead",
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
            let url = format!("{}/v1/memories/", self.base_url);
            let headers = self.build_headers()?;
            let messages: Vec<Value> = batch
                .messages
                .iter()
                .map(|m| {
                    let role = match m.role {
                        MessageRole::User => "user",
                        MessageRole::Assistant => "assistant",
                        MessageRole::System => "system",
                    };
                    json!({
                        "role": role,
                        "content": m.content,
                    })
                })
                .collect();
            let payload = json!({
                "messages": messages,
                "user_id": bank.effective_namespace(),
                "metadata": {
                    "session_id": batch.session_id,
                    "msg_range": batch.msg_range,
                    "idempotency_key": batch.idempotency_key,
                }
            });
            let res = self
                .client
                .post(&url)
                .headers(headers)
                .timeout(self.write_timeout())
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_remote_transport_error(&e, self.secret_slice(), "mem0 ingest"))?;
            let status = res.status();
            let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 ingest").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "mem0 ingest",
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
            if bank.meta.deleted || filter.kind == Some(EntryKind::Core) {
                return Ok(EntryListPage::default());
            }
            let url = format!("{}/v1/memories/", self.base_url);
            let headers = self.build_headers()?;
            let res = self
                .client
                .get(&url)
                .headers(headers)
                .query(&[
                    ("user_id", bank.effective_namespace().to_owned()),
                    ("limit", filter.limit.max(1).to_string()),
                ])
                .timeout(self.write_timeout())
                .send()
                .await
                .map_err(|e| {
                    map_remote_transport_error(&e, self.secret_slice(), "mem0 list_entries")
                })?;
            let status = res.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(EntryListPage::default());
            }
            let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 list_entries").await?;
            if !status.is_success() {
                let preview = String::from_utf8_lossy(&bytes);
                return Err(map_remote_status(
                    status,
                    &preview,
                    self.secret_slice(),
                    "mem0 list_entries",
                ));
            }
            let parsed: Value = serde_json::from_slice(&bytes).map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.memory.invalid_response",
                    format!("mem0 list_entries invalid JSON: {err}"),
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
            let mut all_eps = Vec::new();
            for entry in extract_mem0_array(&parsed) {
                let content = entry
                    .get("memory")
                    .or_else(|| entry.get("text"))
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
                let id = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let created_at = parse_ts_or_now(entry.get("created_at"), now);
                let updated_at = parse_ts_or_now(entry.get("updated_at"), created_at);
                all_eps.push(MemoryEpisode {
                    schema_version: CURRENT_SCHEMA_VERSION,
                    id,
                    rev: 1,
                    hlc: String::new(),
                    created_at,
                    updated_at,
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
            let total_episodes = all_eps.len();
            let episodes = all_eps
                .into_iter()
                .skip(filter.offset)
                .take(filter.limit)
                .collect();
            Ok(EntryListPage {
                core_facts: Vec::new(),
                episodes,
                total_core: 0,
                total_episodes,
            })
        })
    }

    fn mutate_entry<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        op: EntryMutation,
    ) -> BoxFuture<'a, Result<(), DuskError>> {
        Box::pin(async move {
            let headers = self.build_headers()?;
            match op {
                EntryMutation::UpsertCore(_) | EntryMutation::DeleteCore { .. } => {
                    Err(DuskError::new(
                        DuskErrorCode::FormatUnsupported,
                        "error.memory.core_unsupported",
                        "Mem0 backend does not support separate Core Memory documents",
                        false,
                    ))
                }
                EntryMutation::UpsertEpisode(ep) => {
                    let clean = ep.content.trim();
                    if clean.is_empty() {
                        return Err(DuskError::new(
                            DuskErrorCode::InvalidInput,
                            "error.memory.invalid_episode",
                            "episode content must not be empty",
                            false,
                        ));
                    }
                    let res = if ep.id.trim().is_empty() {
                        let url = format!("{}/v1/memories/", self.base_url);
                        let body = json!({
                            "messages": [{ "role": "user", "content": clean }],
                            "user_id": bank.effective_namespace(),
                        });
                        self.client
                            .post(&url)
                            .headers(headers)
                            .timeout(self.write_timeout())
                            .json(&body)
                            .send()
                            .await
                    } else {
                        let id_enc = encode_path_segment(ep.id.trim());
                        let url = format!("{}/v1/memories/{id_enc}/", self.base_url);
                        let body = json!({ "text": clean });
                        self.client
                            .put(&url)
                            .headers(headers)
                            .timeout(self.write_timeout())
                            .json(&body)
                            .send()
                            .await
                    }
                    .map_err(|e| {
                        map_remote_transport_error(&e, self.secret_slice(), "mem0 upsert")
                    })?;
                    let status = res.status();
                    let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 upsert").await?;
                    if !status.is_success() {
                        let preview = String::from_utf8_lossy(&bytes);
                        return Err(map_remote_status(
                            status,
                            &preview,
                            self.secret_slice(),
                            "mem0 upsert",
                        ));
                    }
                    Ok(())
                }
                EntryMutation::DeleteEpisode { id } => {
                    let id_enc = encode_path_segment(id.trim());
                    let url = format!("{}/v1/memories/{id_enc}/", self.base_url);
                    let res = self
                        .client
                        .delete(&url)
                        .headers(headers)
                        .timeout(self.write_timeout())
                        .send()
                        .await
                        .map_err(|e| {
                            map_remote_transport_error(&e, self.secret_slice(), "mem0 delete")
                        })?;
                    let status = res.status();
                    let bytes = read_bounded_bytes(res, self.secret_slice(), "mem0 delete").await?;
                    if !status.is_success() && status != StatusCode::NOT_FOUND {
                        let preview = String::from_utf8_lossy(&bytes);
                        return Err(map_remote_status(
                            status,
                            &preview,
                            self.secret_slice(),
                            "mem0 delete",
                        ));
                    }
                    Ok(())
                }
            }
        })
    }
}
