//! Integration tests for PR-3: 4-layer long-term memory domain models, `1 R/W + N R/O`
//! mount validation, `LocalVaultBackend` (Core Memory + SQLite FTS5 + CJK bigram recall),
//! and lossless `local/index.db` schema v2 rebuild.

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex};

use dusk_core::domain::{
    new_uuid_v7, resolve_effective_mounts, validate_memory_mounts, validate_non_secret_headers,
    Character, CharacterData, ChatMeta, ChatMetaData, CoreFact, DuskErrorCode, EntityMeta,
    ExtractionMode, HlcClock, MemoryBackendKind, MemoryBackendProfile, MemoryBackendProfileData,
    MemoryBankMeta, MemoryBankMetaData, MemoryCoreDoc, MemoryEpisode, MemoryMount,
    MemoryMountAccess, Timestamp, BUILTIN_LOCAL_VAULT_BACKEND_ID, CURRENT_SCHEMA_VERSION,
    DEFAULT_MEMORY_TIMEOUT_MS,
};
use dusk_core::engine::tokenizer::estimate_tokens;
use dusk_core::memory::{
    CoreFactOp, EntryFilter, EntryKind, EntryMutation, ExtractedBatch, LocalVaultBackend,
    MemoryBackend, NewEpisodeInput, RecallRequest,
};
use dusk_core::storage::{StorageEngine, INDEX_DB_FILE_NAME, INDEX_SCHEMA_VERSION};
use tempfile::TempDir;

fn open_test_storage() -> (TempDir, Arc<StorageEngine>, Arc<Mutex<HlcClock>>) {
    let dir = TempDir::new().expect("tempdir");
    let vault = dir.path().join("vault");
    let local = dir.path().join("local");
    let storage = Arc::new(StorageEngine::open(vault, local).expect("open storage"));
    let clock = Arc::new(Mutex::new(HlcClock::new("device-memory-test-1".to_owned())));
    (dir, storage, clock)
}

fn create_local_bank(
    storage: &StorageEngine,
    clock: &Mutex<HlcClock>,
    name: &str,
) -> MemoryBankMeta {
    let now = Timestamp::now();
    let hlc = clock
        .lock()
        .unwrap()
        .send_local(now.as_millisecond())
        .unwrap()
        .to_canonical_string();
    let id = new_uuid_v7();
    let data = MemoryBankMetaData {
        name: name.to_owned(),
        description: "Test local memory bank".to_owned(),
        backend_id: BUILTIN_LOCAL_VAULT_BACKEND_ID.to_owned(),
        namespace: String::new(),
        extraction_mode: ExtractionMode::ClientSide,
        aux_provider_profile_id: None,
        aux_model_id: None,
        token_budget: 1024,
        lag_turns: 1,
        auto_extract_every_n_turns: 3,
    };
    let mut entity = MemoryBankMeta {
        meta: EntityMeta::new(id, hlc, now, ""),
        data,
    };
    entity.refresh_content_hash().unwrap();
    storage.save_memory_bank_meta(&entity).unwrap();
    entity
}

#[test]
fn mount_validator_enforces_single_read_write_and_unique_banks() {
    // 1 R/W + 2 R/O is valid.
    let valid = vec![
        MemoryMount {
            bank_id: "bank-a".to_owned(),
            access: MemoryMountAccess::ReadWrite,
            enabled: true,
        },
        MemoryMount {
            bank_id: "bank-b".to_owned(),
            access: MemoryMountAccess::ReadOnly,
            enabled: true,
        },
        MemoryMount {
            bank_id: "bank-c".to_owned(),
            access: MemoryMountAccess::ReadWrite,
            enabled: false, // disabled R/W does not violate guardrail
        },
    ];
    validate_memory_mounts(&valid).expect("1 active R/W + N R/O should pass");

    // 2 enabled R/W must be rejected.
    let dual_rw = vec![
        MemoryMount {
            bank_id: "bank-a".to_owned(),
            access: MemoryMountAccess::ReadWrite,
            enabled: true,
        },
        MemoryMount {
            bank_id: "bank-b".to_owned(),
            access: MemoryMountAccess::ReadWrite,
            enabled: true,
        },
    ];
    let err = validate_memory_mounts(&dual_rw).expect_err("2 enabled R/W must fail");
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
    assert_eq!(err.message_key, "error.memory.multiple_read_write_mounts");

    // Duplicate bank_id must be rejected.
    let dup = vec![
        MemoryMount {
            bank_id: "bank-a".to_owned(),
            access: MemoryMountAccess::ReadWrite,
            enabled: true,
        },
        MemoryMount {
            bank_id: "bank-a".to_owned(),
            access: MemoryMountAccess::ReadOnly,
            enabled: true,
        },
    ];
    let dup_err = validate_memory_mounts(&dup).expect_err("duplicate bank_id must fail");
    assert_eq!(dup_err.message_key, "error.memory.duplicate_mount");

    // Session override wins over character defaults (including empty override = disable all).
    let override_empty: Vec<MemoryMount> = Vec::new();
    assert!(resolve_effective_mounts(Some(&override_empty), &valid).is_empty());
    assert_eq!(resolve_effective_mounts(None, &valid).len(), 3);
}

