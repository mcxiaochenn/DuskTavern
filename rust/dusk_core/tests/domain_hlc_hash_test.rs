//! Integration tests for pure Rust domain schemas, HLC state machine, and RFC 8785 content_hash.

use std::cmp::Ordering;

use dusk_core::domain::{
    canonicalize_jcs_bytes, compare_hlc_with_tie_breaker, compute_entity_content_hash,
    compute_jcs_sha256, derive_device_short, new_uuid_v7, AuthorNote, Character, CharacterAsset,
    CharacterData, ChatMessage, ChatMeta, ChatMetaData, DuskErrorCode, EntityMeta,
    GroupActivationStrategy, GroupChatMeta, GroupChatMetaData, GroupGenerationMode, GroupMember,
    Hlc, HlcClock, MessageRole, MessageSwipe, Persona, PersonaData, PersonaInjectionPosition,
    Preset, PresetData, PromptBlockKind, RegexPlacement, RegexScript, SamplingParams,
    SelectiveLogic, Timestamp, WorldInfo, WorldInfoData, WorldInfoEntry, WorldInfoPosition,
    CURRENT_SCHEMA_VERSION, MAX_CLOCK_DRIFT_MS, MAX_HLC_COUNTER,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::{Uuid, Version};

const GOLDEN_VECTORS_JSON: &str = include_str!("fixtures/content_hash_vectors.json");

#[derive(Deserialize)]
struct VectorSuite {
    vectors: Vec<HashVector>,
}

#[derive(Deserialize)]
struct HashVector {
    name: String,
    kind: String,
    input: Value,
    expected_canonical: String,
    expected_hash: String,
}

fn fixed_utc(rfc3339: &str) -> Timestamp {
    rfc3339
        .parse::<Timestamp>()
        .expect("valid RFC 3339 timestamp")
}

fn sample_meta(id: &str) -> EntityMeta {
    EntityMeta::new(
        id,
        "1766106544123-0000-a1b2c3d4",
        fixed_utc("2026-12-19T01:00:00.000Z"),
        "sha256:placeholder",
    )
}

// ============================================================================
// RFC 8785 (JCS) & Golden Vectors Tests
// ============================================================================

#[test]
fn golden_vectors_match_canonical_bytes_and_sha256() {
    let suite: VectorSuite =
        serde_json::from_str(GOLDEN_VECTORS_JSON).expect("parse content_hash_vectors.json");
    assert!(
        !suite.vectors.is_empty(),
        "golden vector fixture must not be empty"
    );

    let mut saw_spec_baseline = false;
    let mut nfc_hash = None;
    let mut nfd_hash = None;

    for vector in &suite.vectors {
        let canonical_bytes = canonicalize_jcs_bytes(&vector.input)
            .unwrap_or_else(|e| panic!("canonicalize failed for '{}': {e}", vector.name));
        let canonical_str =
            String::from_utf8(canonical_bytes).expect("JCS canonical bytes must be valid UTF-8");
        assert_eq!(
            canonical_str, vector.expected_canonical,
            "canonical JSON mismatch for vector '{}'",
            vector.name
        );

        let computed_hash = compute_jcs_sha256(&vector.input)
            .unwrap_or_else(|e| panic!("compute_jcs_sha256 failed for '{}': {e}", vector.name));
        assert_eq!(
            computed_hash, vector.expected_hash,
            "SHA-256 mismatch for vector '{}'",
            vector.name
        );

        if vector.kind == "entity" {
            let schema_version = vector.input["schema_version"]
                .as_u64()
                .expect("schema_version") as u32;
            let id = vector.input["id"].as_str().expect("id");
            let deleted = vector.input["deleted"].as_bool().expect("deleted");
            let data = &vector.input["data"];

            let entity_hash = compute_entity_content_hash(schema_version, id, deleted, data)
                .unwrap_or_else(|e| {
                    panic!(
                        "compute_entity_content_hash failed for '{}': {e}",
                        vector.name
                    )
                });
            assert_eq!(
                entity_hash, vector.expected_hash,
                "entity wrapper hash mismatch for vector '{}'",
                vector.name
            );
        }

        if vector.name == "spec_baseline_utf8_cjk" {
            assert_eq!(
                computed_hash,
                "sha256:d0d68c4041c8518a28ef03e69df76415a23717d963073c59def308b9b6e7a980"
            );
            saw_spec_baseline = true;
        } else if vector.name == "unicode_nfc_preserved" {
            nfc_hash = Some(computed_hash);
        } else if vector.name == "unicode_nfd_preserved" {
            nfd_hash = Some(computed_hash);
        }
    }

    assert!(saw_spec_baseline, "spec_baseline_utf8_cjk vector missing");
    assert_ne!(
        nfc_hash.expect("nfc vector"),
        nfd_hash.expect("nfd vector"),
        "NFC and NFD inputs must not be implicitly normalized to the same hash"
    );
}

#[test]
fn canonical_hash_rejects_non_finite_floats_and_normalizes_negative_zero() {
    let ok_hash = compute_entity_content_hash(1, "id-1", false, &json!({ "ok": true }))
        .expect("finite json must succeed");
    assert!(ok_hash.starts_with("sha256:"));

    let neg_zero_bytes = canonicalize_jcs_bytes(&-0.0_f64).expect("-0.0 must canonicalize");
    assert_eq!(neg_zero_bytes, b"0");

    let nan_err = compute_entity_content_hash(1, "id-1", false, &f64::NAN)
        .expect_err("NaN float must fail JCS serialization");
    assert_eq!(nan_err.code, DuskErrorCode::InternalError);

    let inf_err = compute_entity_content_hash(1, "id-1", false, &f64::INFINITY)
        .expect_err("Infinity float must fail JCS serialization");
    assert_eq!(inf_err.code, DuskErrorCode::InternalError);
}

// ============================================================================
// HLC State Machine Tests
// ============================================================================

#[test]
fn hlc_device_short_and_parse_roundtrip() {
    let device_id = "550e8400-e29b-41d4-a716-446655440000";
    let short = derive_device_short(device_id);
    assert_eq!(short.len(), 8);
    assert!(short
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    let clock = HlcClock::new(device_id.to_string());
    assert_eq!(clock.device_short(), short);
    assert_eq!(clock.device_id(), device_id);

    let parsed = Hlc::parse("1766106544123-0042-a1b2c3d4").expect("valid HLC string");
    assert_eq!(parsed.wall_ms, 1_766_106_544_123);
    assert_eq!(parsed.counter, 42);
    assert_eq!(parsed.device_short, "a1b2c3d4");
    assert_eq!(parsed.to_string(), "1766106544123-0042-a1b2c3d4");
}

#[test]
fn hlc_parse_rejects_malformed_inputs() {
    let invalid_cases = [
        "",
        "1766106544123-0000-a1b2c3d",  // too short
        "1766106544123-0000-A1B2C3D4", // uppercase hex rejected
        "1766106544123_0000-a1b2c3d4", // wrong separator
        "176610654412a-0000-a1b2c3d4", // non-digit wall_ms
        "1766106544123-00a0-a1b2c3d4", // non-digit counter
        "1766106544123-0000-g1b2c3d4", // non-hex device_short
    ];

    for raw in invalid_cases {
        let err = match Hlc::parse(raw) {
            Ok(parsed) => panic!("must reject '{raw}', got {parsed}"),
            Err(err) => err,
        };
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }
}

#[test]
fn hlc_tick_local_monotonic_across_same_ms_advance_and_rollback() {
    let mut clock = HlcClock::new("device-alpha".to_string());
    let short = clock.device_short().to_string();

    // First tick at exact 0 works without incrementing to 0001
    let mut zero_clock = HlcClock::new("device-zero".to_string());
    let t0 = zero_clock.send_local(0).expect("wall_ms=0 allowed");
    assert_eq!((t0.wall_ms, t0.counter), (0, 0));

    // Initial tick
    let h1 = clock.tick_local(1_766_106_544_100).expect("tick 1");
    assert_eq!(h1, format!("1766106544100-0000-{short}"));

    // Same millisecond increments counter
    let h2 = clock.tick_local(1_766_106_544_100).expect("tick 2");
    assert_eq!(h2, format!("1766106544100-0001-{short}"));

    // Physical clock regresses by 50ms -> logical wall stays at 1_766_106_544_100 and counter increments
    let h3 = clock.tick_local(1_766_106_544_050).expect("tick 3");
    assert_eq!(h3, format!("1766106544100-0002-{short}"));

    // Physical clock advances -> counter resets to 0
    let h4 = clock.tick_local(1_766_106_544_200).expect("tick 4");
    assert_eq!(h4, format!("1766106544200-0000-{short}"));

    // Strict lexicographical ordering
    assert!(h1 < h2);
    assert!(h2 < h3);
    assert!(h3 < h4);
}

#[test]
fn hlc_counter_9999_carries_when_within_drift_and_errors_at_drift_ceiling() {
    let base_ms: i64 = 1_766_106_544_000;

    // Case 1: l_prev == now_ms, c_prev == 9999 -> carries to (base_ms + 1, 0)
    let mut clock =
        HlcClock::from_state("device-carry".to_string(), base_ms, MAX_HLC_COUNTER).expect("state");
    let carried = clock.send_local(base_ms).expect("carry within drift limit");
    assert_eq!(carried.wall_ms, base_ms + 1);
    assert_eq!(carried.counter, 0);
    assert_eq!(clock.last_wall_ms(), base_ms + 1);
    assert_eq!(clock.last_counter(), 0);

    // Case 2: l_prev == now_ms + MAX_CLOCK_DRIFT_MS, c_prev == 9999 -> cannot carry past drift ceiling
    let ceiling_ms = base_ms + MAX_CLOCK_DRIFT_MS;
    let mut capped = HlcClock::from_state("device-capped".to_string(), ceiling_ms, MAX_HLC_COUNTER)
        .expect("state");
    let err = capped
        .tick_local(base_ms)
        .expect_err("must fail with clock_overflow when carry exceeds drift ceiling");
    assert_eq!(err.message_key, "error.hlc.clock_overflow");
    assert!(
        err.retryable,
        "clock_overflow should be retryable after waiting 1ms"
    );
    // Internal state must remain untouched on error
    assert_eq!(capped.last_wall_ms(), ceiling_ms);
    assert_eq!(capped.last_counter(), MAX_HLC_COUNTER);
}

#[test]
fn hlc_merge_remote_handles_all_four_branches() {
    let now_ms: i64 = 1_766_106_544_500;
    let mut clock = HlcClock::from_state("device-local".to_string(), now_ms, 5).expect("state");
    let short = clock.device_short().to_string();

    // Branch 1: l_new == l_prev == l_r -> max(c_prev, c_r) + 1
    let r1 = format!("{now_ms:013}-0009-bbbbbbbb");
    let m1 = clock.merge_remote(&r1, now_ms).expect("branch 1");
    assert_eq!(m1, format!("{now_ms:013}-0010-{short}"));

    // Branch 2: l_new == l_prev (> l_r and >= now_ms) -> c_prev + 1
    let older_r = format!("{:013}-0099-bbbbbbbb", now_ms - 100);
    let m2 = clock.merge_remote(&older_r, now_ms).expect("branch 2");
    assert_eq!(m2, format!("{now_ms:013}-0011-{short}"));

    // Branch 3: l_new == l_r (> l_prev and > now_ms, within 60s drift) -> c_r + 1
    let ahead_ms = now_ms + 5_000;
    let ahead_r = format!("{ahead_ms:013}-0003-bbbbbbbb");
    let m3 = clock.merge_remote(&ahead_r, now_ms).expect("branch 3");
    assert_eq!(m3, format!("{ahead_ms:013}-0004-{short}"));

    // Branch 4: now_ms strictly ahead of both l_prev and l_r -> (now_ms, 0)
    let later_now = ahead_ms + 1_000;
    let m4 = clock.merge_remote(&ahead_r, later_now).expect("branch 4");
    assert_eq!(m4, format!("{later_now:013}-0000-{short}"));
}

#[test]
fn hlc_merge_remote_rejects_drift_over_60s_without_mutating_state() {
    let now_ms: i64 = 1_766_106_544_000;
    let mut clock = HlcClock::from_state("device-local".to_string(), now_ms, 2).expect("state");

    // Exactly +60_000ms is accepted
    let exact_limit_ms = now_ms + MAX_CLOCK_DRIFT_MS;
    let exact_remote = format!("{exact_limit_ms:013}-0001-cccccccc");
    let merged = clock
        .receive_remote(&exact_remote, now_ms)
        .expect("exact 60s drift must be accepted");
    assert_eq!(merged.wall_ms, exact_limit_ms);
    assert_eq!(merged.counter, 2);

    // +60_001ms must be rejected and must NOT advance clock state
    let prev_wall = clock.last_wall_ms();
    let prev_counter = clock.last_counter();
    let too_far_ms = now_ms + MAX_CLOCK_DRIFT_MS + 1;
    let too_far_remote = format!("{too_far_ms:013}-0000-dddddddd");
    let err = clock
        .merge_remote(&too_far_remote, now_ms)
        .expect_err("drift > 60s must be rejected");
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
    assert_eq!(err.message_key, "error.hlc.clock_drift_exceeded");
    assert_eq!(clock.last_wall_ms(), prev_wall);
    assert_eq!(clock.last_counter(), prev_counter);

    // Remote at exact drift ceiling with counter 9999 fails overflow cleanly without mutating state
    let ceiling_overflow_remote = format!("{exact_limit_ms:013}-9999-eeeeeeee");
    let overflow_err = clock
        .merge_remote(&ceiling_overflow_remote, now_ms)
        .expect_err("counter 9999 at drift ceiling must overflow");
    assert_eq!(overflow_err.message_key, "error.hlc.clock_overflow");
    assert_eq!(clock.last_wall_ms(), prev_wall);
    assert_eq!(clock.last_counter(), prev_counter);
}

#[test]
fn hlc_collision_tie_breaker_is_deterministic() {
    let hlc_a = Hlc::new(1_766_106_544_123, 7, "a1b2c3d4").expect("hlc a");
    let hlc_b = Hlc::new(1_766_106_544_123, 7, "a1b2c3d4").expect("hlc b");

    // Different full device_id breaks device_short collision
    assert_eq!(
        compare_hlc_with_tie_breaker(
            &hlc_a,
            "device-0001",
            "sha256:ffff",
            &hlc_b,
            "device-0002",
            "sha256:0000"
        ),
        Ordering::Less
    );

    // Identical HLC and device_id falls back to content_hash lexicographical order
    assert_eq!(
        compare_hlc_with_tie_breaker(
            &hlc_a,
            "device-0001",
            "sha256:aaaa",
            &hlc_b,
            "device-0001",
            "sha256:bbbb"
        ),
        Ordering::Less
    );
    assert_eq!(
        compare_hlc_with_tie_breaker(
            &hlc_a,
            "device-0001",
            "sha256:aaaa",
            &hlc_b,
            "device-0001",
            "sha256:aaaa"
        ),
        Ordering::Equal
    );
}

// ============================================================================
// Domain Entities Schema, Extensions Losslessness & Hash Exclusion Tests
// ============================================================================

#[test]
fn uuidv7_generator_produces_valid_v7_ids() {
    let id = new_uuid_v7();
    let parsed = Uuid::parse_str(&id).expect("valid UUID");
    assert_eq!(parsed.get_version(), Some(Version::SortRand));
}

#[test]
fn character_roundtrip_preserves_unknown_extensions_and_ignores_volatile_headers() {
    let mut extensions = Map::new();
    extensions.insert("talkativeness".to_string(), json!(0.75));
    extensions.insert(
        "community_plugin".to_string(),
        json!({ "nested_flag": true, "tags": ["v3", "custom"], "score": 42 }),
    );

    let mut character = Character {
        meta: sample_meta("0195a3b0-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: CharacterData {
            name: "艾琳（Erin）".to_string(),
            nickname: Some("Erin".to_string()),
            avatar_blob: Some("blobs/a3/a3f91c.png".to_string()),
            description: "暮光酒馆守夜人".to_string(),
            tags: vec!["fantasy".to_string(), "tavern".to_string()],
            bound_world_info_ids: vec!["0195a3b1-7c4e-7000-8a1b-4c5d6e7f8091".to_string()],
            assets: vec![CharacterAsset {
                asset_type: "icon".to_string(),
                name: "main".to_string(),
                blob_path: "blobs/a3/a3f91c.png".to_string(),
                ext: "png".to_string(),
            }],
            regex_scripts: vec![RegexScript {
                id: "rx-1".to_string(),
                script_name: "strip-ooc".to_string(),
                find_regex: r"\(OOC:.*\)".to_string(),
                replace_string: String::new(),
                placement: vec![RegexPlacement::AiOutput],
                disabled: false,
                display_only: true,
                prompt_only: false,
                min_depth: Some(0),
                max_depth: None,
                extensions: Map::new(),
            }],
            extensions,
            ..CharacterData::default()
        },
    };

    let h1 = character.refresh_content_hash().expect("hash character");
    assert!(h1.starts_with("sha256:"));
    assert_eq!(h1.len(), 7 + 64);

    // JSON round-trip preserves flattened meta and arbitrary extensions losslessly
    let serialized = serde_json::to_string(&character).expect("serialize character");
    let value: Value = serde_json::from_str(&serialized).expect("parse json value");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["data"]["assets"][0]["type"], "icon");
    assert_eq!(
        value["data"]["extensions"]["community_plugin"]["nested_flag"],
        true
    );

    let mut deserialized: Character = serde_json::from_str(&serialized).expect("deserialize");
    assert_eq!(deserialized, character);

    // Mutating volatile header fields must NOT change content_hash
    deserialized.meta.rev = 99;
    deserialized.meta.hlc = "1766106999999-0099-ffffffff".to_string();
    deserialized.meta.updated_at = fixed_utc("2026-12-20T12:00:00.000Z");
    deserialized.meta.content_hash = "sha256:stale".to_string();
    assert_eq!(deserialized.compute_content_hash().expect("recompute"), h1);

    // Mutating business payload MUST change content_hash
    deserialized.data.description.push('！');
    assert_ne!(deserialized.compute_content_hash().expect("recompute"), h1);
}

#[test]
fn persona_world_info_and_preset_roundtrip_and_hash() {
    // Persona
    let mut persona = Persona {
        meta: sample_meta("0195a3b2-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: PersonaData {
            name: "旅人".to_string(),
            avatar_blob: None,
            description: "暮光时分造访酒馆的流浪学者".to_string(),
            injection_position: PersonaInjectionPosition::InPrompt,
            injection_depth: 0,
            is_default: true,
        },
    };
    let persona_hash = persona.refresh_content_hash().expect("persona hash");
    let persona_json = serde_json::to_string(&persona).expect("serialize persona");
    assert!(persona_json.contains("\"injection_position\":\"in_prompt\""));
    let persona_back: Persona = serde_json::from_str(&persona_json).expect("deserialize persona");
    assert_eq!(
        persona_back.compute_content_hash().expect("rehash"),
        persona_hash
    );

    // WorldInfo
    let mut wi_ext = Map::new();
    wi_ext.insert("custom_book_meta".to_string(), json!("preserved"));
    let mut entry_ext = Map::new();
    entry_ext.insert("decorator_hint".to_string(), json!(["depth_lock"]));

    let mut wi = WorldInfo {
        meta: sample_meta("0195a3b1-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: WorldInfoData {
            name: "暮光港设定集".to_string(),
            description: "港口世界观".to_string(),
            scan_depth: 4,
            token_budget: 2048,
            recursive_scanning: true,
            max_recursion_steps: 3,
            entries: vec![WorldInfoEntry {
                uid: "entry-001".to_string(),
                comment: "暮光酒馆背景".to_string(),
                keys: vec!["暮光酒馆".to_string(), "DuskTavern".to_string()],
                secondary_keys: vec!["夜晚".to_string()],
                selective_logic: SelectiveLogic::AndAny,
                content: "海雾笼罩的酒馆。".to_string(),
                position: WorldInfoPosition::BeforeChar,
                extensions: entry_ext,
                ..WorldInfoEntry::default()
            }],
            extensions: wi_ext,
        },
    };
    let wi_hash = wi.refresh_content_hash().expect("wi hash");
    let wi_json = serde_json::to_string(&wi).expect("serialize wi");
    let wi_back: WorldInfo = serde_json::from_str(&wi_json).expect("deserialize wi");
    assert_eq!(wi_back, wi);
    assert_eq!(wi_back.compute_content_hash().expect("rehash"), wi_hash);

    // Preset
    let mut preset = Preset {
        meta: sample_meta("0195a3b3-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: PresetData {
            name: "沉浸叙事预设".to_string(),
            provider_profile_ref: "openai-default".to_string(),
            model_id: "gpt-4.1".to_string(),
            sampling: SamplingParams::default(),
            ..PresetData::default()
        },
    };
    assert_eq!(preset.data.prompt_order.len(), 10);
    assert_eq!(preset.data.prompt_order[0].kind, PromptBlockKind::System);
    assert_eq!(preset.data.prompt_order[1].kind, PromptBlockKind::Marker);

    let preset_hash = preset.refresh_content_hash().expect("preset hash");
    let preset_val = serde_json::to_value(&preset).expect("preset json value");
    // Marker blocks omit role & content
    assert!(preset_val["data"]["prompt_order"][1].get("role").is_none());
    assert!(preset_val["data"]["prompt_order"][1]
        .get("content")
        .is_none());
    let preset_back: Preset = serde_json::from_value(preset_val).expect("deserialize preset");
    assert_eq!(
        preset_back.compute_content_hash().expect("rehash"),
        preset_hash
    );
}

#[test]
fn chat_meta_hash_excludes_view_preferences_and_derived_summaries() {
    let mut chat = ChatMeta {
        meta: sample_meta("0195a3b4-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: ChatMetaData {
            title: "暮光港初遇".to_string(),
            character_id: "0195a3b0-7c4e-7000-8a1b-4c5d6e7f8091".to_string(),
            persona_id: Some("0195a3b2-7c4e-7000-8a1b-4c5d6e7f8091".to_string()),
            preset_id: Some("0195a3b3-7c4e-7000-8a1b-4c5d6e7f8091".to_string()),
            extra_world_info_ids: vec![],
            active_leaf_msg_id: Some("msg-1".to_string()),
            author_note: AuthorNote {
                content: "保持克制与电影感".to_string(),
                depth: 4,
                role: MessageRole::System,
                enabled: true,
            },
            message_count: 10,
            last_message_preview: "旧预览".to_string(),
        },
    };

    let base_hash = chat.refresh_content_hash().expect("chat meta hash");

    // Changing excluded local view preference, derived summaries, and volatile headers MUST NOT change hash
    chat.data.active_leaf_msg_id = Some("msg-999".to_string());
    chat.data.message_count = 420;
    chat.data.last_message_preview = "全新的最后一条消息摘要...".to_string();
    chat.meta.rev = 88;
    chat.meta.hlc = "1766106999999-0007-12345678".to_string();
    chat.meta.updated_at = fixed_utc("2026-12-21T00:00:00.000Z");
    chat.meta.content_hash = "sha256:ignored".to_string();

    assert_eq!(
        chat.compute_content_hash().expect("recompute"),
        base_hash,
        "active_leaf_msg_id, message_count, last_message_preview, and volatile headers must be excluded from ChatMeta content_hash"
    );

    // Changing real config field MUST change hash
    chat.data.author_note.depth = 2;
    assert_ne!(chat.compute_content_hash().expect("recompute"), base_hash);
}

#[test]
fn chat_message_hash_matches_golden_vector_and_excludes_active_swipe() {
    let mut extra = Map::new();
    extra.insert("beta".to_string(), json!([true, null]));
    extra.insert("alpha".to_string(), json!(1));

    let mut msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: "0195a3b9-7c4e-7000-8a1b-4c5d6e7f8099".to_string(),
        parent_id: Some("0195a3b8-7c4e-7000-8a1b-4c5d6e7f8098".to_string()),
        rev: 1,
        hlc: "1766106544999-0000-a1b2c3d4".to_string(),
        created_at: fixed_utc("2026-12-19T01:15:00Z"),
        updated_at: fixed_utc("2026-12-19T01:15:00Z"),
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::Assistant,
        speaker_id: Some("0195a3b0-7c4e-7000-8a1b-4c5d6e7f8091".to_string()),
        speaker_name: "艾琳".to_string(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: "sw-1".to_string(),
            content: "欢迎来到暮光酒馆。".to_string(),
            reasoning: None,
            model: Some("gpt-4.1".to_string()),
            token_count: Some(182),
            created_at: fixed_utc("2026-12-19T01:15:00Z"),
            conflict_origin: None,
        }],
        extra,
    };

    let h = msg.refresh_content_hash().expect("message hash");
    assert_eq!(
        h, "sha256:bf88c3276abc3f081c3c58780dc39a2bab794207a5ee0eb88bee02eb55a6f215",
        "ChatMessage::compute_content_hash must match chat_message_canonical golden vector"
    );

    // Changing active_swipe and volatile headers MUST NOT change hash
    msg.active_swipe = 99;
    msg.rev = 12;
    msg.hlc = "1766106999999-0003-87654321".to_string();
    msg.updated_at = fixed_utc("2026-12-20T05:00:00Z");
    msg.content_hash = "sha256:stale".to_string();
    assert_eq!(msg.compute_content_hash().expect("recompute"), h);

    // Out-of-bounds active_swipe clamps safely to last swipe
    assert_eq!(
        msg.active_swipe_ref().expect("clamped swipe").swipe_id,
        "sw-1"
    );

    // Adding a swipe MUST change hash
    msg.swipes.push(MessageSwipe {
        swipe_id: "sw-2".to_string(),
        content: "另一句候选开场白。".to_string(),
        reasoning: Some("构思中...".to_string()),
        model: Some("gpt-4.1".to_string()),
        token_count: Some(205),
        created_at: fixed_utc("2026-12-19T01:15:10Z"),
        conflict_origin: Some("device-b".to_string()),
    });
    assert_ne!(msg.compute_content_hash().expect("recompute"), h);
}

