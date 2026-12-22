//! Comprehensive integration tests for Task V1-4:
//! World Info matcher, core single-pass macro engine, deterministic tokenizer, and prompt builder.

use dusk_core::domain::{
    AuthorNote, CharacterData, ChatMessage, DuskErrorCode, MessageRole, MessageSwipe, PersonaData,
    PersonaInjectionPosition, PresetData, PromptBlockKind, PromptOrderItem, SelectiveLogic,
    Timestamp, WorldInfoData, WorldInfoEntry, WorldInfoPosition, CURRENT_SCHEMA_VERSION,
};
use dusk_core::engine::{
    build_prompt, estimate_chat_message_tokens, estimate_tokens, evaluate_world_info,
    expand_macros, MacroContext, PromptAssemblyInput, PromptHistoryMessage, PromptRole,
    WorldInfoScanConfig, WorldInfoScanInput, MESSAGE_OVERHEAD_TOKENS,
};
use serde_json::Map;

fn make_entry(uid: &str, keys: &[&str], content: &str) -> WorldInfoEntry {
    WorldInfoEntry {
        uid: uid.to_owned(),
        keys: keys.iter().map(|s| (*s).to_owned()).collect(),
        content: content.to_owned(),
        ..WorldInfoEntry::default()
    }
}

fn fixed_timestamp() -> Timestamp {
    // 2026-12-22T20:15:00Z (Tuesday in UTC, Wednesday 2026-12-23 04:15 in UTC+08:00)
    "2026-12-22T20:15:00Z"
        .parse::<Timestamp>()
        .expect("valid RFC3339 timestamp")
}

#[test]
fn tokenizer_ascii_cjk_emoji_and_monotonicity() {
    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_chat_message_tokens(""), MESSAGE_OVERHEAD_TOKENS);

    let ascii_short = estimate_tokens("hi");
    let ascii_sentence = estimate_tokens("Hello tavern, pour me a cup of dusklight tea.");
    assert!(ascii_short >= 1);
    assert!(ascii_sentence > ascii_short);

    let cjk = estimate_tokens("暮光酒馆角色扮演世界书测试");
    assert!(cjk >= 12);

    let emoji = estimate_tokens("🌙✨");
    assert!(emoji >= 4);

    let combined = estimate_tokens(
        "Hello tavern, pour me a cup of dusklight tea. 暮光酒馆角色扮演世界书测试 🌙✨",
    );
    assert!(combined >= ascii_sentence);
    assert!(combined >= cjk);
    assert_eq!(
        estimate_chat_message_tokens("abc"),
        estimate_tokens("abc") + MESSAGE_OVERHEAD_TOKENS
    );
}

#[test]
fn macro_all_v01_identity_context_and_formatting() {
    let ctx = MacroContext {
        char_name: "Seraphina",
        user_name: "Dusk",
        persona: "A traveling watchmaker with a brass lantern.",
        description: "Silver-haired archivist of the Astral Spire.",
        personality: "Calm, observant, dry humor.",
        scenario: "Midnight rain beats against the spire stained glass.",
        last_message: "Did you hear the bell?",
        last_user_message: "I brought the broken astrolabe.",
        last_char_message: "Did you hear the bell?",
        now: fixed_timestamp(),
        utc_offset_seconds: 0,
        rng_seed: Some(42),
    };

    let template = concat!(
        "Char={{char}}|CHAR={{CHAR}}|User={{user}}|Persona={{persona}}|",
        "Desc={{description}}|Pers={{personality}}|Scen={{scenario}}|",
        "Last={{lastMessage}}|LastU={{lastUserMessage}}|LastC={{lastCharMessage}}|",
        "NL={{newline}}|Comment={{// hidden note {{char}} }}|Keep={{unknown_var}}|",
        "TrimA   {{trim}}   TrimB|Unclosed={{foo"
    );

    let expanded = expand_macros(template, &ctx);
    assert!(expanded.contains("Char=Seraphina|CHAR=Seraphina|User=Dusk|"));
    assert!(expanded.contains("Persona=A traveling watchmaker with a brass lantern.|"));
    assert!(expanded.contains("Desc=Silver-haired archivist of the Astral Spire.|"));
    assert!(expanded.contains("Pers=Calm, observant, dry humor.|"));
    assert!(expanded.contains("Scen=Midnight rain beats against the spire stained glass.|"));
    assert!(expanded.contains("Last=Did you hear the bell?|"));
    assert!(expanded.contains("LastU=I brought the broken astrolabe.|"));
    assert!(expanded.contains("LastC=Did you hear the bell?|"));
    assert!(expanded.contains("NL=\n|"));
    assert!(expanded.contains("Comment=|"));
    assert!(!expanded.contains("hidden note"));
    assert!(expanded.contains("Keep={{unknown_var}}|"));
    assert!(expanded.contains("TrimATrimB|"));
    assert!(expanded.ends_with("Unclosed={{foo"));

    // Unmatched leading `{{` before a valid macro must not swallow the valid macro.
    assert_eq!(
        expand_macros("literal {{ before {{char}} ok", &ctx),
        "literal {{ before Seraphina ok"
    );
}

