//! Lag-Window long-term memory extraction pipeline (`ClientSide` Aux Model + `ServerSide` ingest).
//!
//! Key safety properties:
//! - **Lag Window**: skips the newest `lag_turns` completed turns (default `1`) so a reply the
//!   user is still swiping, editing, or regenerating never pollutes long-term memory.
//! - **Single-Writer Enforcement**: only writes to the single enabled `ReadWrite` mounted bank
//!   (`1 R/W + N R/O`).
//! - **Usage Accountability**: client-side Aux Model calls are logged to `local/usage/` with
//!   `kind = "memory_extract"`.
//! - **Offline Resilience**: remote delivery failures automatically queue into `local/memory_outbox.jsonl`
//!   with deterministic `idempotency_key = <chat_id>:<first_msg_id>..=<last_msg_id>`.

use std::time::Instant;

use serde::Deserialize;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::domain::{
    ChatMessage, CoreFact, DuskError, DuskErrorCode, ExtractionMode, MemoryBankMeta, MemoryMount,
    MemoryMountAccess, MessageRole, SamplingParams,
};
use crate::engine::prompt_build::{AssembledMessage, PromptRole};
use crate::engine::tokenizer::estimate_tokens;
use crate::llm::{stream_llm, LlmProviderKind, LlmRequest, LlmStreamChunk, SecretApiKey};
use crate::memory::backend::{
    ApplyResult, CoreFactOp, ExtractedBatch, IngestBatch, IngestMessage, NewEpisodeInput,
};
use crate::memory::cache::{get_extract_cursor, set_extract_cursor};
use crate::memory::runtime::{MemoryDeliverResult, MemoryRuntime};
use crate::storage::usage_ledger::{record_usage, UsageRecordInput};

const MAX_EXTRACTION_MESSAGES: usize = 24;
const EXTRACTION_MAX_RESPONSE_TOKENS: u32 = 1024;

/// Finalized slice of messages selected by the Lag-Window algorithm.
#[derive(Debug, Clone)]
pub struct LagWindowSelection<'a> {
    pub messages: Vec<&'a ChatMessage>,
    pub msg_range: String,
    pub idempotency_key: String,
    pub last_msg_id: String,
}

/// Selects finalized active-branch messages eligible for memory extraction.
///
/// - Filters out soft-deleted and hidden (`extra["hidden"] == true`) messages.
/// - Drops the trailing `lag_turns` user/assistant turn pairs (`lag_turns * 2` messages,
///   capped so manual extraction with `lag_turns = 0` includes everything).
/// - Starts strictly after `already_covered_msg_id` when present on the active branch.
pub fn select_lag_window_messages<'a>(
    chat_id: &str,
    active_branch: &'a [ChatMessage],
    lag_turns: u32,
    max_messages: usize,
    already_covered_msg_id: Option<&str>,
) -> Option<LagWindowSelection<'a>> {
    let visible: Vec<&ChatMessage> = active_branch
        .iter()
        .filter(|m| !m.deleted && !m.is_hidden())
        .filter(|m| {
            m.active_swipe_ref()
                .is_some_and(|s| !s.content.trim().is_empty())
        })
        .collect();

    let drop_tail = (lag_turns as usize).saturating_mul(2);
    if visible.len() <= drop_tail {
        return None;
    }
    let finalized_end = visible.len() - drop_tail;
    let finalized = &visible[..finalized_end];
    if finalized.is_empty() {
        return None;
    }

    let start_idx = match already_covered_msg_id {
        Some(cursor_id) => match finalized.iter().position(|m| m.id == cursor_id) {
            Some(pos) => pos + 1,
            None => {
                // Cursor may belong to a parallel branch; only take the recent bounded tail.
                finalized.len().saturating_sub(max_messages.max(1))
            }
        },
        None => finalized.len().saturating_sub(max_messages.max(1)),
    };

    if start_idx >= finalized.len() {
        return None;
    }

    let mut slice = &finalized[start_idx..];
    let limit = max_messages.max(1);
    if slice.len() > limit {
        slice = &slice[slice.len() - limit..];
    }

    let first_id = slice.first()?.id.clone();
    let last_id = slice.last()?.id.clone();
    let msg_range = format!("{first_id}..{last_id}");
    let idempotency_key = format!("{chat_id}:{msg_range}");

    Some(LagWindowSelection {
        messages: slice.to_vec(),
        msg_range,
        idempotency_key,
        last_msg_id: last_id,
    })
}