#[test]
fn backend_profile_rejects_secret_headers_and_invalid_urls() {
    let mut bad_headers = BTreeMap::new();
    bad_headers.insert("Authorization".to_owned(), "Bearer sk-leak".to_owned());
    let err = validate_non_secret_headers(&bad_headers).expect_err("secret header must fail");
    assert_eq!(err.message_key, "error.memory.secret_header_disallowed");

    let mut x_api = BTreeMap::new();
    x_api.insert("X-Api-Key".to_owned(), "secret".to_owned());
    assert!(validate_non_secret_headers(&x_api).is_err());

    let mut good_headers = BTreeMap::new();
    good_headers.insert("X-Client-App".to_owned(), "DuskTavern".to_owned());
    validate_non_secret_headers(&good_headers).expect("non-secret header should pass");

    let bad_remote = MemoryBackendProfileData {
        name: "My NAS".to_owned(),
        kind: MemoryBackendKind::HttpCustom,
        base_url: Some("ftp://invalid".to_owned()),
        timeout_ms: DEFAULT_MEMORY_TIMEOUT_MS,
        extra_headers: good_headers.clone(),
        enabled: true,
    };
    assert_eq!(
        bad_remote.validate().unwrap_err().message_key,
        "error.memory.invalid_base_url"
    );

    let good_remote = MemoryBackendProfileData {
        name: "My NAS".to_owned(),
        kind: MemoryBackendKind::HttpCustom,
        base_url: Some("https://nas.local:8443".to_owned()),
        timeout_ms: DEFAULT_MEMORY_TIMEOUT_MS,
        extra_headers: good_headers,
        enabled: true,
    };
    good_remote.validate().expect("valid remote profile");

    let builtin = MemoryBackendProfile::builtin_local_vault();
    assert_eq!(builtin.meta.id, BUILTIN_LOCAL_VAULT_BACKEND_ID);
    assert_eq!(builtin.data.kind, MemoryBackendKind::LocalVault);
}

