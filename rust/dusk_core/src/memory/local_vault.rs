//! Built-in zero-configuration local memory backend (`LocalVaultBackend`).
//!
//! Strictly local-first (zero external cloud Embedding API):
//! - **Core Memory**: persisted atomically at `vault/memory_banks/<id>/core.json`.
//! - **Episodic Memory**: persisted as append-only `UUIDv7 + HLC` JSONL at
//!   `vault/memory_banks/<id>/episodes.jsonl`, indexed in rebuildable `local/index.db`
//!   (`fts_memory_episodes` FTS5).
//! - **Hybrid Local Recall**: combines SQLite FTS5 BM25 ranking with a fast pure-Rust
//!   CJK bigram / lexical overlap scorer so unsegmented Chinese/Japanese queries recall
//!   accurately without any external embedding service, then combines with importance and
//!   recency decay and truncates cleanly within `req.token_budget`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use jiff::Timestamp;
use sha2::{Digest, Sha256};

use crate::domain::{
    new_uuid_v7, rfc3339_ms, CoreFact, DuskError, DuskErrorCode, ExtractionMode, HlcClock,
    MemoryBankMeta, MemoryCoreDoc, MemoryEpisode, CURRENT_SCHEMA_VERSION,
};
use crate::engine::tokenizer::estimate_tokens;
use crate::memory::backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, BoxFuture, CoreFactOp, EntryFilter,
    EntryKind, EntryListPage, EntryMutation, ExtractedBatch, IngestBatch, MemoryBackend,
    RecallRequest, RecalledMemory,
};
use crate::storage::StorageEngine;

const MS_PER_DAY: f64 = 86_400_000.0;

/// Built-in local vault driver backed by [`StorageEngine`] and [`HlcClock`].
pub struct LocalVaultBackend {
    storage: Arc<StorageEngine>,
    clock: Arc<Mutex<HlcClock>>,
    /// Serializes read-modify-write mutations (`apply_extracted`, `mutate_entry`) on local banks
    /// so concurrent background extraction and manual edits never drop updates.
    write_lock: Mutex<()>,
}

impl LocalVaultBackend {
    pub fn new(storage: Arc<StorageEngine>, clock: Arc<Mutex<HlcClock>>) -> Self {
        Self {
            storage,
            clock,
            write_lock: Mutex::new(()),
        }
    }

    fn lock_write(&self) -> Result<std::sync::MutexGuard<'_, ()>, DuskError> {
        self.write_lock.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.write_lock_poisoned",
                "memory backend write mutex poisoned",
                false,
            )
        })
    }

    fn next_hlc(&self, now: Timestamp) -> Result<String, DuskError> {
        let mut guard = self.clock.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.clock_lock_poisoned",
                "memory HLC clock mutex poisoned",
                false,
            )
        })?;
        Ok(guard
            .send_local(now.as_millisecond())?
            .to_canonical_string())
    }

    fn load_or_init_core(
        &self,
        bank_id: &str,
        now: Timestamp,
    ) -> Result<(MemoryCoreDoc, bool), DuskError> {
        match self.storage.load_memory_core_doc(bank_id) {
            Ok(doc) => Ok((doc, true)),
            Err(err) if err.code == DuskErrorCode::NotFound => {
                let hlc = self.next_hlc(now)?;
                let doc = MemoryCoreDoc::new_empty(bank_id, hlc, now)?;
                Ok((doc, false))
            }
            Err(err) => Err(err),
        }
    }
}

