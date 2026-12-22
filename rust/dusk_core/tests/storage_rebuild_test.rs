use std::fs;
use std::path::PathBuf;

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
use rusqlite::Connection;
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
    member_ids: &[&str],
    title: &str,
) -> GroupChatMeta {
    let id = new_uuid_v7();
    let hlc = clock.tick_local(now_ms).expect("tick hlc");
    let data = GroupChatMetaData {
        title: title.to_string(),
        members: member_ids
            .iter()
            .enumerate()
            .map(|(idx, cid)| GroupMember {
                character_id: (*cid).to_string(),
                enabled: true,
                muted: false,
                talkativeness: 0.6,
                order: u32::try_from(idx).unwrap_or(0),
            })
            .collect(),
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
fn open_initializes_vault_layout_and_persists_vault_meta() {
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

    // Overlapping vault/local roots must be rejected.
    let err = StorageEngine::open(vault_dir.clone(), vault_dir.join("local_inside_vault"))
        .err()
        .expect("local inside vault must fail");
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
}

#[test]
fn corrupted_vault_meta_fails_without_silent_overwrite() {
    let tmp = TempDir::new().expect("temp dir");
    let vault_dir = tmp.path().join("vault");
    let local_dir = tmp.path().join("local");
    fs::create_dir_all(vault_dir.join("meta")).expect("create meta dir");
    let meta_path = vault_dir.join("meta").join("vault.json");
    fs::write(&meta_path, b"{not valid json").expect("write corrupted vault.json");

    let err = StorageEngine::open(vault_dir, local_dir)
        .err()
        .expect("corrupted vault.json must fail");
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        fs::read_to_string(&meta_path).expect("read corrupted file"),
        "{not valid json"
    );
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
        "",
        "../meta/vault.json",
        "blobs/../../etc/passwd",
        "blobs/aa/../aa/0123.png",
        "/etc/passwd",
        "C:\\Windows\\win.ini",
        &rel1.replace('/', "\\"),
        "characters/abc.json",
        &format!("blobs/ff/{}.png", "0".repeat(64)),
        &format!("blobs/00/{}.png", "0".repeat(63)),
        &format!("blobs/00/{}.PNG", "0".repeat(64)),
        &format!("blobs/00/{}.png/extra", "0".repeat(64)),
    ];
    for bad in invalid_paths {
        let err = engine
            .get_blob(bad)
            .expect_err(&format!("expected InvalidInput for '{bad}'"));
        assert_eq!(err.code, DuskErrorCode::InvalidInput, "bad path: {bad}");
    }

    // Invalid extensions on put_blob.
    for bad_ext in ["", ".", "../png", "png/exe", "p ng", "abcdefghijklmnopq"] {
        let err = engine
            .put_blob(b"data", bad_ext)
            .expect_err(&format!("expected InvalidInput for ext '{bad_ext}'"));
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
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
        let err = engine
            .load_character(bad_id)
            .expect_err(&format!("bad id '{bad_id}' should fail"));
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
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
fn view_state_persists_only_under_local_directory() {
    let (_tmp, vault_dir, local_dir, engine) = open_temp_engine();

    let chat_id = new_uuid_v7();
    let msg1 = new_uuid_v7();
    let msg2 = new_uuid_v7();

    assert!(engine
        .get_chat_view_state(&chat_id)
        .expect("empty view state")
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
fn fts5_search_dedup_soft_delete_and_query_sanitization() {
    let (_tmp, _vault_dir, _local_dir, engine) = open_temp_engine();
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
    let mut m3 = make_message(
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
    engine
        .append_chat_message(&chat1.meta.id, &m2)
        .expect("append m2");
    engine
        .append_chat_message(&chat1.meta.id, &m3)
        .expect("append m3");
    engine
        .append_chat_message(&chat2.meta.id, &other_msg)
        .expect("append other");

    // Soft-delete m3 by appending a newer revision with the same message ID.
    let del_hlc = clock.tick_local(1_766_200_007_000).expect("del hlc");
    m3.mark_deleted(del_hlc, ts(1_766_200_007_000))
        .expect("mark m3 deleted");
    engine
        .append_chat_message(&chat1.meta.id, &m3)
        .expect("append tombstone m3");

    // Deduplicated load returns 3 unique message nodes, with m3 marked deleted.
    let loaded_chat1 = engine
        .load_chat_messages(&chat1.meta.id)
        .expect("load chat1 messages");
    assert_eq!(loaded_chat1.len(), 3);
    assert!(loaded_chat1.iter().any(|m| m.id == m3.id && m.deleted));

    // Active message count excludes soft-deleted m3 (2 active messages in chat1).
    let chats = engine
        .list_chats_index(Some(&ch.meta.id), false)
        .expect("list chats");
    let chat1_row = chats
        .iter()
        .find(|c| c.id == chat1.meta.id)
        .expect("chat1 indexed");
    assert_eq!(chat1_row.message_count, 2);

    // Search hits English, Chinese token, and non-active swipe content.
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

    // Soft-deleted message must not appear in FTS5 results.
    let deleted_hits = engine
        .search_messages_fts("zephyr999", 10)
        .expect("search deleted");
    assert!(deleted_hits.is_empty());

    // Special FTS5 syntax characters and empty/zero limits never error.
    for tricky in [
        "",
        "   ",
        "\"unclosed quote",
        "foo:bar -baz* AND OR NOT",
        "C++ (test)",
    ] {
        let _ = engine
            .search_messages_fts(tricky, 10)
            .expect(&format!("sanitized FTS query failed for '{tricky}'"));
    }
    assert!(engine
        .search_messages_fts("obsidian", 0)
        .expect("limit 0")
        .is_empty());
}

#[test]
fn deleting_or_corrupting_index_db_auto_rebuilds_with_exact_parity() {
    let (_tmp, vault_dir, local_dir, engine) = open_temp_engine();
    let mut clock = HlcClock::try_new("device-rebuild".to_string()).expect("clock");

    // 1. Populate characters (active + soft-deleted), personas, world info, presets,
    //    single chat, group chat, messages, blobs, and a conflict archive file.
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

    let chat = make_chat_meta(
        &mut clock,
        1_766_300_006_000,
        &char_erin.meta.id,
        "First Twilight Meeting",
    );
    engine.save_chat_meta(&chat).expect("save chat meta");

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

    let group_chat = make_group_chat_meta(
        &mut clock,
        1_766_300_009_000,
        &[&char_erin.meta.id],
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

    // Place a conflict file under vault/conflicts/ and run one rebuild so baseline includes it.
    let conflict_name = format!(
        "world_info_{}.conflict.a1b2c3d4.1766300011000.json",
        world_info.meta.id
    );
    fs::write(vault_dir.join("conflicts").join(&conflict_name), b"{}").expect("write conflict");

    let initial_stats = engine.rebuild_index().expect("initial rebuild");
    assert_eq!(initial_stats.characters, 2);
    assert_eq!(initial_stats.personas, 1);
    assert_eq!(initial_stats.world_infos, 1);
    assert_eq!(initial_stats.presets, 1);
    assert_eq!(initial_stats.chats, 1);
    assert_eq!(initial_stats.group_chats, 1);
    assert_eq!(initial_stats.messages_indexed, 3);
    assert_eq!(initial_stats.conflicts, 1);

    // 2. Capture complete query/list snapshot before deleting local/index.db.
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

    assert_eq!(snap_chars_active.len(), 1);
    assert_eq!(snap_chars_all.len(), 2);
    assert_eq!(snap_chats.len(), 2);
    assert!(snap_chats
        .iter()
        .any(|c| c.kind == ChatKind::Single && c.message_count == 2));
    assert!(snap_chats
        .iter()
        .any(|c| c.kind == ChatKind::Group && c.message_count == 1));
    assert_eq!(snap_conflicts.len(), 1);
    assert_eq!(snap_conflicts[0].entity_type, "world_info");
    assert_eq!(snap_conflicts[0].entity_id, world_info.meta.id);
    assert_eq!(snap_fts_lantern.len(), 1);
    assert_eq!(snap_fts_lantern[0].chat_id, group_chat.meta.id);
    assert_eq!(snap_fts_cider.len(), 1);
    assert_eq!(snap_fts_cider[0].chat_id, chat.meta.id);

    // 3. Physically delete local/index.db (+ WAL/SHM) and reopen StorageEngine.
    drop(engine);
    let db_path = index_db_path(&local_dir);
    let _ = fs::remove_file(&db_path);
    let _ = fs::remove_file(local_dir.join("index.db-wal"));
    let _ = fs::remove_file(local_dir.join("index.db-shm"));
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

    // Entity details loaded from vault/ and blobs remain intact.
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

    // Verify meta_index_info records schema version and last_rebuilt_at.
    {
        let ro_conn = Connection::open(&db_path).expect("open sqlite directly");
        let schema_v = read_index_meta(&ro_conn, "index_schema_version")
            .expect("read schema version")
            .expect("schema version set");
        assert_eq!(schema_v, INDEX_SCHEMA_VERSION.to_string());
        let rebuilt_at = read_index_meta(&ro_conn, "last_rebuilt_at")
            .expect("read last_rebuilt_at")
            .expect("last_rebuilt_at set");
        assert!(rebuilt_at.ends_with('Z'));
    }

    // 5. Simulate on-disk SQLite corruption and verify automatic self-healing on open().
    drop(rebuilt_engine);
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

    // 6. Verify rewrite_chat_messages updates FTS5 and soft-deleting ChatMeta hides its FTS rows.
    let mut edited_msg2 = msg2.clone();
    edited_msg2.swipes[0].content = "Pour me mulled wine instead of cider.".to_string();
    let edit_hlc = clock.tick_local(1_766_300_020_000).expect("edit hlc");
    edited_msg2.hlc = edit_hlc;
    edited_msg2.rev += 1;
    edited_msg2.refresh_content_hash().expect("rehash edited");
    healed_engine
        .rewrite_chat_messages(&chat.meta.id, &[msg1.clone(), edited_msg2])
        .expect("rewrite chat messages");
    assert!(healed_engine
        .search_messages_fts("spiced cider", 10)
        .expect("old phrase removed")
        .is_empty());
    assert_eq!(
        healed_engine
            .search_messages_fts("mulled wine", 10)
            .expect("new phrase indexed")
            .len(),
        1
    );

    let mut deleted_chat = chat.clone();
    let del_chat_hlc = clock.tick_local(1_766_300_021_000).expect("del chat hlc");
    deleted_chat
        .mark_deleted(del_chat_hlc, ts(1_766_300_021_000))
        .expect("soft delete chat");
    healed_engine
        .save_chat_meta(&deleted_chat)
        .expect("save deleted chat");
    assert!(healed_engine
        .search_messages_fts("mulled wine", 10)
        .expect("deleted chat hidden from fts")
        .is_empty());
}