#[tokio::test]
async fn local_vault_backend_core_episodes_recall_and_budget() {
    let (_dir, storage, clock) = open_test_storage();
    let bank = create_local_bank(&storage, &clock, "艾琳专属记忆库");
    let backend = LocalVaultBackend::new(Arc::clone(&storage), Arc::clone(&clock));

    let caps = backend.capabilities();
    assert_eq!(caps.extraction_mode, ExtractionMode::ClientSide);
    assert!(caps.supports_core_memory);
    assert!(caps.supports_manual_edit);
    assert!(caps.supports_batch_sync);

    let health = backend.health_check().await.expect("health check");
    assert!(health.healthy);

    // Apply extracted batch (Core + Episodes in both Chinese and English).
    let apply = backend
        .apply_extracted(
            &bank,
            ExtractedBatch {
                core_ops: vec![
                    CoreFactOp::Upsert {
                        id: None,
                        key: "user_title".to_owned(),
                        content: "用户自称旅人，常在雨夜来暮光酒馆".to_owned(),
                        category: "profile".to_owned(),
                    },
                    CoreFactOp::Upsert {
                        id: None,
                        key: "favorite_drink".to_owned(),
                        content: "艾琳最喜欢调配琥珀蜜酒".to_owned(),
                        category: "preference".to_owned(),
                    },
                ],
                episodes: vec![
                    NewEpisodeInput {
                        content: "在暮光酒馆的壁炉旁，艾琳送给了旅人一枚旧黄铜怀表作为信物。"
                            .to_owned(),
                        tags: vec!["怀表".to_owned(), "信物".to_owned()],
                        importance: 9,
                        source_chat_id: Some("chat-01".to_owned()),
                        source_msg_id: Some("msg-10".to_owned()),
                    },
                    NewEpisodeInput {
                        content: "两人约定下周满月时一起乘船前往北港寻找失落的星图。".to_owned(),
                        tags: vec!["北港".to_owned(), "星图".to_owned()],
                        importance: 8,
                        source_chat_id: Some("chat-01".to_owned()),
                        source_msg_id: Some("msg-20".to_owned()),
                    },
                    NewEpisodeInput {
                        content: "The tavern cellar stores vintage amber mead from Dusk Harbor."
                            .to_owned(),
                        tags: vec!["mead".to_owned(), "cellar".to_owned()],
                        importance: 6,
                        source_chat_id: Some("chat-01".to_owned()),
                        source_msg_id: Some("msg-30".to_owned()),
                    },
                ],
                idempotency_key: Some("chat-01:10..30".to_owned()),
            },
        )
        .await
        .expect("apply_extracted");
    assert_eq!(apply.core_upserted, 2);
    assert_eq!(apply.episodes_added, 3);

    // Core Memory retrieval.
    let core = backend.get_core(&bank).await.expect("get_core");
    assert_eq!(core.len(), 2);

    // Chinese unsegmented query recall (pure local FTS5 + CJK bigram, zero external API).
    let zh_hits = backend
        .recall(
            &bank,
            RecallRequest {
                query: "你还记得那枚黄铜怀表吗？".to_owned(),
                recent_messages: Vec::new(),
                token_budget: 512,
                max_items: 5,
            },
        )
        .await
        .expect("zh recall");
    assert!(
        !zh_hits.is_empty(),
        "Chinese recall must hit matching episode"
    );
    assert!(
        zh_hits[0].content.contains("黄铜怀表"),
        "Top hit should be the pocket watch episode, got: {}",
        zh_hits[0].content
    );

    // English FTS5 BM25 query recall.
    let en_hits = backend
        .recall(
            &bank,
            RecallRequest {
                query: "vintage amber mead".to_owned(),
                recent_messages: Vec::new(),
                token_budget: 512,
                max_items: 5,
            },
        )
        .await
        .expect("en recall");
    assert_eq!(en_hits.len(), 1);
    assert!(en_hits[0].content.contains("amber mead"));

    // Token budget strictly truncates results.
    let tight_budget = estimate_tokens(&zh_hits[0].content).saturating_add(2);
    let budgeted_hits = backend
        .recall(
            &bank,
            RecallRequest {
                query: "旅人 怀表 北港 星图".to_owned(),
                recent_messages: Vec::new(),
                token_budget: tight_budget,
                max_items: 5,
            },
        )
        .await
        .expect("budgeted recall");
    let total_tokens: u32 = budgeted_hits
        .iter()
        .map(|h| estimate_tokens(&h.content))
        .sum();
    assert!(
        total_tokens <= tight_budget,
        "recalled tokens {total_tokens} exceeded budget {tight_budget}"
    );

    // Manual edit & delete via `list_entries` / `mutate_entry`.
    let page = backend
        .list_entries(
            &bank,
            EntryFilter {
                kind: None,
                query: None,
                limit: 20,
                offset: 0,
            },
        )
        .await
        .expect("list_entries");
    assert_eq!(page.total_core, 2);
    assert_eq!(page.total_episodes, 3);

    let fact_id = page.core_facts[0].id.clone();
    backend
        .mutate_entry(&bank, EntryMutation::DeleteCore { id: fact_id })
        .await
        .expect("delete core");
    let ep_id = page.episodes[0].id.clone();
    backend
        .mutate_entry(&bank, EntryMutation::DeleteEpisode { id: ep_id })
        .await
        .expect("delete episode");

    let after_del = backend
        .list_entries(&bank, EntryFilter::default())
        .await
        .expect("list after delete");
    assert_eq!(after_del.total_core, 1);
    assert_eq!(after_del.total_episodes, 2);

    // Verify filter by kind & query.
    let filtered = backend
        .list_entries(
            &bank,
            EntryFilter {
                kind: Some(EntryKind::Episode),
                query: Some("北港".to_owned()),
                limit: 10,
                offset: 0,
            },
        )
        .await
        .expect("filtered episodes");
    assert!(filtered.core_facts.is_empty());
    assert!(filtered.episodes.iter().all(|e| e.content.contains("北港")));
}