#[test]
fn group_chat_meta_reserved_schema_roundtrip_and_hash_exclusions() {
    let mut group = GroupChatMeta {
        meta: sample_meta("0195a3b5-7c4e-7000-8a1b-4c5d6e7f8091"),
        data: GroupChatMetaData {
            title: "暮光圆桌".to_string(),
            persona_id: Some("0195a3b2-7c4e-7000-8a1b-4c5d6e7f8091".to_string()),
            preset_id: None,
            extra_world_info_ids: vec!["0195a3b1-7c4e-7000-8a1b-4c5d6e7f8091".to_string()],
            members: vec![
                GroupMember {
                    character_id: "char-1".to_string(),
                    enabled: true,
                    muted: false,
                    talkativeness: 0.6,
                    order: 0,
                },
                GroupMember {
                    character_id: "char-2".to_string(),
                    enabled: true,
                    muted: true,
                    talkativeness: 0.4,
                    order: 1,
                },
            ],
            activation_strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            generation_mode: GroupGenerationMode::Swap,
            active_leaf_msg_id: Some("msg-10".to_string()),
            author_note: AuthorNote::default(),
            message_count: 10,
            last_message_preview: "摘要A".to_string(),
        },
    };

    let base_hash = group.refresh_content_hash().expect("group hash");
    let json_str = serde_json::to_string(&group).expect("serialize group");
    let mut restored: GroupChatMeta = serde_json::from_str(&json_str).expect("deserialize group");
    assert_eq!(restored, group);

    // Excluded fields do not change hash
    restored.data.active_leaf_msg_id = Some("msg-99".to_string());
    restored.data.message_count = 999;
    restored.data.last_message_preview = "摘要B".to_string();
    assert_eq!(restored.compute_content_hash().expect("rehash"), base_hash);

    // Business config change updates hash
    restored.data.generation_mode = GroupGenerationMode::Join;
    assert_ne!(restored.compute_content_hash().expect("rehash"), base_hash);
}