#[test]
fn macro_time_date_weekday_respects_explicit_utc_offset() {
    let ts = fixed_timestamp(); // 2026-12-22T20:15:00Z (Tuesday)
    let tmpl = "{{date}} {{time}} ({{weekday}})";

    let utc_ctx = MacroContext {
        now: ts,
        utc_offset_seconds: 0,
        ..MacroContext::default()
    };
    assert_eq!(expand_macros(tmpl, &utc_ctx), "2026-12-22 20:15 (Tuesday)");

    // UTC+08:00 crosses midnight into Wednesday 2026-12-23 04:15
    let cn_ctx = MacroContext {
        now: ts,
        utc_offset_seconds: 8 * 3600,
        ..MacroContext::default()
    };
    assert_eq!(expand_macros(tmpl, &cn_ctx), "2026-12-23 04:15 (Wednesday)");

    // UTC-05:00 stays on Tuesday 2026-12-22 15:15
    let est_ctx = MacroContext {
        now: ts,
        utc_offset_seconds: -5 * 3600,
        ..MacroContext::default()
    };
    assert_eq!(expand_macros(tmpl, &est_ctx), "2026-12-22 15:15 (Tuesday)");
}

#[test]
fn macro_random_and_roll_are_deterministic_and_bounded_against_dos() {
    let ctx = MacroContext {
        rng_seed: Some(1337),
        ..MacroContext::default()
    };

    let tmpl = concat!(
        "choice={{random::tea::coffee::cider}},",
        "comma={{random:sun,moon}},",
        "d20={{roll:d20}},",
        "mod={{roll:2d6+3}},",
        "neg={{roll:1d6-10}},",
        "max={{roll:100d10000}}"
    );
    let first = expand_macros(tmpl, &ctx);
    let second = expand_macros(tmpl, &ctx);
    assert_eq!(first, second, "fixed seed must yield identical output");

    // Parse and verify value ranges.
    let parts: Vec<&str> = first.split(',').collect();
    assert_eq!(parts.len(), 6);
    assert!(matches!(
        parts[0],
        "choice=tea" | "choice=coffee" | "choice=cider"
    ));
    assert!(matches!(parts[1], "comma=sun" | "comma=moon"));

    let d20: i64 = parts[2].trim_start_matches("d20=").parse().unwrap();
    assert!((1..=20).contains(&d20));

    let roll_mod: i64 = parts[3].trim_start_matches("mod=").parse().unwrap();
    assert!((5..=15).contains(&roll_mod));

    let roll_neg: i64 = parts[4].trim_start_matches("neg=").parse().unwrap();
    assert!((-9..=-4).contains(&roll_neg));

    let roll_max: i64 = parts[5].trim_start_matches("max=").parse().unwrap();
    assert!((100..=1_000_000).contains(&roll_max));

    // DoS and malformed dice expressions must be preserved verbatim without hanging.
    let hostile = concat!(
        "{{roll:0d6}}|",
        "{{roll:101d6}}|",
        "{{roll:1d0}}|",
        "{{roll:1d10001}}|",
        "{{roll:999999999d999999999}}|",
        "{{roll:2d6+1000001}}|",
        "{{roll:1d20*2}}|",
        "{{roll:notadice}}"
    );
    assert_eq!(expand_macros(hostile, &ctx), hostile);
}

