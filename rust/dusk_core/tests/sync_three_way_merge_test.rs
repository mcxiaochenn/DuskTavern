//! End-to-end dual-device three-way sync and wall-clock-free GC integration tests (TASK 9).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dusk_core::domain::{
    derive_device_short, AuthorNote, CharacterData, CharacterEntity, ChatMessage, ChatMeta,
    ChatMetaData, DuskError, DuskErrorCode, EntityMeta, MessageRole, MessageSwipe, Timestamp,
};
use dusk_core::storage::StorageEngine;
use dusk_core::sync::{
    can_physically_gc_tombstone, load_sync_state, normalize_remote_path, normalize_remote_prefix,
    revoke_sync_device, run_sync, BoxFuture, DeviceAckRecord, GcPolicy, PutCondition,
    RemoteObjectMeta, SyncBackend, SyncBackendError, SyncConcurrencyMode, SyncOptions,
    TombstoneRecord,
};
use serde_json::Map;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

type ObjectMap = Arc<Mutex<BTreeMap<String, (Vec<u8>, String)>>>;
type RaceInjection = Arc<Mutex<Option<(String, Vec<u8>)>>>;

#[derive(Clone)]
struct InMemoryRemote {
    objects: ObjectMap,
    seq: Arc<AtomicUsize>,
    put_calls: Arc<Mutex<HashMap<String, usize>>>,
    inject_412_once: RaceInjection,
    fail_on_put: Arc<AtomicBool>,
}

impl InMemoryRemote {
    fn new() -> Self {
        Self {
            objects: Arc::new(Mutex::new(BTreeMap::new())),
            seq: Arc::new(AtomicUsize::new(0)),
            put_calls: Arc::new(Mutex::new(HashMap::new())),
            inject_412_once: Arc::new(Mutex::new(None)),
            fail_on_put: Arc::new(AtomicBool::new(false)),
        }
    }

    fn put_count_for_prefix(&self, prefix: &str) -> usize {
        self.put_calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(_, v)| *v)
            .sum()
    }

    fn reset_put_counts(&self) {
        self.put_calls.lock().unwrap().clear();
    }

    fn inject_concurrent_412(&self, path: &str, bytes: Vec<u8>) {
        *self.inject_412_once.lock().unwrap() = Some((path.to_string(), bytes));
    }

    fn contains(&self, path: &str) -> bool {
        self.objects.lock().unwrap().contains_key(path)
    }
}

