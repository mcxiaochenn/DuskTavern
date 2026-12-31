//! Integration tests for PR-4 remote memory backends (`http_custom`, `Mem0`, `Zep`),
//! Mobile Guardrails #1/#2/#3 (timeout fuse, Core cache fallback, offline Outbox outside
//! `local/index.db`), secret redaction, PromptBuilder memory injection, and Lag-Window extraction.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dusk_core::domain::{
    new_uuid_v7, ChatMessage, EntityMeta, ExtractionMode, HlcClock, MemoryBackendKind,
    MemoryBackendProfile, MemoryBackendProfileData, MemoryBankMeta, MemoryBankMetaData,
    MemoryMount, MemoryMountAccess, MessageRole, MessageSwipe, PresetData, Timestamp,
    CURRENT_SCHEMA_VERSION,
};
use dusk_core::engine::{build_prompt, PromptAssemblyInput, PromptMemoryContext};
use dusk_core::llm::SecretApiKey;
use dusk_core::memory::{
    parse_extracted_batch_json, select_lag_window_messages, CoreFactOp, ExtractedBatch,
    IngestBatch, IngestMessage, MemoryBackend, MemoryDegradeReason, MemoryRuntime, NewEpisodeInput,
    RecallRequest, FILE_LOCAL_MEMORY_OUTBOX,
};
use dusk_core::storage::{StorageEngine, INDEX_DB_FILE_NAME};
use serde_json::Map;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_mock_http_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(&str, &str, &str, &str) -> (u16, String, u64) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handler = Arc::new(handler);
    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let mut lines = raw.lines();
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");
                let (headers_part, body_part) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
                let (status, resp_body, delay_ms) = h(method, path, headers_part, body_part);
                if delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
                let reason = match status {
                    200 => "OK",
                    302 => "Found",
                    401 => "Unauthorized",
                    404 => "Not Found",
                    500 => "Internal Server Error",
                    _ => "OK",
                };
                let extra_hdr = if status == 302 {
                    "Location: http://evil.example/leak\r\n"
                } else {
                    ""
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\n{extra_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

fn setup_runtime() -> (
    TempDir,
    Arc<StorageEngine>,
    Arc<Mutex<HlcClock>>,
    MemoryRuntime,
) {
    let dir = TempDir::new().unwrap();
    let vault = dir.path().join("vault");
    let local = dir.path().join("local");
    let storage = Arc::new(StorageEngine::open(vault, local.clone()).unwrap());
    let clock = Arc::new(Mutex::new(HlcClock::new(
        "device-guardrail-test".to_owned(),
    )));
    let runtime = MemoryRuntime::new(Arc::clone(&storage), Arc::clone(&clock), local);
    (dir, storage, clock, runtime)
}

fn save_remote_backend_and_bank(
    storage: &StorageEngine,
    clock: &Mutex<HlcClock>,
    kind: MemoryBackendKind,
    base_url: String,
    timeout_ms: u64,
    namespace: &str,
) -> (MemoryBackendProfile, MemoryBankMeta) {
    let now = Timestamp::now();
    let b_hlc = clock
        .lock()
        .unwrap()
        .send_local(now.as_millisecond())
        .unwrap()
        .to_canonical_string();
    let mut profile = MemoryBackendProfile {
        meta: EntityMeta::new(new_uuid_v7(), b_hlc, now, ""),
        data: MemoryBackendProfileData {
            name: "测试远端记忆".to_owned(),
            kind,
            base_url: Some(base_url),
            timeout_ms,
            extra_headers: BTreeMap::new(),
            enabled: true,
        },
    };
    profile.refresh_content_hash().unwrap();
    storage.save_memory_backend(&profile).unwrap();

    let bank_hlc = clock
        .lock()
        .unwrap()
        .send_local(now.as_millisecond() + 1)
        .unwrap()
        .to_canonical_string();
    let mut bank = MemoryBankMeta {
        meta: EntityMeta::new(new_uuid_v7(), bank_hlc, now, ""),
        data: MemoryBankMetaData {
            name: "远端测试库".to_owned(),
            description: String::new(),
            backend_id: profile.meta.id.clone(),
            namespace: namespace.to_owned(),
            extraction_mode: kind.default_extraction_mode(),
            aux_provider_profile_id: None,
            aux_model_id: None,
            token_budget: 1024,
            lag_turns: 1,
            auto_extract_every_n_turns: 3,
        },
    };
    bank.refresh_content_hash().unwrap();
    storage.save_memory_bank_meta(&bank).unwrap();
    (profile, bank)
}

#[tokio::test]
async fn guardrail_1_timeout_fuse_never_blocks_prompt_assembly() {
    let (_dir, storage, clock, runtime) = setup_runtime();
    // Server deliberately stalls for 3 seconds.
    let (base_url, handle) = spawn_mock_http_server(|_m, _p, _h, _b| {
        (200, r#"{"facts":[],"items":[]}"#.to_owned(), 3000)
    })
    .await;

    let (_profile, bank) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::HttpCustom,
        base_url,
        300, // 300ms timeout fuse
        "ns-slow",
    );

    let mounts = vec![MemoryMount {
        bank_id: bank.meta.id.clone(),
        access: MemoryMountAccess::ReadWrite,
        enabled: true,
    }];

    let started = Instant::now();
    let report = runtime
        .assemble_memory_context(&mounts, "你还记得吗？", &[])
        .await;
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_millis(1200),
        "timeout fuse must abort promptly; elapsed={elapsed:?}"
    );
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].reason, MemoryDegradeReason::Timeout);
    handle.abort();
}