#[test]
fn macro_single_pass_prevents_chained_injection_and_loops() {
    let ctx = MacroContext {
        char_name: "Alice {{user}}",
        user_name: "Bob {{description}}",
        description: "Secret lore containing {{user}} and {{description}} and {{roll:10d10}}",
        last_user_message: "User tries {{description}} and {{random::A::B}}",
        rng_seed: Some(7),
        ..MacroContext::default()
    };

    let out = expand_macros(
        "C={{char}}; U={{user}}; D={{description}}; M={{lastUserMessage}}",
        &ctx,
    );
    assert_eq!(
        out,
        concat!(
            "C=Alice {{user}}; ",
            "U=Bob {{description}}; ",
            "D=Secret lore containing {{user}} and {{description}} and {{roll:10d10}}; ",
            "M=User tries {{description}} and {{random::A::B}}"
        )
    );
}

#[test]
fn world_info_constant_primary_and_all_four_secondary_logics() {
    let mut constant_entry = make_entry("wi-const", &[], "Always present lore.");
    constant_entry.constant = true;

    let mut disabled_entry = make_entry("wi-disabled", &["lantern"], "Must not trigger.");
    disabled_entry.enabled = false;

    let empty_key_entry = make_entry("wi-empty-key", &["", "   "], "Must not trigger.");

    let primary_or_entry = make_entry("wi-primary-or", &["dragon", "lantern"], "Primary OR hit.");

    let mut and_any_hit = make_entry("wi-and-any-hit", &["lantern"], "AND_ANY hit.");
    and_any_hit.secondary_keys = vec!["brass".to_owned(), "silver".to_owned()];
    and_any_hit.selective_logic = SelectiveLogic::AndAny;

    let mut and_any_miss = make_entry("wi-and-any-miss", &["lantern"], "AND_ANY miss.");
    and_any_miss.secondary_keys = vec!["gold".to_owned(), "silver".to_owned()];
    and_any_miss.selective_logic = SelectiveLogic::AndAny;

    let mut and_all_hit = make_entry("wi-and-all-hit", &["lantern"], "AND_ALL hit.");
    and_all_hit.secondary_keys = vec!["brass".to_owned(), "rain".to_owned()];
    and_all_hit.selective_logic = SelectiveLogic::AndAll;

    let mut and_all_miss = make_entry("wi-and-all-miss", &["lantern"], "AND_ALL miss.");
    and_all_miss.secondary_keys = vec!["brass".to_owned(), "sunshine".to_owned()];
    and_all_miss.selective_logic = SelectiveLogic::AndAll;

    let mut not_any_hit = make_entry("wi-not-any-hit", &["lantern"], "NOT_ANY hit.");
    not_any_hit.secondary_keys = vec!["gold".to_owned(), "sunshine".to_owned()];
    not_any_hit.selective_logic = SelectiveLogic::NotAny;

    let mut not_any_miss = make_entry("wi-not-any-miss", &["lantern"], "NOT_ANY miss.");
    not_any_miss.secondary_keys = vec!["gold".to_owned(), "brass".to_owned()];
    not_any_miss.selective_logic = SelectiveLogic::NotAny;

    let mut not_all_hit = make_entry("wi-not-all-hit", &["lantern"], "NOT_ALL hit.");
    not_all_hit.secondary_keys = vec!["brass".to_owned(), "sunshine".to_owned()];
    not_all_hit.selective_logic = SelectiveLogic::NotAll;

    let mut not_all_miss = make_entry("wi-not-all-miss", &["lantern"], "NOT_ALL miss.");
    not_all_miss.secondary_keys = vec!["brass".to_owned(), "rain".to_owned()];
    not_all_miss.selective_logic = SelectiveLogic::NotAll;

    let book = WorldInfoData {
        name: "Test Book".to_owned(),
        entries: vec![
            constant_entry,
            disabled_entry,
            empty_key_entry,
            primary_or_entry,
            and_any_hit,
            and_any_miss,
            and_all_hit,
            and_all_miss,
            not_any_hit,
            not_any_miss,
            not_all_hit,
            not_all_miss,
        ],
        ..WorldInfoData::default()
    };

    let history = ["He raises a brass lantern against the rain."];
    let eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[book],
        history_texts: &history,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });

    let uids: Vec<&str> = eval.activated.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(
        uids,
        vec![
            "wi-const",
            "wi-primary-or",
            "wi-and-any-hit",
            "wi-and-all-hit",
            "wi-not-any-hit",
            "wi-not-all-hit",
        ]
    );
}

