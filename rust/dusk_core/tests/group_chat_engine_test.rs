use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;

use dusk_core::domain::character::{CharacterData, RegexPlacement, RegexScript};
use dusk_core::domain::chat::{
    ChatMessage, GroupActivationStrategy, GroupChatMeta, GroupChatMetaData, GroupGenerationMode,
    GroupMember, MessageSwipe,
};
use dusk_core::domain::preset::{PresetData, PromptBlockKind, PromptOrderItem};
use dusk_core::domain::{
    Character, DuskErrorCode, EntityMeta, MessageRole, PersonaData, Timestamp,
};
use dusk_core::engine::{
    build_group_swap_prompt, schedule_next_speaker, GroupScheduleInput, GroupScheduleOutcome,
    GroupScheduleReason, GroupSwapPromptInput, PromptRole, WorldInfoScanConfig,
};
use dusk_core::storage::backup::{
    create_backup, inspect_backup, restore_backup, BackupCounts, BackupCreateOptions,
    BackupEntryMeta, BackupManifest, BackupScope, RestoreMode, BACKUP_FORMAT_NAME,
};
use dusk_core::storage::storage_report::{gc_orphan_blobs, get_storage_report};
use dusk_core::storage::{ChatKind, StorageEngine, INDEX_DB_FILE_NAME};
use serde_json::Map;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn make_member(
    id: &str,
    enabled: bool,
    muted: bool,
    talkativeness: f64,
    order: u32,
) -> GroupMember {
    GroupMember {
        character_id: id.to_owned(),
        enabled,
        muted,
        talkativeness,
        order,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_msg(
    id: &str,
    parent_id: Option<&str>,
    role: MessageRole,
    speaker_id: Option<&str>,
    speaker_name: &str,
    content: &str,
    hlc: &str,
    rev: u64,
) -> ChatMessage {
    let mut msg = ChatMessage {
        schema_version: 1,
        id: id.to_owned(),
        parent_id: parent_id.map(str::to_owned),
        rev,
        hlc: hlc.to_owned(),
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
        content_hash: String::new(),
        deleted: false,
        deleted_at: None,
        role,
        speaker_id: speaker_id.map(str::to_owned),
        speaker_name: speaker_name.to_owned(),
        active_swipe: 0,
        swipes: vec![MessageSwipe {
            swipe_id: format!("sw-{id}-{rev}"),
            content: content.to_owned(),
            reasoning: None,
            model: None,
            token_count: None,
            created_at: Timestamp::UNIX_EPOCH,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    let _ = msg.refresh_content_hash().expect("hash message");
    msg
}

fn make_group_meta(id: &str, title: &str, members: Vec<GroupMember>, hlc: &str) -> GroupChatMeta {
    let mut entity = GroupChatMeta {
        meta: EntityMeta::new(id, hlc, Timestamp::UNIX_EPOCH, "sha256:init"),
        data: GroupChatMetaData {
            title: title.to_owned(),
            members,
            activation_strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            generation_mode: GroupGenerationMode::Swap,
            ..GroupChatMetaData::default()
        },
    };
    let _ = entity.refresh_content_hash().expect("hash group meta");
    entity
}

fn sample_names() -> BTreeMap<String, (String, Option<String>)> {
    BTreeMap::from([
        ("al".to_owned(), ("Al".to_owned(), None)),
        (
            "alice".to_owned(),
            ("Alice".to_owned(), Some("Ali".to_owned())),
        ),
        (
            "irin".to_owned(),
            ("艾琳".to_owned(), Some("小艾".to_owned())),
        ),
        ("bob".to_owned(), ("Bob".to_owned(), None)),
    ])
}

#[test]
fn natural_scheduler_handles_mentions_tie_breaks_weighted_and_uniform_fallback() {
    let names = sample_names();
    let members = vec![
        make_member("al", true, false, 0.2, 0),
        make_member("alice", true, false, 0.8, 1),
        make_member("irin", true, false, 0.5, 2),
        make_member("bob", true, false, 0.0, 3),
    ];

    // 1. English word boundary: "Alice" must NOT match "Al".
    let m1 = vec![make_msg(
        "m1",
        None,
        MessageRole::User,
        None,
        "User",
        "Hey alice, what do you think?",
        "1000000000000-0000-00000001",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m1,
            manual_character_id: None,
            rng_seed: Some(42),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "alice".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );

    // 2. CJK substring + multiple mentions: earliest hit wins ("艾琳" before "Alice").
    let m2 = vec![make_msg(
        "m2",
        None,
        MessageRole::User,
        None,
        "User",
        "请问艾琳先说说，然后Alice补充。",
        "1000000000001-0000-00000001",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m2,
            manual_character_id: None,
            rng_seed: Some(7),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "irin".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );

    // 3. Nickname match + tie-break by `order ASC` when two aliases share start position.
    let m_nick = vec![make_msg(
        "mnick",
        None,
        MessageRole::User,
        None,
        "User",
        "Hey Ali, welcome back!",
        "1000000000002-0000-00000000",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m_nick,
            manual_character_id: None,
            rng_seed: Some(1),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "alice".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );

    let tie_names = BTreeMap::from([
        ("c2".to_owned(), ("星辰".to_owned(), None)),
        ("c1".to_owned(), ("星".to_owned(), None)),
    ]);
    let tie_members = vec![
        make_member("c2", true, false, 0.5, 2),
        make_member("c1", true, false, 0.5, 1),
    ];
    let m_tie = vec![make_msg(
        "mt",
        None,
        MessageRole::User,
        None,
        "User",
        "呼叫星辰！",
        "1000000000002-0000-00000001",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &tie_members,
            character_names: &tie_names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m_tie,
            manual_character_id: None,
            rng_seed: Some(1),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "c1".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );

    // 3b. Equal-order tie-break by `character_id ASC` + `allow_self_response == false` in Natural.
    let same_order_members = vec![
        make_member("zoe", true, false, 0.5, 1),
        make_member("amy", true, false, 0.5, 1),
    ];
    let same_order_names = BTreeMap::from([
        (
            "zoe".to_owned(),
            ("Zoe".to_owned(), Some("Star".to_owned())),
        ),
        (
            "amy".to_owned(),
            ("Amy".to_owned(), Some("Star".to_owned())),
        ),
    ]);
    let m_shared_nick = vec![make_msg(
        "mshared",
        None,
        MessageRole::User,
        None,
        "User",
        "Call Star!",
        "1000000000002-0000-00000002",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &same_order_members,
            character_names: &same_order_names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m_shared_nick,
            manual_character_id: None,
            rng_seed: Some(1),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "amy".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );
    let m_amy_just_spoke = vec![make_msg(
        "mamy",
        None,
        MessageRole::Assistant,
        Some("amy"),
        "Amy",
        "Amy mentions Star!",
        "1000000000002-0000-00000003",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &same_order_members,
            character_names: &same_order_names,
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            recent_messages: &m_amy_just_spoke,
            manual_character_id: None,
            rng_seed: Some(1),
        }),
        GroupScheduleOutcome::Selected {
            character_id: "zoe".to_owned(),
            reason: GroupScheduleReason::MentionMatch,
        }
    );

    // 3c. Duplicate member entry: muted canonical entry cannot be shadowed by later unmuted copy.
    let dup_members = vec![
        make_member("amy", true, true, 0.5, 0),
        make_member("amy", true, false, 0.5, 1),
        make_member("zoe", true, false, 0.5, 2),
    ];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &dup_members,
            character_names: &same_order_names,
            strategy: GroupActivationStrategy::List,
            allow_self_response: true,
            recent_messages: &[],
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "zoe".to_owned(),
            reason: GroupScheduleReason::ListRoundRobin,
        }
    );

    // 4. Weighted fallback across deterministic seeds when no member is mentioned (with >1.0 clamp).
    let weighted_members = vec![
        make_member("low", true, false, 0.1, 0),
        make_member("high", true, false, 9.0, 1),
        make_member("zero", true, false, 0.0, 2),
    ];
    let m_none = vec![make_msg(
        "mn",
        None,
        MessageRole::User,
        None,
        "User",
        "Anyone around?",
        "1000000000003-0000-00000001",
        1,
    )];
    let mut high_hits = 0usize;
    let mut zero_hits = 0usize;
    for seed in 0..200u64 {
        match schedule_next_speaker(&GroupScheduleInput {
            members: &weighted_members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m_none,
            manual_character_id: None,
            rng_seed: Some(seed),
        }) {
            GroupScheduleOutcome::Selected {
                character_id,
                reason: GroupScheduleReason::TalkativenessWeighted,
            } => {
                if character_id == "high" {
                    high_hits += 1;
                } else if character_id == "zero" {
                    zero_hits += 1;
                }
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    assert!(high_hits > 140, "expected high_hits > 140, got {high_hits}");
    assert_eq!(zero_hits, 0, "0.0 talkativeness must not win weighted draw");

    // 5. All-zero talkativeness falls back to uniform draw (every candidate reachable).
    let zero_members = vec![
        make_member("a", true, false, 0.0, 0),
        make_member("b", true, false, f64::NAN, 1),
        make_member("c", true, false, -0.5, 2),
    ];
    let mut seen = BTreeMap::<String, usize>::new();
    for seed in 0..150u64 {
        match schedule_next_speaker(&GroupScheduleInput {
            members: &zero_members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: true,
            recent_messages: &m_none,
            manual_character_id: None,
            rng_seed: Some(seed),
        }) {
            GroupScheduleOutcome::Selected {
                character_id,
                reason: GroupScheduleReason::UniformFallback,
            } => {
                *seen.entry(character_id).or_default() += 1;
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn list_scheduler_round_robins_skips_muted_disabled_and_avoids_single_member_deadlock() {
    let members = vec![
        make_member("c_third", true, false, 0.5, 2),
        make_member("c_muted", true, true, 0.5, 1),
        make_member("c_disabled", false, false, 0.5, 0),
        make_member("c_first", true, false, 0.5, 0),
    ];

    // Turn 1: no assistant yet -> c_first.
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::List,
            allow_self_response: false,
            recent_messages: &[],
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "c_first".to_owned(),
            reason: GroupScheduleReason::ListRoundRobin,
        }
    );

    // Turn 2: after c_first + intervening user turn -> c_third (skips muted & disabled).
    let history = vec![
        make_msg(
            "m1",
            None,
            MessageRole::Assistant,
            Some("c_first"),
            "First",
            "Hello",
            "1000000000001-0000-00000001",
            1,
        ),
        make_msg(
            "m2",
            Some("m1"),
            MessageRole::User,
            None,
            "User",
            "Go on",
            "1000000000002-0000-00000001",
            1,
        ),
    ];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::List,
            allow_self_response: false,
            recent_messages: &history,
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "c_third".to_owned(),
            reason: GroupScheduleReason::ListRoundRobin,
        }
    );

    // Turn 3: after c_third -> wraps around to c_first.
    let history_wrap = vec![make_msg(
        "m3",
        None,
        MessageRole::Assistant,
        Some("c_third"),
        "Third",
        "My turn",
        "1000000000003-0000-00000001",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::List,
            allow_self_response: false,
            recent_messages: &history_wrap,
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "c_first".to_owned(),
            reason: GroupScheduleReason::ListRoundRobin,
        }
    );

    // Single eligible member pool with `allow_self_response == false` must NOT deadlock.
    let solo = vec![
        make_member("only", true, false, 0.5, 0),
        make_member("muted", true, true, 0.5, 1),
    ];
    let solo_history = vec![make_msg(
        "ms",
        None,
        MessageRole::Assistant,
        Some("only"),
        "Only",
        "Still here",
        "1000000000004-0000-00000001",
        1,
    )];
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &solo,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::List,
            allow_self_response: false,
            recent_messages: &solo_history,
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "only".to_owned(),
            reason: GroupScheduleReason::OnlyEligibleFallback,
        }
    );
}

#[test]
fn manual_scheduler_awaits_selection_and_wakes_muted_member() {
    let members = vec![
        make_member("alice", true, true, 0.5, 0),
        make_member("disabled", false, false, 0.5, 1),
    ];

    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Manual,
            allow_self_response: false,
            recent_messages: &[],
            manual_character_id: None,
            rng_seed: None,
        }),
        GroupScheduleOutcome::AwaitManualSelection
    );

    // Disabled member cannot be selected manually.
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Manual,
            allow_self_response: false,
            recent_messages: &[],
            manual_character_id: Some("disabled"),
            rng_seed: None,
        }),
        GroupScheduleOutcome::AwaitManualSelection
    );

    // Muted but enabled member IS awakened by manual call.
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Manual,
            allow_self_response: false,
            recent_messages: &[],
            manual_character_id: Some("alice"),
            rng_seed: None,
        }),
        GroupScheduleOutcome::Selected {
            character_id: "alice".to_owned(),
            reason: GroupScheduleReason::Manual,
        }
    );

    // Explicit manual override in Natural mode targeting disabled member fails explicitly.
    assert_eq!(
        schedule_next_speaker(&GroupScheduleInput {
            members: &members,
            character_names: &BTreeMap::new(),
            strategy: GroupActivationStrategy::Natural,
            allow_self_response: false,
            recent_messages: &[],
            manual_character_id: Some("disabled"),
            rng_seed: None,
        }),
        GroupScheduleOutcome::NoEligibleMember
    );
}