impl MemoryBackend for LocalVaultBackend {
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
            let _ = self.storage.list_memory_banks_index(None, false)?;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            Ok(BackendHealthStatus {
                healthy: true,
                latency_ms,
                message: "本地记忆库状态正常".to_owned(),
                server_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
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
            match self.storage.load_memory_core_doc(&bank.meta.id) {
                Ok(doc) if !doc.meta.deleted => {
                    Ok(doc.active_facts().into_iter().cloned().collect())
                }
                Ok(_) => Ok(Vec::new()),
                Err(err) if err.code == DuskErrorCode::NotFound => Ok(Vec::new()),
                Err(err) => Err(err),
            }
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

            let combined_query = build_combined_query(&req.query, &req.recent_messages);
            let now_ms = Timestamp::now().as_millisecond();

            // Load active episodes for exact metadata + local CJK bigram scoring.
            let episodes = match self.storage.load_memory_episodes(&bank.meta.id) {
                Ok(list) => list,
                Err(err) if err.code == DuskErrorCode::NotFound => return Ok(Vec::new()),
                Err(err) => return Err(err),
            };
            let active_episodes: Vec<MemoryEpisode> =
                episodes.into_iter().filter(|e| !e.deleted).collect();
            if active_episodes.is_empty() {
                return Ok(Vec::new());
            }

            // Stage 1: Fast FTS5 BM25 search via SQLite index.
            let fts_limit = req.max_items.saturating_mul(4).clamp(16, 128);
            let fts_hits = if combined_query.is_empty() {
                Vec::new()
            } else {
                self.storage
                    .search_memory_episodes_fts(&bank.meta.id, &combined_query, fts_limit)
                    .unwrap_or_default()
            };

            let mut bm25_boost: HashMap<String, f64> = HashMap::with_capacity(fts_hits.len());
            for hit in fts_hits {
                // SQLite bm25() returns more negative values for stronger matches.
                let score = if hit.rank.is_nan() {
                    0.0
                } else if hit.rank < 0.0 {
                    1.0 + (-hit.rank).ln_1p()
                } else {
                    1.0 / (1.0 + hit.rank)
                };
                bm25_boost.insert(hit.episode_id, score);
            }

            // Stage 2: Pure-local lexical / CJK bigram overlap + importance + recency decay.
            let query_tokens = extract_local_tokens(&combined_query);
            let mut scored: Vec<RecalledMemory> = Vec::new();

            for ep in active_episodes {
                let fts_score = bm25_boost.get(&ep.id).copied().unwrap_or(0.0);
                let lexical_score = if query_tokens.is_empty() {
                    0.0
                } else {
                    compute_local_overlap(&query_tokens, &ep.content, &ep.tags)
                };

                // Require a lexical or FTS hit whenever the caller supplied a non-empty query.
                if !combined_query.is_empty() && fts_score <= 0.0 && lexical_score <= 0.0 {
                    continue;
                }

                let importance_norm = (f64::from(ep.importance.clamp(1, 10))) / 10.0;
                let age_days =
                    ((now_ms - ep.created_at.as_millisecond()).max(0) as f64) / MS_PER_DAY;
                let recency_norm = 1.0 / (1.0 + age_days / 30.0);

                let total_score = fts_score * 2.0
                    + lexical_score * 3.0
                    + importance_norm * 0.6
                    + recency_norm * 0.4;

                scored.push(RecalledMemory {
                    id: ep.id,
                    content: ep.content,
                    tags: ep.tags,
                    importance: ep.importance,
                    score: total_score,
                    created_at: ep.created_at,
                    source_chat_id: ep.source_chat_id,
                });
            }

            // Deterministic ordering: highest score first, then newest, then ID ascending.
            scored.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then_with(|| b.created_at.cmp(&a.created_at))
                    .then_with(|| a.id.cmp(&b.id))
            });

            // Enforce `max_items` and `token_budget`.
            let mut selected = Vec::new();
            let mut used_tokens: u32 = 0;
            for item in scored {
                if selected.len() >= req.max_items {
                    break;
                }
                let item_tokens = estimate_tokens(&item.content).max(1);
                if used_tokens.saturating_add(item_tokens) > req.token_budget {
                    continue;
                }
                used_tokens = used_tokens.saturating_add(item_tokens);
                selected.push(item);
            }