#[test]
fn world_info_case_sensitivity_whole_word_ascii_and_cjk_substring() {
    let mut case_sens_miss = make_entry("case-miss", &["Spire"], "Upper only.");
    case_sens_miss.case_sensitive = true;

    let mut case_sens_hit = make_entry("case-hit", &["spire"], "Lower matches.");
    case_sens_hit.case_sensitive = true;

    let mut whole_word_miss = make_entry("ww-miss", &["cat"], "Must not match scatter or cat_1.");
    whole_word_miss.match_whole_words = true;

    let mut whole_word_hit = make_entry("ww-hit", &["fox"], "Matches standalone fox.");
    whole_word_hit.match_whole_words = true;

    let mut cjk_whole_word_hit = make_entry("cjk-hit", &["龙族"], "CJK substring match.");
    cjk_whole_word_hit.match_whole_words = true;

    let mut mixed_boundary_hit = make_entry("mixed-hit", &["mana"], "Matches CJK-adjacent ASCII.");
    mixed_boundary_hit.match_whole_words = true;

    let book = WorldInfoData {
        name: "Boundary Book".to_owned(),
        entries: vec![
            case_sens_miss,
            case_sens_hit,
            whole_word_miss,
            whole_word_hit,
            cjk_whole_word_hit,
            mixed_boundary_hit,
        ],
        ..WorldInfoData::default()
    };

    let history =
        ["We scatter cat_1 near the spire while a fox watches 古老的龙族遗迹 and 魔法mana光辉."];
    let eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[book],
        history_texts: &history,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });

    let uids: Vec<&str> = eval.activated.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(uids, vec!["case-hit", "ww-hit", "cjk-hit", "mixed-hit"]);
}

#[test]
fn world_info_scan_depth_extra_sources_and_regex_diagnostic() {
    let old_entry = make_entry("wi-old", &["ancient"], "Should be outside scan_depth.");
    let recent_entry = make_entry("wi-recent", &["tavern"], "Within scan_depth.");
    let desc_entry = make_entry(
        "wi-from-desc",
        &["clockwork"],
        "Triggered from description.",
    );

    let mut regex_entry = make_entry("wi-regex", &["/tavern/i"], "Regex deferred to v0.2.");
    regex_entry.use_regex = true;

    let book = WorldInfoData {
        name: "Depth Book".to_owned(),
        scan_depth: 2,
        entries: vec![old_entry, recent_entry, desc_entry, regex_entry],
        ..WorldInfoData::default()
    };

    let history = [
        "An ancient prophecy was spoken.",
        "They walked across the bridge.",
        "They entered the warm tavern.",
    ];

    let eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[book],
        history_texts: &history,
        character_description: "A clockwork owl sits on her shoulder.",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig {
            include_character_description: true,
            ..WorldInfoScanConfig::default()
        },
    });

    let uids: Vec<&str> = eval.activated.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(uids, vec!["wi-recent", "wi-from-desc"]);

    // Regex entry must NOT silently downgrade to literal match; it must emit RegexUnsupported.
    assert_eq!(eval.diagnostics.len(), 1);
    assert_eq!(eval.diagnostics[0].code, DuskErrorCode::RegexUnsupported);
    assert_eq!(eval.diagnostics[0].source_id, "wi-regex");
}

#[test]
fn world_info_priority_budget_pruning_and_insertion_order() {
    let mut const_late = make_entry("wi-const", &[], "Constant world rule.");
    const_late.constant = true;
    const_late.priority = 1;
    const_late.order = 300;

    let mut high_prio = make_entry("wi-high", &["key"], "High priority lore entry.");
    high_prio.priority = 100;
    high_prio.order = 10;

    let mut huge_mid_prio = make_entry(
        "wi-huge-skipped",
        &["key"],
        &"Oversized lore text ".repeat(30),
    );
    huge_mid_prio.priority = 50;
    huge_mid_prio.order = 5;

    let mut small_low_prio = make_entry("wi-small-fits", &["key"], "Short.");
    small_low_prio.priority = 10;
    small_low_prio.order = 20;

    let budget = estimate_tokens(&const_late.content)
        + estimate_tokens(&high_prio.content)
        + estimate_tokens(&small_low_prio.content);

    let book = WorldInfoData {
        name: "Budget Book".to_owned(),
        token_budget: budget,
        entries: vec![const_late, high_prio, huge_mid_prio, small_low_prio],
        ..WorldInfoData::default()
    };

    let history = ["key"];
    let eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[book],
        history_texts: &history,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });

    // Final activated entries must be ordered by `order` ASC (10 -> 20 -> 300).
    let activated_uids: Vec<&str> = eval.activated.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(activated_uids, vec!["wi-high", "wi-small-fits", "wi-const"]);
    assert_eq!(eval.skipped_budget_uids, vec!["wi-huge-skipped"]);
    assert!(eval.used_tokens <= budget);
}

