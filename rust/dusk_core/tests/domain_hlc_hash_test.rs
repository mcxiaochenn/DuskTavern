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
    CURRENT_SCHEMA_VERSION, MAX_CLOCK_DRIFT_MS, MAX_HLC_COUNTER, MAX_WALL_MS,
};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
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

    // Top-level and nested -0.0 normalize to 0
    assert_eq!(
        canonicalize_jcs_bytes(&-0.0_f64).expect("-0.0 must canonicalize"),
        b"0"
    );
    let neg_zero_sampling = SamplingParams {
        temperature: Some(-0.0),
        frequency_penalty: Some(-0.0),
        ..SamplingParams::default()
    };
    let pos_zero_sampling = SamplingParams {
        temperature: Some(0.0),
        frequency_penalty: Some(0.0),
        ..SamplingParams::default()
    };
    assert_eq!(
        compute_jcs_sha256(&neg_zero_sampling).expect("neg zero sampling"),
        compute_jcs_sha256(&pos_zero_sampling).expect("pos zero sampling")
    );

    // All non-finite floats must be rejected
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = compute_entity_content_hash(1, "id-1", false, &bad)
            .expect_err("non-finite f64 must fail JCS serialization");
        assert_eq!(err.code, DuskErrorCode::InternalError);
    }
    let f32_nan_err = compute_entity_content_hash(1, "id-1", false, &f32::NAN)
        .expect_err("f32::NAN must fail JCS serialization");
    assert_eq!(f32_nan_err.code, DuskErrorCode::InternalError);
}

#[test]
fn jcs_handles_unicode_del_line_separators_flatten_duplicate_keys_and_malformed_maps() {
    // U+007F, U+2028, U+2029 remain raw UTF-8 per RFC 8785 §3.2.2.2
    let special = "a\u{007f}b\u{2028}c\u{2029}d";
    let encoded =
        String::from_utf8(canonicalize_jcs_bytes(&special).expect("special chars")).expect("utf8");
    assert_eq!(encoded, format!("\"{special}\""));

    // #[serde(flatten)] serialization works and sorts flattened keys by UTF-16 code units
    #[derive(Serialize)]
    struct Inner {
        z: i32,
        a: i32,
    }
    #[derive(Serialize)]
    struct Outer {
        m: bool,
        #[serde(flatten)]
        inner: Inner,
    }
    let flat_bytes = canonicalize_jcs_bytes(&Outer {
        m: true,
        inner: Inner { z: 2, a: 1 },
    })
    .expect("flatten struct");
    assert_eq!(flat_bytes, br#"{"a":1,"m":true,"z":2}"#);

    // Duplicate keys: last write wins cleanly in BTreeMap
    struct DuplicateKeyMap;
    impl Serialize for DuplicateKeyMap {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("b", &1)?;
            map.serialize_entry("a", &10)?;
            map.serialize_entry("b", &2)?;
            map.end()
        }
    }
    assert_eq!(
        canonicalize_jcs_bytes(&DuplicateKeyMap).expect("duplicate key map"),
        br#"{"a":10,"b":2}"#
    );

    // Consecutive serialize_key without serialize_value must error instead of dropping the key
    struct DoubleKeyMap;
    impl Serialize for DoubleKeyMap {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_key("orphan")?;
            map.serialize_key("second")?;
            map.serialize_value(&1)?;
            map.end()
        }
    }
    let double_key_err =
        canonicalize_jcs_bytes(&DoubleKeyMap).expect_err("consecutive serialize_key must fail");
    assert_eq!(double_key_err.code, DuskErrorCode::InternalError);

    // Map ending with pending key missing its value must error
    struct DanglingKeyMap;
    impl Serialize for DanglingKeyMap {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_key("orphan")?;
            map.end()
        }
    }
    let dangling_err = canonicalize_jcs_bytes(&DanglingKeyMap)
        .expect_err("dangling serialize_key at end must fail");
    assert_eq!(dangling_err.code, DuskErrorCode::InternalError);
}

// ============================================================================
// HLC State Machine Tests
// ============================================================================