/// Finds the single enabled `ReadWrite` mounted bank ID from `mounts`.
pub fn find_primary_writable_bank_id(mounts: &[MemoryMount]) -> Option<&str> {
    mounts
        .iter()
        .find(|m| m.enabled && m.access == MemoryMountAccess::ReadWrite)
        .map(|m| m.bank_id.as_str())
}

/// Builds the structured JSON extraction prompt sent to the auxiliary model.
pub fn build_extraction_prompt(
    existing_core: &[CoreFact],
    messages: &[&ChatMessage],
    char_name: &str,
    user_name: &str,
) -> Vec<AssembledMessage> {
    let mut existing_block = String::new();
    if existing_core.is_empty() {
        existing_block.push_str("（当前暂无核心印象记录）");
    } else {
        for fact in existing_core {
            existing_block.push_str(&format!(
                "- [id={}] ({}) {}: {}\n",
                fact.id, fact.category, fact.key, fact.content
            ));
        }
    }

    let mut transcript = String::new();
    for msg in messages {
        let Some(swipe) = msg.active_swipe_ref() else {
            continue;
        };
        let speaker = if !msg.speaker_name.trim().is_empty() {
            msg.speaker_name.as_str()
        } else {
            match msg.role {
                MessageRole::User => user_name,
                MessageRole::Assistant => char_name,
                MessageRole::System => "系统",
            }
        };
        transcript.push_str(&format!("{speaker}: {}\n", swipe.content.trim()));
    }

    let system_prompt = "你是长期记忆整理助手。请从给定对话片段中提取值得长期保留的信息，\
严格仅输出一个合法 JSON 对象，不要包含额外解释文字。\n\
JSON 格式：\n\
{\n\
  \"core_ops\": [\n\
    {\"op\": \"upsert\", \"id\": null, \"key\": \"简短英文或中文键名\", \"content\": \"一句话长期稳定事实/偏好/关系\", \"category\": \"profile|relationship|preference|world|general\"},\n\
    {\"op\": \"delete\", \"id\": \"已过时的核心印象id\"}\n\
  ],\n\
  \"episodes\": [\n\
    {\"content\": \"客观精炼的事件回忆摘要\", \"tags\": [\"关键词1\", \"关键词2\"], \"importance\": 7}\n\
  ]\n\
}\n\
规则：\n\
1. 仅记录明确发生的事实、重要约定、人物关系变化或长期偏好；不要记录寒暄或无意义过渡。\n\
2. 若没有新的核心印象或事件，返回空数组 []。\n\
3. importance 为 1 到 10 的整数（10 最重要）。";

    let user_prompt = format!(
        "当前已有核心印象：\n{existing_block}\n\n待提取的已定稿对话片段：\n{transcript}\n请输出 JSON："
    );

    vec![
        AssembledMessage {
            role: PromptRole::System,
            content: system_prompt.to_owned(),
            source_tag: "memory_extract_system".to_owned(),
        },
        AssembledMessage {
            role: PromptRole::User,
            content: user_prompt,
            source_tag: "memory_extract_input".to_owned(),
        },
    ]
}

#[derive(Deserialize)]
struct RawExtractedJson {
    #[serde(default)]
    core_ops: Vec<CoreFactOp>,
    #[serde(default)]
    episodes: Vec<RawEpisodeJson>,
}

#[derive(Deserialize)]
struct RawEpisodeJson {
    content: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default = "default_raw_importance")]
    importance: u8,
}

fn default_raw_importance() -> u8 {
    5
}

/// Strips optional `<think>...</think>` blocks and markdown code fences before parsing JSON.
pub fn parse_extracted_batch_json(
    raw: &str,
    chat_id: &str,
    last_msg_id: &str,
    idempotency_key: &str,
) -> Result<ExtractedBatch, DuskError> {
    let stripped_think = strip_think_blocks(raw);
    let trimmed = stripped_think.trim();
    let json_slice = extract_json_object_slice(trimmed).ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.memory.invalid_extract_json",
            "auxiliary model did not return a valid JSON object for memory extraction",
            false,
        )
    })?;

    let parsed: RawExtractedJson = serde_json::from_str(json_slice).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.memory.invalid_extract_json",
            format!("failed to parse extracted memory JSON: {err}"),
            false,
        )
    })?;

    let episodes = parsed
        .episodes
        .into_iter()
        .filter(|e| !e.content.trim().is_empty())
        .map(|e| NewEpisodeInput {
            content: e.content.trim().to_owned(),
            tags: e.tags,
            importance: e.importance.clamp(1, 10),
            source_chat_id: Some(chat_id.to_owned()),
            source_msg_id: Some(last_msg_id.to_owned()),
        })
        .collect();

    Ok(ExtractedBatch {
        core_ops: parsed.core_ops,
        episodes,
        idempotency_key: Some(idempotency_key.to_owned()),
    })
}

