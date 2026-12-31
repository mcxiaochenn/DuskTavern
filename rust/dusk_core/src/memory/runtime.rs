//! Memory runtime coordinator & Mobile Guardrails #1/#2/#3.
//!
//! - **Guardrail #1 (Recall Timeout Fuse)**: concurrently queries all mounted memory banks via
//!   `futures_util::future::join_all` with a per-backend `tokio::time::timeout(timeout_ms)`
//!   (default `1500ms`). Timeouts or offline errors degrade gracefully and emit a gentle warning
//!   without ever blocking chat sending.
//! - **Guardrail #2 (Core Memory Local Cache)**: refreshes `local/memory_cache/<bank_id>.json`
//!   on every successful remote `get_core` and falls back to the cached snapshot when offline.
//! - **Guardrail #3 (Offline Outbox Queue)**: queues failed remote writes into
//!   `local/memory_outbox.jsonl` (strictly outside `local/index.db`) and flushes idempotently
//!   on reconnection or `health_check`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use jiff::Timestamp;

use crate::domain::{
    CoreFact, DuskError, DuskErrorCode, HlcClock, MemoryBackendKind, MemoryBackendProfile,
    MemoryBankMeta, MemoryMount, BUILTIN_LOCAL_VAULT_BACKEND_ID,
};
use crate::llm::{sanitize_secret_text, SecretApiKey};
use crate::memory::backend::{
    ApplyResult, BackendCapabilities, BackendHealthStatus, ExtractedBatch, IngestBatch,
    MemoryBackend, RecallRequest, RecalledMemory,
};
use crate::memory::cache::{load_core_cache, save_core_cache};
use crate::memory::local_vault::LocalVaultBackend;
use crate::memory::mem0::Mem0Backend;
use crate::memory::outbox::{MemoryOutboxFlushReport, MemoryOutboxPayload, MemoryOutboxStore};
use crate::memory::remote_http::HttpCustomBackend;
use crate::memory::zep::ZepBackend;
use crate::storage::StorageEngine;

const DEFAULT_MAX_RECALL_ITEMS_PER_BANK: usize = 8;

/// Core facts assembled for a single mounted memory bank.
#[derive(Debug, Clone)]
pub struct RecalledBankCore {
    pub bank_id: String,
    pub bank_name: String,
    pub facts: Vec<CoreFact>,
    pub from_cache: bool,
}

/// Episodic memories recalled for a single mounted memory bank.
#[derive(Debug, Clone)]
pub struct RecalledBankEpisodes {
    pub bank_id: String,
    pub bank_name: String,
    pub items: Vec<RecalledMemory>,
}

/// Reason a mounted remote memory bank degraded during prompt assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryDegradeReason {
    Timeout,
    OfflineFallbackCache,
    FailedSkipped,
}

/// Gentle, user-friendly degradation notice surfaced to the chat stage without blocking sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRecallWarning {
    pub bank_id: String,
    pub bank_name: String,
    pub reason: MemoryDegradeReason,
    pub message: String,
}

/// Complete non-blocking memory recall result fed into `PromptBuilder` and UI diagnostics.
#[derive(Debug, Clone, Default)]
pub struct MemoryRecallReport {
    pub core_blocks: Vec<RecalledBankCore>,
    pub episode_blocks: Vec<RecalledBankEpisodes>,
    pub warnings: Vec<MemoryRecallWarning>,
}

impl MemoryRecallReport {
    pub fn total_core_count(&self) -> usize {
        self.core_blocks.iter().map(|b| b.facts.len()).sum()
    }

    pub fn total_episode_count(&self) -> usize {
        self.episode_blocks.iter().map(|b| b.items.len()).sum()
    }