#[test]
fn hlc_device_short_parse_and_serde_string_roundtrip() {
    let device_id = "550e8400-e29b-41d4-a716-446655440000";
    let short = derive_device_short(device_id);
    assert_eq!(short.len(), 8);
    assert!(short
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    let clock = HlcClock::try_new(device_id.to_string()).expect("valid device_id");
    assert_eq!(clock.device_short(), short);
    assert_eq!(clock.device_id(), device_id);

    let parsed = Hlc::parse("1766106544123-0042-a1b2c3d4").expect("valid HLC string");
    assert_eq!(parsed.wall_ms(), 1_766_106_544_123);
    assert_eq!(parsed.counter(), 42);
    assert_eq!(parsed.device_short(), "a1b2c3d4");
    assert_eq!(parsed.to_string(), "1766106544123-0042-a1b2c3d4");

    // Hlc serializes strictly as canonical 27-byte JSON string (never a JSON object)
    let serialized = serde_json::to_string(&parsed).expect("serialize Hlc");
    assert_eq!(serialized, "\"1766106544123-0042-a1b2c3d4\"");
    let deserialized: Hlc = serde_json::from_str(&serialized).expect("deserialize Hlc");
    assert_eq!(deserialized, parsed);

    // Rejects object-shaped JSON and invalid strings during deserialization
    assert!(serde_json::from_str::<Hlc>(
        r#"{"wall_ms":1766106544123,"counter":42,"device_short":"a1b2c3d4"}"#
    )
    .is_err());
    assert!(serde_json::from_str::<Hlc>(r#""-000000000001-0000-a1b2c3d4""#).is_err());
    assert!(serde_json::from_str::<Hlc>(r#""1766106544123-0000-A1B2C3D4""#).is_err());
}

#[test]
fn hlc_parse_and_constructors_reject_malformed_and_invalid_inputs() {
    // 27-byte UTF-8 string containing multibyte characters must be rejected safely without panic
    let utf8_27_bytes = "暮光酒馆守夜人123456"; // 7 * 3 + 6 = 27 bytes
    assert_eq!(utf8_27_bytes.len(), 27);

    let invalid_cases = [
        "",
        "1766106544123-0000-a1b2c3d",  // too short
        "1766106544123-0000-A1B2C3D4", // uppercase hex rejected
        "1766106544123_0000-a1b2c3d4", // wrong separator
        "176610654412a-0000-a1b2c3d4", // non-digit wall_ms
        "1766106544123-00a0-a1b2c3d4", // non-digit counter
        "1766106544123-0000-g1b2c3d4", // non-hex device_short
        utf8_27_bytes,                 // 27 bytes non-ASCII UTF-8
    ];

    for raw in invalid_cases {
        let err = match Hlc::parse(raw) {
            Ok(parsed) => panic!("must reject '{raw}', got {parsed}"),
            Err(err) => err,
        };
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }

    // Empty / whitespace device_id and out-of-range wall_ms / counter rejected
    assert_eq!(
        HlcClock::try_new("   ".to_string())
            .expect_err("blank device_id")
            .message_key,
        "error.hlc.invalid_device_id"
    );
    assert_eq!(
        HlcClock::from_state("".to_string(), 1000, 0)
            .expect_err("empty device_id")
            .message_key,
        "error.hlc.invalid_device_id"
    );
    assert_eq!(
        HlcClock::from_state("dev-1".to_string(), -1, 0)
            .expect_err("negative l_prev")
            .message_key,
        "error.hlc.invalid_wall_time"
    );
    assert_eq!(
        HlcClock::from_state("dev-1".to_string(), MAX_WALL_MS + 1, 0)
            .expect_err("l_prev > MAX_WALL_MS")
            .message_key,
        "error.hlc.invalid_wall_time"
    );
    assert_eq!(
        HlcClock::from_state("dev-1".to_string(), 1000, MAX_HLC_COUNTER + 1)
            .expect_err("counter > 9999")
            .message_key,
        "error.hlc.invalid_counter"
    );

    let mut clock = HlcClock::try_new("dev-1".to_string()).expect("clock");
    assert_eq!(
        clock.tick_local(-1).expect_err("negative now_ms").code,
        DuskErrorCode::InvalidInput
    );
    assert_eq!(
        clock
            .tick_local(MAX_WALL_MS + 1)
            .expect_err("now_ms > MAX_WALL_MS")
            .code,
        DuskErrorCode::InvalidInput
    );
}

#[test]
fn hlc_tick_local_monotonic_across_same_ms_advance_and_rollback() {
    let mut clock = HlcClock::new("device-alpha".to_string());
    let short = clock.device_short().to_string();

    // First tick at exact 0 works without incrementing to 0001
    let mut zero_clock = HlcClock::new("device-zero".to_string());
    let t0 = zero_clock.send_local(0).expect("wall_ms=0 allowed");
    assert_eq!((t0.wall_ms(), t0.counter()), (0, 0));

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
fn hlc_counter_9999_carries_when_within_drift_and_errors_at_drift_or_max_wall_ceiling() {
    let base_ms: i64 = 1_766_106_544_000;

    // Case 1: l_prev == now_ms, c_prev == 9999 -> carries to (base_ms + 1, 0)
    let mut clock =
        HlcClock::from_state("device-carry".to_string(), base_ms, MAX_HLC_COUNTER).expect("state");
    let carried = clock.send_local(base_ms).expect("carry within drift limit");
    assert_eq!(carried.wall_ms(), base_ms + 1);
    assert_eq!(carried.counter(), 0);
    assert_eq!(clock.last_wall_ms(), base_ms + 1);
    assert_eq!(clock.last_counter(), 0);

    // Case 2: l_prev == now_ms + MAX_CLOCK_DRIFT_MS, c_prev == 9999 -> retryable drift ceiling error
    let ceiling_ms = base_ms + MAX_CLOCK_DRIFT_MS;
    let mut capped = HlcClock::from_state("device-capped".to_string(), ceiling_ms, MAX_HLC_COUNTER)
        .expect("state");
    let err = capped
        .tick_local(base_ms)
        .expect_err("must fail with clock_overflow when carry exceeds drift ceiling");
    assert_eq!(err.message_key, "error.hlc.clock_overflow");
    assert!(
        err.retryable,
        "clock_overflow at drift ceiling should be retryable after waiting 1ms"
    );
    assert_eq!(capped.last_wall_ms(), ceiling_ms);
    assert_eq!(capped.last_counter(), MAX_HLC_COUNTER);

    // Case 3: hard 13-digit MAX_WALL_MS ceiling with counter 9999 -> non-retryable overflow
    let mut max_clock =
        HlcClock::from_state("device-max".to_string(), MAX_WALL_MS, MAX_HLC_COUNTER)
            .expect("max state");
    let hard_err = max_clock
        .tick_local(MAX_WALL_MS)
        .expect_err("cannot carry past MAX_WALL_MS");
    assert_eq!(hard_err.message_key, "error.hlc.clock_overflow");
    assert!(
        !hard_err.retryable,
        "hard MAX_WALL_MS overflow is not retryable"
    );
    assert_eq!(max_clock.last_wall_ms(), MAX_WALL_MS);
    assert_eq!(max_clock.last_counter(), MAX_HLC_COUNTER);
}

#[test]
fn hlc_uninitialized_receive_remote_handles_all_cases() {
    let now_ms: i64 = 1_766_106_544_000;

    // 1. Fresh clock receives remote ahead of now_ms (within drift) -> (remote.wall_ms, remote.counter + 1)
    let mut c1 = HlcClock::try_new("fresh-1".to_string()).expect("clock");
    let r_ahead = format!("{:013}-0007-aaaaaaaa", now_ms + 500);
    let m1 = c1.receive_remote(&r_ahead, now_ms).expect("ahead merge");
    assert_eq!((m1.wall_ms(), m1.counter()), (now_ms + 500, 8));

    // 2. Fresh clock receives remote behind now_ms -> (now_ms, 0)
    let mut c2 = HlcClock::try_new("fresh-2".to_string()).expect("clock");
    let r_behind = format!("{:013}-0042-aaaaaaaa", now_ms - 500);
    let m2 = c2.receive_remote(&r_behind, now_ms).expect("behind merge");
    assert_eq!((m2.wall_ms(), m2.counter()), (now_ms, 0));

    // 3. Fresh clock receives remote with counter=9999 within drift -> carries to (remote.wall_ms + 1, 0)
    let mut c3 = HlcClock::try_new("fresh-3".to_string()).expect("clock");
    let r_carry = format!("{:013}-9999-aaaaaaaa", now_ms + 100);
    let m3 = c3.receive_remote(&r_carry, now_ms).expect("remote carry");
    assert_eq!((m3.wall_ms(), m3.counter()), (now_ms + 101, 0));

    // 4. Fresh clock rejects remote exceeding 60s drift without initializing
    let mut c4 = HlcClock::try_new("fresh-4".to_string()).expect("clock");
    let r_drift = format!("{:013}-0000-aaaaaaaa", now_ms + MAX_CLOCK_DRIFT_MS + 1);
    let err = c4
        .receive_remote(&r_drift, now_ms)
        .expect_err("drift rejected on fresh clock");
    assert_eq!(err.message_key, "error.hlc.clock_drift_exceeded");
    assert_eq!((c4.last_wall_ms(), c4.last_counter()), (0, 0));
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

    // Branch 3 with remote counter=9999 carry within drift
    let ahead_carry_ms = ahead_ms + 100;
    let ahead_carry_r = format!("{ahead_carry_ms:013}-9999-bbbbbbbb");
    let m3_carry = clock
        .merge_remote(&ahead_carry_r, now_ms)
        .expect("branch 3 carry");
    assert_eq!(m3_carry, format!("{:013}-0000-{short}", ahead_carry_ms + 1));

    // Branch 4: now_ms strictly ahead of both l_prev and l_r -> (now_ms, 0)
    let later_now = ahead_carry_ms + 1_000;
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
    assert_eq!(merged.wall_ms(), exact_limit_ms);
    assert_eq!(merged.counter(), 2);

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
fn character_roundtrip_preserves_unknown_extensions_and_atomic_tombstone_delete() {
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

    // JSON round-trip preserves flattened meta, fixed 3-digit ms timestamps, and arbitrary extensions
    let serialized = serde_json::to_string(&character).expect("serialize character");
    let value: Value = serde_json::from_str(&serialized).expect("parse json value");
    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["created_at"], "2026-12-19T01:00:00.000Z");
    assert_eq!(value["data"]["assets"][0]["type"], "icon");
    assert_eq!(
        value["data"]["extensions"]["community_plugin"]["nested_flag"],
        true
    );

    let mut deserialized: Character = serde_json::from_str(&serialized).expect("deserialize");
    assert_eq!(deserialized, character);

    // Mutating volatile header fields via bump_revision must NOT change content_hash
    deserialized.meta.bump_revision(
        "1766106999999-0099-ffffffff",
        fixed_utc("2026-12-20T12:00:00.999999Z"),
        h1.clone(),
    );
    assert_eq!(deserialized.meta.rev, 2);
    assert_eq!(deserialized.compute_content_hash().expect("recompute"), h1);

    // Atomic mark_deleted updates deleted=true, deleted_at, rev, and tombstone content_hash
    let del_time = fixed_utc("2026-12-21T08:30:00.123456Z");
    let del_hash = deserialized
        .mark_deleted("1766107000000-0001-a1b2c3d4", del_time)
        .expect("mark deleted");
    assert!(deserialized.meta.deleted);
    assert_eq!(
        deserialized.meta.deleted_at,
        Some(fixed_utc("2026-12-21T08:30:00.123Z"))
    );
    assert_eq!(deserialized.meta.rev, 3);
    assert_eq!(deserialized.meta.content_hash, del_hash);
    assert_eq!(
        deserialized.compute_content_hash().expect("tombstone hash"),
        del_hash
    );
    assert_ne!(del_hash, h1);

    // Mutating business payload MUST change content_hash
    deserialized.data.description.push('！');
    assert_ne!(
        deserialized.compute_content_hash().expect("recompute"),
        del_hash
    );
}

#[test]
fn persona_world_info_and_preset_roundtrip_defaults_and_hash() {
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

    // Minimal JSON deserialization triggers all #[serde(default = "...")] defaults cleanly
    let minimal_char: CharacterData =
        serde_json::from_value(json!({ "name": "Minimal" })).expect("minimal character");
    assert_eq!(minimal_char.source_spec, "chara_card_v3");

    let minimal_wi: WorldInfoData =
        serde_json::from_value(json!({ "name": "Book", "entries": [{ "uid": "e1" }] }))
            .expect("minimal world info");
    assert_eq!(minimal_wi.scan_depth, 4);
    assert_eq!(minimal_wi.token_budget, 2048);
    assert_eq!(minimal_wi.max_recursion_steps, 3);
    assert!(minimal_wi.entries[0].enabled);
    assert_eq!(minimal_wi.entries[0].order, 100);
    assert_eq!(minimal_wi.entries[0].priority, 10);
    assert_eq!(minimal_wi.entries[0].probability, 100);

    // Preset: omitted "sampling" uses SamplingParams::default(), explicit "sampling": {} yields None fields
    let minimal_preset: PresetData =
        serde_json::from_value(json!({ "name": "DefaultPreset" })).expect("minimal preset");
    assert_eq!(minimal_preset.max_context_tokens, 32_768);
    assert_eq!(minimal_preset.max_response_tokens, 1_024);
    assert_eq!(minimal_preset.sampling.temperature, Some(0.85));
    assert_eq!(minimal_preset.prompt_order.len(), 10);

    let explicit_empty_sampling: PresetData =
        serde_json::from_value(json!({ "name": "EmptySampling", "sampling": {} }))
            .expect("preset with empty sampling");
    assert_eq!(explicit_empty_sampling.sampling.temperature, None);
    assert_eq!(explicit_empty_sampling.sampling.top_p, None);

    // Preset roundtrip & marker block omission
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
    assert_eq!(preset.data.prompt_order[0].kind, PromptBlockKind::System);
    assert_eq!(preset.data.prompt_order[1].kind, PromptBlockKind::Marker);

    let preset_hash = preset.refresh_content_hash().expect("preset hash");
    let preset_val = serde_json::to_value(&preset).expect("preset json value");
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
            memory_mounts_override: None,
            active_leaf_msg_id: Some("msg-1".to_string()),
            author_note: AuthorNote {
                content: "保持克制与电影感".to_string(),
                depth: 4,
                role: MessageRole::System,
                enabled: true,
            },
            message_count: 10,
            last_message_preview: "旧预览".to_string(),
            summary: dusk_core::domain::ChatSummary::default(),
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

    // Atomic mark_deleted updates tombstone hash
    let del_hash = chat
        .mark_deleted(
            "1766107000000-0002-12345678",
            fixed_utc("2026-12-22T00:00:00.000Z"),
        )
        .expect("mark chat deleted");
    assert!(chat.meta.deleted);
    assert_eq!(chat.meta.content_hash, del_hash);
    assert_eq!(chat.compute_content_hash().expect("recompute"), del_hash);
}

#[test]
fn chat_message_hash_matches_golden_vector_normalizes_timestamps_and_excludes_active_swipe() {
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
        updated_at: fixed_utc("2026-12-19T01:15:00.000999999Z"),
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
            created_at: fixed_utc("2026-12-19T01:15:00.000987654Z"),
            conflict_origin: None,
        }],
        extra,
    };

    let h = msg.refresh_content_hash().expect("message hash");
    assert_eq!(
        h,
        "sha256:d67162e1752765d421b4126786c4d5d6f2a86bdea9e17c07e0c44dfa3178ef17",
        "ChatMessage::compute_content_hash must match chat_message_canonical golden vector with fixed 3-digit ms"
    );

    // Different RFC 3339 representations of the same millisecond produce the exact same serialized form & hash
    for ts_variant in [
        "2026-12-19T01:15:00Z",
        "2026-12-19T01:15:00.000Z",
        "2026-12-19T01:15:00.000999999Z",
        "2026-12-19T09:15:00.000456+08:00",
    ] {
        let mut raw_val = serde_json::to_value(&msg).expect("to_value");
        raw_val["swipes"][0]["created_at"] = json!(ts_variant);
        let parsed_msg: ChatMessage = serde_json::from_value(raw_val).expect("parse variant");
        assert_eq!(parsed_msg.compute_content_hash().expect("variant hash"), h);
        let reserialized = serde_json::to_value(&parsed_msg).expect("reserialize");
        assert_eq!(
            reserialized["swipes"][0]["created_at"],
            "2026-12-19T01:15:00.000Z"
        );
    }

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
        created_at: fixed_utc("2026-12-19T01:15:10.000Z"),
        conflict_origin: Some("device-b".to_string()),
    });
    assert_ne!(msg.compute_content_hash().expect("recompute"), h);

    // Atomic mark_deleted updates message tombstone hash and rev
    let pre_del_rev = msg.rev;
    let del_hash = msg
        .mark_deleted(
            "1766107000001-0000-87654321",
            fixed_utc("2026-12-21T01:00:00.456789Z"),
        )
        .expect("mark message deleted");
    assert!(msg.deleted);
    assert_eq!(msg.rev, pre_del_rev + 1);
    assert_eq!(msg.deleted_at, Some(fixed_utc("2026-12-21T01:00:00.456Z")));
    assert_eq!(msg.content_hash, del_hash);
    assert_eq!(msg.compute_content_hash().expect("recompute"), del_hash);

    // Empty swipes returns None safely
    msg.swipes.clear();
    assert!(msg.active_swipe_ref().is_none());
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
            memory_mounts_override: None,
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
            summary: dusk_core::domain::ChatSummary::default(),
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

    // Atomic mark_deleted updates group tombstone hash
    let del_hash = restored
        .mark_deleted(
            "1766107000002-0000-a1b2c3d4",
            fixed_utc("2026-12-22T02:00:00.000Z"),
        )
        .expect("mark group deleted");
    assert!(restored.meta.deleted);
    assert_eq!(restored.meta.content_hash, del_hash);
    assert_eq!(
        restored.compute_content_hash().expect("recompute"),
        del_hash
    );
}