#[tokio::test]
async fn guardrail_2_core_cache_fallback_and_index_rebuild_isolation() {
    let (dir, storage, clock, runtime) = setup_runtime();
    let (base_url, handle) = spawn_mock_http_server(|method, path, _h, _b| {
        if method == "GET" && path.ends_with("/core") {
            (
                200,
                r#"{"facts":[{"id":"f-1","key":"user_title","content":"旅人喜欢雨夜","category":"profile","updated_at":"2026-12-31T12:00:00.000Z","deleted":false}]}"#.to_owned(),
                0,
            )
        } else if method == "POST" && path.ends_with("/recall") {
            (
                200,
                r#"{"items":[{"id":"ep-1","content":"在北港码头告别","tags":["北港"],"importance":8,"score":0.95}]}"#.to_owned(),
                0,
            )
        } else {
            (404, "{}".to_owned(), 0)
        }
    })
    .await;

    let (_profile, bank) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::HttpCustom,
        base_url,
        1500,
        "ns-cache",
    );
    let mounts = vec![MemoryMount {
        bank_id: bank.meta.id.clone(),
        access: MemoryMountAccess::ReadOnly,
        enabled: true,
    }];

    // Online call populates both live core/episodes AND writes `local/memory_cache/<bank_id>.json`.
    let online = runtime.assemble_memory_context(&mounts, "北港", &[]).await;
    assert_eq!(online.total_core_count(), 1);
    assert_eq!(online.total_episode_count(), 1);
    assert!(!online.core_blocks[0].from_cache);
    assert!(online.warnings.is_empty());

    // PromptBuilder injects `[长期核心印象]` and `[相关记忆回忆]` before chat_history.
    let mem_ctx = PromptMemoryContext::from_recall_report(&online);
    let built = build_prompt(&PromptAssemblyInput {
        preset: PresetData::default(),
        memory_context: mem_ctx,
        ..PromptAssemblyInput::default()
    })
    .unwrap();
    assert!(built.messages.iter().any(|m| m.source_tag == "memory_core"));
    assert!(built
        .messages
        .iter()
        .any(|m| m.source_tag == "memory_recall"));

    // Shut down remote server -> offline call MUST fall back to cached Core facts!
    handle.abort();
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Also verify deleting `local/index.db` does NOT destroy `local/memory_cache/<bank_id>.json`!
    let index_path = dir.path().join("local").join(INDEX_DB_FILE_NAME);
    assert!(index_path.is_file());
    fs::remove_file(&index_path).unwrap();

    let offline = runtime.assemble_memory_context(&mounts, "北港", &[]).await;
    assert_eq!(offline.total_core_count(), 1);
    assert!(offline.core_blocks[0].from_cache);
    assert_eq!(offline.core_blocks[0].facts[0].content, "旅人喜欢雨夜");
    assert!(!offline.warnings.is_empty());
}