    pub fn warning_messages(&self) -> Vec<String> {
        self.warnings.iter().map(|w| w.message.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.total_core_count() == 0 && self.total_episode_count() == 0
    }
}

/// Result of attempting to write extracted or raw memories with automatic outbox fallback.
#[derive(Debug, Clone, Default)]
pub struct MemoryDeliverResult {
    pub apply: ApplyResult,
    pub queued_to_outbox: bool,
}

/// Runtime coordinator for local and remote long-term memory operations.
pub struct MemoryRuntime {
    storage: Arc<StorageEngine>,
    clock: Arc<Mutex<HlcClock>>,
    local_root: PathBuf,
    outbox: MemoryOutboxStore,
    /// In-memory session secrets injected via FFI from OS secure storage (NEVER written to disk).
    secrets: Mutex<HashMap<String, SecretApiKey>>,
}

impl MemoryRuntime {
    pub fn new(
        storage: Arc<StorageEngine>,
        clock: Arc<Mutex<HlcClock>>,
        local_root: PathBuf,
    ) -> Self {
        let outbox = MemoryOutboxStore::open(&local_root);
        Self {
            storage,
            clock,
            local_root,
            outbox,
            secrets: Mutex::new(HashMap::new()),
        }
    }

    pub fn outbox(&self) -> &MemoryOutboxStore {
        &self.outbox
    }

    pub fn local_root(&self) -> &PathBuf {
        &self.local_root
    }

