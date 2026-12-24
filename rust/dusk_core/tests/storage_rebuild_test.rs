use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use dusk_core::domain::{
    new_uuid_v7, Character, CharacterData, ChatMessage, ChatMeta, ChatMetaData, EntityMeta,
    GroupChatMeta, GroupChatMetaData, GroupMember, HlcClock, MessageRole, MessageSwipe, Persona,
    PersonaData, Preset, PresetData, Timestamp, WorldInfo, WorldInfoData, WorldInfoEntry,
    CURRENT_SCHEMA_VERSION,
};
use dusk_core::storage::index_db::{index_db_path, read_index_meta, INDEX_SCHEMA_VERSION};
use dusk_core::storage::{
    ChatKind, StorageEngine, DEFAULT_GC_EPOCH, VAULT_FORMAT_VERSION, VIEW_STATE_FILE_NAME,
};
use dusk_core::DuskErrorCode;
use rusqlite::{params, Connection};
use serde_json::{json, Map};
use tempfile::TempDir;

fn ts(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("valid timestamp")
}

fn make_character(clock: &mut HlcClock, now_ms: i64, name: &str, tags: Vec<&str>) -> Character {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let mut ext = Map::new();
    ext.insert("community_flag".to_string(), json!({"version": 3}));
    let data = CharacterData {
        name: name.to_string(),
        description: format!("{name} runs the DuskTavern hearth."),
        tags: tags.into_iter().map(str::to_string).collect(),
        extensions: ext,
        ..CharacterData::default()
    };
    let mut entity = Character {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash character");
    entity
}

fn make_persona(clock: &mut HlcClock, now_ms: i64, name: &str, is_default: bool) -> Persona {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = PersonaData {
        name: name.to_string(),
        description: "Wandering archivist of the dusk harbor.".to_string(),
        is_default,
        ..PersonaData::default()
    };
    let mut entity = Persona {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash persona");
    entity
}

fn make_world_info(clock: &mut HlcClock, now_ms: i64, name: &str) -> WorldInfo {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = WorldInfoData {
        name: name.to_string(),
        description: "Lore of Dusk Harbor".to_string(),
        entries: vec![
            WorldInfoEntry {
                uid: "entry-1".to_string(),
                comment: "Tavern history".to_string(),
                keys: vec!["DuskTavern".to_string(), "暮光酒馆".to_string()],
                content: "Built beside the lantern pier.".to_string(),
                ..WorldInfoEntry::default()
            },
            WorldInfoEntry {
                uid: "entry-2".to_string(),
                comment: "Clocktower".to_string(),
                keys: vec!["clocktower".to_string()],
                content: "Rings thirteen times at twilight.".to_string(),
                ..WorldInfoEntry::default()
            },
        ],
        ..WorldInfoData::default()
    };
    let mut entity = WorldInfo {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash world_info");
    entity
}

fn make_preset(clock: &mut HlcClock, now_ms: i64, name: &str) -> Preset {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = PresetData {
        name: name.to_string(),
        provider_profile_ref: "openai-main".to_string(),
        model_id: "gpt-4.1".to_string(),
        ..PresetData::default()
    };
    let mut entity = Preset {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash preset");
    entity
}

fn make_chat_meta(clock: &mut HlcClock, now_ms: i64, character_id: &str, title: &str) -> ChatMeta {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = ChatMetaData {
        title: title.to_string(),
        character_id: character_id.to_string(),
        ..ChatMetaData::default()
    };
    let mut entity = ChatMeta {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash chat_meta");
    entity
}

fn make_group_chat_meta(
    clock: &mut HlcClock,
    now_ms: i64,
    members: Vec<GroupMember>,
    title: &str,
) -> GroupChatMeta {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = GroupChatMetaData {
        title: title.to_string(),
        members,
        ..GroupChatMetaData::default()
    };
    let mut entity = GroupChatMeta {
        meta: EntityMeta::new(id, hlc, ts(now_ms), ""),
        data,
    };
    entity.refresh_content_hash().expect("hash group_chat_meta");
    entity
}

fn make_message(
    clock: &mut HlcClock,
    now_ms: i64,
    parent_id: Option<&str>,
    role: MessageRole,
    speaker_id: Option<&str>,
    speaker_name: &str,
    swipes_content: &[&str],
) -> ChatMessage {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let swipes = swipes_content
        .iter()
        .enumerate()
        .map(|(idx, content)| MessageSwipe {
            swipe_id: format!("sw-{}", idx + 1),
            content: (*content).to_string(),
            reasoning: None,
            model: Some("gpt-4.1".to_string()),
            token_count: Some(42),
            created_at: ts(now_ms),
            conflict_origin: None,
        })
        .collect();

    let mut msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id,
        parent_id: parent_id.map(str::to_string),
        rev: 1,
        hlc,
        created_at: ts(now_ms),
        updated_at: ts(now_ms),
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role,
        speaker_id: speaker_id.map(str::to_string),
        speaker_name: speaker_name.to_string(),
        active_swipe: 0,
        swipes,
        extra: Map::new(),
    };
    msg.refresh_content_hash().expect("hash chat message");
    msg
}

fn open_temp_engine() -> (TempDir, PathBuf, PathBuf, StorageEngine) {
    let dir = TempDir::new().expect("create temp root");
    let vault_dir = dir.path().join("vault");
    let local_dir = dir.path().join("local");
    let engine = StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("open storage");
    (dir, vault_dir, local_dir, engine)
}

#[test]
fn open_initializes_vault_layout_and_rejects_overlapping_roots_cleanly() {
    let (_tmp, vault_dir, local_dir, engine) = open_temp_engine();

    for rel in [
        "meta",
        "meta/devices",
        "characters",
        "personas",
        "world_info",
        "presets",
        "chats",
        "group_chats",
        "blobs",
        "conflicts",
    ] {
        assert!(vault_dir.join(rel).is_dir(), "missing vault/{rel}");
    }
    assert!(local_dir.join("thumbnails").is_dir());
    assert!(local_dir.join("logs").is_dir());
    assert!(index_db_path(&local_dir).is_file());

    let meta = engine.vault_meta().expect("load vault.json");
    assert_eq!(meta.vault_format_version, VAULT_FORMAT_VERSION);
    assert_eq!(meta.gc_epoch, DEFAULT_GC_EPOCH);
    assert!(!meta.vault_id.is_empty());
    assert!(!meta.encryption.enabled);
    assert_eq!(meta.encryption.envelope_version, 0);
    assert_eq!(meta.encryption.kdf, "argon2id");
    assert_eq!(meta.encryption.cipher, "xchacha20poly1305");

    drop(engine);

    // Reopening keeps the exact same vault_id without regenerating.
    let reopened = StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("reopen");
    let meta_after = reopened.vault_meta().expect("reload vault.json");
    assert_eq!(meta_after, meta);

    // Overlapping vault/local roots must be rejected BEFORE creating any directory inside vault/.
    let nested_local = vault_dir.join("local_inside_vault");
    let err = StorageEngine::open(vault_dir.clone(), nested_local.clone())
        .err()
        .expect("local inside vault must fail");
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
    assert!(
        !nested_local.exists(),
        "overlapping open must not create local directory inside vault/"
    );
}

#[test]
fn corrupted_or_unsupported_vault_meta_fails_without_silent_overwrite() {
    let tmp = TempDir::new().expect("temp dir");
    let vault_dir = tmp.path().join("vault");
    let local_dir = tmp.path().join("local");
    fs::create_dir_all(vault_dir.join("meta")).expect("create meta dir");
    let meta_path = vault_dir.join("meta").join("vault.json");

    // Corrupted JSON.
    fs::write(&meta_path, b"{not valid json").expect("write corrupted vault.json");
    let err = StorageEngine::open(vault_dir.clone(), local_dir.clone())
        .err()
        .expect("corrupted vault.json must fail");
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        fs::read_to_string(&meta_path).expect("read corrupted file"),
        "{not valid json"
    );

    // Unsupported future vault_format_version.
    let future_meta = json!({
        "vault_format_version": 99,
        "vault_id": new_uuid_v7(),
        "gc_epoch": 1,
        "encryption": {
            "enabled": false,
            "envelope_version": 0,
            "kdf": "argon2id",
            "kdf_salt_b64": null,
            "cipher": "xchacha20poly1305",
            "key_check_tag": null
        }
    });
    fs::write(&meta_path, future_meta.to_string()).expect("write future vault.json");
    let err = StorageEngine::open(vault_dir.clone(), local_dir.clone())
        .err()
        .expect("future version must fail");
    assert_eq!(err.code, DuskErrorCode::FormatUnsupported);

    // Unsupported E2EE envelope_version = 1.
    let encrypted_meta = json!({
        "vault_format_version": 1,
        "vault_id": new_uuid_v7(),
        "gc_epoch": 1,
        "encryption": {
            "enabled": true,
            "envelope_version": 1,
            "kdf": "argon2id",
            "kdf_salt_b64": "AAAA",
            "cipher": "xchacha20poly1305",
            "key_check_tag": "BBBB"
        }
    });
    fs::write(&meta_path, encrypted_meta.to_string()).expect("write encrypted vault.json");
    let err = StorageEngine::open(vault_dir, local_dir)
        .err()
        .expect("encrypted vault must return FormatUnsupported in v0.1");
    assert_eq!(err.code, DuskErrorCode::FormatUnsupported);
}

#[test]
fn blobs_deduplicate_verify_sha256_and_block_path_traversal() {
    let (_tmp, vault_dir, _local_dir, engine) = open_temp_engine();

    let payload = b"\x89PNG\r\n\x1a\nfake-avatar-bytes-for-dusk-tavern";
    let rel1 = engine.put_blob(payload, ".PNG").expect("put blob");
    let rel2 = engine.put_blob(payload, "png").expect("dedup put blob");
    assert_eq!(rel1, rel2);
    assert!(rel1.starts_with("blobs/"));
    assert!(rel1.ends_with(".png"));
    assert!(engine.blob_exists(&rel1).expect("blob exists"));

    let loaded = engine.get_blob(&rel1).expect("get blob");
    assert_eq!(loaded, payload);

    // Tampering with on-disk bytes must surface FormatCorrupted on read.
    let disk_path = vault_dir.join(&rel1);
    let mut tampered = payload.to_vec();
    tampered[0] ^= 0xff;
    fs::write(&disk_path, &tampered).expect("tamper blob on disk");

    let corrupt_err = engine
        .get_blob(&rel1)
        .expect_err("tampered blob must fail SHA-256 check");
    assert_eq!(corrupt_err.code, DuskErrorCode::FormatCorrupted);

    // Re-putting the intact payload heals the corrupted file atomically.
    let rel3 = engine.put_blob(payload, "png").expect("heal blob");
    assert_eq!(rel3, rel1);
    assert_eq!(engine.get_blob(&rel1).expect("re-read healed"), payload);

    // Missing blob returns NotFound.
    let missing_rel = format!("blobs/00/{}.png", "0".repeat(64));
    let missing_err = engine
        .get_blob(&missing_rel)
        .expect_err("missing blob must fail");
    assert_eq!(missing_err.code, DuskErrorCode::NotFound);

    // Path traversal, wrong prefix, mismatched shard, backslashes, and bad extensions must be rejected.
    let invalid_paths = [
        String::new(),
        "../meta/vault.json".to_string(),
        "blobs/../../etc/passwd".to_string(),
        "blobs/aa/../aa/0123.png".to_string(),
        "/etc/passwd".to_string(),
        "C:\\Windows\\win.ini".to_string(),
        rel1.replace('/', "\\"),
        "characters/abc.json".to_string(),
        format!("blobs/ff/{}.png", "0".repeat(64)),
        format!("blobs/00/{}.png", "0".repeat(63)),
        format!("blobs/00/{}.PNG", "0".repeat(64)),
        format!("blobs/00/{}.png/extra", "0".repeat(64)),
    ];
    for bad in &invalid_paths {
        match engine.get_blob(bad) {
            Err(err) => assert_eq!(err.code, DuskErrorCode::InvalidInput, "bad path: {bad}"),
            Ok(_) => panic!("expected InvalidInput for '{bad}'"),
        }
    }

    // Invalid extensions on put_blob (including multiple leading dots).
    for bad_ext in [
        "",
        ".",
        "..png",
        "...png",
        "../png",
        "png/exe",
        "p ng",
        "abcdefghijklmnopq",
    ] {
        match engine.put_blob(b"data", bad_ext) {
            Err(err) => assert_eq!(err.code, DuskErrorCode::InvalidInput, "bad ext: {bad_ext}"),
            Ok(_) => panic!("expected InvalidInput for ext '{bad_ext}'"),
        }
    }
}

#[test]
fn atomic_entity_roundtrip_and_id_validation() {
    let (_tmp, vault_dir, _local_dir, engine) = open_temp_engine();
    let mut clock = HlcClock::try_new("device-alpha".to_string()).expect("clock");

    let mut ch = make_character(&mut clock, 1_766_100_000_000, "Erin", vec!["tavern"]);
    engine.save_character(&ch).expect("save character");

    // Overwrite atomically and confirm no temporary files remain.
    ch.data.name = "Erin the Keeper".to_string();
    let next_hlc = clock.tick_local(1_766_100_001_000).expect("tick");
    let next_hash = ch.compute_content_hash().expect("hash");
    ch.meta
        .bump_revision(next_hlc, ts(1_766_100_001_000), next_hash);
    engine.save_character(&ch).expect("overwrite character");

    let loaded = engine.load_character(&ch.meta.id).expect("load character");
    assert_eq!(loaded, ch);
    assert_eq!(loaded.data.extensions["community_flag"]["version"], 3);

    let leftover_tmp: Vec<_> = fs::read_dir(vault_dir.join("characters"))
        .expect("read characters dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(leftover_tmp.is_empty(), "leftover temp files found");

    // Path traversal or reserved filenames are rejected.
    for bad_id in ["", "../escape", "a/b", "a\\b", "CON", "nul", "bad.id"] {
        match engine.load_character(bad_id) {
            Err(err) => assert_eq!(err.code, DuskErrorCode::InvalidInput, "bad id: {bad_id}"),
            Ok(_) => panic!("bad id '{bad_id}' should fail"),
        }
    }

    // Mismatched file name vs inner JSON id surfaces FormatCorrupted.
    let rogue_id = new_uuid_v7();
    let rogue_path = vault_dir
        .join("characters")
        .join(format!("{rogue_id}.json"));
    fs::write(
        &rogue_path,
        serde_json::to_vec(&ch).expect("serialize char"),
    )
    .expect("write mismatched id file");
    let mismatch_err = engine
        .load_character(&rogue_id)
        .expect_err("mismatched inner id must fail");
    assert_eq!(mismatch_err.code, DuskErrorCode::FormatCorrupted);
}

#[test]
fn view_state_persists_only_under_local_and_prunes_empty_entries() {
    let (_tmp, vault_dir, local_dir, engine) = open_temp_engine();

    let chat_id = new_uuid_v7();
    let empty_chat_id = new_uuid_v7();
    let msg1 = new_uuid_v7();
    let msg2 = new_uuid_v7();

    assert!(engine
        .get_chat_view_state(&chat_id)
        .expect("empty view state")
        .is_none());

    // Clearing a non-existent chat_id must not insert an empty entry.
    engine
        .set_active_leaf(&empty_chat_id, None)
        .expect("clear absent chat leaf");
    assert!(engine
        .get_chat_view_state(&empty_chat_id)
        .expect("still absent")
        .is_none());

    // Setting and then clearing leaf without swipes prunes the entry.
    engine
        .set_active_leaf(&empty_chat_id, Some(msg1.clone()))
        .expect("set leaf");
    engine
        .set_active_leaf(&empty_chat_id, None)
        .expect("prune empty leaf");
    assert!(engine
        .get_chat_view_state(&empty_chat_id)
        .expect("pruned")
        .is_none());

    engine
        .set_active_leaf(&chat_id, Some(msg2.clone()))
        .expect("set active leaf");
    engine
        .set_active_swipe(&chat_id, &msg1, 2)
        .expect("set swipe 1");
    engine
        .set_active_swipe(&chat_id, &msg2, 1)
        .expect("set swipe 2");

    assert!(local_dir.join(VIEW_STATE_FILE_NAME).is_file());
    assert!(!vault_dir.join(VIEW_STATE_FILE_NAME).exists());

    drop(engine);

    let reopened = StorageEngine::open(vault_dir, local_dir).expect("reopen");
    let state = reopened
        .get_chat_view_state(&chat_id)
        .expect("load chat view state")
        .expect("chat view state present");
    assert_eq!(state.active_leaf_msg_id.as_deref(), Some(msg2.as_str()));
    assert_eq!(state.active_swipes.get(&msg1), Some(&2));
    assert_eq!(state.active_swipes.get(&msg2), Some(&1));
}

#[test]
fn fts5_search_stale_revision_guard_jsonl_edges_and_query_sanitization() {
    let (_tmp, vault_dir, _local_dir, engine) = open_temp_engine();
    let mut clock = HlcClock::try_new("device-fts".to_string()).expect("clock");

    let ch = make_character(&mut clock, 1_766_200_000_000, "Erin", vec!["fantasy"]);
    engine.save_character(&ch).expect("save char");

    let chat1 = make_chat_meta(&mut clock, 1_766_200_001_000, &ch.meta.id, "Harbor Night");
    let chat2 = make_chat_meta(&mut clock, 1_766_200_002_000, &ch.meta.id, "Lantern Pier");
    engine.save_chat_meta(&chat1).expect("save chat1");
    engine.save_chat_meta(&chat2).expect("save chat2");

    let m1 = make_message(
        &mut clock,
        1_766_200_003_000,
        None,
        MessageRole::Assistant,
        Some(&ch.meta.id),
        "Erin",
        &[
            "Welcome to DuskTavern, traveler. 暮光酒馆 的灯火正亮。",
            "Alternative swipe mentioning starlight compass.",
        ],
    );
    let m2 = make_message(
        &mut clock,
        1_766_200_004_000,
        Some(&m1.id),
        MessageRole::User,
        None,
        "Traveler",
        &["I brought an obsidian lantern from the harbor."],
    );
    let stale_m3 = make_message(
        &mut clock,
        1_766_200_005_000,
        Some(&m2.id),
        MessageRole::Assistant,
        Some(&ch.meta.id),
        "Erin",
        &["Secret deleted passphrase zephyr999."],
    );
    let other_msg = make_message(
        &mut clock,
        1_766_200_006_000,
        None,
        MessageRole::User,
        None,
        "Traveler",
        &["Another harbor tale about an obsidian ring."],
    );

    engine
        .append_chat_message(&chat1.meta.id, &m1)
        .expect("append m1");

    // Strip trailing newline from messages.jsonl to verify safe newline insertion on next append.
    let jsonl_path = vault_dir
        .join("chats")
        .join(&chat1.meta.id)
        .join("messages.jsonl");
    let raw_without_nl = fs::read_to_string(&jsonl_path)
        .expect("read jsonl")
        .trim_end_matches('\n')
        .to_string();
    fs::write(&jsonl_path, raw_without_nl).expect("strip trailing newline");

    engine
        .append_chat_message(&chat1.meta.id, &m2)
        .expect("append m2 after missing newline");
    engine
        .append_chat_message(&chat1.meta.id, &stale_m3)
        .expect("append m3");
    engine
        .append_chat_message(&chat2.meta.id, &other_msg)
        .expect("append other");

    // Soft-delete m3 by appending a newer revision with the same message ID.
    let mut deleted_m3 = stale_m3.clone();
    let del_hlc = clock.tick_local(1_766_200_007_000).expect("del hlc");
    deleted_m3
        .mark_deleted(del_hlc, ts(1_766_200_007_000))
        .expect("mark m3 deleted");
    engine
        .append_chat_message(&chat1.meta.id, &deleted_m3)
        .expect("append tombstone m3");

    // Appending an out-of-order stale revision of m3 must NOT resurrect it in FTS5 or counts.
    engine
        .append_chat_message(&chat1.meta.id, &stale_m3)
        .expect("append stale m3");

    // Deduplicated load returns 3 unique message nodes, with m3 still deleted.
    let loaded_chat1 = engine
        .load_chat_messages(&chat1.meta.id)
        .expect("load chat1 messages");
    assert_eq!(loaded_chat1.len(), 3);
    assert!(loaded_chat1
        .iter()
        .any(|m| m.id == stale_m3.id && m.deleted));

    let chats_before = engine
        .list_chats_index(Some(&ch.meta.id), false)
        .expect("list chats");
    let chat1_row = chats_before
        .iter()
        .find(|c| c.id == chat1.meta.id)
        .expect("chat1 indexed");
    assert_eq!(chat1_row.message_count, 2);

    // Search hits English, Chinese token, speaker name highlight, and non-active swipe content.
    let hits_compass = engine
        .search_messages_fts("starlight compass", 10)
        .expect("search swipe 2");
    assert_eq!(hits_compass.len(), 1);
    assert_eq!(hits_compass[0].msg_id, m1.id);

    let hits_cjk = engine
        .search_messages_fts("暮光酒馆", 10)
        .expect("search CJK");
    assert_eq!(hits_cjk.len(), 1);
    assert_eq!(hits_cjk[0].msg_id, m1.id);

    // Standalone punctuation separators must be dropped rather than causing empty AND match.
    let hits_with_punct = engine
        .search_messages_fts("Erin - DuskTavern", 10)
        .expect("search with standalone punctuation");
    assert_eq!(hits_with_punct.len(), 1);
    assert_eq!(hits_with_punct[0].msg_id, m1.id);

    // NUL byte and control characters must never trigger FTS5 syntax errors.
    let hits_nul = engine
        .search_messages_fts("obsidian\0lantern", 10)
        .expect("search with NUL byte");
    assert_eq!(hits_nul.len(), 1);
    assert_eq!(hits_nul[0].msg_id, m2.id);

    // Speaker-only match highlights speaker_name via snippet(..., -1, ...).
    let hits_speaker = engine
        .search_messages_fts("Traveler", 10)
        .expect("search speaker");
    assert_eq!(hits_speaker.len(), 3);
    assert!(hits_speaker
        .iter()
        .any(|h| h.snippet.contains("[Traveler]")));

    // Scoped search restricts to chat1 only.
    let global_obsidian = engine
        .search_messages_fts("obsidian", 10)
        .expect("global obsidian");
    assert_eq!(global_obsidian.len(), 2);

    let scoped_obsidian = engine
        .search_chat_messages_fts(&chat1.meta.id, "obsidian", 10)
        .expect("scoped obsidian");
    assert_eq!(scoped_obsidian.len(), 1);
    assert_eq!(scoped_obsidian[0].chat_id, chat1.meta.id);

    // Soft-deleted message must not appear in FTS5 results even after stale revision append.
    assert!(engine
        .search_messages_fts("zephyr999", 10)
        .expect("search deleted")
        .is_empty());

    // Parity check against rebuild_index() after stale revision append.
    let fts_before_rebuild = engine
        .search_messages_fts("obsidian", 10)
        .expect("fts before rebuild");
    engine.rebuild_index().expect("rebuild after stale append");
    assert_eq!(
        engine
            .list_chats_index(Some(&ch.meta.id), false)
            .expect("list after rebuild"),
        chats_before
    );
    assert_eq!(
        engine
            .search_messages_fts("obsidian", 10)
            .expect("fts after rebuild"),
        fts_before_rebuild
    );
    assert!(engine
        .search_messages_fts("zephyr999", 10)
        .expect("deleted still hidden after rebuild")
        .is_empty());

    // Special FTS5 syntax characters, pure punctuation, control chars, and zero limit never error.
    for tricky in [
        "",
        "   ",
        "--- *** :::",
        "\0\0\t\n",
        "\"unclosed quote",
        "foo:bar -baz* AND OR NOT",
        "C++ (test)",
    ] {
        let _ = engine
            .search_messages_fts(tricky, 10)
            .unwrap_or_else(|err| panic!("sanitized FTS query failed for '{tricky}': {err}"));
    }
    assert!(engine
        .search_messages_fts("obsidian", 0)
        .expect("limit 0")
        .is_empty());

    // Corrupted JSONL line returns FormatCorrupted.
    let bad_chat = make_chat_meta(&mut clock, 1_766_200_020_000, &ch.meta.id, "Corrupted");
    engine.save_chat_meta(&bad_chat).expect("save bad chat");
    fs::write(
        vault_dir
            .join("chats")
            .join(&bad_chat.meta.id)
            .join("messages.jsonl"),
        b"{not valid json}\n",
    )
    .expect("write bad jsonl");
    let err = engine
        .load_chat_messages(&bad_chat.meta.id)
        .expect_err("corrupted jsonl must fail");
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
}

#[test]
fn deleting_corrupting_orphaned_wal_or_schema_mismatch_auto_rebuilds_with_exact_parity() {
    let (_tmp, vault_dir, local_dir, engine) = open_temp_engine();
    let mut clock = HlcClock::try_new("device-rebuild".to_string()).expect("clock");

    // 1. Populate characters (active + soft-deleted), personas, world info, presets,
    //    single chat, group chat (with unordered member `order`), messages, blobs, and conflict.
    let avatar_blob = engine
        .put_blob(b"avatar-binary-bytes", "png")
        .expect("put avatar");

    let mut char_erin = make_character(
        &mut clock,
        1_766_300_000_000,
        "Erin",
        vec!["tavern", "fantasy"],
    );
    char_erin.data.avatar_blob = Some(avatar_blob.clone());
    char_erin.refresh_content_hash().expect("rehash erin");
    engine.save_character(&char_erin).expect("save erin");

    let char_secondary = make_character(&mut clock, 1_766_300_000_500, "Bram", vec!["smith"]);
    engine
        .save_character(&char_secondary)
        .expect("save secondary");

    let mut char_deleted =
        make_character(&mut clock, 1_766_300_001_000, "Ghost NPC", vec!["archived"]);
    let del_hlc = clock.tick_local(1_766_300_002_000).expect("del hlc");
    char_deleted
        .mark_deleted(del_hlc, ts(1_766_300_002_000))
        .expect("delete ghost");
    engine
        .save_character(&char_deleted)
        .expect("save deleted char");

    let persona = make_persona(&mut clock, 1_766_300_003_000, "Wanderer", true);
    engine.save_persona(&persona).expect("save persona");

    let world_info = make_world_info(&mut clock, 1_766_300_004_000, "Dusk Harbor Lore");
    engine
        .save_world_info(&world_info)
        .expect("save world_info");

    let preset = make_preset(&mut clock, 1_766_300_005_000, "Narrative Default");
    engine.save_preset(&preset).expect("save preset");

    let mut chat = make_chat_meta(
        &mut clock,
        1_766_300_006_000,
        &char_erin.meta.id,
        "First Twilight Meeting",
    );
    engine.save_chat_meta(&chat).expect("save chat meta");

    // Updating title without toggling deleted keeps fast-path stats intact.
    chat.data.title = "Twilight Meeting Revised".to_string();
    let title_hlc = clock.tick_local(1_766_300_006_500).expect("title hlc");
    let title_hash = chat.compute_content_hash().expect("hash chat");
    chat.meta
        .bump_revision(title_hlc, ts(1_766_300_006_500), title_hash);
    engine.save_chat_meta(&chat).expect("update chat title");

    let msg1 = make_message(
        &mut clock,
        1_766_300_007_000,
        None,
        MessageRole::Assistant,
        Some(&char_erin.meta.id),
        "Erin",
        &["The harbor fog rolls in as DuskTavern lanterns glow amber."],
    );
    let msg2 = make_message(
        &mut clock,
        1_766_300_008_000,
        Some(&msg1.id),
        MessageRole::User,
        None,
        "Wanderer",
        &["Pour me a spiced cider and tell me about the clocktower."],
    );
    engine
        .append_chat_message(&chat.meta.id, &msg1)
        .expect("append msg1");
    engine
        .append_chat_message(&chat.meta.id, &msg2)
        .expect("append msg2");

    // Put higher `order` member first to verify `min_by_key(|m| m.order)` picks Erin (order=0).
    let group_chat = make_group_chat_meta(
        &mut clock,
        1_766_300_009_000,
        vec![
            GroupMember {
                character_id: char_secondary.meta.id.clone(),
                enabled: true,
                muted: false,
                talkativeness: 0.5,
                order: 2,
            },
            GroupMember {
                character_id: char_erin.meta.id.clone(),
                enabled: true,
                muted: false,
                talkativeness: 0.7,
                order: 0,
            },
        ],
        "Harbor Council",
    );
    engine
        .save_group_chat_meta(&group_chat)
        .expect("save group chat");
    let group_msg = make_message(
        &mut clock,
        1_766_300_010_000,
        None,
        MessageRole::Assistant,
        Some(&char_erin.meta.id),
        "Erin",
        &["The council agrees to reinforce the lantern pier before winter."],
    );
    engine
        .append_group_chat_message(&group_chat.meta.id, &group_msg)
        .expect("append group msg");

    let conflict_name = format!(
        "world_info_{}.conflict.a1b2c3d4.1766300011000.json",
        world_info.meta.id
    );
    fs::write(vault_dir.join("conflicts").join(&conflict_name), b"{}").expect("write conflict");

    let initial_stats = engine.rebuild_index().expect("initial rebuild");
    assert_eq!(initial_stats.characters, 3);
    assert_eq!(initial_stats.personas, 1);
    assert_eq!(initial_stats.world_infos, 1);
    assert_eq!(initial_stats.presets, 1);
    assert_eq!(initial_stats.chats, 1);
    assert_eq!(initial_stats.group_chats, 1);
    assert_eq!(initial_stats.messages_indexed, 3);
    assert_eq!(initial_stats.conflicts, 1);

    // 2. Capture complete snapshot before deleting local/index.db.
    let snap_chars_active = engine.list_characters_index(false).expect("chars active");
    let snap_chars_all = engine.list_characters_index(true).expect("chars all");
    let snap_personas = engine.list_personas_index(false).expect("personas");
    let snap_world_infos = engine.list_world_infos_index(false).expect("world infos");
    let snap_presets = engine.list_presets_index(false).expect("presets");
    let snap_chats = engine.list_chats_index(None, false).expect("chats");
    let snap_conflicts = engine.list_conflicts_index().expect("conflicts");
    let snap_fts_lantern = engine
        .search_messages_fts("lantern", 10)
        .expect("fts lantern");
    let snap_fts_cider = engine
        .search_messages_fts("spiced cider", 10)
        .expect("fts cider");

    assert_eq!(snap_chars_active.len(), 2);
    assert_eq!(snap_chars_all.len(), 3);
    assert_eq!(snap_chats.len(), 2);
    assert!(snap_chats
        .iter()
        .any(|c| c.kind == ChatKind::Single && c.message_count == 2));
    assert!(snap_chats.iter().any(|c| c.kind == ChatKind::Group
        && c.message_count == 1
        && c.primary_char_id.as_deref() == Some(char_erin.meta.id.as_str())));
    assert_eq!(snap_conflicts.len(), 1);
    assert_eq!(snap_conflicts[0].entity_type, "world_info");
    assert_eq!(snap_conflicts[0].entity_id, world_info.meta.id);
    assert_eq!(snap_fts_lantern.len(), 1);
    assert_eq!(snap_fts_lantern[0].chat_id, group_chat.meta.id);
    assert_eq!(snap_fts_cider.len(), 1);
    assert_eq!(snap_fts_cider[0].chat_id, chat.meta.id);

    // 3. Delete ONLY local/index.db and plant stale orphaned `-wal`/`-shm` sidecars!
    drop(engine);
    let db_path = index_db_path(&local_dir);
    let _ = fs::remove_file(&db_path);
    fs::write(local_dir.join("index.db-wal"), b"ORPHANED-CORRUPT-WAL-DATA")
        .expect("plant orphan wal");
    fs::write(local_dir.join("index.db-shm"), b"ORPHANED-CORRUPT-SHM-DATA")
        .expect("plant orphan shm");
    assert!(!db_path.exists());

    let rebuilt_engine =
        StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("open triggers rebuild");
    assert!(db_path.is_file());

    // 4. Verify 100% parity across every index table and FTS5 query.
    assert_eq!(
        rebuilt_engine.list_characters_index(false).expect("chars"),
        snap_chars_active
    );
    assert_eq!(
        rebuilt_engine
            .list_characters_index(true)
            .expect("chars all"),
        snap_chars_all
    );
    assert_eq!(
        rebuilt_engine.list_personas_index(false).expect("personas"),
        snap_personas
    );
    assert_eq!(
        rebuilt_engine.list_world_infos_index(false).expect("wi"),
        snap_world_infos
    );
    assert_eq!(
        rebuilt_engine.list_presets_index(false).expect("presets"),
        snap_presets
    );
    assert_eq!(
        rebuilt_engine.list_chats_index(None, false).expect("chats"),
        snap_chats
    );
    assert_eq!(
        rebuilt_engine
            .list_conflicts_index()
            .expect("conflicts")
            .len(),
        snap_conflicts.len()
    );
    assert_eq!(
        rebuilt_engine.list_conflicts_index().expect("conflicts")[0].file_name,
        snap_conflicts[0].file_name
    );
    assert_eq!(
        rebuilt_engine
            .search_messages_fts("lantern", 10)
            .expect("fts lantern after rebuild"),
        snap_fts_lantern
    );
    assert_eq!(
        rebuilt_engine
            .search_messages_fts("spiced cider", 10)
            .expect("fts cider after rebuild"),
        snap_fts_cider
    );

    assert_eq!(
        rebuilt_engine
            .load_character(&char_erin.meta.id)
            .expect("load erin"),
        char_erin
    );
    assert_eq!(
        rebuilt_engine.get_blob(&avatar_blob).expect("load avatar"),
        b"avatar-binary-bytes"
    );

    // 5. Downgrade `index_schema_version` in meta_index_info and clear idx_characters to verify
    //    schema-version mismatch triggers automatic full rebuild on open().
    drop(rebuilt_engine);
    {
        let conn = Connection::open(&db_path).expect("open sqlite directly");
        let schema_v = read_index_meta(&conn, "index_schema_version")
            .expect("read schema version")
            .expect("schema version set");
        assert_eq!(schema_v, INDEX_SCHEMA_VERSION.to_string());
        let rebuilt_at = read_index_meta(&conn, "last_rebuilt_at")
            .expect("read last_rebuilt_at")
            .expect("last_rebuilt_at set");
        assert!(rebuilt_at.ends_with('Z'));

        conn.execute(
            "UPDATE meta_index_info SET value = ?1 WHERE key = 'index_schema_version'",
            params!["0"],
        )
        .expect("downgrade schema version");
        conn.execute("DELETE FROM idx_characters", [])
            .expect("clear characters");
    }

    let upgraded_engine =
        StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("schema upgrade rebuild");
    assert_eq!(
        upgraded_engine
            .list_characters_index(false)
            .expect("chars after schema rebuild"),
        snap_chars_active
    );

    // 6. Simulate on-disk SQLite corruption and verify automatic self-healing on open().
    drop(upgraded_engine);
    fs::write(&db_path, b"THIS IS CORRUPTED GARBAGE NOT A SQLITE FILE").expect("corrupt index.db");

    let healed_engine = StorageEngine::open(vault_dir, local_dir).expect("open heals corrupt db");
    assert_eq!(
        healed_engine
            .list_characters_index(false)
            .expect("healed chars"),
        snap_chars_active
    );
    assert_eq!(
        healed_engine
            .search_messages_fts("spiced cider", 10)
            .expect("healed fts"),
        snap_fts_cider
    );

    // 7. Verify rewrite_chat_messages & rewrite_group_chat_messages remove high-HLC messages
    //    and maintain 100% updated_hlc parity with rebuild_index().
    healed_engine
        .rewrite_chat_messages(&chat.meta.id, std::slice::from_ref(&msg1))
        .expect("rewrite chat removing msg2");
    assert!(healed_engine
        .search_messages_fts("spiced cider", 10)
        .expect("removed msg2 not in fts")
        .is_empty());

    let chats_after_rewrite = healed_engine
        .list_chats_index(None, false)
        .expect("chats after rewrite");
    let chat_row_after_rewrite = chats_after_rewrite
        .iter()
        .find(|c| c.id == chat.meta.id)
        .expect("chat present");
    assert_eq!(chat_row_after_rewrite.message_count, 1);
    assert_eq!(chat_row_after_rewrite.updated_hlc, msg1.hlc);

    healed_engine
        .rewrite_group_chat_messages(&group_chat.meta.id, &[])
        .expect("rewrite group chat empty");
    let chats_after_group_rewrite = healed_engine
        .list_chats_index(None, false)
        .expect("chats after group rewrite");
    let group_row_after = chats_after_group_rewrite
        .iter()
        .find(|c| c.id == group_chat.meta.id)
        .expect("group present");
    assert_eq!(group_row_after.message_count, 0);
    assert_eq!(group_row_after.updated_hlc, group_chat.meta.hlc);

    healed_engine
        .rebuild_index()
        .expect("rebuild after rewrite");
    assert_eq!(
        healed_engine
            .list_chats_index(None, false)
            .expect("chats match after rebuild"),
        chats_after_group_rewrite
    );

    // 8. Soft-deleting ChatMeta hides its FTS rows, appending while deleted stays hidden,
    //    and restoring ChatMeta brings back all active messages into FTS5.
    let mut deleted_chat = chat.clone();
    let del_chat_hlc = clock.tick_local(1_766_300_021_000).expect("del chat hlc");
    deleted_chat
        .mark_deleted(del_chat_hlc, ts(1_766_300_021_000))
        .expect("soft delete chat");
    healed_engine
        .save_chat_meta(&deleted_chat)
        .expect("save deleted chat");
    assert!(healed_engine
        .search_messages_fts("amber", 10)
        .expect("deleted chat hidden from fts")
        .is_empty());

    let msg_while_deleted = make_message(
        &mut clock,
        1_766_300_022_000,
        Some(&msg1.id),
        MessageRole::User,
        None,
        "Wanderer",
        &["Appended emerald glass while chat soft-deleted."],
    );
    healed_engine
        .append_chat_message(&chat.meta.id, &msg_while_deleted)
        .expect("append while deleted");
    assert!(healed_engine
        .search_messages_fts("emerald", 10)
        .expect("message in deleted chat stays hidden")
        .is_empty());

    let mut restored_chat = deleted_chat.clone();
    restored_chat.meta.deleted = false;
    restored_chat.meta.deleted_at = None;
    let restore_hlc = clock.tick_local(1_766_300_023_000).expect("restore hlc");
    let restore_hash = restored_chat.compute_content_hash().expect("hash restored");
    restored_chat
        .meta
        .bump_revision(restore_hlc, ts(1_766_300_023_000), restore_hash);
    healed_engine
        .save_chat_meta(&restored_chat)
        .expect("restore chat");
    assert_eq!(
        healed_engine
            .search_messages_fts("emerald", 10)
            .expect("restored chat searchable")
            .len(),
        1
    );
}

#[test]
fn concurrent_reads_and_writes_remain_consistent_without_errors() {
    let (_tmp, _vault_dir, _local_dir, engine) = open_temp_engine();
    let engine = Arc::new(engine);

    let mut clock = HlcClock::try_new("device-conc".to_string()).expect("clock");
    let base_char = make_character(&mut clock, 1_766_400_000_000, "Erin", vec!["concurrent"]);
    engine.save_character(&base_char).expect("save base char");

    let chat = make_chat_meta(
        &mut clock,
        1_766_400_001_000,
        &base_char.meta.id,
        "Concurrent Stress",
    );
    engine.save_chat_meta(&chat).expect("save chat");

    let blob_path = engine
        .put_blob(b"shared-concurrent-blob", "bin")
        .expect("seed blob");

    let mut handles = Vec::new();

    // Writer thread: repeatedly saves character updates and appends messages.
    {
        let eng = Arc::clone(&engine);
        let mut ch = base_char.clone();
        let chat_id = chat.meta.id.clone();
        handles.push(thread::spawn(move || {
            let mut local_clock = HlcClock::try_new("writer-1".to_string()).expect("clock");
            for i in 0..25i64 {
                ch.data.name = format!("Erin-{i}");
                let hlc = local_clock
                    .tick_local(1_766_400_100_000 + i * 10)
                    .expect("tick");
                let hash = ch.compute_content_hash().expect("hash");
                ch.meta
                    .bump_revision(hlc, ts(1_766_400_100_000 + i * 10), hash);
                eng.save_character(&ch).expect("concurrent save char");

                let msg = make_message(
                    &mut local_clock,
                    1_766_400_100_005 + i * 10,
                    None,
                    MessageRole::User,
                    None,
                    "Traveler",
                    &[&format!("Concurrent tavern entry number{i}")],
                );
                eng.append_chat_message(&chat_id, &msg)
                    .expect("concurrent append msg");
                let _ = eng
                    .put_blob(b"shared-concurrent-blob", "bin")
                    .expect("concurrent dedup blob");
            }
        }));
    }

    // Reader threads: hammer load_character, load_chat_messages, get_blob, and FTS5 concurrently.
    for _ in 0..3 {
        let eng = Arc::clone(&engine);
        let char_id = base_char.meta.id.clone();
        let chat_id = chat.meta.id.clone();
        let rel = blob_path.clone();
        handles.push(thread::spawn(move || {
            for _ in 0..40 {
                let loaded_ch = eng.load_character(&char_id).expect("concurrent load char");
                assert_eq!(loaded_ch.meta.id, char_id);
                let msgs = eng
                    .load_chat_messages(&chat_id)
                    .expect("concurrent load msgs");
                assert!(msgs.len() <= 25);
                let bytes = eng.get_blob(&rel).expect("concurrent get blob");
                assert_eq!(bytes, b"shared-concurrent-blob");
                let _ = eng
                    .search_messages_fts("tavern", 10)
                    .expect("concurrent fts");
            }
        }));
    }

    for handle in handles {
        handle.join().expect("worker thread must not panic");
    }

    assert_eq!(
        engine
            .load_chat_messages(&chat.meta.id)
            .expect("final messages")
            .len(),
        25
    );
    let final_chats = engine
        .list_chats_index(Some(&base_char.meta.id), false)
        .expect("final chats");
    assert_eq!(final_chats[0].message_count, 25);
}

#[test]
fn max_persisted_hlc_ignores_malformed_and_reads_all_tables_including_tombstones() {
    let tmp = TempDir::new().expect("temp dir");
    let vault_dir = tmp.path().join("vault");
    let local_dir = tmp.path().join("local");
    let engine = StorageEngine::open(vault_dir, local_dir.clone()).expect("open storage");

    // Empty vault returns None.
    assert!(engine.max_persisted_hlc().expect("empty max hlc").is_none());

    let mut clock = HlcClock::try_new("hlc-test-device".to_owned()).expect("clock");
    let ch = make_character(&mut clock, 1_766_500_000_000, "Sera", vec!["test"]);
    engine.save_character(&ch).expect("save char");

    // Save a soft-deleted persona tombstone with a newer HLC.
    let tombstone_hlc = clock.tick_local(1_766_500_050_000).expect("tombstone hlc");
    let mut persona = Persona {
        meta: EntityMeta::new(
            new_uuid_v7(),
            tombstone_hlc.clone(),
            ts(1_766_500_050_000),
            String::new(),
        ),
        data: PersonaData {
            name: "Deleted Traveler".to_owned(),
            ..PersonaData::default()
        },
    };
    persona.meta.deleted = true;
    persona.meta.deleted_at = Some(ts(1_766_500_050_000));
    persona.refresh_content_hash().expect("hash");
    engine.save_persona(&persona).expect("save persona");

    // Inject malformed lexicographically-greater strings directly into SQLite index tables;
    // they must NOT shadow valid canonical HLCs.
    {
        let conn = Connection::open(index_db_path(&local_dir)).expect("open index db");
        conn.execute(
            "INSERT INTO idx_characters (id, name, tags_json, avatar_blob, updated_hlc, deleted)
             VALUES ('corrupt-1', 'Bad', '[]', NULL, 'zzz-corrupt-hlc', 0)",
            params![],
        )
        .expect("insert corrupt char hlc");
        conn.execute(
            "INSERT INTO idx_personas (id, name, avatar_blob, is_default, updated_hlc, deleted)
             VALUES ('corrupt-2', 'BadP', NULL, 0, '99999999999999-0000-deadbeef', 0)",
            params![],
        )
        .expect("insert oversized persona hlc");
    }

    let max_hlc = engine
        .max_persisted_hlc()
        .expect("query max hlc")
        .expect("must find valid persisted hlc");
    assert_eq!(max_hlc.to_canonical_string(), tombstone_hlc);
}