#[tokio::test]
async fn guardrail_3_offline_outbox_survives_index_rebuild_and_flushes_idempotently() {
    let (dir, storage, clock, runtime) = setup_runtime();
    let seen_idempotency_keys: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_auth_headers: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let server_online = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let keys_clone = Arc::clone(&seen_idempotency_keys);
    let auth_clone = Arc::clone(&seen_auth_headers);
    let online_clone = Arc::clone(&server_online);

    let (base_url, handle) = spawn_mock_http_server(move |method, path, headers, _body| {
        if !online_clone.load(std::sync::atomic::Ordering::SeqCst) {
            return (503, r#"{"error":"offline"}"#.to_owned(), 0);
        }
        for line in headers.lines() {
            if let Some(val) = line
                .strip_prefix("idempotency-key:")
                .or_else(|| line.strip_prefix("Idempotency-Key:"))
            {
                keys_clone.lock().unwrap().push(val.trim().to_owned());
            }
            if let Some(val) = line
                .strip_prefix("authorization:")
                .or_else(|| line.strip_prefix("Authorization:"))
            {
                auth_clone.lock().unwrap().push(val.trim().to_owned());
            }
        }
        if method == "GET" && path == "/health" {
            return (200, r#"{"status":"ok","version":"1.0.0"}"#.to_owned(), 0);
        }
        if method == "POST" && path.ends_with("/ingest") {
            return (
                200,
                r#"{"core_upserted":1,"core_deleted":0,"episodes_added":1,"messages_ingested":0}"#
                    .to_owned(),
                0,
            );
        }
        (200, "{}".to_owned(), 0)
    })
    .await;

    let (profile, bank) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::HttpCustom,
        base_url,
        1500,
        "ns-outbox",
    );
    let mut secrets = HashMap::new();
    secrets.insert(
        profile.meta.id.clone(),
        SecretApiKey::new("sk-super-secret-token-999"),
    );
    runtime.set_backend_secrets(secrets).unwrap();

    let batch = ExtractedBatch {
        core_ops: vec![CoreFactOp::Upsert {
            id: None,
            key: "home".to_owned(),
            content: "暮光酒馆".to_owned(),
            category: "world".to_owned(),
        }],
        episodes: vec![NewEpisodeInput {
            content: "离线状态下记录的重要约定".to_owned(),
            tags: vec!["约定".to_owned()],
            importance: 9,
            source_chat_id: Some("chat-1".to_owned()),
            source_msg_id: Some("msg-5".to_owned()),
        }],
        idempotency_key: Some("chat-1:msg-1..msg-5".to_owned()),
    };

    // Server returns 503 -> write queues cleanly to `local/memory_outbox.jsonl`.
    let res1 = runtime
        .deliver_extracted_or_enqueue(&bank, "chat-1", "msg-1..msg-5", batch.clone())
        .await
        .unwrap();
    assert!(res1.queued_to_outbox);
    assert_eq!(runtime.outbox().count_pending(None).unwrap(), 1);

    // Duplicate idempotency_key enqueue does NOT duplicate outbox entry.
    let res2 = runtime
        .deliver_extracted_or_enqueue(&bank, "chat-1", "msg-1..msg-5", batch)
        .await
        .unwrap();
    assert!(res2.queued_to_outbox);
    assert_eq!(runtime.outbox().count_pending(None).unwrap(), 1);

    // Outbox file exists directly under `local/` (NOT inside `local/index.db`) and survives index rebuild.
    assert!(dir
        .path()
        .join("local")
        .join(FILE_LOCAL_MEMORY_OUTBOX)
        .is_file());
    storage.rebuild_index().unwrap();
    assert_eq!(runtime.outbox().count_pending(None).unwrap(), 1);

    // Server comes back online -> `health_check_and_flush` delivers with Idempotency-Key & Bearer auth!
    server_online.store(true, std::sync::atomic::Ordering::SeqCst);
    let (health, flush) = runtime
        .health_check_and_flush(&profile.meta.id, None)
        .await
        .unwrap();
    assert!(health.healthy);
    assert_eq!(flush.flushed, 1);
    assert_eq!(flush.remaining, 0);
    assert_eq!(
        seen_idempotency_keys.lock().unwrap().as_slice(),
        &["chat-1:msg-1..msg-5"]
    );
    assert!(seen_auth_headers
        .lock()
        .unwrap()
        .iter()
        .any(|h| h == "Bearer sk-super-secret-token-999"));
    handle.abort();
}

#[tokio::test]
async fn mem0_and_zep_adapters_and_secret_redaction_work() {
    let (_dir, storage, clock, runtime) = setup_runtime();
    let (base_url, handle) = spawn_mock_http_server(|method, path, _h, _b| {
        if method == "POST" && path == "/v1/memories/search/" {
            return (
                200,
                r#"{"results":[{"id":"m1","memory":"User loves jasmine tea","score":0.9}]}"#
                    .to_owned(),
                0,
            );
        }
        if method == "POST" && path == "/v1/memories/" {
            return (200, r#"{"results":[]}"#.to_owned(), 0);
        }
        if method == "GET" && path == "/api/v2/sessions/zep-ns/memory" {
            return (
                200,
                r#"{"facts":[{"uuid":"zf-1","fact":"Traveler carries a brass lantern"}]}"#
                    .to_owned(),
                0,
            );
        }
        if method == "GET" && path == "/health" {
            // Simulate leaking the secret back in an error body: must be redacted!
            return (401, r#"invalid key: sk-do-not-leak-me"#.to_owned(), 0);
        }
        (404, "{}".to_owned(), 0)
    })
    .await;

    // 1. Mem0 recall & ingest.
    let (m0_prof, m0_bank) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::Mem0,
        base_url.clone(),
        1500,
        "mem0-user-1",
    );
    let m0_driver = runtime
        .build_driver(&m0_prof, Some(SecretApiKey::new("mem0-secret")))
        .unwrap();
    let m0_hits = m0_driver
        .recall(
            &m0_bank,
            RecallRequest {
                query: "tea".to_owned(),
                recent_messages: Vec::new(),
                token_budget: 512,
                max_items: 5,
            },
        )
        .await
        .unwrap();
    assert_eq!(m0_hits.len(), 1);
    assert!(m0_hits[0].content.contains("jasmine tea"));

    let ingest_res = m0_driver
        .ingest_messages(
            &m0_bank,
            IngestBatch {
                session_id: "chat-m0".to_owned(),
                msg_range: "m1..m2".to_owned(),
                idempotency_key: "chat-m0:m1..m2".to_owned(),
                messages: vec![IngestMessage {
                    id: "m1".to_owned(),
                    role: MessageRole::User,
                    speaker_name: "旅人".to_owned(),
                    content: "I love jasmine tea".to_owned(),
                    created_at: Timestamp::now(),
                }],
            },
        )
        .await
        .unwrap();
    assert_eq!(ingest_res.messages_ingested, 1);

    // 2. Zep get_core.
    let (zep_prof, zep_bank) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::Zep,
        base_url.clone(),
        1500,
        "zep-ns",
    );
    let zep_driver = runtime
        .build_driver(&zep_prof, Some(SecretApiKey::new("zep-secret")))
        .unwrap();
    let zep_core = zep_driver.get_core(&zep_bank).await.unwrap();
    assert_eq!(zep_core.len(), 1);
    assert!(zep_core[0].content.contains("brass lantern"));

    // 3. Secret redaction on 401 error body.
    let (hc_prof, _) = save_remote_backend_and_bank(
        &storage,
        &clock,
        MemoryBackendKind::HttpCustom,
        base_url,
        1500,
        "ns-err",
    );
    let hc_driver = runtime
        .build_driver(&hc_prof, Some(SecretApiKey::new("sk-do-not-leak-me")))
        .unwrap();
    let err = hc_driver.health_check().await.unwrap_err();
    assert!(
        !err.detail.contains("sk-do-not-leak-me"),
        "secret leaked into error detail: {}",
        err.detail
    );
    handle.abort();
}

#[test]
fn lag_window_skips_latest_unstable_turn_and_extract_parser_handles_fences() {
    let now = Timestamp::now();
    let make_msg = |id: &str, role: MessageRole, text: &str| ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: id.to_owned(),
        parent_id: None,
        rev: 1,
        hlc: "1766100000000-0000-aaaaaaaa".to_owned(),
        created_at: now,
        updated_at: now,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role,
        speaker_id: None,
        speaker_name: "Test".to_owned(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: "s1".to_owned(),
            content: text.to_owned(),
            reasoning: None,
            model: None,
            token_count: None,
            created_at: now,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };

    let branch = vec![
        make_msg("m1", MessageRole::User, "Turn 1 user"),
        make_msg("m2", MessageRole::Assistant, "Turn 1 AI"),
        make_msg("m3", MessageRole::User, "Turn 2 user (unstable)"),
        make_msg("m4", MessageRole::Assistant, "Turn 2 AI (being swiped)"),
    ];

    // lag_turns = 1 skips m3 & m4, selecting only finalized m1..m2!
    let sel = select_lag_window_messages("chat-1", &branch, 1, 20, None).expect("lag window");
    assert_eq!(sel.messages.len(), 2);
    assert_eq!(sel.msg_range, "m1..m2");
    assert_eq!(sel.idempotency_key, "chat-1:m1..m2");

    // Once m2 is recorded as cursor, re-running with lag_turns=1 selects nothing.
    assert!(select_lag_window_messages("chat-1", &branch, 1, 20, Some("m2")).is_none());

    // Parser strips <think> blocks and markdown fences cleanly.
    let raw_llm = "<think>let me think</think>\n```json\n{\"core_ops\":[{\"op\":\"upsert\",\"id\":null,\"key\":\"pet\",\"content\":\"养了一只黑猫\",\"category\":\"profile\"}],\"episodes\":[{\"content\":\"约定明天去港口\",\"tags\":[\"港口\"],\"importance\":8}]}\n```";
    let parsed = parse_extracted_batch_json(raw_llm, "chat-1", "m2", "chat-1:m1..m2").unwrap();
    assert_eq!(parsed.core_ops.len(), 1);
    assert_eq!(parsed.episodes.len(), 1);
    assert_eq!(parsed.episodes[0].importance, 8);
    assert_eq!(parsed.idempotency_key.as_deref(), Some("chat-1:m1..m2"));
}