#[test]
fn index_db_schema_v2_rebuilds_memory_tables_losslessly_from_vault() {
    assert_eq!(INDEX_SCHEMA_VERSION, 2);
    let dir = TempDir::new().expect("tempdir");
    let vault_dir = dir.path().join("vault");
    let local_dir = dir.path().join("local");

    let bank_id;
    {
        let storage = StorageEngine::open(vault_dir.clone(), local_dir.clone()).unwrap();
        let clock = Mutex::new(HlcClock::new("device-rebuild-test".to_owned()));
        let now = Timestamp::now();

        // Save a remote backend profile.
        let b_hlc = clock
            .lock()
            .unwrap()
            .send_local(now.as_millisecond())
            .unwrap()
            .to_canonical_string();
        let mut backend_entity = MemoryBackendProfile {
            meta: EntityMeta::new(new_uuid_v7(), b_hlc, now, ""),
            data: MemoryBackendProfileData {
                name: "家庭 NAS".to_owned(),
                kind: MemoryBackendKind::HttpCustom,
                base_url: Some("https://nas.example.test".to_owned()),
                timeout_ms: 1500,
                extra_headers: BTreeMap::new(),
                enabled: true,
            },
        };
        backend_entity.refresh_content_hash().unwrap();
        storage.save_memory_backend(&backend_entity).unwrap();

        // Save a bank + core + episode.
        let bank = create_local_bank(&storage, &clock, "主线记忆");
        bank_id = bank.meta.id.clone();

        let c_hlc = clock
            .lock()
            .unwrap()
            .send_local(now.as_millisecond())
            .unwrap()
            .to_canonical_string();
        let mut core = MemoryCoreDoc::new_empty(&bank_id, c_hlc, now).unwrap();
        core.data.facts.push(CoreFact {
            id: new_uuid_v7(),
            key: "secret_base".to_owned(),
            content: "旧灯塔地下室是秘密据点".to_owned(),
            category: "world".to_owned(),
            updated_at: now,
            deleted: false,
        });
        core.refresh_content_hash().unwrap();
        storage.save_memory_core_doc(&core).unwrap();

        let e_hlc = clock
            .lock()
            .unwrap()
            .send_local(now.as_millisecond())
            .unwrap()
            .to_canonical_string();
        let mut ep = MemoryEpisode {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: new_uuid_v7(),
            rev: 1,
            hlc: e_hlc,
            created_at: now,
            updated_at: now,
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
            content: "Discovered lantern key inside the old lighthouse cellar.".to_owned(),
            tags: vec!["lighthouse".to_owned()],
            importance: 8,
            source_chat_id: None,
            source_msg_id: None,
        };
        ep.refresh_content_hash().unwrap();
        storage.append_memory_episode(&bank_id, &ep).unwrap();
    }

    // Delete `local/index.db` completely to verify 100% lossless rebuild from `vault/`.
    fs::remove_file(local_dir.join(INDEX_DB_FILE_NAME)).expect("delete index.db");

    let reopened = StorageEngine::open(vault_dir, local_dir).expect("reopen & rebuild");
    let backends = reopened.list_memory_backends_index(false).unwrap();
    assert_eq!(backends.len(), 1);
    assert_eq!(backends[0].name, "家庭 NAS");

    let banks = reopened.list_memory_banks_index(None, false).unwrap();
    assert_eq!(banks.len(), 1);
    assert_eq!(banks[0].id, bank_id);
    assert_eq!(banks[0].core_count, 1);
    assert_eq!(banks[0].episode_count, 1);

    let hits = reopened
        .search_memory_episodes_fts(&bank_id, "lighthouse cellar", 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].content.contains("lantern key"));
}