impl SyncBackend for InMemoryRemote {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>> {
        let prefix = prefix.to_owned();
        Box::pin(async move {
            let norm = normalize_remote_prefix(&prefix)?;
            let with_slash = if norm.is_empty() {
                None
            } else {
                Some(format!("{norm}/"))
            };
            let map = self.objects.lock().unwrap();
            let mut out = Vec::new();
            for (k, (bytes, etag)) in map.iter() {
                if let Some(ref p) = with_slash {
                    if !k.starts_with(p) {
                        continue;
                    }
                }
                out.push(RemoteObjectMeta {
                    path: k.clone(),
                    etag: Some(etag.clone()),
                    size_bytes: bytes.len() as u64,
                    last_modified: None,
                });
            }
            Ok(out)
        })
    }

    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let norm = normalize_remote_path(&path)?;
            let map = self.objects.lock().unwrap();
            Ok(map.get(&norm).map(|(bytes, etag)| RemoteObjectMeta {
                path: norm,
                etag: Some(etag.clone()),
                size_bytes: bytes.len() as u64,
                last_modified: None,
            }))
        })
    }

    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let norm = normalize_remote_path(&path)?;
            let map = self.objects.lock().unwrap();
            map.get(&norm)
                .map(|(bytes, _)| bytes.clone())
                .ok_or_else(|| SyncBackendError::NotFound { path: norm }.into())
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
            let norm = normalize_remote_path(&path)?;
            *self
                .put_calls
                .lock()
                .unwrap()
                .entry(norm.clone())
                .or_insert(0) += 1;

            if self.fail_on_put.load(Ordering::SeqCst) {
                return Err(SyncBackendError::Network {
                    detail: "injected put failure".to_string(),
                    retryable: true,
                }
                .into());
            }

            // Optional one-shot concurrent write injection returning 412.
            let injected = {
                let mut guard = self.inject_412_once.lock().unwrap();
                if guard.as_ref().is_some_and(|(p, _)| p == &norm) {
                    guard.take()
                } else {
                    None
                }
            };
            if let Some((_, concurrent_bytes)) = injected {
                let rev = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
                let etag = format!("\"etag-{rev}\"");
                self.objects
                    .lock()
                    .unwrap()
                    .insert(norm.clone(), (concurrent_bytes, etag));
                return Err(SyncBackendError::PreconditionFailed {
                    detail: "simulated concurrent writer 412".to_string(),
                }
                .into());
            }

            let mut map = self.objects.lock().unwrap();
            match &condition {
                PutCondition::Unconditional => {}
                PutCondition::IfNoneMatchAny => {
                    if map.contains_key(&norm) {
                        return Err(SyncBackendError::PreconditionFailed {
                            detail: "object already exists".to_string(),
                        }
                        .into());
                    }
                }
                PutCondition::IfMatch(expected) => match map.get(&norm) {
                    Some((_, cur)) if cur == expected => {}
                    _ => {
                        return Err(SyncBackendError::PreconditionFailed {
                            detail: "etag mismatch".to_string(),
                        }
                        .into());
                    }
                },
            }

            let rev = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            let etag = format!("\"etag-{rev}\"");
            let size = bytes.len() as u64;
            map.insert(norm.clone(), (bytes, etag.clone()));
            Ok(RemoteObjectMeta {
                path: norm,
                etag: Some(etag),
                size_bytes: size,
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
        let expected_etag = expected_etag.map(str::to_owned);
        Box::pin(async move {
            let norm = normalize_remote_path(&path)?;
            let mut map = self.objects.lock().unwrap();
            if let Some(expect) = expected_etag {
                match map.get(&norm) {
                    Some((_, cur)) if cur == &expect => {}
                    Some(_) => {
                        return Err(SyncBackendError::PreconditionFailed {
                            detail: "delete etag mismatch".to_string(),
                        }
                        .into());
                    }
                    None => return Ok(()),
                }
            }
            map.remove(&norm);
            Ok(())
        })
    }
}

fn ts(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("valid ts")
}

fn open_device(dir: &TempDir, name: &str) -> StorageEngine {
    let root = dir.path().join(name);
    StorageEngine::open(root.join("vault"), root.join("local")).expect("open storage")
}

fn make_char(
    id: &str,
    name: &str,
    desc: &str,
    hlc: &str,
    avatar_blob: Option<String>,
    deleted: bool,
) -> CharacterEntity {
    let mut c = CharacterEntity {
        meta: EntityMeta {
            schema_version: 1,
            id: id.to_string(),
            rev: 1,
            hlc: hlc.to_string(),
            created_at: ts(1_766_100_000_000),
            updated_at: ts(1_766_100_000_000),
            content_hash: String::new(),
            deleted,
            deleted_at: if deleted {
                Some(ts(1_766_100_000_000))
            } else {
                None
            },
        },
        data: CharacterData {
            name: name.to_string(),
            avatar_blob,
            description: desc.to_string(),
            ..CharacterData::default()
        },
    };
    c.refresh_content_hash().expect("hash char");
    c
}

fn make_chat_meta(id: &str, char_id: &str, hlc: &str) -> ChatMeta {
    let mut m = ChatMeta {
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
            title: "Shared Chat".to_string(),
            character_id: char_id.to_string(),
            persona_id: None,
            preset_id: None,
            extra_world_info_ids: vec![],
            memory_mounts_override: None,
            active_leaf_msg_id: None,
            author_note: AuthorNote::default(),
            message_count: 0,
            last_message_preview: String::new(),
            summary: dusk_core::domain::ChatSummary::default(),
        },
    };
    m.refresh_content_hash().expect("hash meta");
    m
}

