//! Multi-device sync merge tests for PR-3 long-term memory entities:
//! - `vault/memory_backends/<id>.json` three-way sync
//! - `vault/memory_banks/<id>/{meta.json, core.json, episodes.jsonl}` sync & line-level
//!   UUIDv7 + HLC `episodes.jsonl` non-destructive auto-merge (both NativeCas & ImmutableManifestLog).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dusk_core::domain::{
    new_uuid_v7, CoreFact, DuskError, DuskErrorCode, EntityMeta, ExtractionMode, HlcClock,
    MemoryBackendKind, MemoryBackendProfile, MemoryBackendProfileData, MemoryBankMeta,
    MemoryBankMetaData, MemoryCoreDoc, MemoryEpisode, Timestamp, BUILTIN_LOCAL_VAULT_BACKEND_ID,
    CURRENT_SCHEMA_VERSION,
};
use dusk_core::storage::StorageEngine;
use dusk_core::sync::backend::{
    BoxFuture, PutCondition, RemoteObjectMeta, SyncBackend, SyncConcurrencyMode,
};
use dusk_core::sync::conflict::{merge_memory_episodes_jsonl, MessagesSide};
use dusk_core::sync::planner::{run_sync, SyncOptions};
use dusk_core::sync::state::{
    manifest_object_path, snapshot_object_path, DeviceDeltaManifest, DeviceManifestEntry,
    MANIFEST_SCHEMA_VERSION,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct InMemoryRemote {
    objects: Mutex<BTreeMap<String, (Vec<u8>, u64)>>,
}

impl SyncBackend for InMemoryRemote {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>> {
        let prefix = prefix.trim_matches('/').to_owned();
        Box::pin(async move {
            let guard = self.objects.lock().unwrap();
            let mut out = Vec::new();
            for (path, (bytes, ver)) in guard.iter() {
                if prefix.is_empty() || path == &prefix || path.starts_with(&format!("{prefix}/")) {
                    out.push(RemoteObjectMeta {
                        path: path.clone(),
                        etag: Some(format!("\"v{ver}\"")),
                        size_bytes: bytes.len() as u64,
                        last_modified: None,
                    });
                }
            }
            Ok(out)
        })
    }

    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let guard = self.objects.lock().unwrap();
            Ok(guard.get(&path).map(|(bytes, ver)| RemoteObjectMeta {
                path: path.clone(),
                etag: Some(format!("\"v{ver}\"")),
                size_bytes: bytes.len() as u64,
                last_modified: None,
            }))
        })
    }

    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let guard = self.objects.lock().unwrap();
            guard.get(&path).map(|(b, _)| b.clone()).ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.sync.not_found",
                    format!("missing remote object {path}"),
                    false,
                )
            })
        })
    }

    fn put(
        &self,
        path: &str,
        bytes: Vec<u8>,
        condition: PutCondition,
    ) -> BoxFuture<'_, Result<RemoteObjectMeta, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let mut guard = self.objects.lock().unwrap();
            let existing = guard.get(&path).map(|(_, v)| *v);
            match condition {
                PutCondition::Unconditional => {}
                PutCondition::IfNoneMatchAny => {
                    if existing.is_some() {
                        return Err(DuskError::new(
                            DuskErrorCode::SyncConflict,
                            "error.sync.precondition_failed",
                            format!("object already exists: {path}"),
                            true,
                        ));
                    }
                }
                PutCondition::IfMatch(expected) => {
                    let current = existing.map(|v| format!("\"v{v}\""));
                    if current.as_deref() != Some(expected.as_str()) {
                        return Err(DuskError::new(
                            DuskErrorCode::SyncConflict,
                            "error.sync.precondition_failed",
                            format!("etag mismatch for {path}"),
                            true,
                        ));
                    }
                }
            }
            let next_ver = existing.unwrap_or(0) + 1;
            let len = bytes.len() as u64;
            guard.insert(path.clone(), (bytes, next_ver));
            Ok(RemoteObjectMeta {
                path,
                etag: Some(format!("\"v{next_ver}\"")),
                size_bytes: len,
                last_modified: None,
            })
        })
    }

    fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> BoxFuture<'_, Result<(), DuskError>> {
        let path = path.to_owned();
        let expected = expected_etag.map(str::to_owned);
        Box::pin(async move {
            let mut guard = self.objects.lock().unwrap();
            if let Some(exp) = expected {
                let current = guard.get(&path).map(|(_, v)| format!("\"v{v}\""));
                if current.as_deref() != Some(exp.as_str()) {
                    return Err(DuskError::new(
                        DuskErrorCode::SyncConflict,
                        "error.sync.precondition_failed",
                        "etag mismatch on delete",
                        true,
                    ));
                }
            }
            guard.remove(&path);
            Ok(())
        })
    }
}

