//! Unit & integration tests for TASK 8:
//! - Atomic `local/sync_state.json` baseline state (zero credentials)
//! - CAS-less `ImmutableManifestLog` manifest/snapshot aggregation
//! - Non-destructive three-way entity merging
//! - Strict 4-step chat and group-chat collaborative merging

use std::collections::BTreeMap;
use std::fs;

use dusk_core::domain::{
    AuthorNote, ChatMessage, ChatMeta, ChatMetaData, EntityMeta, GroupActivationStrategy,
    GroupChatMeta, GroupChatMetaData, GroupGenerationMode, GroupMember, MessageRole, MessageSwipe,
    Timestamp,
};
use dusk_core::sync::{
    commit_entry_baseline, compute_backend_fingerprint, load_sync_state, manifest_object_path,
    merge_chat_bundle, merge_device_manifests, merge_entity_three_way, merge_group_chat_bundle,
    remove_entry_baseline, save_sync_state_atomic, snapshot_object_path, write_conflict_archive,
    DeviceDeltaManifest, DeviceManifestEntry, EntityVersion, MessagesSide, SyncBaselineEntry,
    SyncConcurrencyMode, SyncState, ThreeWayMergeInput, ThreeWayMergeOutcome,
};
use serde_json::Map;
use tempfile::TempDir;

fn ts(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("valid ts")
}

fn make_swipe(id: &str, content: &str, reasoning: Option<&str>, ms: i64) -> MessageSwipe {
    MessageSwipe {
        swipe_id: id.to_string(),
        content: content.to_string(),
        reasoning: reasoning.map(str::to_owned),
        model: Some("test-model".to_string()),
        token_count: Some(12),
        created_at: ts(ms),
        conflict_origin: None,
    }
}

fn make_msg(
    id: &str,
    parent_id: Option<&str>,
    hlc: &str,
    rev: u64,
    role: MessageRole,
    swipes: Vec<MessageSwipe>,
    deleted: bool,
) -> ChatMessage {
    let mut msg = ChatMessage {
        schema_version: 1,
        id: id.to_string(),
        parent_id: parent_id.map(str::to_owned),
        rev,
        hlc: hlc.to_string(),
        created_at: ts(1_766_100_000_000),
        updated_at: ts(1_766_100_000_000),
        content_hash: String::new(),
        deleted,
        deleted_at: if deleted {
            Some(ts(1_766_100_001_000))
        } else {
            None
        },
        role,
        speaker_id: Some("char-1".to_string()),
        speaker_name: "Alice".to_string(),
        active_swipe: 0,
        swipes,
        extra: Map::new(),
    };
    msg.refresh_content_hash().expect("hash msg");
    msg
}

fn jsonl_bytes(msgs: &[ChatMessage]) -> Vec<u8> {
    let mut out = String::new();
    for m in msgs {
        out.push_str(&serde_json::to_string(m).expect("serialize msg"));
        out.push('\n');
    }
    out.into_bytes()
}

fn make_chat_meta(id: &str, title: &str, hlc: &str, active_leaf: Option<&str>) -> ChatMeta {
    let mut meta = ChatMeta {
        meta: EntityMeta {
            schema_version: 1,
            id: id.to_string(),
            rev: 1,
            hlc: hlc.to_string(),
            created_at: ts(1_766_100_000_000),
            updated_at: ts(1_766_100_000_000),
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
        },
        data: ChatMetaData {
            title: title.to_string(),
            character_id: "char-1".to_string(),
            persona_id: Some("persona-1".to_string()),
            preset_id: Some("preset-1".to_string()),
            extra_world_info_ids: vec![],
            active_leaf_msg_id: active_leaf.map(str::to_owned),
            author_note: AuthorNote::default(),
            message_count: 999,
            last_message_preview: "stale-preview".to_string(),
        },
    };
    meta.refresh_content_hash().expect("hash meta");
    meta
}