fn make_msg(id: &str, parent_id: Option<&str>, hlc: &str, rev: u64, content: &str) -> ChatMessage {
    let mut msg = ChatMessage {
        schema_version: 1,
        id: id.to_string(),
        parent_id: parent_id.map(str::to_owned),
        rev,
        hlc: hlc.to_string(),
        created_at: ts(1_766_100_000_000),
        updated_at: ts(1_766_100_000_000),
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::Assistant,
        speaker_id: Some("char-1".to_string()),
        speaker_name: "Alice".to_string(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: format!("sw-{id}"),
            content: content.to_string(),
            reasoning: None,
            model: None,
            token_count: None,
            created_at: ts(1_766_100_000_000),
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    msg.refresh_content_hash().expect("hash msg");
    msg
}

fn opts(dev_id: &str, mode: SyncConcurrencyMode, now_ms: i64) -> SyncOptions {
    let mut o = SyncOptions::new(dev_id, dev_id, mode);
    o.now = ts(now_ms);
    o
}

#[tokio::test]
async fn dual_device_offline_continuation_and_zero_blob_reupload() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let remote = InMemoryRemote::new();

    // Seed character with avatar blob + initial chat message on Device A.
    let blob_rel = dev_a
        .put_blob(b"avatar-png-bytes", "png")
        .expect("put blob");
    let ch = make_char(
        "char-1",
        "Alice",
        "Initial desc",
        "1766100000001-0000-aaaaaaaa",
        Some(blob_rel.clone()),
        false,
    );
    dev_a.save_character(&ch).expect("save char");
    let meta = make_chat_meta("chat-1", "char-1", "1766100000001-0000-aaaaaaaa");
    dev_a.save_chat_meta(&meta).expect("save meta");
    let root_msg = make_msg("m-root", None, "1766100000001-0000-aaaaaaaa", 1, "Welcome");
    dev_a
        .append_chat_message("chat-1", &root_msg)
        .expect("append root");

    // Initial sync: A pushes, B pulls.
    let s1 = run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A1");
    assert_eq!(s1.pushed_blobs, 1);

    let sb1 = run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_000_100),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync B1");
    assert_eq!(sb1.pulled_blobs, 1);
    assert!(dev_b.blob_exists(&blob_rel).expect("blob exists on B"));

    // Reset PUT counters and have both devices append distinct sibling messages offline.
    remote.reset_put_counts();
    let msg_a = make_msg(
        "m-a2",
        Some("m-root"),
        "1766100000010-0000-aaaaaaaa",
        1,
        "From A",
    );
    let msg_b = make_msg(
        "m-b2",
        Some("m-root"),
        "1766100000020-0000-bbbbbbbb",
        1,
        "From B",
    );
    dev_a
        .append_chat_message("chat-1", &msg_a)
        .expect("append A");
    dev_b
        .append_chat_message("chat-1", &msg_b)
        .expect("append B");

    // Sync A then B then A -> both converge with 3 messages, zero conflicts, ZERO blob re-uploads.
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A2");
    run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_002_000),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync B2");
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_003_000),
        CancellationToken::new(),
        None,
    )
    .await
    .expect("sync A3");

    assert_eq!(remote.put_count_for_prefix("vault/blobs/"), 0);
    assert_eq!(dev_a.load_chat_messages("chat-1").unwrap().len(), 3);
    assert_eq!(dev_b.load_chat_messages("chat-1").unwrap().len(), 3);
    assert!(dev_a.list_conflicts_index().unwrap().is_empty());
    assert!(dev_b.list_conflicts_index().unwrap().is_empty());

    // Incremental index matches full rebuild!
    let inc_hits = dev_b.search_messages_fts("From", 10).unwrap().len();
    dev_b.rebuild_index().unwrap();
    let rebuilt_hits = dev_b.search_messages_fts("From", 10).unwrap().len();
    assert_eq!(inc_hits, rebuilt_hits);
    assert_eq!(inc_hits, 2);
}