fn make_episode(id: &str, hlc: &str, content: &str, now: Timestamp) -> MemoryEpisode {
    let mut ep = MemoryEpisode {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: id.to_owned(),
        rev: 1,
        hlc: hlc.to_owned(),
        created_at: now,
        updated_at: now,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        content: content.to_owned(),
        tags: vec!["rp".to_owned()],
        importance: 7,
        source_chat_id: None,
        source_msg_id: None,
    };
    ep.refresh_content_hash().unwrap();
    ep
}

#[test]
fn merge_episodes_jsonl_preserves_disjoint_and_archives_same_id_conflict() {
    let now = Timestamp::now();
    let ep_a = make_episode(
        "ep-001",
        "1766106544001-0000-aaaaaaaa",
        "设备A记录的事件",
        now,
    );
    let ep_b = make_episode(
        "ep-002",
        "1766106544002-0000-bbbbbbbb",
        "设备B记录的事件",
        now,
    );

    // Same ID edited concurrently on both devices -> HLC winner kept, loser archived.
    let ep_shared_a = make_episode(
        "ep-003",
        "1766106544010-0000-aaaaaaaa",
        "设备A改写后的记忆",
        now,
    );
    let ep_shared_b = make_episode(
        "ep-003",
        "1766106544020-0000-bbbbbbbb",
        "设备B改写后的记忆",
        now,
    );

    let local_raw = format!(
        "{}\n{}\n",
        serde_json::to_string(&ep_a).unwrap(),
        serde_json::to_string(&ep_shared_a).unwrap()
    );
    let remote_raw = format!(
        "{}\n{}\n",
        serde_json::to_string(&ep_b).unwrap(),
        serde_json::to_string(&ep_shared_b).unwrap()
    );

    let merged = merge_memory_episodes_jsonl(
        "bank-01",
        MessagesSide {
            raw_jsonl: local_raw.as_bytes(),
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: remote_raw.as_bytes(),
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        now.as_millisecond(),
    )
    .expect("merge episodes");

    assert_eq!(merged.episodes.len(), 3);
    assert_eq!(merged.episode_conflicts, 1);
    assert_eq!(merged.conflict_records.len(), 1);
    let shared = merged
        .episodes
        .iter()
        .find(|e| e.id == "ep-003")
        .expect("shared ep present");
    assert_eq!(shared.content, "设备B改写后的记忆");
    let conflict_json =
        String::from_utf8(merged.conflict_records[0].content_bytes.clone()).unwrap();
    assert!(conflict_json.contains("设备A改写后的记忆"));
}

#[tokio::test]
async fn two_devices_sync_memory_backends_and_concurrent_episodes_without_loss() {
    let remote = Arc::new(InMemoryRemote::default());
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let storage_a =
        StorageEngine::open(dir_a.path().join("vault"), dir_a.path().join("local")).unwrap();
    let storage_b =
        StorageEngine::open(dir_b.path().join("vault"), dir_b.path().join("local")).unwrap();

    // Share vault_id by syncing A first, then B.
    let mut clock_a = HlcClock::new("device-sync-a".to_owned());
    let mut clock_b = HlcClock::new("device-sync-b".to_owned());
    let now = Timestamp::now();

    // Device A creates a remote backend config + a local bank + core + 1 episode.
    let mut backend_cfg = MemoryBackendProfile {
        meta: EntityMeta::new(
            new_uuid_v7(),
            clock_a
                .send_local(now.as_millisecond())
                .unwrap()
                .to_canonical_string(),
            now,
            "",
        ),
        data: MemoryBackendProfileData {
            name: "我的家庭服务器".to_owned(),
            kind: MemoryBackendKind::HttpCustom,
            base_url: Some("https://home.example.test".to_owned()),
            timeout_ms: 1500,
            extra_headers: BTreeMap::new(),
            enabled: true,
        },
    };
    backend_cfg.refresh_content_hash().unwrap();
    storage_a.save_memory_backend(&backend_cfg).unwrap();

    let bank_id = new_uuid_v7();
    let mut bank_meta = MemoryBankMeta {
        meta: EntityMeta::new(
            bank_id.clone(),
            clock_a
                .send_local(now.as_millisecond())
                .unwrap()
                .to_canonical_string(),
            now,
            "",
        ),
        data: MemoryBankMetaData {
            name: "共享世界线记忆".to_owned(),
            description: String::new(),
            backend_id: BUILTIN_LOCAL_VAULT_BACKEND_ID.to_owned(),
            namespace: String::new(),
            extraction_mode: ExtractionMode::ClientSide,
            aux_provider_profile_id: None,
            aux_model_id: None,
            token_budget: 1024,
            lag_turns: 1,
            auto_extract_every_n_turns: 3,
        },
    };
    bank_meta.refresh_content_hash().unwrap();
    storage_a.save_memory_bank_meta(&bank_meta).unwrap();

    let mut core = MemoryCoreDoc::new_empty(
        &bank_id,
        clock_a
            .send_local(now.as_millisecond())
            .unwrap()
            .to_canonical_string(),
        now,
    )
    .unwrap();
    core.data.facts.push(CoreFact {
        id: new_uuid_v7(),
        key: "pact".to_owned(),
        content: "二人立下暮光港契约".to_owned(),
        category: "relationship".to_owned(),
        updated_at: now,
        deleted: false,
    });
    core.refresh_content_hash().unwrap();
    storage_a.save_memory_core_doc(&core).unwrap();

    let ep1 = make_episode(
        &new_uuid_v7(),
        &clock_a
            .send_local(now.as_millisecond())
            .unwrap()
            .to_canonical_string(),
        "初遇于暮光酒馆",
        now,
    );
    storage_a.append_memory_episode(&bank_id, &ep1).unwrap();

    // Sync A -> Remote, then Remote -> B.
    run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-sync-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A initial");

    run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new("device-sync-b", "B", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync B pull");

    assert_eq!(
        storage_b.list_memory_backends_index(false).unwrap().len(),
        1
    );
    assert_eq!(
        storage_b
            .list_memory_banks_index(None, false)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(storage_b.load_memory_episodes(&bank_id).unwrap().len(), 1);

    // Both A and B append different episodes concurrently offline!
    let ep_a2 = make_episode(
        &new_uuid_v7(),
        &clock_a
            .send_local(now.as_millisecond() + 100)
            .unwrap()
            .to_canonical_string(),
        "A端在北港发现失落日志",
        now,
    );
    storage_a.append_memory_episode(&bank_id, &ep_a2).unwrap();

    let ep_b2 = make_episode(
        &new_uuid_v7(),
        &clock_b
            .send_local(now.as_millisecond() + 200)
            .unwrap()
            .to_canonical_string(),
        "B端在酒馆学会了新配方",
        now,
    );
    storage_b.append_memory_episode(&bank_id, &ep_b2).unwrap();

    // Sync A, then B, then A again -> both devices converge with all 3 episodes and 0 conflicts!
    run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-sync-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A push ep_a2");

    let summary_b = run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new("device-sync-b", "B", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync B merge");
    assert_eq!(summary_b.conflicts_created, 0);

    run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-sync-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A converge");

    let eps_a = storage_a.load_memory_episodes(&bank_id).unwrap();
    let eps_b = storage_b.load_memory_episodes(&bank_id).unwrap();
    assert_eq!(eps_a.len(), 3);
    assert_eq!(eps_b.len(), 3);
    assert!(eps_a.iter().any(|e| e.content.contains("失落日志")));
    assert!(eps_a.iter().any(|e| e.content.contains("新配方")));
    assert!(eps_b.iter().any(|e| e.content.contains("失落日志")));
    assert!(eps_b.iter().any(|e| e.content.contains("新配方")));

    // FTS5 index was also incrementally refreshed on both sides!
    let banks_b = storage_b.list_memory_banks_index(None, false).unwrap();
    assert_eq!(banks_b[0].episode_count, 3);
    assert_eq!(banks_b[0].core_count, 1);
}

#[tokio::test]
async fn single_device_edit_and_remote_edit_then_delete_propagate_without_false_conflict() {
    let remote = Arc::new(InMemoryRemote::default());
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let storage_a =
        StorageEngine::open(dir_a.path().join("vault"), dir_a.path().join("local")).unwrap();
    let storage_b =
        StorageEngine::open(dir_b.path().join("vault"), dir_b.path().join("local")).unwrap();

    let mut clock_a = HlcClock::new("device-ff-a".to_owned());
    let now = Timestamp::now();
    let bank_id = new_uuid_v7();
    let mut bank_meta = MemoryBankMeta {
        meta: EntityMeta::new(
            bank_id.clone(),
            clock_a
                .send_local(now.as_millisecond())
                .unwrap()
                .to_canonical_string(),
            now,
            "",
        ),
        data: MemoryBankMetaData {
            name: "快进同步验证".to_owned(),
            ..MemoryBankMetaData::default()
        },
    };
    bank_meta.refresh_content_hash().unwrap();
    storage_a.save_memory_bank_meta(&bank_meta).unwrap();

    // 1. Device A creates ep-1 (v1) and syncs to Remote, Device B pulls v1.
    let ep_id = new_uuid_v7();
    let mut ep = make_episode(
        &ep_id,
        &clock_a
            .send_local(now.as_millisecond() + 10)
            .unwrap()
            .to_canonical_string(),
        "原始版本 v1",
        now,
    );
    storage_a.append_memory_episode(&bank_id, &ep).unwrap();

    run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-ff-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new("device-ff-b", "B", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // 2. Single-device edit: Device A updates ep-1 to v2 and syncs -> MUST produce 0 conflicts!
    ep.content = "单端修改后的 v2".to_owned();
    ep.rev = 2;
    ep.hlc = clock_a
        .send_local(now.as_millisecond() + 20)
        .unwrap()
        .to_canonical_string();
    ep.refresh_content_hash().unwrap();
    storage_a.append_memory_episode(&bank_id, &ep).unwrap();

    let sum_a_v2 = run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-ff-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        sum_a_v2.conflicts_created, 0,
        "single-device edit must not create false conflict"
    );

    // 3. Unmodified Device B pulls v2 -> MUST produce 0 conflicts and receive v2!
    let sum_b_v2 = run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new("device-ff-b", "B", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        sum_b_v2.conflicts_created, 0,
        "unmodified peer pull must not create false conflict"
    );
    let b_eps = storage_b.load_memory_episodes(&bank_id).unwrap();
    assert_eq!(b_eps.len(), 1);
    assert_eq!(b_eps[0].content, "单端修改后的 v2");

    // 4. Device A edits ep-1 to v3 AND soft-deletes it (v4), then syncs;
    //    unmodified Device B (holding v2) syncs -> MUST accept tombstone, NOT resurrect v2!
    ep.content = "删除前的 v3".to_owned();
    ep.rev = 3;
    ep.hlc = clock_a
        .send_local(now.as_millisecond() + 30)
        .unwrap()
        .to_canonical_string();
    ep.refresh_content_hash().unwrap();
    let del_hlc = clock_a
        .send_local(now.as_millisecond() + 40)
        .unwrap()
        .to_canonical_string();
    ep.mark_deleted(del_hlc, now).unwrap();
    storage_a.append_memory_episode(&bank_id, &ep).unwrap();

    let sum_a_del = run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new("device-ff-a", "A", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(sum_a_del.conflicts_created, 0);

    let sum_b_del = run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new("device-ff-b", "B", SyncConcurrencyMode::NativeCas),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(sum_b_del.conflicts_created, 0);
    let b_after_del = storage_b.load_memory_episodes(&bank_id).unwrap();
    assert_eq!(b_after_del.len(), 1);
    assert!(
        b_after_del[0].deleted,
        "remote edit-then-delete must propagate tombstone without resurrection"
    );
}

#[tokio::test]
async fn immutable_manifest_log_episodes_sync_is_idempotent_without_manifest_storm() {
    let remote = Arc::new(InMemoryRemote::default());
    let dir_a = TempDir::new().unwrap();
    let dir_b = TempDir::new().unwrap();
    let storage_a =
        StorageEngine::open(dir_a.path().join("vault"), dir_a.path().join("local")).unwrap();
    let storage_b =
        StorageEngine::open(dir_b.path().join("vault"), dir_b.path().join("local")).unwrap();

    let mut clock_a = HlcClock::new("device-mlog-a".to_owned());
    let mut clock_b = HlcClock::new("device-mlog-b".to_owned());
    let now = Timestamp::now();
    let bank_id = new_uuid_v7();
    let mut bank_meta = MemoryBankMeta {
        meta: EntityMeta::new(
            bank_id.clone(),
            clock_a
                .send_local(now.as_millisecond())
                .unwrap()
                .to_canonical_string(),
            now,
            "",
        ),
        data: MemoryBankMetaData {
            name: "清单模式幂等验证".to_owned(),
            ..MemoryBankMetaData::default()
        },
    };
    bank_meta.refresh_content_hash().unwrap();
    storage_a.save_memory_bank_meta(&bank_meta).unwrap();

    let ep_id = new_uuid_v7();
    let ep_v1 = make_episode(
        &ep_id,
        &clock_a
            .send_local(now.as_millisecond() + 10)
            .unwrap()
            .to_canonical_string(),
        "A 初始版本 v1",
        now,
    );
    storage_a.append_memory_episode(&bank_id, &ep_v1).unwrap();

    // A pushes v1, B pulls v1 in ImmutableManifestLog mode.
    run_sync(
        &storage_a,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-a",
            "A",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-b",
            "B",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // B edits ep to v2 and pushes.
    let mut ep_v2 = ep_v1.clone();
    ep_v2.content = "B 更新版本 v2".to_owned();
    ep_v2.rev = 2;
    ep_v2.hlc = clock_b
        .send_local(now.as_millisecond() + 20)
        .unwrap()
        .to_canonical_string();
    ep_v2.refresh_content_hash().unwrap();
    storage_b.append_memory_episode(&bank_id, &ep_v2).unwrap();

    let b_push = run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-b",
            "B",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(b_push.conflicts_created, 0);

    // B syncs AGAIN with zero local changes before A syncs -> MUST be 0 conflicts & 0 pushes!
    let b_noop = run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-b",
            "B",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        b_noop.conflicts_created, 0,
        "repeated ImmutableManifestLog sync must not generate conflict storm"
    );
    assert_eq!(
        b_noop.pushed_entities, 0,
        "repeated ImmutableManifestLog sync must not re-upload duplicate manifests"
    );

    // Concurrent sibling manifest test: B already pushed B2([ep_v2, ep_b_only]) so
    // `unchanged_local == true` on B. Meanwhile sibling device C (which only saw A's v1)
    // concurrently published its own delta manifest C1([ep_v1, ep_c_only]) directly to remote.
    // On B's next sync, B MUST merge C1 with B's local episodes and NEVER drop `ep_b_only`!
    let mut clock_c = HlcClock::new("device-mlog-c".to_owned());

    let ep_b_only = make_episode(
        &new_uuid_v7(),
        &clock_b
            .send_local(now.as_millisecond() + 30)
            .unwrap()
            .to_canonical_string(),
        "B 独占新记忆 ep-B",
        now,
    );
    storage_b
        .append_memory_episode(&bank_id, &ep_b_only)
        .unwrap();
    run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-b",
            "B",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // Publish C's concurrent sibling manifest C1([ep_v1, ep_c_only]) directly to remote.
    let ep_c_only = make_episode(
        &new_uuid_v7(),
        &clock_c
            .send_local(now.as_millisecond() + 40)
            .unwrap()
            .to_canonical_string(),
        "C 并发新记忆 ep-C",
        now,
    );
    let c_jsonl = format!(
        "{}\n{}\n",
        serde_json::to_string(&ep_v1).unwrap(),
        serde_json::to_string(&ep_c_only).unwrap()
    )
    .into_bytes();
    let c_hash = format!("sha256:{}", hex::encode(Sha256::digest(&c_jsonl)));
    let c_snap_path = snapshot_object_path(&c_hash).unwrap();
    remote
        .put(&c_snap_path, c_jsonl, PutCondition::Unconditional)
        .await
        .unwrap();
    let c_hlc = clock_c
        .send_local(now.as_millisecond() + 45)
        .unwrap()
        .to_canonical_string();
    let c_manifest = DeviceDeltaManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        device_id: "device-mlog-c".to_owned(),
        seq: 1,
        hlc: c_hlc.clone(),
        entries: vec![DeviceManifestEntry {
            rel_path: format!("vault/memory_banks/{bank_id}/episodes.jsonl"),
            snapshot_object_path: c_snap_path,
            content_hash: c_hash,
            hlc: c_hlc.clone(),
            deleted: false,
        }],
    };
    let c_manifest_path = manifest_object_path("device-mlog-c", 1, &c_hlc).unwrap();
    remote
        .put(
            &c_manifest_path,
            serde_json::to_vec_pretty(&c_manifest).unwrap(),
            PutCondition::Unconditional,
        )
        .await
        .unwrap();

    // B now syncs with unchanged_local == true while C's sibling manifest is unseen:
    // B MUST retain `ep_b_only` AND merge `ep_c_only`!
    run_sync(
        &storage_b,
        remote.as_ref(),
        SyncOptions::new(
            "device-mlog-b",
            "B",
            SyncConcurrencyMode::ImmutableManifestLog,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    let b_final = storage_b.load_memory_episodes(&bank_id).unwrap();
    assert!(
        b_final.iter().any(|e| e.content == "B 独占新记忆 ep-B"),
        "ImmutableManifestLog must NEVER drop B's own episode when merging unseen sibling manifest"
    );
    assert!(
        b_final.iter().any(|e| e.content == "C 并发新记忆 ep-C"),
        "ImmutableManifestLog must merge C's concurrent sibling episode"
    );
}