#[test]
fn prompt_build_respects_preset_order_and_all_injection_positions() {
    let mut preset = PresetData::default();
    preset.prompt_order[0] = PromptOrderItem::block(
        "main_system",
        PromptBlockKind::System,
        MessageRole::System,
        "System for {{char}} and {{user}}.",
    );

    let character = CharacterData {
        name: "Lyra".to_owned(),
        system_prompt: "Character rule for {{char}}.".to_owned(),
        description: "Desc of {{char}}.".to_owned(),
        personality: "Kind and sharp.".to_owned(),
        scenario: "Inside DuskTavern on {{date}}.".to_owned(),
        mes_example: "{{user}}: Hi\n{{char}}: Welcome.".to_owned(),
        post_history_instructions: "Stay in character as {{char}}.".to_owned(),
        ..CharacterData::default()
    };

    let persona = PersonaData {
        name: "Chen".to_owned(),
        description: "Player persona for {{user}}.".to_owned(),
        injection_position: PersonaInjectionPosition::InPrompt,
        ..PersonaData::default()
    };

    let mut wi_before = make_entry("wi-before", &["tea"], "BeforeChar lore for {{char}}.");
    wi_before.position = WorldInfoPosition::BeforeChar;
    wi_before.order = 10;

    let mut wi_after = make_entry("wi-after", &["tea"], "AfterChar lore.");
    wi_after.position = WorldInfoPosition::AfterChar;
    wi_after.order = 20;

    let mut wi_before_an = make_entry("wi-before-an", &["tea"], "BeforeAN lore.");
    wi_before_an.position = WorldInfoPosition::BeforeAn;
    wi_before_an.order = 1;

    let mut wi_after_an = make_entry("wi-after-an", &["tea"], "AfterAN lore.");
    wi_after_an.position = WorldInfoPosition::AfterAn;
    wi_after_an.order = 1;

    let mut wi_depth_0 = make_entry("wi-d0", &["tea"], "AtDepth 0 tail hint.");
    wi_depth_0.position = WorldInfoPosition::AtDepth;
    wi_depth_0.depth = 0;
    wi_depth_0.role = MessageRole::System;

    let mut wi_depth_1 = make_entry("wi-d1", &["tea"], "AtDepth 1 before newest.");
    wi_depth_1.position = WorldInfoPosition::AtDepth;
    wi_depth_1.depth = 1;
    wi_depth_1.role = MessageRole::User;

    let mut wi_depth_clamp = make_entry("wi-d99", &["tea"], "AtDepth 99 clamped to start.");
    wi_depth_clamp.position = WorldInfoPosition::AtDepth;
    wi_depth_clamp.depth = 99;
    wi_depth_clamp.role = MessageRole::Assistant;

    let book = WorldInfoData {
        name: "Position Book".to_owned(),
        entries: vec![
            wi_before,
            wi_after,
            wi_before_an,
            wi_after_an,
            wi_depth_0,
            wi_depth_1,
            wi_depth_clamp,
        ],
        ..WorldInfoData::default()
    };

    let author_note = AuthorNote {
        content: "Author note at depth 2 for {{char}}.".to_owned(),
        depth: 2,
        role: MessageRole::System,
        enabled: true,
    };

    let history = vec![
        PromptHistoryMessage::new(PromptRole::Assistant, "Turn 0: Welcome!"),
        PromptHistoryMessage::new(PromptRole::User, "Turn 1: Any tea?"),
        PromptHistoryMessage::new(PromptRole::Assistant, "Turn 2: Fresh dusklight tea."),
    ];

    let output = build_prompt(&PromptAssemblyInput {
        preset,
        character,
        persona: Some(persona),
        world_infos: vec![book],
        author_note: Some(author_note),
        history,
        world_info_config: WorldInfoScanConfig::default(),
        now: fixed_timestamp(),
        utc_offset_seconds: 0,
        rng_seed: Some(99),
    })
    .expect("build_prompt succeeds");

    let tags: Vec<&str> = output
        .messages
        .iter()
        .map(|m| m.source_tag.as_str())
        .collect();

    assert_eq!(
        tags,
        vec![
            "main_system",
            "char_system_prompt",
            "world_info:wi-before",
            "persona",
            "char_description",
            "char_personality",
            "scenario",
            "world_info:wi-after",
            "dialogue_examples",
            // chat_history (3 turns: M0, M1, M2):
            // idx 0 (depth 99 clamped): wi-d99
            "world_info:wi-d99",
            "chat_history", // M0
            // idx 1 (depth 2): BeforeAn -> author_note -> AfterAn
            "world_info:wi-before-an",
            "author_note",
            "world_info:wi-after-an",
            "chat_history", // M1
            // idx 2 (depth 1): wi-d1
            "world_info:wi-d1",
            "chat_history", // M2
            // idx 3 (depth 0): wi-d0
            "world_info:wi-d0",
            "post_history",
        ]
    );

    // Verify macro expansion and role preservation on depth-injected entries.
    assert_eq!(output.messages[0].content, "System for Lyra and Chen.");
    assert_eq!(output.messages[2].content, "BeforeChar lore for Lyra.");
    assert_eq!(
        output.messages[6].content,
        "Inside DuskTavern on 2026-12-22."
    );

    let wi_d99 = output
        .messages
        .iter()
        .find(|m| m.source_tag == "world_info:wi-d99")
        .unwrap();
    assert_eq!(wi_d99.role, PromptRole::Assistant);

    let wi_d1 = output
        .messages
        .iter()
        .find(|m| m.source_tag == "world_info:wi-d1")
        .unwrap();
    assert_eq!(wi_d1.role, PromptRole::User);

    assert_eq!(output.trimmed_history_count, 0);
    assert_eq!(output.activated_world_info_uids.len(), 7);
}