#[test]
fn build_group_swap_prompt_isolates_roles_injects_roster_and_falls_back_from_join() {
    let alice = CharacterData {
        name: "Alice".to_owned(),
        description: "You are {{char}}, a meticulous alchemist.\n\nSecond paragraph omitted."
            .to_owned(),
        system_prompt: "Stay in character as {{char}}.".to_owned(),
        post_history_instructions: "Reply solely as {{char}}.".to_owned(),
        regex_scripts: vec![RegexScript {
            id: "r1".to_owned(),
            script_name: "Replace secret token".to_owned(),
            find_regex: "SECRET".to_owned(),
            replace_string: "REDACTED".to_owned(),
            placement: vec![RegexPlacement::UserInput],
            disabled: false,
            display_only: false,
            prompt_only: true,
            min_depth: None,
            max_depth: None,
            extensions: Map::new(),
        }],
        ..CharacterData::default()
    };
    let bob = CharacterData {
        name: "Bob".to_owned(),
        nickname: Some("Bobby".to_owned()),
        description: "A cheerful tavern bard.\n\nPlays lute loudly.".to_owned(),
        ..CharacterData::default()
    };
    let ghost = CharacterData {
        name: "Ghost".to_owned(),
        description: "Disabled member should not appear in roster.".to_owned(),
        ..CharacterData::default()
    };

    let member_characters = BTreeMap::from([
        ("alice".to_owned(), alice),
        ("bob".to_owned(), bob),
        ("ghost".to_owned(), ghost),
    ]);
    let members = vec![
        make_member("alice", true, false, 0.5, 0),
        make_member("bob", true, false, 0.5, 1),
        make_member("ghost", false, false, 0.5, 2),
    ];

    let preset = PresetData {
        max_context_tokens: 4096,
        max_response_tokens: 512,
        prompt_order: vec![
            PromptOrderItem {
                id: "main_system".to_owned(),
                kind: PromptBlockKind::System,
                enabled: true,
                role: Some(MessageRole::System),
                content: Some("Group scene for {{char}}.".to_owned()),
            },
            PromptOrderItem {
                id: "char_description".to_owned(),
                kind: PromptBlockKind::Marker,
                enabled: true,
                role: None,
                content: None,
            },
            PromptOrderItem {
                id: "chat_history".to_owned(),
                kind: PromptBlockKind::Marker,
                enabled: true,
                role: None,
                content: None,
            },
            PromptOrderItem {
                id: "post_history".to_owned(),
                kind: PromptBlockKind::Marker,
                enabled: true,
                role: None,
                content: None,
            },
        ],
        ..PresetData::default()
    };

    let mut alice_msg = make_msg(
        "m2",
        Some("m1"),
        MessageRole::Assistant,
        Some("alice"),
        "Alice",
        "I measured the vials carefully.",
        "1000000000002-0000-00000001",
        1,
    );
    alice_msg.swipes[0].reasoning = Some("Alice private plan".to_owned());
    let _ = alice_msg.refresh_content_hash().expect("hash alice msg");

    let mut bob_msg = make_msg(
        "m3",
        Some("m2"),
        MessageRole::Assistant,
        Some("bob"),
        "Bob",
        "And I sang a tune!",
        "1000000000003-0000-00000001",
        1,
    );
    bob_msg.swipes[0].reasoning = Some("Bob secret thought".to_owned());
    let _ = bob_msg.refresh_content_hash().expect("hash bob msg");

    let history = vec![
        make_msg(
            "m1",
            None,
            MessageRole::User,
            None,
            "Traveler",
            "Tell me about SECRET potion.",
            "1000000000001-0000-00000001",
            1,
        ),
        alice_msg,
        bob_msg,
        make_msg(
            "m4",
            Some("m3"),
            MessageRole::Assistant,
            None,
            "Narrator",
            "The lantern flickered.",
            "1000000000004-0000-00000001",
            1,
        ),
    ];

    let output = build_group_swap_prompt(&GroupSwapPromptInput {
        preset,
        group_title: "Dusk Tavern".to_owned(),
        generation_mode: GroupGenerationMode::Join,
        members,
        member_characters,
        active_character_id: "alice".to_owned(),
        persona: Some(PersonaData {
            name: "Traveler".to_owned(),
            ..PersonaData::default()
        }),
        world_infos: Vec::new(),
        author_note: None,
        summary: None,
        memory_context: None,
        history,
        world_info_config: WorldInfoScanConfig::default(),
        now: Timestamp::UNIX_EPOCH,
        utc_offset_seconds: 0,
        rng_seed: Some(123),
        include_reasoning: true,
    })
    .expect("swap prompt succeeds");

    // 1. Join fallback diagnostic emitted.
    assert!(output.diagnostics.iter().any(|d| {
        d.code == DuskErrorCode::FormatUnsupported
            && d.source_id == "group_generation_mode"
            && d.detail.contains("swap")
    }));

    // 2. {{char}} resolved to Alice in main_system, char_system_prompt, char_description, post_history.
    assert!(output
        .messages
        .iter()
        .any(|m| m.source_tag == "main_system" && m.content == "Group scene for Alice."));
    assert!(output.messages.iter().any(
        |m| m.source_tag == "char_system_prompt" && m.content == "Stay in character as Alice."
    ));
    assert!(output.messages.iter().any(|m| {
        m.source_tag == "char_description"
            && m.content.contains("You are Alice, a meticulous alchemist.")
    }));
    assert!(output
        .messages
        .iter()
        .any(|m| m.source_tag == "post_history" && m.content == "Reply solely as Alice."));

    // 3. Roster block includes Bob (nickname + first paragraph), excludes Alice & disabled Ghost.
    let roster = output
        .messages
        .iter()
        .find(|m| m.source_tag == "group_roster")
        .expect("roster injected");
    assert_eq!(roster.role, PromptRole::System);
    assert!(roster.content.contains("Dusk Tavern"));
    assert!(roster.content.contains("Bob（昵称：Bobby）"));
    assert!(roster.content.contains("A cheerful tavern bard."));
    assert!(!roster.content.contains("Plays lute loudly."));
    assert!(!roster.content.contains("Ghost"));

    // 4. History perspective & reasoning isolation: ONLY Alice's turn is Assistant and keeps <think>.
    let history_msgs: Vec<_> = output
        .messages
        .iter()
        .filter(|m| m.source_tag == "chat_history")
        .collect();
    assert_eq!(history_msgs.len(), 4);
    assert_eq!(history_msgs[0].role, PromptRole::User);
    assert_eq!(history_msgs[0].content, "Tell me about REDACTED potion.");
    assert_eq!(history_msgs[1].role, PromptRole::Assistant);
    assert_eq!(
        history_msgs[1].content,
        "<think>\nAlice private plan\n</think>\nI measured the vials carefully."
    );
    assert_eq!(history_msgs[2].role, PromptRole::User);
    assert_eq!(history_msgs[2].content, "[Bob]: And I sang a tune!");
    assert!(!history_msgs[2].content.contains("Bob secret thought"));
    assert_eq!(history_msgs[3].role, PromptRole::User);
    assert_eq!(
        history_msgs[3].content,
        "[Narrator]: The lantern flickered."
    );
}