#[tokio::test]
async fn same_message_id_fork_and_ordinary_entity_conflict_and_412_retry() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let remote = InMemoryRemote::new();

    let ch = make_char(
        "char-1",
        "Alice",
        "v0",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch).unwrap();
    let meta = make_chat_meta("chat-1", "char-1", "1766100000001-0000-aaaaaaaa");
    dev_a.save_chat_meta(&meta).unwrap();
    let m0 = make_msg("m-1", None, "1766100000001-0000-aaaaaaaa", 1, "Original");
    dev_a.append_chat_message("chat-1", &m0).unwrap();

    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_000_100),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // Concurrent edit to BOTH character description and message m-1.
    let ch_a = make_char(
        "char-1",
        "Alice",
        "Desc A",
        "1766100000010-0000-aaaaaaaa",
        None,
        false,
    );
    let ch_b = make_char(
        "char-1",
        "Alice",
        "Desc B",
        "1766100000020-0000-bbbbbbbb",
        None,
        false,
    );
    dev_a.save_character(&ch_a).unwrap();
    dev_b.save_character(&ch_b).unwrap();

    let m_a = make_msg("m-1", None, "1766100000010-0000-aaaaaaaa", 2, "Edit A");
    let m_b = make_msg("m-1", None, "1766100000020-0000-bbbbbbbb", 2, "Edit B");
    dev_a.rewrite_chat_messages("chat-1", &[m_a]).unwrap();
    dev_b.rewrite_chat_messages("chat-1", &[m_b]).unwrap();

    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    let sb = run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_002_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // Character conflict archived into vault/conflicts/ and indexed in idx_conflicts.
    assert!(sb.conflicts_created >= 1);
    let conflicts = dev_b.list_conflicts_index().unwrap();
    assert!(conflicts
        .iter()
        .any(|c| c.entity_type == "character" && c.entity_id == "char-1"));
    assert_eq!(
        dev_b.load_character("char-1").unwrap().data.description,
        "Desc B"
    );

    // Message m-1 retains both edits (plus original version since messages have no per-row base
    // snapshot, guaranteeing zero silent loss) with conflict_origin annotations.
    let merged_msgs = dev_b.load_chat_messages("chat-1").unwrap();
    assert!(merged_msgs[0].swipes.iter().any(|s| s.content == "Edit A"));
    assert!(merged_msgs[0].swipes.iter().any(|s| s.content == "Edit B"));
    assert!(merged_msgs[0]
        .swipes
        .iter()
        .any(|s| s.conflict_origin.is_some()));

    // Inject 412 race on Device A's next character push -> auto pull, merge, and retry succeeds.
    let ch_a2 = make_char(
        "char-1",
        "Alice",
        "Desc A2",
        "1766100000050-0000-aaaaaaaa",
        None,
        false,
    );
    let ch_race = make_char(
        "char-1",
        "Alice",
        "Race Winner",
        "1766100000090-0000-cccccccc",
        None,
        false,
    );
    dev_a.save_character(&ch_a2).unwrap();
    remote.inject_concurrent_412(
        "vault/characters/char-1.json",
        serde_json::to_vec_pretty(&ch_race).unwrap(),
    );
    let sa_retry = run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_003_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(sa_retry.cas_retries, 1);
    assert_eq!(
        dev_a.load_character("char-1").unwrap().data.description,
        "Race Winner"
    );
}

#[tokio::test]
async fn gc_epoch_prevents_resurrection_and_wall_clock_free_predicate() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let remote = InMemoryRemote::new();

    // Pure predicate check: wall clock alone NEVER permits GC without ack.
    let day_ms = 86_400_000i64;
    let deleted_at = ts(1_700_000_000_000);
    let forty_days_later = ts(1_700_000_000_000 + 40 * day_ms);
    let tomb = TombstoneRecord {
        rel_path: "vault/characters/char-1.json".to_string(),
        origin_device_id: "dev-a".to_string(),
        tombstone_seq: 5,
        deleted_at,
    };
    let dev_a_ack = DeviceAckRecord {
        device_id: "dev-a".to_string(),
        device_name: "A".to_string(),
        gc_epoch: 1,
        applied_generations: BTreeMap::from([("dev-a".to_string(), 5)]),
        last_seen_at: forty_days_later,
        revoked: false,
    };
    let dev_b_stale = DeviceAckRecord {
        device_id: "dev-b".to_string(),
        device_name: "B".to_string(),
        gc_epoch: 1,
        applied_generations: BTreeMap::from([("dev-a".to_string(), 4)]),
        last_seen_at: forty_days_later,
        revoked: false,
    };
    // Even after 40 days (> 30), unacked active device B blocks physical GC.
    assert!(!can_physically_gc_tombstone(
        &tomb,
        &[dev_a_ack.clone(), dev_b_stale.clone()],
        GcPolicy::default(),
        forty_days_later
    ));
    // Revoking B lifts the block immediately once retention is met.
    let mut dev_b_revoked = dev_b_stale;
    dev_b_revoked.revoked = true;
    assert!(can_physically_gc_tombstone(
        &tomb,
        &[dev_a_ack, dev_b_revoked],
        GcPolicy::default(),
        forty_days_later
    ));

    // End-to-end zombie resurrection prevention.
    let ch = make_char(
        "char-gc",
        "Temp",
        "Will be deleted",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_000_100),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert!(dev_b.load_character("char-gc").is_ok());

    // Soft-delete on A, revoke lost B (gc_epoch: 1 -> 2), then physically delete tombstone from remote.
    let ch_del = make_char(
        "char-gc",
        "Temp",
        "Will be deleted",
        "1766100000050-0000-aaaaaaaa",
        None,
        true,
    );
    dev_a.save_character(&ch_del).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    let bumped = revoke_sync_device(&dev_a, &remote, "dev-b", ts(1_766_100_002_000))
        .await
        .unwrap();
    assert_eq!(bumped.gc_epoch, 2);
    remote
        .delete("vault/characters/char-gc.json", None)
        .await
        .unwrap();

    // B reconnects -> detects gc_epoch 1 < 2 -> triggers Full Reconcile and MUST NOT resurrect char-gc.
    let sb_re = run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_003_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert!(sb_re.full_reconcile_triggered);
    assert!(!remote.contains("vault/characters/char-gc.json"));
    assert!(dev_b.load_character("char-gc").is_err());
    assert_eq!(
        load_sync_state(dev_b.local_root()).unwrap().local_gc_epoch,
        2
    );
}