            Ok(selected)
        })
    }

    fn apply_extracted<'a>(
        &'a self,
        bank: &'a MemoryBankMeta,
        batch: ExtractedBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            let _write_guard = self.lock_write()?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            let mut result = ApplyResult::default();

            if !batch.core_ops.is_empty() {
                let (mut core_doc, existed) = self.load_or_init_core(&bank.meta.id, now)?;
                let mut mutated = false;

                for op in batch.core_ops {
                    match op {
                        CoreFactOp::Upsert {
                            id,
                            key,
                            content,
                            category,
                        } => {
                            let clean_key = key.trim().to_owned();
                            let clean_content = content.trim().to_owned();
                            if clean_key.is_empty() || clean_content.is_empty() {
                                continue;
                            }
                            let clean_cat = if category.trim().is_empty() {
                                "general".to_owned()
                            } else {
                                category.trim().to_owned()
                            };
                            let normalized_id = id
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);

                            let existing_pos = if let Some(ref target_id) = normalized_id {
                                core_doc.data.facts.iter().position(|f| f.id == *target_id)
                            } else {
                                core_doc.data.facts.iter().position(|f| {
                                    !f.deleted && f.key.eq_ignore_ascii_case(&clean_key)
                                })
                            };

                            if let Some(pos) = existing_pos {
                                let fact = &mut core_doc.data.facts[pos];
                                let unchanged = !fact.deleted
                                    && fact.key == clean_key
                                    && fact.content == clean_content
                                    && fact.category == clean_cat
                                    && !core_doc.meta.deleted;
                                if unchanged {
                                    continue;
                                }
                                fact.key = clean_key;
                                fact.content = clean_content;
                                fact.category = clean_cat;
                                fact.updated_at = now;
                                fact.deleted = false;
                            } else {
                                core_doc.data.facts.push(CoreFact {
                                    id: normalized_id.unwrap_or_else(new_uuid_v7),
                                    key: clean_key,
                                    content: clean_content,
                                    category: clean_cat,
                                    updated_at: now,
                                    deleted: false,
                                });
                            }
                            if core_doc.meta.deleted {
                                core_doc.meta.deleted = false;
                                core_doc.meta.deleted_at = None;
                            }
                            result.core_upserted = result.core_upserted.saturating_add(1);
                            mutated = true;
                        }
                        CoreFactOp::Delete { id } => {
                            if !existed || core_doc.meta.deleted {
                                continue;
                            }
                            if let Some(fact) = core_doc
                                .data
                                .facts
                                .iter_mut()
                                .find(|f| f.id == id && !f.deleted)
                            {
                                fact.deleted = true;
                                fact.updated_at = now;
                                result.core_deleted = result.core_deleted.saturating_add(1);
                                mutated = true;
                            }
                        }
                    }
                }

                if mutated {
                    if existed {
                        let hlc = self.next_hlc(now)?;
                        let hash = core_doc.compute_content_hash()?;
                        core_doc.meta.bump_revision(hlc, now, hash);
                    } else {
                        core_doc.refresh_content_hash()?;
                    }
                    self.storage.save_memory_core_doc(&core_doc)?;
                }
            }

            if !batch.episodes.is_empty() {
                let existing_episodes = match self.storage.load_memory_episodes(&bank.meta.id) {
                    Ok(list) => list,
                    Err(err) if err.code == DuskErrorCode::NotFound => Vec::new(),
                    Err(err) => return Err(err),
                };
                let mut seen_ids: HashSet<String> =
                    existing_episodes.iter().map(|e| e.id.clone()).collect();
                let mut seen_active_tuples: HashSet<(String, String, String)> = existing_episodes
                    .iter()
                    .filter(|e| !e.deleted)
                    .filter_map(|e| {
                        Some((
                            e.source_chat_id.clone()?,
                            e.source_msg_id.clone()?,
                            e.content.clone(),
                        ))
                    })
                    .collect();

                let idem_key = batch
                    .idempotency_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                for (idx, ep_in) in batch.episodes.into_iter().enumerate() {
                    let clean_content = ep_in.content.trim().to_owned();
                    if clean_content.is_empty() {
                        continue;
                    }

                    // Deterministic ID when `idempotency_key` is present guarantees safe retries
                    // across restarts and `index.db` rebuilds without duplicating episodes.
                    let episode_id = if let Some(ik) = idem_key {
                        let digest =
                            Sha256::digest(format!("{ik}:{idx}:{clean_content}").as_bytes());
                        let hex_str = hex::encode(digest);
                        format!("idem-{}", &hex_str[..24])
                    } else {
                        new_uuid_v7()
                    };

                    if seen_ids.contains(&episode_id) {
                        continue;
                    }
                    if let (Some(chat_id), Some(msg_id)) =
                        (&ep_in.source_chat_id, &ep_in.source_msg_id)
                    {
                        let tuple = (chat_id.clone(), msg_id.clone(), clean_content.clone());
                        if seen_active_tuples.contains(&tuple) {
                            continue;
                        }
                        seen_active_tuples.insert(tuple);
                    }

                    let hlc = self.next_hlc(now)?;
                    let mut episode = MemoryEpisode {
                        schema_version: CURRENT_SCHEMA_VERSION,
                        id: episode_id.clone(),
                        rev: 1,
                        hlc,
                        created_at: now,
                        updated_at: now,
                        content_hash: String::new(),
                        deleted: false,
                        deleted_at: None,
                        content: clean_content,
                        tags: ep_in
                            .tags
                            .into_iter()
                            .map(|t| t.trim().to_owned())
                            .filter(|t| !t.is_empty())
                            .collect(),
                        importance: ep_in.importance.clamp(1, 10),
                        source_chat_id: ep_in.source_chat_id,
                        source_msg_id: ep_in.source_msg_id,
                    };
                    episode.refresh_content_hash()?;
                    self.storage
                        .append_memory_episode(&bank.meta.id, &episode)?;
                    seen_ids.insert(episode_id);
                    result.episodes_added = result.episodes_added.saturating_add(1);
                }
            }

            Ok(result)
        })
    }

    fn ingest_messages<'a>(
        &'a self,
        _bank: &'a MemoryBankMeta,
        _batch: IngestBatch,
    ) -> BoxFuture<'a, Result<ApplyResult, DuskError>> {
        Box::pin(async move {
            Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.memory.server_ingest_unsupported",
                "LocalVaultBackend uses client_side extraction; call apply_extracted instead",
                false,
            ))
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
            let query_lower = filter
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);

            let want_core = filter.kind.is_none() || filter.kind == Some(EntryKind::Core);
            let want_episodes = filter.kind.is_none() || filter.kind == Some(EntryKind::Episode);

            let mut all_core = if want_core {
                match self.storage.load_memory_core_doc(&bank.meta.id) {
                    Ok(doc) if !doc.meta.deleted => doc
                        .active_facts()
                        .into_iter()
                        .filter(|f| match &query_lower {
                            None => true,
                            Some(q) => {
                                f.key.to_lowercase().contains(q)
                                    || f.content.to_lowercase().contains(q)
                                    || f.category.to_lowercase().contains(q)
                            }
                        })
                        .cloned()
                        .collect::<Vec<_>>(),
                    Ok(_) => Vec::new(),
                    Err(err) if err.code == DuskErrorCode::NotFound => Vec::new(),
                    Err(err) => return Err(err),
                }
            } else {
                Vec::new()
            };
            all_core.sort_by(|a, b| {
                b.updated_at
                    .cmp(&a.updated_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let total_core = all_core.len();
            let core_facts = all_core
                .into_iter()
                .skip(filter.offset)
                .take(filter.limit)
                .collect();

            let mut all_episodes = if want_episodes {
                match self.storage.load_memory_episodes(&bank.meta.id) {
                    Ok(list) => list
                        .into_iter()
                        .filter(|ep| !ep.deleted)
                        .filter(|ep| match &query_lower {
                            None => true,
                            Some(q) => {
                                ep.content.to_lowercase().contains(q)
                                    || ep.tags.iter().any(|t| t.to_lowercase().contains(q))
                            }
                        })
                        .collect::<Vec<_>>(),
                    Err(err) if err.code == DuskErrorCode::NotFound => Vec::new(),
                    Err(err) => return Err(err),
                }
            } else {
                Vec::new()
            };
            all_episodes.sort_by(|a, b| {
                b.created_at
                    .cmp(&a.created_at)
                    .then_with(|| b.hlc.cmp(&a.hlc))
                    .then_with(|| a.id.cmp(&b.id))
            });
            let total_episodes = all_episodes.len();
            let episodes = all_episodes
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
        bank: &'a MemoryBankMeta,
        op: EntryMutation,
    ) -> BoxFuture<'a, Result<(), DuskError>> {
        Box::pin(async move {
            let _write_guard = self.lock_write()?;
            let now = rfc3339_ms::truncate_to_millis(Timestamp::now());
            match op {
                EntryMutation::UpsertCore(mut fact) => {
                    let clean_key = fact.key.trim().to_owned();
                    let clean_content = fact.content.trim().to_owned();
                    if clean_key.is_empty() || clean_content.is_empty() {
                        return Err(DuskError::new(
                            DuskErrorCode::InvalidInput,
                            "error.memory.invalid_core_fact",
                            "core fact key and content must not be empty",
                            false,
                        ));
                    }
                    fact.key = clean_key;
                    fact.content = clean_content;
                    if fact.category.trim().is_empty() {
                        fact.category = "general".to_owned();
                    } else {
                        fact.category = fact.category.trim().to_owned();
                    }
                    let explicit_id = {
                        let trimmed = fact.id.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_owned())
                        }
                    };
                    fact.updated_at = now;
                    fact.deleted = false;

                    let (mut doc, existed) = self.load_or_init_core(&bank.meta.id, now)?;
                    let existing_pos = if let Some(ref target_id) = explicit_id {
                        doc.data.facts.iter().position(|f| f.id == *target_id)
                    } else {
                        doc.data
                            .facts
                            .iter()
                            .position(|f| !f.deleted && f.key.eq_ignore_ascii_case(&fact.key))
                    };
                    if let Some(pos) = existing_pos {
                        fact.id = doc.data.facts[pos].id.clone();
                        doc.data.facts[pos] = fact;
                    } else {
                        fact.id = explicit_id.unwrap_or_else(new_uuid_v7);
                        doc.data.facts.push(fact);
                    }
                    if doc.meta.deleted {
                        doc.meta.deleted = false;
                        doc.meta.deleted_at = None;
                    }
                    if existed {
                        let hlc = self.next_hlc(now)?;
                        let hash = doc.compute_content_hash()?;
                        doc.meta.bump_revision(hlc, now, hash);
                    } else {
                        doc.refresh_content_hash()?;
                    }
                    self.storage.save_memory_core_doc(&doc)
                }
                EntryMutation::DeleteCore { id } => {
                    let (mut doc, existed) = self.load_or_init_core(&bank.meta.id, now)?;
                    if !existed || doc.meta.deleted {
                        return Err(DuskError::new(
                            DuskErrorCode::NotFound,
                            "error.memory.core_fact_not_found",
                            format!("core fact '{id}' not found"),
                            false,
                        ));
                    }
                    let Some(fact) = doc.data.facts.iter_mut().find(|f| f.id == id && !f.deleted)
                    else {
                        return Err(DuskError::new(
                            DuskErrorCode::NotFound,
                            "error.memory.core_fact_not_found",
                            format!("core fact '{id}' not found"),
                            false,
                        ));
                    };
                    fact.deleted = true;
                    fact.updated_at = now;
                    let hlc = self.next_hlc(now)?;
                    let hash = doc.compute_content_hash()?;
                    doc.meta.bump_revision(hlc, now, hash);
                    self.storage.save_memory_core_doc(&doc)
                }
                EntryMutation::UpsertEpisode(mut episode) => {
                    let clean_content = episode.content.trim().to_owned();
                    if clean_content.is_empty() {
                        return Err(DuskError::new(
                            DuskErrorCode::InvalidInput,
                            "error.memory.invalid_episode",
                            "episode content must not be empty",
                            false,
                        ));
                    }
                    episode.content = clean_content;
                    episode.importance = episode.importance.clamp(1, 10);
                    episode.tags = episode
                        .tags
                        .into_iter()
                        .map(|t| t.trim().to_owned())
                        .filter(|t| !t.is_empty())
                        .collect();

                    let existing_list = match self.storage.load_memory_episodes(&bank.meta.id) {
                        Ok(list) => list,
                        Err(err) if err.code == DuskErrorCode::NotFound => Vec::new(),
                        Err(err) => return Err(err),
                    };

                    let hlc = self.next_hlc(now)?;
                    if let Some(prev) = existing_list.iter().find(|e| e.id == episode.id) {
                        episode.schema_version = CURRENT_SCHEMA_VERSION;
                        episode.rev = prev.rev.saturating_add(1);
                        episode.hlc = hlc;
                        episode.created_at = prev.created_at;
                        episode.updated_at = now;
                        episode.deleted = false;
                        episode.deleted_at = None;
                    } else {
                        if episode.id.trim().is_empty() {
                            episode.id = new_uuid_v7();
                        }
                        episode.schema_version = CURRENT_SCHEMA_VERSION;
                        episode.rev = 1;
                        episode.hlc = hlc;
                        episode.created_at = now;
                        episode.updated_at = now;
                        episode.deleted = false;
                        episode.deleted_at = None;
                    }
                    episode.refresh_content_hash()?;
                    self.storage.append_memory_episode(&bank.meta.id, &episode)
                }
                EntryMutation::DeleteEpisode { id } => {
                    let existing_list = self.storage.load_memory_episodes(&bank.meta.id)?;
                    let Some(mut ep) = existing_list.into_iter().find(|e| e.id == id && !e.deleted)
                    else {
                        return Err(DuskError::new(
                            DuskErrorCode::NotFound,
                            "error.memory.episode_not_found",
                            format!("episode '{id}' not found"),
                            false,
                        ));
                    };
                    let hlc = self.next_hlc(now)?;
                    ep.mark_deleted(hlc, now)?;
                    self.storage.append_memory_episode(&bank.meta.id, &ep)
                }
            }
        })
    }
}