#[test]
fn secret_headers_url_credentials_and_path_traversal_bank_ids_are_rejected() {
    for bad_header in [
        "X-Mem0-ApiKey",
        "X-Zep-API_Key",
        "X-Custom-Auth",
        "X-Credentials",
        "Bad Header",
    ] {
        let mut h = BTreeMap::new();
        h.insert(bad_header.to_owned(), "val".to_owned());
        assert!(
            validate_non_secret_headers(&h).is_err(),
            "header '{bad_header}' must be rejected"
        );
    }

    for bad_url in [
        "https://user:pass@nas.local:8443",
        "https://nas.local:8443/api?api_key=sk-123",
        "https://nas.local/api#token=abc",
    ] {
        let profile = MemoryBackendProfileData {
            name: "Bad Remote".to_owned(),
            kind: MemoryBackendKind::HttpCustom,
            base_url: Some(bad_url.to_owned()),
            timeout_ms: DEFAULT_MEMORY_TIMEOUT_MS,
            extra_headers: BTreeMap::new(),
            enabled: true,
        };
        assert!(
            profile.validate().is_err(),
            "url '{bad_url}' must be rejected"
        );
    }

    let traversal_mount = vec![MemoryMount {
        bank_id: "../escape".to_owned(),
        access: MemoryMountAccess::ReadOnly,
        enabled: true,
    }];
    assert!(validate_memory_mounts(&traversal_mount).is_err());
}