#[tokio::test]
async fn immutable_manifest_log_mode_and_cancellation_leave_no_dirty_baseline() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let remote = InMemoryRemote::new();

    // Manifest-log dual-device sync converges cleanly.
    let ch_a = make_char(
        "char-m",
        "Manifest",
        "Hello",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch_a).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts(
            "dev-a",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_000_000,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &dev_b,
        &remote,
        opts(
            "dev-b",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_000_100,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        dev_b.load_character("char-m").unwrap().data.name,
        "Manifest"
    );

    // Pre-cancelled token leaves sync_state untouched.
    let ch_c = make_char(
        "char-c",
        "Cancel",
        "Unsynced",
        "1766100000099-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch_c).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let err = run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        cancel,
        None,
    )
    .await
    .expect_err("cancelled");
    assert_eq!(err.code, DuskErrorCode::Cancelled);
    let state = load_sync_state(dev_a.local_root()).unwrap();
    assert!(!state.entries.contains_key("vault/characters/char-c.json"));
}

#[tokio::test]
async fn manifest_log_merges_multiple_divergent_chat_and_entity_heads() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let dev_c = open_device(&dir, "dev-c");
    let remote = InMemoryRemote::new();

    // Seed shared chat on A, push to manifest log, pull onto B.
    let meta = make_chat_meta("chat-m", "char-1", "1766100000001-0000-aaaaaaaa");
    dev_a.save_chat_meta(&meta).unwrap();
    dev_a
        .append_chat_message(
            "chat-m",
            &make_msg("m-root", None, "1766100000001-0000-aaaaaaaa", 1, "Root"),
        )
        .unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts(
            "dev-a",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_000_000,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &dev_b,
        &remote,
        opts(
            "dev-b",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_000_100,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // A and B both append divergent messages offline, then BOTH push manifests directly.
    dev_a
        .append_chat_message(
            "chat-m",
            &make_msg(
                "m-a",
                Some("m-root"),
                "1766100000010-0000-aaaaaaaa",
                1,
                "Manifest A",
            ),
        )
        .unwrap();
    dev_b
        .append_chat_message(
            "chat-m",
            &make_msg(
                "m-b",
                Some("m-root"),
                "1766100000020-0000-bbbbbbbb",
                1,
                "Manifest B",
            ),
        )
        .unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts(
            "dev-a",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_001_000,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    run_sync(
        &dev_b,
        &remote,
        opts(
            "dev-b",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_002_000,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // Fresh Device C pulls both divergent remote manifest heads and must retain ALL 3 messages!
    run_sync(
        &dev_c,
        &remote,
        opts(
            "dev-c",
            SyncConcurrencyMode::ImmutableManifestLog,
            1_766_100_003_000,
        ),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    let msgs_c = dev_c.load_chat_messages("chat-m").unwrap();
    assert_eq!(msgs_c.len(), 3, "expected all 3 messages across both heads");
}

#[tokio::test]
async fn gc_aborts_fail_closed_on_corrupt_device_ack_and_ack_412_preserves_revoked() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let remote = InMemoryRemote::new();

    let ch_del = make_char(
        "char-del",
        "Gone",
        "Deleted",
        "1766100000010-0000-aaaaaaaa",
        None,
        true,
    );
    dev_a.save_character(&ch_del).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // 1. Corrupt peer device ack must abort GC fail-closed and leave tombstone untouched.
    remote
        .put(
            "vault/meta/devices/dev-corrupt.json",
            b"{not-valid-json".to_vec(),
            PutCondition::Unconditional,
        )
        .await
        .unwrap();
    let mut gc_opts = opts(
        "dev-a",
        SyncConcurrencyMode::NativeCas,
        1_766_100_000_000 + 40 * 86_400_000,
    );
    gc_opts.gc_policy = Some(GcPolicy::default());
    gc_opts.pending_tombstones = vec![TombstoneRecord {
        rel_path: "vault/characters/char-del.json".to_string(),
        origin_device_id: "dev-a".to_string(),
        tombstone_seq: 1,
        deleted_at: ts(1_766_100_000_000),
    }];
    let err = run_sync(&dev_a, &remote, gc_opts, CancellationToken::new(), None)
        .await
        .expect_err("corrupt device ack must abort GC");
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
    assert!(remote.contains("vault/characters/char-del.json"));

    // 2. Concurrent revoke injected as 412 during device_ack update preserves revoked=true.
    remote
        .delete("vault/meta/devices/dev-corrupt.json", None)
        .await
        .unwrap();
    let revoked_ack = DeviceAckRecord {
        device_id: "dev-a".to_string(),
        device_name: "A".to_string(),
        gc_epoch: 1,
        applied_generations: BTreeMap::from([("dev-a".to_string(), 7)]),
        last_seen_at: ts(1_766_100_000_500),
        revoked: true,
    };
    remote.inject_concurrent_412(
        "vault/meta/devices/dev-a.json",
        serde_json::to_vec_pretty(&revoked_ack).unwrap(),
    );
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    let persisted: DeviceAckRecord =
        serde_json::from_slice(&remote.get("vault/meta/devices/dev-a.json").await.unwrap())
            .unwrap();
    assert!(persisted.revoked, "revoked flag must survive CAS retry");
    assert_eq!(persisted.applied_generations.get("dev-a"), Some(&7));
}

#[test]
fn refresh_index_for_paths_parity_for_deletions_groups_and_conflicts() {
    use dusk_core::domain::{
        GroupActivationStrategy, GroupChatMeta, GroupChatMetaData, GroupGenerationMode, GroupMember,
    };

    let dir = TempDir::new().expect("tempdir");
    let storage = open_device(&dir, "idx-dev");

    // Seed character, group chat, valid conflict file, and invalid non-json conflict file.
    let ch = make_char(
        "char-1",
        "Idx",
        "Desc",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    storage.save_character(&ch).unwrap();

    let mut gmeta = GroupChatMeta {
        meta: EntityMeta {
            schema_version: 1,
            id: "grp-1".to_string(),
            rev: 1,
            hlc: "1766100000002-0000-aaaaaaaa".to_string(),
            created_at: ts(1_766_100_000_000),
            updated_at: ts(1_766_100_000_000),
            content_hash: String::new(),
            deleted: false,
            deleted_at: None,
        },
        data: GroupChatMetaData {
            title: "Tavern Group".to_string(),
            persona_id: None,
            preset_id: None,
            extra_world_info_ids: vec![],
            memory_mounts_override: None,
            members: vec![GroupMember {
                character_id: "char-1".to_string(),
                enabled: true,
                muted: false,
                talkativeness: 0.6,
                order: 0,
            }],
            activation_strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            generation_mode: GroupGenerationMode::Swap,
            active_leaf_msg_id: None,
            author_note: AuthorNote::default(),
            message_count: 0,
            last_message_preview: String::new(),
            summary: dusk_core::domain::ChatSummary::default(),
        },
    };
    gmeta.refresh_content_hash().unwrap();
    storage.save_group_chat_meta(&gmeta).unwrap();
    storage
        .rewrite_group_chat_messages(
            "grp-1",
            &[make_msg(
                "gm-1",
                None,
                "1766100000003-0000-aaaaaaaa",
                1,
                "Group unique token",
            )],
        )
        .unwrap();

    // Remove character file on disk directly, create one valid and one non-json conflict file.
    std::fs::remove_file(storage.vault_root().join("characters/char-1.json")).unwrap();
    std::fs::write(
        storage
            .vault_root()
            .join("conflicts/chatmeta_c1.conflict.aaaaaaaa.100.json"),
        b"{}",
    )
    .unwrap();
    std::fs::write(
        storage.vault_root().join("conflicts/ignore.txt"),
        b"skip me",
    )
    .unwrap();

    storage
        .refresh_index_for_paths(&[
            "vault/characters/char-1.json".to_string(),
            "vault/group_chats/grp-1/meta.json".to_string(),
            "vault/group_chats/grp-1/messages.jsonl".to_string(),
            "vault/conflicts/chatmeta_c1.conflict.aaaaaaaa.100.json".to_string(),
            "vault/conflicts/ignore.txt".to_string(),
        ])
        .unwrap();

    let inc_chars = storage.list_characters_index(true).unwrap();
    let inc_hits = storage.search_messages_fts("unique", 10).unwrap().len();
    let inc_conflicts: Vec<String> = storage
        .list_conflicts_index()
        .unwrap()
        .into_iter()
        .map(|c| c.file_name)
        .collect();

    storage.rebuild_index().unwrap();
    let reb_chars = storage.list_characters_index(true).unwrap();
    let reb_hits = storage.search_messages_fts("unique", 10).unwrap().len();
    let reb_conflicts: Vec<String> = storage
        .list_conflicts_index()
        .unwrap()
        .into_iter()
        .map(|c| c.file_name)
        .collect();

    assert_eq!(inc_chars, reb_chars);
    assert!(inc_chars.is_empty());
    assert_eq!(inc_hits, reb_hits);
    assert_eq!(inc_hits, 1);
    assert_eq!(inc_conflicts, reb_conflicts);
    assert_eq!(
        inc_conflicts,
        vec!["chatmeta_c1.conflict.aaaaaaaa.100.json".to_string()]
    );
}

/// Plan scenario (4): a 412 on the first conditional PUT must trigger a re-pull plus three-way
/// merge and then a SECOND conditional write that succeeds.
///
/// The concurrent writer re-uploads the identical base payload while bumping the ETag, so the
/// re-pulled remote has NOT diverged from base and the merge resolves to `TakeLocal`. This is the
/// branch that previously had zero coverage: the executor must re-PUT with the freshly fetched
/// ETag instead of silently adopting a remote version.
#[tokio::test]
async fn push_412_repull_take_local_then_second_conditional_write_succeeds() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let remote = InMemoryRemote::new();

    let ch_base = make_char(
        "char-412",
        "Alice",
        "Base desc",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch_base).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    // Local diverges from base while remote still sits at base.
    let ch_local = make_char(
        "char-412",
        "Alice",
        "Local wins",
        "1766100000050-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch_local).unwrap();

    remote.inject_concurrent_412(
        "vault/characters/char-412.json",
        serde_json::to_vec_pretty(&ch_base).unwrap(),
    );
    remote.reset_put_counts();

    let summary = run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    assert_eq!(
        summary.cas_retries, 1,
        "exactly one 412 pull-merge-retry cycle"
    );
    assert_eq!(
        remote.put_count_for_prefix("vault/characters/char-412.json"),
        2,
        "first conditional PUT must 412 and the retry must succeed"
    );
    assert!(summary.pushed_entities >= 1);

    let remote_char: CharacterEntity =
        serde_json::from_slice(&remote.get("vault/characters/char-412.json").await.unwrap())
            .unwrap();
    assert_eq!(remote_char.data.description, "Local wins");
    assert_eq!(
        dev_a.load_character("char-412").unwrap().data.description,
        "Local wins"
    );

    // Baseline may only advance after the second conditional write returned 2xx.
    let state = load_sync_state(dev_a.local_root()).unwrap();
    let entry = state
        .entries
        .get("vault/characters/char-412.json")
        .expect("baseline entry");
    assert_eq!(entry.base_content_hash, ch_local.meta.content_hash);
}

/// Plan scenario (4), divergent variant: the concurrent version diverges from base but carries an
/// EARLIER HLC, so the re-pull merge resolves to a local-won conflict. The loser must be archived
/// and the executor must still retry the conditional write with the fresh ETag.
#[tokio::test]
async fn push_412_repull_local_wins_conflict_then_second_conditional_write_succeeds() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let remote = InMemoryRemote::new();

    let ch_base = make_char(
        "char-412b",
        "Alice",
        "Base desc",
        "1766100000001-0000-aaaaaaaa",
        None,
        false,
    );
    dev_a.save_character(&ch_base).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    let ch_local = make_char(
        "char-412b",
        "Alice",
        "Local wins",
        "1766100000050-0000-aaaaaaaa",
        None,
        false,
    );
    let ch_concurrent = make_char(
        "char-412b",
        "Alice",
        "Concurrent loser",
        "1766100000020-0000-cccccccc",
        None,
        false,
    );
    dev_a.save_character(&ch_local).unwrap();

    remote.inject_concurrent_412(
        "vault/characters/char-412b.json",
        serde_json::to_vec_pretty(&ch_concurrent).unwrap(),
    );
    remote.reset_put_counts();

    let summary = run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_001_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    assert_eq!(summary.cas_retries, 1);
    assert_eq!(
        remote.put_count_for_prefix("vault/characters/char-412b.json"),
        2,
        "first conditional PUT must 412 and the retry must succeed"
    );
    assert!(summary.conflicts_created >= 1, "loser must be archived");
    assert!(!dev_a.list_conflicts_index().unwrap().is_empty());

    let remote_char: CharacterEntity =
        serde_json::from_slice(&remote.get("vault/characters/char-412b.json").await.unwrap())
            .unwrap();
    assert_eq!(remote_char.data.description, "Local wins");
}

/// NativeCas (primary mode) must advance `applied_generations` on device acknowledgement records
/// and must physically GC a tombstone discovered by production code — with ZERO caller-supplied
/// `pending_tombstones`.
#[tokio::test]
async fn native_cas_advances_applied_generations_and_gcs_production_tombstone() {
    let dir = TempDir::new().expect("tempdir");
    let dev_a = open_device(&dir, "dev-a");
    let dev_b = open_device(&dir, "dev-b");
    let remote = InMemoryRemote::new();

    // The tombstone HLC must carry dev-a's real derived device_short so production discovery can
    // resolve the origin device from the remote acknowledgement records.
    let short_a = derive_device_short("dev-a");
    let ch_tomb = make_char(
        "char-tomb",
        "Temp",
        "Soft deleted",
        &format!("1766100000001-0000-{short_a}"),
        None,
        true,
    );
    dev_a.save_character(&ch_tomb).unwrap();
    run_sync(
        &dev_a,
        &remote,
        opts("dev-a", SyncConcurrencyMode::NativeCas, 1_766_100_000_000),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();

    let a_ack: DeviceAckRecord =
        serde_json::from_slice(&remote.get("vault/meta/devices/dev-a.json").await.unwrap())
            .unwrap();
    assert!(
        a_ack.applied_generations.get("dev-a").copied().unwrap_or(0) >= 1,
        "NativeCas publisher must announce its own published generation"
    );

    run_sync(
        &dev_b,
        &remote,
        opts("dev-b", SyncConcurrencyMode::NativeCas, 1_766_100_000_100),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    let b_ack: DeviceAckRecord =
        serde_json::from_slice(&remote.get("vault/meta/devices/dev-b.json").await.unwrap())
            .unwrap();
    assert!(
        b_ack.applied_generations.get("dev-a").copied().unwrap_or(0) >= 1,
        "NativeCas pull must advance applied_generations for peers"
    );
    assert!(dev_b.load_character("char-tomb").unwrap().meta.deleted);

    // Retention satisfied (40d >= 30d), both devices active and applied -> production-discovered
    // tombstone must be physically collected in the primary mode.
    let mut gc_opts = opts(
        "dev-a",
        SyncConcurrencyMode::NativeCas,
        1_766_100_000_000 + 40 * 86_400_000,
    );
    gc_opts.gc_policy = Some(GcPolicy::default());
    assert!(gc_opts.pending_tombstones.is_empty());
    let summary = run_sync(&dev_a, &remote, gc_opts, CancellationToken::new(), None)
        .await
        .unwrap();

    assert_eq!(
        summary.gc_deleted, 1,
        "production tombstone discovery must GC"
    );
    assert!(!remote.contains("vault/characters/char-tomb.json"));
    assert!(!dev_a
        .vault_root()
        .join("characters/char-tomb.json")
        .exists());
}