    /// Replaces the in-memory runtime secret map (sourced from OS secure storage over FFI).
    pub fn set_backend_secrets(&self, map: HashMap<String, SecretApiKey>) -> Result<(), DuskError> {
        let mut guard = self.secrets.lock().map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.memory.secret_lock_poisoned",
                "memory secrets mutex poisoned",
                false,
            )
        })?;
        *guard = map;
        Ok(())
    }

    /// Retrieves a cloned transient secret for `backend_id`, if injected in memory.
    pub fn get_backend_secret(&self, backend_id: &str) -> Option<SecretApiKey> {
        self.secrets
            .lock()
            .ok()
            .and_then(|g| g.get(backend_id).cloned())
    }

    /// Resolves a [`MemoryBackendProfile`] by ID (including the virtual `builtin_local_vault`).
    pub fn resolve_backend_profile(
        &self,
        backend_id: &str,
    ) -> Result<MemoryBackendProfile, DuskError> {
        if backend_id == BUILTIN_LOCAL_VAULT_BACKEND_ID {
            return Ok(MemoryBackendProfile::builtin_local_vault());
        }
        let profile = self.storage.load_memory_backend(backend_id)?;
        if profile.meta.deleted {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.memory.backend_not_found",
                format!("memory backend '{backend_id}' has been deleted"),
                false,
            ));
        }
        Ok(profile)
    }

    /// Returns static capabilities for a backend kind.
    pub fn capabilities_for_kind(kind: MemoryBackendKind) -> BackendCapabilities {
        match kind {
            MemoryBackendKind::LocalVault => BackendCapabilities {
                extraction_mode: crate::domain::ExtractionMode::ClientSide,
                supports_core_memory: true,
                supports_manual_edit: true,
                supports_batch_sync: true,
            },
            MemoryBackendKind::HttpCustom => BackendCapabilities {
                extraction_mode: crate::domain::ExtractionMode::ClientSide,
                supports_core_memory: true,
                supports_manual_edit: true,
                supports_batch_sync: true,
            },
            MemoryBackendKind::Mem0 => BackendCapabilities {
                extraction_mode: crate::domain::ExtractionMode::ServerSide,
                supports_core_memory: false,
                supports_manual_edit: true,
                supports_batch_sync: false,
            },
            MemoryBackendKind::Zep => BackendCapabilities {
                extraction_mode: crate::domain::ExtractionMode::ServerSide,
                supports_core_memory: true,
                supports_manual_edit: false,
                supports_batch_sync: false,
            },
        }
    }

    /// Constructs a concrete [`MemoryBackend`] driver for `profile`.
    pub fn build_driver(
        &self,
        profile: &MemoryBackendProfile,
        secret_override: Option<SecretApiKey>,
    ) -> Result<Box<dyn MemoryBackend>, DuskError> {
        let secret = secret_override.or_else(|| self.get_backend_secret(&profile.meta.id));
        match profile.data.kind {
            MemoryBackendKind::LocalVault => Ok(Box::new(LocalVaultBackend::new(
                Arc::clone(&self.storage),
                Arc::clone(&self.clock),
            ))),
            MemoryBackendKind::HttpCustom => {
                Ok(Box::new(HttpCustomBackend::new(&profile.data, secret)?))
            }
            MemoryBackendKind::Mem0 => Ok(Box::new(Mem0Backend::new(&profile.data, secret)?)),
            MemoryBackendKind::Zep => Ok(Box::new(ZepBackend::new(&profile.data, secret)?)),
        }
    }

    /// Runs a health check against `backend_id` and automatically flushes queued outbox entries
    /// for that backend when the connection is healthy.
    pub async fn health_check_and_flush(
        &self,
        backend_id: &str,
        secret_override: Option<SecretApiKey>,
    ) -> Result<(BackendHealthStatus, MemoryOutboxFlushReport), DuskError> {
        let profile = self.resolve_backend_profile(backend_id)?;
        let driver = self.build_driver(&profile, secret_override.clone())?;
        let status = driver.health_check().await?;
        let flush = if status.healthy && profile.data.kind != MemoryBackendKind::LocalVault {
            self.flush_outbox(Some(backend_id), secret_override)
                .await
                .unwrap_or_default()
        } else {
            MemoryOutboxFlushReport {
                flushed: 0,
                failed: 0,
                remaining: self.outbox.count_pending(Some(backend_id)).unwrap_or(0),
            }
        };
        Ok((status, flush))
    }

    /// Concurrently queries all mounted memory banks with hard per-backend timeout fusing
    /// (`timeout_ms`, default `1500ms`) and automatic Core Memory cache fallback.
    ///
    /// Guarantees chat sending is **never** blocked or failed by an unreachable remote server.
    pub async fn assemble_memory_context(
        &self,
        mounts: &[MemoryMount],
        query: &str,
        recent_messages: &[String],
    ) -> MemoryRecallReport {
        let enabled_bank_ids: Vec<String> = mounts
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.bank_id.clone())
            .collect();
        if enabled_bank_ids.is_empty() {
            return MemoryRecallReport::default();
        }

        let query_owned = query.to_owned();
        let recent_owned = recent_messages.to_vec();

        let futures = enabled_bank_ids.into_iter().map(|bank_id| {
            let q = query_owned.clone();
            let recent = recent_owned.clone();
            async move { self.recall_single_bank(&bank_id, &q, &recent).await }
        });

        let outcomes = join_all(futures).await;
        let mut report = MemoryRecallReport::default();
        for outcome in outcomes.into_iter().flatten() {
            if let Some(core) = outcome.core {
                report.core_blocks.push(core);
            }
            if let Some(eps) = outcome.episodes {
                report.episode_blocks.push(eps);
            }
            if let Some(warn) = outcome.warning {
                report.warnings.push(warn);
            }
        }
        report
    }

    async fn recall_single_bank(
        &self,
        bank_id: &str,
        query: &str,
        recent_messages: &[String],
    ) -> Option<SingleBankOutcome> {
        let bank = match self.storage.load_memory_bank_meta(bank_id) {
            Ok(b) if !b.meta.deleted => b,
            _ => return None,
        };
        let profile = match self.resolve_backend_profile(&bank.data.backend_id) {
            Ok(p) if p.data.enabled => p,
            _ => return None,
        };
        let is_remote = profile.data.kind != MemoryBackendKind::LocalVault;
        let driver = match self.build_driver(&profile, None) {
            Ok(d) => d,
            Err(_) => {
                return Some(self.fallback_for_failed_remote(
                    &bank,
                    MemoryDegradeReason::FailedSkipped,
                    format!("记忆库「{}」配置不可用，本次已跳过", bank.data.name),
                ));
            }
        };

        let caps = driver.capabilities();
        let req = RecallRequest {
            query: query.to_owned(),
            recent_messages: recent_messages.to_vec(),
            token_budget: bank.data.token_budget,
            max_items: DEFAULT_MAX_RECALL_ITEMS_PER_BANK,
        };

        if !is_remote {
            let core_facts = if caps.supports_core_memory {
                driver.get_core(&bank).await.unwrap_or_default()
            } else {
                Vec::new()
            };
            let episodes = driver.recall(&bank, req).await.unwrap_or_default();
            return Some(SingleBankOutcome {
                core: (!core_facts.is_empty()).then(|| RecalledBankCore {
                    bank_id: bank.meta.id.clone(),
                    bank_name: bank.data.name.clone(),
                    facts: core_facts,
                    from_cache: false,
                }),
                episodes: (!episodes.is_empty()).then(|| RecalledBankEpisodes {
                    bank_id: bank.meta.id.clone(),
                    bank_name: bank.data.name.clone(),
                    items: episodes,
                }),
                warning: None,
            });
        }

        // Guardrail #1: Hard per-remote-backend timeout fuse (default 1500ms).
        let fuse = Duration::from_millis(profile.data.timeout_ms.max(200));
        let query_fut = async {
            let core_fut = async {
                if caps.supports_core_memory {
                    driver.get_core(&bank).await
                } else {
                    Ok(Vec::new())
                }
            };
            let recall_fut = driver.recall(&bank, req);
            tokio::join!(core_fut, recall_fut)
        };

        match tokio::time::timeout(fuse, query_fut).await {
            Err(_) => Some(self.fallback_for_failed_remote(
                &bank,
                MemoryDegradeReason::Timeout,
                format!("记忆库「{}」连接超时，本次已跳过远端回忆", bank.data.name),
            )),
            Ok((core_res, recall_res)) => {
                let mut warning = None;
                let core_block = match core_res {
                    Ok(facts) => {
                        if caps.supports_core_memory {
                            let _ = save_core_cache(
                                &self.local_root,
                                &bank.meta.id,
                                &facts,
                                Timestamp::now(),
                            );
                        }
                        (!facts.is_empty()).then(|| RecalledBankCore {
                            bank_id: bank.meta.id.clone(),
                            bank_name: bank.data.name.clone(),
                            facts,
                            from_cache: false,
                        })
                    }
                    Err(_) => {
                        // Guardrail #2: Fallback to cached Core Memory snapshot on error.
                        let cached = self.load_cached_core_block(&bank);
                        let reason = if cached.is_some() {
                            MemoryDegradeReason::OfflineFallbackCache
                        } else {
                            MemoryDegradeReason::FailedSkipped
                        };
                        let msg = if cached.is_some() {
                            format!(
                                "记忆库「{}」暂时离线，已使用本地缓存核心印象",
                                bank.data.name
                            )
                        } else {
                            format!("记忆库「{}」暂时无法连接，本次已跳过", bank.data.name)
                        };
                        warning = Some(MemoryRecallWarning {
                            bank_id: bank.meta.id.clone(),
                            bank_name: bank.data.name.clone(),
                            reason,
                            message: msg,
                        });
                        cached
                    }
                };

                let episode_block = match recall_res {
                    Ok(items) => (!items.is_empty()).then(|| RecalledBankEpisodes {
                        bank_id: bank.meta.id.clone(),
                        bank_name: bank.data.name.clone(),
                        items,
                    }),
                    Err(_) => {
                        if warning.is_none() {
                            warning = Some(MemoryRecallWarning {
                                bank_id: bank.meta.id.clone(),
                                bank_name: bank.data.name.clone(),
                                reason: MemoryDegradeReason::FailedSkipped,
                                message: format!(
                                    "记忆库「{}」远端回忆暂时不可用，本次已跳过",
                                    bank.data.name
                                ),
                            });
                        }
                        None
                    }
                };

                Some(SingleBankOutcome {
                    core: core_block,
                    episodes: episode_block,
                    warning,
                })
            }
        }
    }

    fn load_cached_core_block(&self, bank: &MemoryBankMeta) -> Option<RecalledBankCore> {
        let snap = load_core_cache(&self.local_root, &bank.meta.id).ok()??;
        let active: Vec<CoreFact> = snap.facts.into_iter().filter(|f| !f.deleted).collect();
        if active.is_empty() {
            return None;
        }
        Some(RecalledBankCore {
            bank_id: bank.meta.id.clone(),
            bank_name: bank.data.name.clone(),
            facts: active,
            from_cache: true,
        })
    }

    fn fallback_for_failed_remote(
        &self,
        bank: &MemoryBankMeta,
        reason: MemoryDegradeReason,
        default_msg: String,
    ) -> SingleBankOutcome {
        let cached = self.load_cached_core_block(bank);
        let (effective_reason, message) =
            if cached.is_some() && reason == MemoryDegradeReason::Timeout {
                (
                    MemoryDegradeReason::Timeout,
                    format!(
                        "记忆库「{}」连接超时，已回退使用本地核心印象缓存",
                        bank.data.name
                    ),
                )
            } else {
                (reason, default_msg)
            };
        SingleBankOutcome {
            core: cached,
            episodes: None,
            warning: Some(MemoryRecallWarning {
                bank_id: bank.meta.id.clone(),
                bank_name: bank.data.name.clone(),
                reason: effective_reason,
                message,
            }),
        }
    }

    /// Delivers a `ClientSide` extracted batch to `bank`, queuing to `local/memory_outbox.jsonl`
    /// automatically if a remote backend is transiently unreachable.
    pub async fn deliver_extracted_or_enqueue(
        &self,
        bank: &MemoryBankMeta,
        session_id: &str,
        msg_range: &str,
        batch: ExtractedBatch,
    ) -> Result<MemoryDeliverResult, DuskError> {
        let profile = self.resolve_backend_profile(&bank.data.backend_id)?;
        let driver = self.build_driver(&profile, None)?;
        let is_remote = profile.data.kind != MemoryBackendKind::LocalVault;

        match driver.apply_extracted(bank, batch.clone()).await {
            Ok(apply) => {
                // Refresh Core cache if remote supports core memory and core ops were applied.
                if is_remote
                    && driver.capabilities().supports_core_memory
                    && (apply.core_upserted > 0 || apply.core_deleted > 0)
                {
                    if let Ok(fresh_core) = driver.get_core(bank).await {
                        let _ = save_core_cache(
                            &self.local_root,
                            &bank.meta.id,
                            &fresh_core,
                            Timestamp::now(),
                        );
                    }
                }
                Ok(MemoryDeliverResult {
                    apply,
                    queued_to_outbox: false,
                })
            }
            Err(err) if is_remote && should_enqueue_to_outbox(&err) => {
                let secret = self
                    .get_backend_secret(&profile.meta.id)
                    .map(|s| s.expose_secret().to_owned())
                    .unwrap_or_default();
                let safe_err = sanitize_secret_text(&err.detail, &secret);
                let idem = batch
                    .idempotency_key
                    .clone()
                    .unwrap_or_else(|| format!("{session_id}:{msg_range}"));
                let _ = self.outbox.enqueue(
                    bank.meta.id.clone(),
                    profile.meta.id.clone(),
                    session_id.to_owned(),
                    msg_range.to_owned(),
                    idem,
                    MemoryOutboxPayload::Extracted(batch),
                    Some(safe_err),
                )?;
                Ok(MemoryDeliverResult {
                    apply: ApplyResult::default(),
                    queued_to_outbox: true,
                })
            }
            Err(err) => Err(err),
        }
    }

    /// Delivers a `ServerSide` raw message batch to `bank`, queuing to `local/memory_outbox.jsonl`
    /// automatically if the remote backend is transiently unreachable.
    pub async fn deliver_ingest_or_enqueue(
        &self,
        bank: &MemoryBankMeta,
        batch: IngestBatch,
    ) -> Result<MemoryDeliverResult, DuskError> {
        let profile = self.resolve_backend_profile(&bank.data.backend_id)?;
        let driver = self.build_driver(&profile, None)?;
        let is_remote = profile.data.kind != MemoryBackendKind::LocalVault;

        match driver.ingest_messages(bank, batch.clone()).await {
            Ok(apply) => Ok(MemoryDeliverResult {
                apply,
                queued_to_outbox: false,
            }),
            Err(err) if is_remote && should_enqueue_to_outbox(&err) => {
                let secret = self
                    .get_backend_secret(&profile.meta.id)
                    .map(|s| s.expose_secret().to_owned())
                    .unwrap_or_default();
                let safe_err = sanitize_secret_text(&err.detail, &secret);
                let _ = self.outbox.enqueue(
                    bank.meta.id.clone(),
                    profile.meta.id.clone(),
                    batch.session_id.clone(),
                    batch.msg_range.clone(),
                    batch.idempotency_key.clone(),
                    MemoryOutboxPayload::Ingest(batch),
                    Some(safe_err),
                )?;
                Ok(MemoryDeliverResult {
                    apply: ApplyResult::default(),
                    queued_to_outbox: true,
                })
            }
            Err(err) => Err(err),
        }
    }

    /// Flushes pending items from `local/memory_outbox.jsonl` in FIFO order.
    pub async fn flush_outbox(
        &self,
        backend_id_filter: Option<&str>,
        secret_override: Option<SecretApiKey>,
    ) -> Result<MemoryOutboxFlushReport, DuskError> {
        let pending = self.outbox.list_pending(backend_id_filter)?;
        if pending.is_empty() {
            return Ok(MemoryOutboxFlushReport {
                flushed: 0,
                failed: 0,
                remaining: self.outbox.count_pending(backend_id_filter)?,
            });
        }

        let mut delivered_ids = HashSet::new();
        let mut flushed = 0u32;
        let mut failed = 0u32;

        for item in pending {
            let bank = match self.storage.load_memory_bank_meta(&item.bank_id) {
                Ok(b) if !b.meta.deleted => b,
                _ => {
                    // Bank no longer exists: drop orphaned outbox item cleanly.
                    delivered_ids.insert(item.id);
                    continue;
                }
            };
            let profile = match self.resolve_backend_profile(&item.backend_id) {
                Ok(p) if p.data.enabled => p,
                Err(err) if err.code == DuskErrorCode::NotFound => {
                    delivered_ids.insert(item.id);
                    continue;
                }
                _ => {
                    failed = failed.saturating_add(1);
                    continue;
                }
            };
            let override_for_item = if backend_id_filter == Some(item.backend_id.as_str()) {
                secret_override.clone()
            } else {
                None
            };
            let driver = match self.build_driver(&profile, override_for_item) {
                Ok(d) => d,
                Err(err) => {
                    let _ = self.outbox.record_failure(&item.id, err.detail);
                    failed = failed.saturating_add(1);
                    continue;
                }
            };

            let send_res = match item.payload {
                MemoryOutboxPayload::Extracted(batch) => driver.apply_extracted(&bank, batch).await,
                MemoryOutboxPayload::Ingest(batch) => driver.ingest_messages(&bank, batch).await,
            };

            match send_res {
                Ok(_) => {
                    delivered_ids.insert(item.id);
                    flushed = flushed.saturating_add(1);
                }
                Err(err) => {
                    let secret = self
                        .get_backend_secret(&profile.meta.id)
                        .map(|s| s.expose_secret().to_owned())
                        .unwrap_or_default();
                    let safe_err = sanitize_secret_text(&err.detail, &secret);
                    let _ = self.outbox.record_failure(&item.id, safe_err);
                    failed = failed.saturating_add(1);
                }
            }
        }

        let _ = self.outbox.remove_ids(&delivered_ids)?;
        let remaining = self.outbox.count_pending(backend_id_filter)?;
        Ok(MemoryOutboxFlushReport {
            flushed,
            failed,
            remaining,
        })
    }
}

struct SingleBankOutcome {
    core: Option<RecalledBankCore>,
    episodes: Option<RecalledBankEpisodes>,
    warning: Option<MemoryRecallWarning>,
}

fn should_enqueue_to_outbox(err: &DuskError) -> bool {
    err.retryable
        || matches!(
            err.code,
            DuskErrorCode::NetworkError | DuskErrorCode::RateLimited
        )
}