#[test]
fn group_chat_storage_rebuild_fts_backup_and_legacy_compat_work_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let vault_dir = dir.path().join("vault");
    let local_dir = dir.path().join("local");
    let storage = StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("open");

    // Store a blob referenced ONLY by a group chat message to verify safe orphan GC.
    let group_blob = storage.put_blob(b"group-only-image", "png").expect("blob");
    let _orphan_blob = storage.put_blob(b"true-orphan", "png").expect("orphan");

    let mut ch_a = Character {
        meta: EntityMeta::new(
            "char-a",
            "1000000000000-0000-00000001",
            Timestamp::UNIX_EPOCH,
            "sha256:tmp",
        ),
        data: CharacterData {
            name: "Alice".to_owned(),
            ..CharacterData::default()
        },
    };
    let _ = ch_a.refresh_content_hash().expect("hash ch_a");
    storage.save_character(&ch_a).expect("save ch_a");

    // Create group chat (primary_char_id should pick lowest-order enabled member: "char-a").
    let group = make_group_meta(
        "grp-1",
        "Moonlight Council",
        vec![
            make_member("char-disabled", false, false, 0.5, 0),
            make_member("char-b", true, false, 0.5, 2),
            make_member("char-a", true, false, 0.5, 1),
        ],
        "1000000000001-0000-00000001",
    );
    storage.create_group_chat(&group).expect("create group");
    let dup_err = storage
        .create_group_chat(&group)
        .expect_err("duplicate group id must fail");
    assert_eq!(dup_err.code, DuskErrorCode::InvalidInput);

    // Cross-kind ID collision with an existing single chat in `idx_chats` must also fail.
    let mut single_chat = dusk_core::domain::ChatMeta {
        meta: EntityMeta::new(
            "shared-id",
            "1000000000001-0000-00000000",
            Timestamp::UNIX_EPOCH,
            "sha256:tmp",
        ),
        data: dusk_core::domain::ChatMetaData {
            title: "Single".to_owned(),
            character_id: "char-a".to_owned(),
            ..dusk_core::domain::ChatMetaData::default()
        },
    };
    let _ = single_chat.refresh_content_hash().expect("hash single");
    storage.save_chat_meta(&single_chat).expect("save single");
    let colliding_group = make_group_meta(
        "shared-id",
        "Colliding",
        vec![make_member("char-a", true, false, 0.5, 0)],
        "1000000000001-0000-00000002",
    );
    let collision_err = storage
        .create_group_chat(&colliding_group)
        .expect_err("cross-kind id collision must fail");
    assert_eq!(collision_err.code, DuskErrorCode::InvalidInput);

    // Create an unrelated group chat to verify selective backup excludes non-matching groups.
    let other_group = make_group_meta(
        "grp-other",
        "Other Council",
        vec![make_member("char-z", true, false, 0.5, 0)],
        "1000000000000-0000-00000002",
    );
    storage
        .create_group_chat(&other_group)
        .expect("create other group");

    let m1 = make_msg(
        "gmsg-1",
        None,
        MessageRole::User,
        None,
        "Traveler",
        "Searchable keyword zephyrlantern",
        "1000000000002-0000-00000001",
        1,
    );
    let m2 = make_msg(
        "gmsg-2",
        Some("gmsg-1"),
        MessageRole::Assistant,
        Some("char-a"),
        "Alice",
        &format!("Attached artifact {group_blob}"),
        "1000000000003-0000-00000001",
        1,
    );
    storage
        .append_group_chat_message("grp-1", &m1)
        .expect("append m1");
    storage
        .append_group_chat_message("grp-1", &m2)
        .expect("append m2");

    // Verify metadata summary, canonical header immutability, index, and FTS5.
    let meta_after_append = storage.get_group_chat_meta("grp-1").expect("get meta");
    assert_eq!(meta_after_append.meta.content_hash, group.meta.content_hash);
    assert_eq!(meta_after_append.meta.rev, group.meta.rev);
    assert_eq!(meta_after_append.meta.hlc, group.meta.hlc);
    assert_eq!(meta_after_append.data.message_count, 2);
    assert!(meta_after_append
        .data
        .last_message_preview
        .contains("Attached artifact"));
    let listed = storage.list_group_chats(false).expect("list groups");
    assert_eq!(listed.len(), 2);
    let grp1_row = listed.iter().find(|r| r.id == "grp-1").expect("grp-1 row");
    assert_eq!(grp1_row.kind, ChatKind::Group);
    assert_eq!(grp1_row.primary_char_id.as_deref(), Some("char-a"));
    assert_eq!(grp1_row.message_count, 2);

    // Update message revision & verify stale revision is rejected.
    let m2_updated = make_msg(
        "gmsg-2",
        Some("gmsg-1"),
        MessageRole::Assistant,
        Some("char-a"),
        "Alice",
        &format!("Updated lantern {group_blob}"),
        "1000000000004-0000-00000001",
        2,
    );
    storage
        .update_group_chat_message("grp-1", &m2_updated)
        .expect("update m2");
    let stale_err = storage
        .update_group_chat_message("grp-1", &m2)
        .expect_err("stale revision must fail");
    assert_eq!(stale_err.code, DuskErrorCode::InvalidInput);

    let meta_after_update = storage
        .get_group_chat_meta("grp-1")
        .expect("meta after update");
    assert_eq!(meta_after_update.meta.content_hash, group.meta.content_hash);
    assert_eq!(meta_after_update.meta.rev, group.meta.rev);
    assert_eq!(meta_after_update.meta.hlc, group.meta.hlc);
    assert!(meta_after_update
        .data
        .last_message_preview
        .contains("Updated lantern"));
    let listed_after_update = storage.list_group_chats(false).expect("list after update");
    assert_eq!(
        listed_after_update[0].updated_hlc,
        "1000000000004-0000-00000001"
    );

    // Storage report includes group chat in largest_chats and protects group-only blob.
    let report = get_storage_report(&storage).expect("storage report");
    assert!(report
        .largest_chats
        .iter()
        .any(|c| c.chat_id == "grp-1" && c.character_id == "char-a"));
    assert_eq!(report.orphan_blob_count, 1);
    let gc = gc_orphan_blobs(&storage, false).expect("gc");
    assert_eq!(gc.orphan_count, 1);
    assert!(storage.blob_exists(&group_blob).expect("blob exists"));

    // Delete `local/index.db` and reopen -> full parity recovery.
    drop(storage);
    fs::remove_file(local_dir.join(INDEX_DB_FILE_NAME)).expect("remove index.db");
    let reopened = StorageEngine::open(vault_dir.clone(), local_dir.clone()).expect("reopen");
    let rebuilt_groups = reopened.list_group_chats(false).expect("rebuilt list");
    assert_eq!(rebuilt_groups, listed_after_update);
    let hits = reopened
        .search_messages_fts("zephyrlantern", 10)
        .expect("fts search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chat_id, "grp-1");
    assert_eq!(hits[0].msg_id, "gmsg-1");

    // Create `.dtbak` backup (including group_chats/) and restore into a brand new vault.
    let backup_res = create_backup(
        &reopened,
        BackupCreateOptions {
            scope: BackupScope::default(),
            character_ids: Some(vec!["char-a".to_owned()]),
            app_settings_json: None,
            provider_profiles_json: None,
            dest_dir: None,
            app_version: "0.3.0".to_owned(),
            build: "1".to_owned(),
        },
        None,
        None,
    )
    .expect("create selective backup");
    // Selective backup includes `grp-1` & `shared-id` (both reference `char-a`), excludes `grp-other`.
    assert_eq!(backup_res.counts.chats, 2);
    let manifest = inspect_backup(&backup_res.path).expect("inspect");
    assert!(manifest
        .entries
        .iter()
        .any(|e| e.path == "vault/group_chats/grp-1/meta.json"));
    assert!(manifest
        .entries
        .iter()
        .any(|e| e.path == "vault/group_chats/grp-1/messages.jsonl"));
    assert!(!manifest
        .entries
        .iter()
        .any(|e| e.path.starts_with("vault/group_chats/grp-other/")));

    let dir2 = tempfile::tempdir().expect("tempdir2");
    let restored_storage =
        StorageEngine::open(dir2.path().join("vault"), dir2.path().join("local")).expect("open 2");
    restore_backup(
        &restored_storage,
        &backup_res.path,
        RestoreMode::Merge,
        "0.3.0",
    )
    .expect("restore");
    let restored_groups = restored_storage
        .list_group_chats(false)
        .expect("restored list");
    assert_eq!(restored_groups.len(), 1);
    assert_eq!(
        restored_groups[0].primary_char_id.as_deref(),
        Some("char-a")
    );
    assert_eq!(
        restored_storage
            .load_group_chat_messages("grp-1")
            .expect("restored msgs")
            .len(),
        2
    );
    assert_eq!(
        restored_storage
            .search_messages_fts("zephyrlantern", 10)
            .expect("restored fts")
            .len(),
        1
    );

    // Soft delete a single message via update_group_chat_message -> summary & FTS5 stay in parity after rebuild.
    let mut m1_deleted = m1.clone();
    let _ = m1_deleted
        .mark_deleted("1000000000004-0000-00000002", Timestamp::UNIX_EPOCH)
        .expect("mark m1 deleted");
    reopened
        .update_group_chat_message("grp-1", &m1_deleted)
        .expect("update deleted m1");
    assert_eq!(
        reopened
            .get_group_chat_meta("grp-1")
            .expect("meta after msg delete")
            .data
            .message_count,
        1
    );
    assert!(reopened
        .search_messages_fts("zephyrlantern", 10)
        .expect("fts empty after msg delete")
        .is_empty());

    // Soft delete removes from active list & FTS5 while keeping tombstone for include_deleted.
    let tombstone = reopened
        .soft_delete_group_chat(
            "grp-1",
            "1000000000005-0000-00000001",
            Timestamp::UNIX_EPOCH,
        )
        .expect("soft delete");
    assert!(tombstone.meta.deleted);
    assert_eq!(reopened.list_group_chats(false).expect("active").len(), 1);
    assert_eq!(reopened.list_group_chats(true).expect("all").len(), 2);
    assert!(reopened
        .search_messages_fts("zephyrlantern", 10)
        .expect("fts empty after delete")
        .is_empty());

    // Backward compatibility: legacy `.dtbak` archive lacking `group_chats/` restores cleanly.
    let legacy_zip_path = dir.path().join("legacy-v0.2.dtbak");
    let char_json = serde_json::to_vec(&ch_a).expect("serialize char");
    let char_sha = hex::encode(Sha256::digest(&char_json));
    {
        let file = File::create(&legacy_zip_path).expect("create legacy zip");
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("vault/characters/char-a.json", opts)
            .expect("start char");
        zip.write_all(&char_json).expect("write char");
        let legacy_manifest = BackupManifest {
            format: BACKUP_FORMAT_NAME.to_owned(),
            format_version: 1,
            app_version: "0.2.0".to_owned(),
            build: "1".to_owned(),
            created_at: "2026-12-28T00:00:00.000Z".to_owned(),
            scope: BackupScope::default(),
            counts: BackupCounts {
                characters: 1,
                ..BackupCounts::default()
            },
            entries: vec![BackupEntryMeta {
                path: "vault/characters/char-a.json".to_owned(),
                size: char_json.len() as u64,
                sha256: char_sha,
            }],
        };
        zip.start_file("manifest.json", opts)
            .expect("start manifest");
        zip.write_all(&serde_json::to_vec(&legacy_manifest).expect("manifest json"))
            .expect("write manifest");
        zip.finish().expect("finish zip");
    }

    let dir3 = tempfile::tempdir().expect("tempdir3");
    let legacy_storage =
        StorageEngine::open(dir3.path().join("vault"), dir3.path().join("local")).expect("open 3");
    let legacy_report = restore_backup(
        &legacy_storage,
        &legacy_zip_path.to_string_lossy(),
        RestoreMode::Merge,
        "0.3.0",
    )
    .expect("legacy restore succeeds");
    assert_eq!(legacy_report.added, 1);
    assert_eq!(
        legacy_storage
            .load_character("char-a")
            .expect("loaded char-a")
            .data
            .name,
        "Alice"
    );
    assert!(legacy_storage
        .list_group_chats(true)
        .expect("no groups")
        .is_empty());
}