fn make_group_meta(id: &str, title: &str, hlc: &str) -> GroupChatMeta {
    let mut meta = GroupChatMeta {
        meta: EntityMeta {
            schema_version: 1,
            id: id.to_string(),
            rev: 1,
            hlc: hlc.to_string(),
            created_at: ts(1_766_100_000_000),
            updated_at: ts(1_766_100_000_000),
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
        },
        data: GroupChatMetaData {
            title: title.to_string(),
            persona_id: None,
            preset_id: None,
            extra_world_info_ids: vec![],
            members: vec![GroupMember {
                character_id: "char-1".to_string(),
                enabled: true,
                muted: false,
                talkativeness: 0.7,
                order: 0,
            }],
            activation_strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            generation_mode: GroupGenerationMode::Swap,
            active_leaf_msg_id: None,
            author_note: AuthorNote::default(),
            message_count: 777,
            last_message_preview: "old".to_string(),
        },
    };
    meta.refresh_content_hash().expect("hash group meta");
    meta
}

#[test]
fn sync_state_atomic_roundtrip_and_single_entry_commit() {
    let tmp = TempDir::new().expect("tempdir");
    let local_root = tmp.path().join("local");

    // Absent file loads default empty state.
    let mut state = load_sync_state(&local_root).expect("load default");
    assert_eq!(state.schema_version, 1);
    assert!(state.entries.is_empty());

    state.remote_vault_id = Some("vault-123".to_string());
    state.backend_fingerprint =
        compute_backend_fingerprint("s3", "https://r2.example.com", "dusk-bucket", "prod");
    state.concurrency_mode = SyncConcurrencyMode::NativeCas;
    assert_eq!(state.next_device_seq(), 1);
    save_sync_state_atomic(&local_root, &state).expect("save");

    commit_entry_baseline(
        &local_root,
        &mut state,
        "vault/characters/char-1.json",
        SyncBaselineEntry {
            base_etag: Some("\"e1\"".to_string()),
            base_content_hash: "sha256:aaa".to_string(),
            base_hlc: Some("1766100000001-0000-aaaaaaaa".to_string()),
            last_synced_at: "2026-12-29T07:00:00.000Z".to_string(),
        },
    )
    .expect("commit char-1");

    commit_entry_baseline(
        &local_root,
        &mut state,
        "vault/personas/p-1.json",
        SyncBaselineEntry {
            base_etag: Some("\"e2\"".to_string()),
            base_content_hash: "sha256:bbb".to_string(),
            base_hlc: None,
            last_synced_at: "2026-12-29T07:00:01.000Z".to_string(),
        },
    )
    .expect("commit p-1");

    let reloaded = load_sync_state(&local_root).expect("reload");
    assert_eq!(reloaded.local_device_seq, 1);
    assert_eq!(reloaded.entries.len(), 2);
    assert_eq!(
        reloaded
            .entries
            .get("vault/characters/char-1.json")
            .and_then(|e| e.base_etag.as_deref()),
        Some("\"e1\"")
    );

    // Removing one entry preserves the other intact.
    remove_entry_baseline(&local_root, &mut state, "vault/personas/p-1.json").expect("remove");
    let after_rm = load_sync_state(&local_root).expect("reload after remove");
    assert_eq!(after_rm.entries.len(), 1);
    assert!(after_rm
        .entries
        .contains_key("vault/characters/char-1.json"));

    // Reject traversal path without polluting state.
    let err = commit_entry_baseline(
        &local_root,
        &mut state,
        "../escape.json",
        SyncBaselineEntry {
            base_etag: None,
            base_content_hash: "sha256:ccc".to_string(),
            base_hlc: None,
            last_synced_at: "2026-12-29T07:00:02.000Z".to_string(),
        },
    )
    .expect_err("must reject traversal");
    assert_eq!(state.entries.len(), 1);
    assert!(err.detail.contains(".."));

    // Raw JSON must never contain password/secret fields.
    let raw_json = fs::read_to_string(local_root.join("sync_state.json")).expect("read raw");
    assert!(!raw_json.contains("password"));
    assert!(!raw_json.contains("secret"));
    assert_eq!(
        SyncState::default().concurrency_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
}

#[test]
fn immutable_manifest_log_paths_and_multi_device_aggregation() {
    let hash_a = "a".repeat(64);
    let hash_b = "b".repeat(64);
    let hash_c = "c".repeat(64);

    assert_eq!(
        manifest_object_path("dev-alpha", 42, "1766100000010-0000-aaaaaaaa")
            .expect("manifest path"),
        "vault/meta/manifests/dev-alpha/0000000042_1766100000010-0000-aaaaaaaa.json"
    );
    assert_eq!(
        snapshot_object_path(&format!("sha256:{hash_a}")).expect("snapshot path"),
        format!("vault/meta/snapshots/aa/{hash_a}.bin")
    );
    assert!(snapshot_object_path("not-a-hash").is_err());

    let manifests = vec![
        // Device A older write for char-1
        DeviceDeltaManifest {
            schema_version: 1,
            device_id: "dev-a".to_string(),
            seq: 1,
            hlc: "1766100000001-0000-aaaaaaaa".to_string(),
            entries: vec![DeviceManifestEntry {
                rel_path: "vault/characters/char-1.json".to_string(),
                snapshot_object_path: snapshot_object_path(&hash_a).unwrap(),
                content_hash: format!("sha256:{hash_a}"),
                hlc: "1766100000001-0000-aaaaaaaa".to_string(),
                deleted: false,
            }],
        },
        // Device A newer write supersedes its own seq=1
        DeviceDeltaManifest {
            schema_version: 1,
            device_id: "dev-a".to_string(),
            seq: 2,
            hlc: "1766100000010-0000-aaaaaaaa".to_string(),
            entries: vec![
                DeviceManifestEntry {
                    rel_path: "vault/characters/char-1.json".to_string(),
                    snapshot_object_path: snapshot_object_path(&hash_b).unwrap(),
                    content_hash: format!("sha256:{hash_b}"),
                    hlc: "1766100000010-0000-aaaaaaaa".to_string(),
                    deleted: false,
                },
                DeviceManifestEntry {
                    rel_path: "vault/personas/p-1.json".to_string(),
                    snapshot_object_path: snapshot_object_path(&hash_a).unwrap(),
                    content_hash: format!("sha256:{hash_a}"),
                    hlc: "1766100000010-0000-aaaaaaaa".to_string(),
                    deleted: false,
                },
            ],
        },
        // Device B converges on p-1 (same hash_a) and diverges on char-1 (hash_c)
        DeviceDeltaManifest {
            schema_version: 1,
            device_id: "dev-b".to_string(),
            seq: 1,
            hlc: "1766100000020-0000-bbbbbbbb".to_string(),
            entries: vec![
                DeviceManifestEntry {
                    rel_path: "vault/characters/char-1.json".to_string(),
                    snapshot_object_path: snapshot_object_path(&hash_c).unwrap(),
                    content_hash: format!("sha256:{hash_c}"),
                    hlc: "1766100000020-0000-bbbbbbbb".to_string(),
                    deleted: false,
                },
                DeviceManifestEntry {
                    rel_path: "vault/personas/p-1.json".to_string(),
                    snapshot_object_path: snapshot_object_path(&hash_a).unwrap(),
                    content_hash: format!("sha256:{hash_a}"),
                    hlc: "1766100000020-0000-bbbbbbbb".to_string(),
                    deleted: false,
                },
            ],
        },
    ];

    let merged = merge_device_manifests(&manifests);
    // char-1 retains BOTH divergent heads (device B hash_c newest first, then device A hash_b).
    let char_heads = merged.get("vault/characters/char-1.json").unwrap();
    assert_eq!(char_heads.len(), 2);
    assert_eq!(char_heads[0].content_hash, format!("sha256:{hash_c}"));
    assert_eq!(char_heads[1].content_hash, format!("sha256:{hash_b}"));

    // p-1 deduplicates identical hash_a keeping the newest HLC.
    let persona_heads = merged.get("vault/personas/p-1.json").unwrap();
    assert_eq!(persona_heads.len(), 1);
    assert_eq!(persona_heads[0].hlc, "1766100000020-0000-bbbbbbbb");
}

#[test]
fn ordinary_entity_three_way_merge_preserves_loser_verbatim() {
    let tmp = TempDir::new().expect("tempdir");
    let vault_root = tmp.path().join("vault");

    let local_bytes = br#"{"name":"local-edit"}"#;
    let remote_bytes = br#"{"name":"remote-edit"}"#;

    let outcome = merge_entity_three_way(ThreeWayMergeInput {
        entity_type: "character",
        entity_id: "char-1",
        base_hash: Some("sha256:base"),
        local: EntityVersion {
            bytes: local_bytes,
            content_hash: "sha256:local",
            hlc: "1766100000010-0000-aaaaaaaa",
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        remote: EntityVersion {
            bytes: remote_bytes,
            content_hash: "sha256:remote",
            hlc: "1766100000020-0000-bbbbbbbb",
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        ts_ms: 1_766_100_000_999,
    })
    .expect("merge");

    match outcome {
        ThreeWayMergeOutcome::ResolvedConflict {
            winner_is_local,
            winner_bytes,
            conflict_record,
        } => {
            assert!(!winner_is_local);
            assert_eq!(winner_bytes, remote_bytes);
            assert_eq!(
                conflict_record.file_name,
                "character_char-1.conflict.aaaaaaaa.1766100000999.json"
            );
            assert_eq!(conflict_record.content_bytes, local_bytes);

            let saved = write_conflict_archive(&vault_root, &conflict_record).expect("write");
            assert_eq!(
                saved,
                "conflicts/character_char-1.conflict.aaaaaaaa.1766100000999.json"
            );
            assert_eq!(fs::read(vault_root.join(&saved)).unwrap(), local_bytes);

            // Second write with same filename never overwrites existing archive.
            let saved2 = write_conflict_archive(&vault_root, &conflict_record).expect("write 2");
            assert_ne!(saved, saved2);
            assert_eq!(fs::read(vault_root.join(&saved2)).unwrap(), local_bytes);
        }
        other => panic!("expected ResolvedConflict, got {other:?}"),
    }

    // One-sided edit takes modified side without conflict.
    let take_local = merge_entity_three_way(ThreeWayMergeInput {
        entity_type: "persona",
        entity_id: "p-1",
        base_hash: Some("sha256:base"),
        local: EntityVersion {
            bytes: local_bytes,
            content_hash: "sha256:local",
            hlc: "1766100000010-0000-aaaaaaaa",
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        remote: EntityVersion {
            bytes: b"base",
            content_hash: "sha256:base",
            hlc: "1766100000005-0000-bbbbbbbb",
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        ts_ms: 1_766_100_000_999,
    })
    .expect("merge");
    assert_eq!(take_local, ThreeWayMergeOutcome::TakeLocal);
}

#[test]
fn chat_offline_continuation_creates_sibling_branches_without_conflict() {
    let root = make_msg(
        "m-root",
        None,
        "1766100000001-0000-aaaaaaaa",
        1,
        MessageRole::User,
        vec![make_swipe("s-1", "Hello", None, 1_766_100_000_001)],
        false,
    );
    let local_branch = make_msg(
        "m-local-2",
        Some("m-root"),
        "1766100000010-0000-aaaaaaaa",
        1,
        MessageRole::Assistant,
        vec![make_swipe("s-2", "Local reply", None, 1_766_100_000_010)],
        false,
    );
    let remote_branch = make_msg(
        "m-remote-2",
        Some("m-root"),
        "1766100000020-0000-bbbbbbbb",
        1,
        MessageRole::Assistant,
        vec![make_swipe("s-3", "Remote reply", None, 1_766_100_000_020)],
        false,
    );

    let local_meta = make_chat_meta(
        "chat-1",
        "Tavern",
        "1766100000001-0000-aaaaaaaa",
        Some("m-local-2"),
    );
    let remote_meta = make_chat_meta(
        "chat-1",
        "Tavern",
        "1766100000001-0000-bbbbbbbb",
        Some("m-remote-2"),
    );
    let base_hash = local_meta.compute_content_hash().unwrap();

    let local_jsonl = jsonl_bytes(&[root.clone(), local_branch]);
    let remote_jsonl = jsonl_bytes(&[root, remote_branch]);

    let merged = merge_chat_bundle(
        "chat-1",
        Some(&base_hash),
        &local_meta,
        &remote_meta,
        MessagesSide {
            raw_jsonl: &local_jsonl,
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        Some("m-local-2"),
        None,
        1_766_100_000_999,
    )
    .expect("merge chat");

    assert!(!merged.meta_conflict);
    assert!(merged.conflict_records.is_empty());
    assert_eq!(merged.swipe_forks_merged, 0);
    assert_eq!(merged.messages.len(), 3);
    assert_eq!(merged.meta.data.message_count, 3);
    // Preserves local surviving view_state leaf preference and recomputes preview from it.
    assert_eq!(merged.resolved_active_leaf.as_deref(), Some("m-local-2"));
    assert_eq!(
        merged.meta.data.active_leaf_msg_id.as_deref(),
        Some("m-local-2")
    );
    assert_eq!(merged.meta.data.last_message_preview, "Local reply");
}

#[test]
fn chat_same_message_id_fork_merges_swipes_idempotently() {
    let local_msg = make_msg(
        "m-1",
        None,
        "1766100000010-0000-aaaaaaaa",
        2,
        MessageRole::Assistant,
        vec![make_swipe("s-1", "Local text", None, 1_766_100_000_010)],
        false,
    );
    let remote_msg = make_msg(
        "m-1",
        None,
        "1766100000020-0000-bbbbbbbb",
        2,
        MessageRole::Assistant,
        vec![make_swipe("s-1", "Remote text", None, 1_766_100_000_020)],
        false,
    );

    let meta = make_chat_meta("chat-2", "Fork", "1766100000001-0000-aaaaaaaa", Some("m-1"));
    let local_jsonl = jsonl_bytes(&[local_msg]);
    let remote_jsonl = jsonl_bytes(&[remote_msg]);

    let first = merge_chat_bundle(
        "chat-2",
        None,
        &meta,
        &meta,
        MessagesSide {
            raw_jsonl: &local_jsonl,
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        Some("m-1"),
        Some(&BTreeMap::from([("m-1".to_string(), 99)])),
        1_766_100_000_999,
    )
    .expect("first merge");

    assert_eq!(first.swipe_forks_merged, 1);
    assert_eq!(first.messages.len(), 1);
    assert_eq!(first.messages[0].swipes.len(), 2);
    assert_eq!(first.messages[0].swipes[0].content, "Remote text");
    assert_eq!(first.messages[0].swipes[1].content, "Local text");
    assert_eq!(
        first.messages[0].swipes[1].conflict_origin.as_deref(),
        Some("aaaaaaaa@1766100000010-0000-aaaaaaaa")
    );
    // Duplicate swipe_id `s-1` disambiguated.
    assert_ne!(
        first.messages[0].swipes[0].swipe_id,
        first.messages[0].swipes[1].swipe_id
    );
    // Out-of-range active_swipe clamped to swipes.len() - 1.
    assert_eq!(first.messages[0].active_swipe, 1);

    // Re-merging merged result against remote is strictly idempotent (zero duplicate swipes).
    let second = merge_chat_bundle(
        "chat-2",
        None,
        &first.meta,
        &meta,
        MessagesSide {
            raw_jsonl: &first.messages_jsonl,
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        Some("m-1"),
        None,
        1_766_100_001_000,
    )
    .expect("second merge");

    assert_eq!(second.swipe_forks_merged, 0);
    assert_eq!(second.messages[0].swipes.len(), 2);
    assert_eq!(second.messages[0].rev, first.messages[0].rev);
    assert_eq!(
        second.messages[0].content_hash,
        first.messages[0].content_hash
    );
}

#[test]
fn chat_corrupted_jsonl_backed_up_and_deleted_leaf_falls_back() {
    let valid_local = make_msg(
        "m-1",
        None,
        "1766100000001-0000-aaaaaaaa",
        1,
        MessageRole::User,
        vec![make_swipe("s-1", "Hi", None, 1_766_100_000_001)],
        false,
    );
    let deleted_leaf = make_msg(
        "m-del",
        Some("m-1"),
        "1766100000050-0000-aaaaaaaa",
        2,
        MessageRole::Assistant,
        vec![make_swipe("s-d", "Deleted", None, 1_766_100_000_050)],
        true,
    );
    let live_remote_leaf = make_msg(
        "m-live",
        Some("m-1"),
        "1766100000030-0000-bbbbbbbb",
        1,
        MessageRole::Assistant,
        vec![make_swipe("s-l", "Live reply", None, 1_766_100_000_030)],
        false,
    );

    let mut local_jsonl = jsonl_bytes(&[valid_local, deleted_leaf]);
    local_jsonl.extend_from_slice(b"{truncated-json-line\n");
    let remote_jsonl = jsonl_bytes(&[live_remote_leaf]);

    let local_meta = make_chat_meta(
        "chat-3",
        "Old Title",
        "1766100000010-0000-aaaaaaaa",
        Some("m-del"),
    );
    let remote_meta = make_chat_meta(
        "chat-3",
        "New Title",
        "1766100000020-0000-bbbbbbbb",
        Some("m-live"),
    );

    let merged = merge_chat_bundle(
        "chat-3",
        Some("sha256:base-meta"),
        &local_meta,
        &remote_meta,
        MessagesSide {
            raw_jsonl: &local_jsonl,
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        Some("m-del"),
        None,
        1_766_100_000_999,
    )
    .expect("merge with corruption");

    // Corrupted JSONL archived AND chatmeta conflict archived.
    assert!(merged
        .conflict_records
        .iter()
        .any(|r| r.file_name.ends_with(".corrupt.jsonl")));
    assert!(merged.meta_conflict);
    assert!(merged
        .conflict_records
        .iter()
        .any(|r| r.file_name.starts_with("chatmeta_chat-3.conflict.")));

    // Step 3 & Step 4: deleted local leaf falls back to highest-HLC live leaf `m-live`.
    assert_eq!(merged.meta.data.title, "New Title");
    assert_eq!(merged.meta.data.message_count, 2);
    assert_eq!(merged.resolved_active_leaf.as_deref(), Some("m-live"));
    assert_eq!(merged.meta.data.last_message_preview, "Live reply");

    // Group chat uses `groupmeta_` conflict prefix.
    let g_local = make_group_meta("grp-1", "Local Group", "1766100000010-0000-aaaaaaaa");
    let g_remote = make_group_meta("grp-1", "Remote Group", "1766100000020-0000-bbbbbbbb");
    let g_merged = merge_group_chat_bundle(
        "grp-1",
        Some("sha256:base-group"),
        &g_local,
        &g_remote,
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-a",
            device_short: "aaaaaaaa",
        },
        MessagesSide {
            raw_jsonl: &remote_jsonl,
            device_id: "dev-b",
            device_short: "bbbbbbbb",
        },
        None,
        None,
        1_766_100_000_999,
    )
    .expect("merge group chat");
    assert!(g_merged.meta_conflict);
    assert!(g_merged
        .conflict_records
        .iter()
        .any(|r| r.file_name.starts_with("groupmeta_grp-1.conflict.")));
    assert_eq!(g_merged.meta.data.message_count, 1);
    assert_eq!(g_merged.resolved_active_leaf.as_deref(), Some("m-live"));
}