#[test]
fn prompt_build_persona_top_bottom_and_at_depth_positions() {
    let character = CharacterData {
        name: "Lyra".to_owned(),
        description: "Archivist.".to_owned(),
        ..CharacterData::default()
    };
    let history = vec![
        PromptHistoryMessage::new(PromptRole::User, "First"),
        PromptHistoryMessage::new(PromptRole::Assistant, "Second"),
    ];

    // TopOfPrompt
    let top_out = build_prompt(&PromptAssemblyInput {
        character: character.clone(),
        persona: Some(PersonaData {
            name: "U".to_owned(),
            description: "Top persona".to_owned(),
            injection_position: PersonaInjectionPosition::TopOfPrompt,
            ..PersonaData::default()
        }),
        history: history.clone(),
        ..PromptAssemblyInput::default()
    })
    .unwrap();
    assert_eq!(top_out.messages.first().unwrap().source_tag, "persona");

    // BottomOfPrompt
    let bottom_out = build_prompt(&PromptAssemblyInput {
        character: character.clone(),
        persona: Some(PersonaData {
            name: "U".to_owned(),
            description: "Bottom persona".to_owned(),
            injection_position: PersonaInjectionPosition::BottomOfPrompt,
            ..PersonaData::default()
        }),
        history: history.clone(),
        ..PromptAssemblyInput::default()
    })
    .unwrap();
    assert_eq!(bottom_out.messages.last().unwrap().source_tag, "persona");

    // AtDepth (depth 1 -> right before newest turn "Second")
    let depth_out = build_prompt(&PromptAssemblyInput {
        character,
        persona: Some(PersonaData {
            name: "U".to_owned(),
            description: "Depth persona".to_owned(),
            injection_position: PersonaInjectionPosition::AtDepth,
            injection_depth: 1,
            ..PersonaData::default()
        }),
        history,
        ..PromptAssemblyInput::default()
    })
    .unwrap();
    let tags: Vec<&str> = depth_out
        .messages
        .iter()
        .map(|m| m.source_tag.as_str())
        .collect();
    assert_eq!(
        tags,
        vec![
            "char_description",
            "chat_history",
            "persona",
            "chat_history"
        ]
    );
}