fn strip_think_blocks(raw: &str) -> String {
    let mut out = raw.to_owned();
    while let Some(start) = out.find("<think>") {
        if let Some(rel_end) = out[start..].find("</think>") {
            let end = start + rel_end + "</think>".len();
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out
}

fn extract_json_object_slice(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    if end < start {
        return None;
    }
    Some(&s[start..=end])
}

/// Transient LLM credentials for client-side memory extraction.
pub struct AuxLlmCredentials {
    pub provider: LlmProviderKind,
    pub base_url: String,
    pub api_key: SecretApiKey,
    pub model_id: String,
}

/// Outcome returned by [`run_bank_memory_extraction`].
#[derive(Debug, Clone, Default)]
pub struct MemoryExtractionOutcome {
    pub bank_id: String,
    pub extracted_messages: u32,
    pub apply: ApplyResult,
    pub queued_to_outbox: bool,
    pub skipped_reason: Option<String>,
}

/// Executes lag-window (or manual `lag_turns = 0`) extraction for a chat's writable memory bank.
#[allow(clippy::too_many_arguments)]
pub async fn run_bank_memory_extraction(
    runtime: &MemoryRuntime,
    bank: &MemoryBankMeta,
    chat_id: &str,
    character_id: &str,
    char_name: &str,
    user_name: &str,
    active_branch: &[ChatMessage],
    force_ignore_lag: bool,
    aux_llm: Option<AuxLlmCredentials>,
    cancel: CancellationToken,
) -> Result<MemoryExtractionOutcome, DuskError> {
    let cursor = get_extract_cursor(runtime.local_root(), chat_id, &bank.meta.id)?;
    let effective_lag = if force_ignore_lag {
        0
    } else {
        bank.data.lag_turns
    };
    let Some(selection) = select_lag_window_messages(
        chat_id,
        active_branch,
        effective_lag,
        MAX_EXTRACTION_MESSAGES,
        cursor.as_deref(),
    ) else {
        return Ok(MemoryExtractionOutcome {
            bank_id: bank.meta.id.clone(),
            skipped_reason: Some("no_finalized_messages".to_owned()),
            ..MemoryExtractionOutcome::default()
        });
    };

    let extracted_messages = u32::try_from(selection.messages.len()).unwrap_or(u32::MAX);
    let profile = runtime.resolve_backend_profile(&bank.data.backend_id)?;
    let caps = MemoryRuntime::capabilities_for_kind(profile.data.kind);

    // Effective mode: ServerSide backends (Mem0 / Zep) always use ServerSide ingest;
    // HttpCustom honors bank.data.extraction_mode; LocalVault always uses ClientSide.
    let effective_mode = match profile.data.kind {
        crate::domain::MemoryBackendKind::LocalVault => ExtractionMode::ClientSide,
        crate::domain::MemoryBackendKind::Mem0 | crate::domain::MemoryBackendKind::Zep => {
            ExtractionMode::ServerSide
        }
        crate::domain::MemoryBackendKind::HttpCustom => bank.data.extraction_mode,
    };

    let deliver: MemoryDeliverResult = match effective_mode {
        ExtractionMode::ServerSide => {
            let ingest_msgs: Vec<IngestMessage> = selection
                .messages
                .iter()
                .filter_map(|m| {
                    let sw = m.active_swipe_ref()?;
                    Some(IngestMessage {
                        id: m.id.clone(),
                        role: m.role,
                        speaker_name: m.speaker_name.clone(),
                        content: sw.content.clone(),
                        created_at: m.created_at,
                    })
                })
                .collect();
            let batch = IngestBatch {
                session_id: chat_id.to_owned(),
                msg_range: selection.msg_range.clone(),
                idempotency_key: selection.idempotency_key.clone(),
                messages: ingest_msgs,
            };
            runtime.deliver_ingest_or_enqueue(bank, batch).await?
        }
        ExtractionMode::ClientSide => {
            let creds = aux_llm.ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.missing_aux_llm",
                    "client_side memory extraction requires auxiliary or main LLM credentials",
                    false,
                )
            })?;

            // Load existing core facts (best-effort) so the Aux Model can update/delete cleanly.
            let existing_core = if caps.supports_core_memory {
                match runtime.build_driver(&profile, None) {
                    Ok(driver) => driver.get_core(bank).await.unwrap_or_default(),
                    Err(_) => Vec::new(),
                }
            } else {
                Vec::new()
            };

            let prompt_msgs =
                build_extraction_prompt(&existing_core, &selection.messages, char_name, user_name);
            let est_prompt_tokens: u32 = prompt_msgs
                .iter()
                .map(|m| estimate_tokens(&m.content))
                .sum();

            let llm_req = LlmRequest {
                provider: creds.provider,
                base_url: creds.base_url.clone(),
                api_key: creds.api_key,
                model_id: creds.model_id.clone(),
                messages: prompt_msgs,
                sampling: SamplingParams {
                    temperature: Some(0.2),
                    top_p: Some(0.9),
                    ..SamplingParams::default()
                },
                max_response_tokens: EXTRACTION_MAX_RESPONSE_TOKENS,
                reasoning: None,
            };

            let started = Instant::now();
            let (tx, mut rx) = mpsc::channel::<LlmStreamChunk>(64);
            let stream_task = tokio::spawn(stream_llm(llm_req, cancel, tx));

            let mut collected = String::new();
            let mut prompt_tokens = est_prompt_tokens;
            let mut completion_tokens = 0u32;
            let mut cached_prompt_tokens = 0u32;
            let mut reasoning_tokens = 0u32;
            let mut exact_usage = false;

            while let Some(chunk) = rx.recv().await {
                match chunk {
                    LlmStreamChunk::ContentDelta(d) => collected.push_str(&d),
                    LlmStreamChunk::ReasoningDelta(_) => {}
                    LlmStreamChunk::Usage {
                        prompt_tokens: p,
                        completion_tokens: c,
                        cached_prompt_tokens: cp,
                        reasoning_tokens: rt,
                    } => {
                        prompt_tokens = p;
                        completion_tokens = c;
                        exact_usage = true;
                        if let Some(cp_val) = cp {
                            cached_prompt_tokens = cp_val;
                        }
                        if let Some(rt_val) = rt {
                            reasoning_tokens = rt_val;
                        }
                    }
                    LlmStreamChunk::Done => break,
                }
            }

            let llm_res = stream_task.await.map_err(|err| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.memory.extract_join_failed",
                    format!("memory extraction task join failed: {err}"),
                    false,
                )
            })?;
            let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            if !exact_usage {
                completion_tokens = estimate_tokens(&collected);
            }

            let outcome_str = match &llm_res {
                Ok(()) => "ok",
                Err(e) if e.code == DuskErrorCode::Cancelled => "cancelled",
                Err(_) => "error",
            };
            let _ = record_usage(
                runtime.local_root(),
                UsageRecordInput {
                    chat_id: chat_id.to_owned(),
                    character_id: character_id.to_owned(),
                    message_id: selection.last_msg_id.clone(),
                    swipe_id: String::new(),
                    kind: "memory_extract".to_owned(),
                    provider: format!("{:?}", creds.provider).to_lowercase(),
                    provider_profile_id: bank
                        .data
                        .aux_provider_profile_id
                        .clone()
                        .unwrap_or_default(),
                    base_url: creds.base_url,
                    model_id: creds.model_id,
                    prompt_tokens,
                    completion_tokens,
                    cached_prompt_tokens,
                    reasoning_tokens,
                    estimated: !exact_usage,
                    outcome: outcome_str.to_owned(),
                    latency_ms,
                },
            );
            llm_res?;

            let batch = parse_extracted_batch_json(
                &collected,
                chat_id,
                &selection.last_msg_id,
                &selection.idempotency_key,
            )?;
            if batch.core_ops.is_empty() && batch.episodes.is_empty() {
                let _ = set_extract_cursor(
                    runtime.local_root(),
                    chat_id,
                    &bank.meta.id,
                    &selection.last_msg_id,
                );
                return Ok(MemoryExtractionOutcome {
                    bank_id: bank.meta.id.clone(),
                    extracted_messages,
                    apply: ApplyResult::default(),
                    queued_to_outbox: false,
                    skipped_reason: Some("nothing_to_store".to_owned()),
                });
            }

            runtime
                .deliver_extracted_or_enqueue(bank, chat_id, &selection.msg_range, batch)
                .await?
        }
    };

    let _ = set_extract_cursor(
        runtime.local_root(),
        chat_id,
        &bank.meta.id,
        &selection.last_msg_id,
    );

    Ok(MemoryExtractionOutcome {
        bank_id: bank.meta.id.clone(),
        extracted_messages,
        apply: deliver.apply,
        queued_to_outbox: deliver.queued_to_outbox,
        skipped_reason: None,
    })
}