fn build_combined_query(query: &str, recent_messages: &[String]) -> String {
    let mut parts = Vec::new();
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed);
    }
    for msg in recent_messages.iter().rev().take(3) {
        let t = msg.trim();
        if !t.is_empty() {
            parts.push(t);
        }
    }
    parts.join(" ")
}

/// Extracts lowercase ASCII words (>=2 chars) and CJK character bigrams for zero-dependency
/// local lexical recall across English, Chinese, Japanese, and Korean.
fn extract_local_tokens(text: &str) -> HashSet<String> {
    let mut tokens = HashSet::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut HashSet<String>| {
        if buf.len() >= 2 {
            out.insert(buf.to_ascii_lowercase());
        }
        buf.clear();
    };
    let flush_cjk = |run: &mut Vec<char>, out: &mut HashSet<String>| {
        if run.len() == 1 {
            out.insert(run[0].to_string());
        } else if run.len() >= 2 {
            for win in run.windows(2) {
                let mut gram = String::with_capacity(8);
                gram.push(win[0]);
                gram.push(win[1]);
                out.insert(gram);
            }
        }
        run.clear();
    };

    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if !cjk_run.is_empty() {
                flush_cjk(&mut cjk_run, &mut tokens);
            }
            ascii_buf.push(ch);
        } else if is_cjk_ideograph_or_kana(ch) {
            if !ascii_buf.is_empty() {
                flush_ascii(&mut ascii_buf, &mut tokens);
            }
            cjk_run.push(ch);
        } else {
            if !ascii_buf.is_empty() {
                flush_ascii(&mut ascii_buf, &mut tokens);
            }
            if !cjk_run.is_empty() {
                flush_cjk(&mut cjk_run, &mut tokens);
            }
        }
    }
    flush_ascii(&mut ascii_buf, &mut tokens);
    flush_cjk(&mut cjk_run, &mut tokens);

    tokens
}

fn is_cjk_ideograph_or_kana(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
    )
}

fn compute_local_overlap(query_tokens: &HashSet<String>, content: &str, tags: &[String]) -> f64 {
    if query_tokens.is_empty() {
        return 0.0;
    }
    let content_tokens = extract_local_tokens(content);
    let mut tag_tokens = HashSet::new();
    for tag in tags {
        for tok in extract_local_tokens(tag) {
            tag_tokens.insert(tok);
        }
    }

    let mut matched_content = 0usize;
    let mut matched_tags = 0usize;
    for q in query_tokens {
        if content_tokens.contains(q) {
            matched_content += 1;
        }
        if tag_tokens.contains(q) {
            matched_tags += 1;
        }
    }
    if matched_content == 0 && matched_tags == 0 {
        return 0.0;
    }

    let denom = (query_tokens.len() as f64).sqrt().max(1.0);
    (matched_content as f64 + (matched_tags as f64) * 1.5) / denom
}