#[tokio::test]
async fn local_vault_fts_or_recall_idempotency_dedup_and_deleted_core_revival() {
    let (_dir, storage, clock) = open_test_storage();
    let bank = create_local_bank(&storage, &clock, "回归验证记忆库");
    let backend = LocalVaultBackend::new(Arc::clone(&storage), Arc::clone(&clock));

    // No-op empty core op should NOT create core.json.
    let noop = backend
        .apply_extracted(
            &bank,
            ExtractedBatch {
                core_ops: vec![CoreFactOp::Upsert {
                    id: None,
                    key: "   ".to_owned(),
                    content: "".to_owned(),
                    category: "general".to_owned(),
                }],
                episodes: Vec::new(),
                idempotency_key: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(noop.core_upserted, 0);
    assert_eq!(
        storage
            .load_memory_core_doc(&bank.meta.id)
            .unwrap_err()
            .code,
        DuskErrorCode::NotFound
    );

    // First apply creates core.json at rev = 1 and inserts episode with idempotency key.
    let batch = ExtractedBatch {
        core_ops: vec![CoreFactOp::Upsert {
            id: Some("   ".to_owned()),
            key: "alias".to_owned(),
            content: "守夜人".to_owned(),
            category: "profile".to_owned(),
        }],
        episodes: vec![NewEpisodeInput {
            content: "Found the silver compass near the harbor clocktower.".to_owned(),
            tags: vec!["compass".to_owned()],
            importance: 8,
            source_chat_id: Some("chat-99".to_owned()),
            source_msg_id: Some("msg-1".to_owned()),
        }],
        idempotency_key: Some("chat-99:1..2".to_owned()),
    };
    let first = backend.apply_extracted(&bank, batch.clone()).await.unwrap();
    assert_eq!(first.core_upserted, 1);
    assert_eq!(first.episodes_added, 1);
    assert_eq!(
        storage
            .load_memory_core_doc(&bank.meta.id)
            .unwrap()
            .meta
            .rev,
        1
    );

    // Re-applying identical batch with same idempotency key is 100% idempotent.
    let second = backend.apply_extracted(&bank, batch).await.unwrap();
    assert_eq!(second.core_upserted, 0);
    assert_eq!(second.episodes_added, 0);
    assert_eq!(
        storage.load_memory_episodes(&bank.meta.id).unwrap().len(),
        1
    );

    // Upserting same key with empty id updates in place without duplicating key.
    backend
        .mutate_entry(
            &bank,
            EntryMutation::UpsertCore(CoreFact {
                id: " ".to_owned(),
                key: "ALIAS".to_owned(),
                content: "暮光守夜人".to_owned(),
                category: "profile".to_owned(),
                updated_at: Timestamp::now(),
                deleted: false,
            }),
        )
        .await
        .unwrap();
    let core_facts = backend.get_core(&bank).await.unwrap();
    assert_eq!(core_facts.len(), 1);
    assert_eq!(core_facts[0].content, "暮光守夜人");

    // Natural-language query with unrelated extra words + recent_messages still hits FTS5 OR search!
    let fts_hits = storage
        .search_memory_episodes_fts(
            &bank.meta.id,
            "Hey do you still remember where we found the silver compass yesterday?",
            5,
        )
        .unwrap();
    assert_eq!(fts_hits.len(), 1);
    let recalled = backend
        .recall(
            &bank,
            RecallRequest {
                query: "Tell me about the silver compass".to_owned(),
                recent_messages: vec!["Let's walk down the street tonight.".to_owned()],
                token_budget: 512,
                max_items: 5,
            },
        )
        .await
        .unwrap();
    assert_eq!(recalled.len(), 1);

    // Soft-deleted core.json revives when a new fact is written.
    let mut core_doc = storage.load_memory_core_doc(&bank.meta.id).unwrap();
    let now = Timestamp::now();
    let del_hlc = clock
        .lock()
        .unwrap()
        .send_local(now.as_millisecond())
        .unwrap()
        .to_canonical_string();
    core_doc.mark_deleted(del_hlc, now).unwrap();
    storage.save_memory_core_doc(&core_doc).unwrap();
    assert!(backend.get_core(&bank).await.unwrap().is_empty());

    backend
        .mutate_entry(
            &bank,
            EntryMutation::UpsertCore(CoreFact {
                id: String::new(),
                key: "revived_key".to_owned(),
                content: "复活的记忆".to_owned(),
                category: "general".to_owned(),
                updated_at: now,
                deleted: false,
            }),
        )
        .await
        .unwrap();
    let revived = backend.get_core(&bank).await.unwrap();
    assert!(revived.iter().any(|f| f.key == "revived_key"));

    // Soft-deleted bank returns empty from read APIs.
    let mut deleted_bank = bank.clone();
    deleted_bank.meta.deleted = true;
    assert!(backend.get_core(&deleted_bank).await.unwrap().is_empty());
    assert!(backend
        .recall(
            &deleted_bank,
            RecallRequest {
                query: "compass".to_owned(),
                recent_messages: Vec::new(),
                token_budget: 512,
                max_items: 5,
            },
        )
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        backend
            .list_entries(&deleted_bank, EntryFilter::default())
            .await
            .unwrap()
            .total_episodes,
        0
    );
}

#[test]
fn empty_memory_mounts_preserve_legacy_entity_content_hash() {
    let now = Timestamp::from_millisecond(1_766_100_000_000).unwrap();
    let ch = Character {
        meta: EntityMeta::new("char-legacy-1", "1766100000000-0000-aaaaaaaa", now, ""),
        data: CharacterData {
            name: "艾琳".to_owned(),
            ..CharacterData::default()
        },
    };
    let hash_new = ch.compute_content_hash().unwrap();
    let serialized = serde_json::to_string(&ch).unwrap();
    assert!(
        !serialized.contains("default_memory_mounts"),
        "empty default_memory_mounts must be omitted from JSON"
    );
    let reparsed: Character = serde_json::from_str(&serialized).unwrap();
    assert_eq!(reparsed.compute_content_hash().unwrap(), hash_new);

    let chat = ChatMeta {
        meta: EntityMeta::new("chat-legacy-1", "1766100000000-0000-aaaaaaaa", now, ""),
        data: ChatMetaData {
            title: "旧会话".to_owned(),
            character_id: "char-legacy-1".to_owned(),
            ..ChatMetaData::default()
        },
    };
    let chat_json = serde_json::to_string(&chat).unwrap();
    assert!(
        !chat_json.contains("memory_mounts_override"),
        "None memory_mounts_override must be omitted from JSON"
    );
}