#[test]
fn prompt_build_history_budget_trimming_preserves_system_and_newest_turns() {
    let mut preset = PresetData::default();
    preset.prompt_order[0] = PromptOrderItem::block(
        "main_system",
        PromptBlockKind::System,
        MessageRole::System,
        "Core system prompt.",
    );

    let character = CharacterData {
        name: "Lyra".to_owned(),
        description: "Hidden secret lore that user messages must never expand.".to_owned(),
        ..CharacterData::default()
    };

    let fixed_cost = estimate_chat_message_tokens("Core system prompt.")
        + estimate_chat_message_tokens(&character.description);

    let m0 = "Turn 0 very old conversation turn that should be trimmed first.";
    let m1 = "Turn 1 another older message that also exceeds budget.";
    let m2 = "Turn 2 kept recent message.";
    // Include a macro-like payload in user history to prove chat_history is never macro-expanded.
    let m3 = "Turn 3 newest message with literal {{description}} and {{roll:1d20}}.";

    let keep_two_cost = estimate_chat_message_tokens(m2) + estimate_chat_message_tokens(m3);
    preset.max_response_tokens = 100;
    preset.max_context_tokens = 100 + fixed_cost + keep_two_cost;

    let history = vec![
        PromptHistoryMessage::new(PromptRole::User, m0),
        PromptHistoryMessage::new(PromptRole::Assistant, m1),
        PromptHistoryMessage::new(PromptRole::User, m2),
        PromptHistoryMessage::new(PromptRole::User, m3),
    ];

    let output = build_prompt(&PromptAssemblyInput {
        preset,
        character,
        history,
        rng_seed: Some(123),
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds");

    assert_eq!(output.trimmed_history_count, 2);
    assert!(output.estimated_prompt_tokens <= fixed_cost + keep_two_cost);

    let history_contents: Vec<&str> = output
        .messages
        .iter()
        .filter(|m| m.source_tag == "chat_history")
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(history_contents, vec![m2, m3]);

    // System and character description must remain intact.
    assert!(output
        .messages
        .iter()
        .any(|m| m.source_tag == "main_system" && m.content == "Core system prompt."));
    assert!(output
        .messages
        .iter()
        .any(|m| m.source_tag == "char_description"));
}

#[test]
fn prompt_build_from_chat_messages_and_input_validation() {
    let ts = fixed_timestamp();
    let active_msg = ChatMessage {
        schema_version: CURRENT_SCHEMA_VERSION,
        id: "msg-1".to_owned(),
        parent_id: None,
        rev: 1,
        hlc: "0000000000001-0000-aaaaaaaa".to_owned(),
        created_at: ts,
        updated_at: ts,
        content_hash: "sha256:00".to_owned(),
        deleted: false,
        deleted_at: None,
        role: MessageRole::Assistant,
        speaker_id: Some("char-1".to_owned()),
        speaker_name: "Lyra".to_owned(),
        active_swipe: 1,
        swipes: vec![
            MessageSwipe {
                swipe_id: "s0".to_owned(),
                content: "Draft 0".to_owned(),
                reasoning: None,
                model: None,
                token_count: None,
                created_at: ts,
                conflict_origin: None,
            },
            MessageSwipe {
                swipe_id: "s1".to_owned(),
                content: "Selected swipe 1".to_owned(),
                reasoning: None,
                model: None,
                token_count: None,
                created_at: ts,
                conflict_origin: None,
            },
        ],
        extra: Map::new(),
    };

    let mut deleted_msg = active_msg.clone();
    deleted_msg.id = "msg-2".to_owned();
    deleted_msg.deleted = true;

    let converted = PromptHistoryMessage::from_chat_messages(&[active_msg, deleted_msg]);
    assert_eq!(converted.len(), 1);
    assert_eq!(converted[0].id, "msg-1");
    assert_eq!(converted[0].role, PromptRole::Assistant);
    assert_eq!(converted[0].content, "Selected swipe 1");

    // Invalid context budget errors cleanly with InvalidInput.
    let mut bad_budget = PromptAssemblyInput::default();
    bad_budget.preset.max_context_tokens = 1024;
    bad_budget.preset.max_response_tokens = 1024;
    let err = build_prompt(&bad_budget).unwrap_err();
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
    assert_eq!(err.message_key, "error.engine.invalid_context_budget");

    // Invalid timezone offset errors cleanly with InvalidInput.
    let bad_tz = PromptAssemblyInput {
        utc_offset_seconds: 100_000,
        ..PromptAssemblyInput::default()
    };
    let tz_err = build_prompt(&bad_tz).unwrap_err();
    assert_eq!(tz_err.code, DuskErrorCode::InvalidInput);
    assert_eq!(tz_err.message_key, "error.engine.invalid_utc_offset");
}
