//! Comprehensive integration tests for Task V1-4:
//! World Info matcher, core single-pass macro engine, deterministic tokenizer, and prompt builder.

use dusk_core::domain::{
    AuthorNote, CharacterData, ChatMessage, DuskErrorCode, MessageRole, MessageSwipe, PersonaData,
    PersonaInjectionPosition, PresetData, PromptBlockKind, PromptOrderItem, RegexPlacement,
    RegexScript, SelectiveLogic, Timestamp, WorldInfoData, WorldInfoEntry, WorldInfoPosition,
    CURRENT_SCHEMA_VERSION,
};
use dusk_core::engine::{
    build_prompt, estimate_chat_message_tokens, estimate_tokens, evaluate_world_info,
    expand_macros, ActivationReason, MacroContext, PromptAssemblyInput, PromptHistoryMessage,
    PromptRole, TemporalSuppressionReason, WorldInfoScanConfig, WorldInfoScanInput,
    MAX_WORLD_INFO_RECURSION_STEPS, MESSAGE_OVERHEAD_TOKENS,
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

    let emoji_mixed = estimate_tokens("🌙✨"); // U+1F319 (supplementary=2) + U+2728 (BMP=1)
    assert_eq!(emoji_mixed, 3);
    let emoji_supplementary = estimate_tokens("🌙🚀"); // two supplementary-plane emojis = 4
    assert_eq!(emoji_supplementary, 4);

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

    let mut regex_entry = make_entry("wi-regex", &["/tavern/i"], "Regex key matched.");
    regex_entry.use_regex = true;

    let mut bad_regex_entry = make_entry("wi-bad-regex", &["/[/g"], "Broken regex key.");
    bad_regex_entry.use_regex = true;

    let book = WorldInfoData {
        name: "Depth Book".to_owned(),
        scan_depth: 2,
        entries: vec![
            old_entry,
            recent_entry,
            desc_entry,
            regex_entry,
            bad_regex_entry,
        ],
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
    assert_eq!(uids, vec!["wi-recent", "wi-from-desc", "wi-regex"]);
    let regex_act = eval
        .activated
        .iter()
        .find(|e| e.uid == "wi-regex")
        .expect("regex entry activated");
    assert_eq!(regex_act.activation_reason, ActivationReason::RegexMatch);

    // Invalid regex must NOT silently downgrade to literal match; it must emit RegexUnsupported.
    assert_eq!(eval.diagnostics.len(), 1);
    assert_eq!(eval.diagnostics[0].code, DuskErrorCode::RegexUnsupported);
    assert_eq!(eval.diagnostics[0].source_id, "wi-bad-regex");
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
        summary: None,
        memory_context: None,
        active_branch_msg_ids: Vec::new(),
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

#[test]
fn macro_nested_comments_spaced_comments_and_triple_braces() {
    let ctx = MacroContext {
        char_name: "Seraphina",
        user_name: "Dusk",
        ..MacroContext::default()
    };

    // Nested macro inside comment and leading-space comment are stripped cleanly.
    assert_eq!(
        expand_macros(
            "A{{// outer {{char}} {{user}} }}B{{ // spaced {{char}} }}C",
            &ctx
        ),
        "ABC"
    );

    // Unclosed comment preserves trailing text verbatim without panicking.
    assert_eq!(
        expand_macros("keep {{// unclosed {{char}}", &ctx),
        "keep {{// unclosed {{char}}"
    );

    // Triple and quadruple braces peel leading literal `{` consistently.
    assert_eq!(expand_macros("{{{char}}}", &ctx), "{Seraphina}");
    assert_eq!(expand_macros("{{{{char}}}}", &ctx), "{{Seraphina}}");
}

#[test]
fn world_info_whole_word_retry_loop_accented_latin_and_constant_regex() {
    // First occurrence inside "scatter" fails boundary; scanner must retry and hit "cat".
    let mut retry_entry = make_entry("wi-retry", &["cat"], "Hit on second occurrence.");
    retry_entry.match_whole_words = true;

    // Accented Latin boundary: "caf" must NOT match "café", while "café" matches standalone.
    let mut latin_miss = make_entry("wi-latin-miss", &["caf"], "Must not match café.");
    latin_miss.match_whole_words = true;
    let mut latin_hit = make_entry("wi-latin-hit", &["café"], "Matches café.");
    latin_hit.match_whole_words = true;

    // Constant entry with `use_regex = true` still activates without RegexUnsupported diagnostic.
    let mut const_regex = make_entry("wi-const-regex", &["/unused/i"], "Always active.");
    const_regex.constant = true;
    const_regex.use_regex = true;

    let book = WorldInfoData {
        name: "Edge Book".to_owned(),
        entries: vec![retry_entry, latin_miss, latin_hit, const_regex],
        ..WorldInfoData::default()
    };

    let history = ["They scatter near a cat outside the café."];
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
    assert_eq!(uids, vec!["wi-retry", "wi-latin-hit", "wi-const-regex"]);
    assert!(eval.diagnostics.is_empty());
}

#[test]
fn world_info_multi_book_independent_and_global_override_budgets() {
    let mut a_small = make_entry("a-keep", &["magic"], "Short rule.");
    a_small.priority = 100;
    let mut a_big = make_entry("a-skip", &["magic"], &"Oversized book A lore ".repeat(20));
    a_big.priority = 10;

    let mut b_entry = make_entry("b-keep", &["magic"], "Book B medium lore entry.");
    b_entry.priority = 50;

    let book_a = WorldInfoData {
        name: "Book A".to_owned(),
        token_budget: estimate_tokens(&a_small.content),
        entries: vec![a_small.clone(), a_big],
        ..WorldInfoData::default()
    };
    let book_b = WorldInfoData {
        name: "Book B".to_owned(),
        token_budget: 2048,
        entries: vec![b_entry.clone()],
        ..WorldInfoData::default()
    };

    let history = ["magic"];

    // Without override: Book B's large budget must NOT let Book A exceed its own tight cap.
    let independent = evaluate_world_info(&WorldInfoScanInput {
        books: &[book_a.clone(), book_b.clone()],
        history_texts: &history,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });
    let ind_uids: Vec<&str> = independent
        .activated
        .iter()
        .map(|e| e.uid.as_str())
        .collect();
    assert_eq!(ind_uids, vec!["a-keep", "b-keep"]);
    assert_eq!(independent.skipped_budget_uids, vec!["a-skip"]);

    // With explicit global override: both books compete globally by priority under the global cap.
    let global_cap = estimate_tokens(&a_small.content);
    let global = evaluate_world_info(&WorldInfoScanInput {
        books: &[book_a, book_b],
        history_texts: &history,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig {
            token_budget_override: Some(global_cap),
            ..WorldInfoScanConfig::default()
        },
    });
    let global_uids: Vec<&str> = global.activated.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(global_uids, vec!["a-keep"]);
    assert_eq!(global.skipped_budget_uids, vec!["b-keep", "a-skip"]);
}

#[test]
fn prompt_build_contiguous_history_suffix_and_oversized_fixed_blocks() {
    let mut preset = PresetData::default();
    preset.prompt_order[0] = PromptOrderItem::block(
        "main_system",
        PromptBlockKind::System,
        MessageRole::System,
        "Sys.",
    );

    let sys_cost = estimate_chat_message_tokens("Sys.");
    let short_old = "Old.";
    let huge_mid = "Middle turn that intentionally blows past remaining history budget ".repeat(8);
    let short_new = "New.";

    // Budget fits `Sys.` + `short_new` + `short_old`, but NOT `huge_mid`.
    // Trimmer must stop at `huge_mid` and NEVER skip it to pull `short_old`.
    preset.max_response_tokens = 100;
    preset.max_context_tokens = 100
        + sys_cost
        + estimate_chat_message_tokens(short_new)
        + estimate_chat_message_tokens(short_old);

    let history = vec![
        PromptHistoryMessage::new(PromptRole::User, short_old),
        PromptHistoryMessage::new(PromptRole::Assistant, huge_mid.clone()),
        PromptHistoryMessage::new(PromptRole::User, short_new),
    ];

    let out = build_prompt(&PromptAssemblyInput {
        preset: preset.clone(),
        history: history.clone(),
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds");

    assert_eq!(out.trimmed_history_count, 2);
    let kept: Vec<&str> = out
        .messages
        .iter()
        .filter(|m| m.source_tag == "chat_history")
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(kept, vec![short_new]);

    // Extreme case: fixed blocks alone exceed available prompt budget -> no underflow,
    // system block preserved intact, all history turns trimmed cleanly.
    let mut tiny_preset = preset;
    tiny_preset.max_response_tokens = 10;
    tiny_preset.max_context_tokens = 11; // available_prompt_budget = 1 < sys_cost
    let extreme = build_prompt(&PromptAssemblyInput {
        preset: tiny_preset,
        history,
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt does not underflow");

    assert_eq!(extreme.trimmed_history_count, 3);
    assert_eq!(extreme.messages.len(), 1);
    assert_eq!(extreme.messages[0].source_tag, "main_system");
}

#[test]
fn prompt_build_depth_anchoring_after_history_trimming() {
    let mut preset = PresetData::default();
    let m0 = "Turn 0 very old message trimmed out.";
    let m1 = "Turn 1 kept older.";
    let m2 = "Turn 2 kept newest.";

    let mut wi_depth = make_entry("wi-trimmed-d5", &[], "Clamped depth after trim.");
    wi_depth.constant = true;
    wi_depth.position = WorldInfoPosition::AtDepth;
    wi_depth.depth = 5;

    let author_note = AuthorNote {
        content: "AN at depth 1.".to_owned(),
        depth: 1,
        role: MessageRole::System,
        enabled: true,
    };

    let fixed_cost = estimate_chat_message_tokens(&wi_depth.content)
        + estimate_chat_message_tokens(&author_note.content);
    let keep_two = estimate_chat_message_tokens(m1) + estimate_chat_message_tokens(m2);
    preset.max_response_tokens = 50;
    preset.max_context_tokens = 50 + fixed_cost + keep_two;

    let book = WorldInfoData {
        name: "Trim Depth Book".to_owned(),
        entries: vec![wi_depth],
        ..WorldInfoData::default()
    };

    let out = build_prompt(&PromptAssemblyInput {
        preset,
        world_infos: vec![book],
        author_note: Some(author_note),
        history: vec![
            PromptHistoryMessage::new(PromptRole::User, m0),
            PromptHistoryMessage::new(PromptRole::Assistant, m1),
            PromptHistoryMessage::new(PromptRole::User, m2),
        ],
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds");

    assert_eq!(out.trimmed_history_count, 1);
    let pairs: Vec<(&str, &str)> = out
        .messages
        .iter()
        .map(|m| (m.source_tag.as_str(), m.content.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("world_info:wi-trimmed-d5", "Clamped depth after trim."),
            ("chat_history", m1),
            ("author_note", "AN at depth 1."),
            ("chat_history", m2),
        ]
    );
}

#[test]
fn prompt_build_scans_expanded_static_fields_not_comments() {
    let character = CharacterData {
        name: "Lyra".to_owned(),
        scenario: "{{char}} guards the astral gate.".to_owned(),
        ..CharacterData::default()
    };
    let author_note = AuthorNote {
        content: "{{// hidden keyword: dragon}} Keep the pace brisk.".to_owned(),
        depth: 0,
        role: MessageRole::System,
        enabled: true,
    };

    let wi_lyra = make_entry("wi-lyra", &["Lyra"], "Triggered via expanded {{char}}.");
    let wi_dragon = make_entry("wi-dragon", &["dragon"], "Must NOT trigger from comment.");

    let book = WorldInfoData {
        name: "Static Scan Book".to_owned(),
        entries: vec![wi_lyra, wi_dragon],
        ..WorldInfoData::default()
    };

    let out = build_prompt(&PromptAssemblyInput {
        character,
        world_infos: vec![book],
        author_note: Some(author_note),
        world_info_config: WorldInfoScanConfig {
            include_scenario: true,
            include_author_note: true,
            ..WorldInfoScanConfig::default()
        },
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds");

    assert_eq!(out.activated_world_info_uids, vec!["wi-lyra"]);
}

#[test]
fn prompt_build_explicit_markers_disabled_wi_budget_and_duplicate_idempotency() {
    // Disable `world_info_before` and include duplicate `world_info_after` + explicit
    // `char_system_prompt` and `author_note` markers.
    let mut wi_before_disabled = PromptOrderItem::marker("world_info_before");
    wi_before_disabled.enabled = false;

    let preset = PresetData {
        prompt_order: vec![
            PromptOrderItem::block(
                "main_system",
                PromptBlockKind::System,
                MessageRole::System,
                "Main sys.",
            ),
            PromptOrderItem::marker("char_system_prompt"),
            wi_before_disabled,
            PromptOrderItem::marker("world_info_after"),
            PromptOrderItem::marker("world_info_after"), // duplicate marker must be idempotent
            PromptOrderItem::marker("author_note"),
            PromptOrderItem::marker("author_note"), // duplicate marker must be idempotent
            PromptOrderItem::marker("chat_history"),
        ],
        ..PresetData::default()
    };

    let character = CharacterData {
        name: "Lyra".to_owned(),
        system_prompt: "Char sys.".to_owned(),
        ..CharacterData::default()
    };

    // High-priority BeforeChar entry would exhaust the tight budget if evaluated despite
    // `world_info_before` being disabled; AfterChar entry must still fit and activate!
    let mut wi_before = make_entry("wi-before-disabled", &["tea"], "Expensive before entry.");
    wi_before.position = WorldInfoPosition::BeforeChar;
    wi_before.priority = 999;

    let mut wi_after = make_entry("wi-after-enabled", &["tea"], "After fits!");
    wi_after.position = WorldInfoPosition::AfterChar;
    wi_after.priority = 10;

    let mut wi_before_an = make_entry("wi-before-an", &["tea"], "Before AN.");
    wi_before_an.position = WorldInfoPosition::BeforeAn;
    wi_before_an.priority = 10;

    let tight_budget = estimate_tokens(&wi_after.content) + estimate_tokens(&wi_before_an.content);
    let book = WorldInfoData {
        name: "Marker Gate Book".to_owned(),
        token_budget: tight_budget,
        entries: vec![wi_before, wi_after, wi_before_an],
        ..WorldInfoData::default()
    };

    let author_note = AuthorNote {
        content: "Explicit AN slot.".to_owned(),
        depth: 2,
        role: MessageRole::System,
        enabled: true,
    };

    let out = build_prompt(&PromptAssemblyInput {
        preset,
        character,
        world_infos: vec![book],
        author_note: Some(author_note),
        history: vec![PromptHistoryMessage::new(PromptRole::User, "Pass the tea.")],
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds");

    let tags: Vec<&str> = out.messages.iter().map(|m| m.source_tag.as_str()).collect();
    assert_eq!(
        tags,
        vec![
            "main_system",
            "char_system_prompt",
            "world_info:wi-after-enabled",
            "world_info:wi-before-an",
            "author_note",
            "chat_history",
        ]
    );
    assert_eq!(
        out.activated_world_info_uids,
        vec!["wi-after-enabled", "wi-before-an"]
    );
    assert!(out.skipped_budget_uids.is_empty());
}

#[test]
fn build_prompt_defaults_user_macro_to_user_when_no_persona() {
    let character = CharacterData {
        name: "Lyra".to_owned(),
        description: "Greets {{user}} warmly at the tavern.".to_owned(),
        ..CharacterData::default()
    };
    let out = build_prompt(&PromptAssemblyInput {
        preset: PresetData::default(),
        character,
        persona: None,
        history: vec![PromptHistoryMessage::new(PromptRole::User, "Hello!")],
        now: fixed_timestamp(),
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt succeeds without persona");

    let desc_msg = out
        .messages
        .iter()
        .find(|m| m.source_tag == "char_description")
        .expect("char_description block present");
    assert_eq!(desc_msg.content, "Greets User warmly at the tavern.");
}

#[test]
fn world_info_honors_imported_selective_false_flag() {
    use dusk_core::formats::lorebook::parse_lorebook_value;
    use serde_json::json;

    let raw = json!({
        "name": "Selective False Book",
        "entries": [
            {
                "uid": "sel-false",
                "keys": ["lantern"],
                "secondary_keys": ["never-mentioned-token"],
                "selective": false,
                "selective_logic": "and_all",
                "content": "Lantern glows regardless of secondary_keys when selective is false."
            },
            {
                "uid": "sel-true",
                "keys": ["lantern"],
                "secondary_keys": ["never-mentioned-token"],
                "selective": true,
                "selective_logic": "and_all",
                "content": "Must NOT trigger without secondary key."
            }
        ]
    });
    let (book, _warnings) = parse_lorebook_value(&raw, "fallback").expect("parse lorebook");
    let history_texts = ["I raise the lantern."];
    let eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[book],
        history_texts: &history_texts,
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });

    let activated_uids: Vec<&str> = eval.activated.iter().map(|a| a.uid.as_str()).collect();
    assert_eq!(activated_uids, vec!["sel-false"]);
}

#[test]
fn world_info_regex_primary_secondary_lookahead_and_redos_diagnostic() {
    let mut lookahead_entry = make_entry(
        "wi-la",
        &[r"/\bdragon(?=\s+lair)/i"],
        "Matched via lookahead.",
    );
    lookahead_entry.use_regex = true;
    lookahead_entry.secondary_keys = vec![r"/(?<=golden\s)key/".to_owned()];
    lookahead_entry.selective_logic = SelectiveLogic::AndAll;

    let mut lookahead_miss = make_entry("wi-la-miss", &[r"/\bdragon(?=\s+nest)/i"], "No hit.");
    lookahead_miss.use_regex = true;

    let mut redos_entry = make_entry("wi-redos", &[r"/((a+)+)\1$/"], "Should abort cleanly.");
    redos_entry.use_regex = true;

    let book = WorldInfoData {
        name: "Regex Book".to_owned(),
        entries: vec![lookahead_entry, lookahead_miss, redos_entry],
        ..WorldInfoData::default()
    };

    let redos_text = format!("{}!", "a".repeat(40));
    let history = [
        "They found a golden key outside the Dragon lair.",
        redos_text.as_str(),
    ];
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

    assert_eq!(eval.activated.len(), 1);
    assert_eq!(eval.activated[0].uid, "wi-la");
    assert_eq!(
        eval.activated[0].activation_reason,
        ActivationReason::RegexMatch
    );
    assert!(eval
        .diagnostics
        .iter()
        .any(|d| d.code == DuskErrorCode::RegexBudgetExceeded && d.source_id == "wi-redos"));
}

#[test]
fn world_info_recursive_chain_flags_clamp_and_cycle_safety() {
    let entry_a = make_entry("rec-a", &["seed"], "Mentions beta.");
    let entry_b = make_entry("rec-b", &["beta"], "Mentions gamma.");
    let entry_c = make_entry("rec-c", &["gamma"], "Mentions delta.");
    let entry_d = make_entry("rec-d", &["delta"], "Too deep when steps=2.");

    let mut prevent_src = make_entry("rec-prevent", &["seed"], "Mentions blocked.");
    prevent_src.prevent_recursion = true;
    let blocked_target = make_entry("rec-blocked", &["blocked"], "Should not trigger.");

    let mut excluded_target = make_entry("rec-excluded", &["beta"], "Excluded from recursion.");
    excluded_target.exclude_recursion = true;

    // Cycle pair: cyc-1 <-> cyc-2 must terminate cleanly without duplicating.
    let cyc1 = make_entry("cyc-1", &["ring"], "Links to cyc2token.");
    let cyc2 = make_entry("cyc-2", &["cyc2token"], "Links back to ring.");

    let book = WorldInfoData {
        name: "Recursive Book".to_owned(),
        recursive_scanning: true,
        max_recursion_steps: 2,
        entries: vec![
            entry_a,
            entry_b,
            entry_c,
            entry_d,
            prevent_src,
            blocked_target,
            excluded_target,
            cyc1,
            cyc2,
        ],
        ..WorldInfoData::default()
    };

    let history = ["seed ring"];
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

    let reason_of = |uid: &str| {
        eval.activated
            .iter()
            .find(|e| e.uid == uid)
            .map(|e| e.activation_reason)
    };
    assert_eq!(reason_of("rec-a"), Some(ActivationReason::DirectMatch));
    assert_eq!(
        reason_of("rec-b"),
        Some(ActivationReason::Recursive { step: 1 })
    );
    assert_eq!(
        reason_of("rec-c"),
        Some(ActivationReason::Recursive { step: 2 })
    );
    assert_eq!(reason_of("rec-d"), None);
    assert_eq!(
        reason_of("rec-prevent"),
        Some(ActivationReason::DirectMatch)
    );
    assert_eq!(reason_of("rec-blocked"), None);
    assert_eq!(reason_of("rec-excluded"), None);
    assert_eq!(reason_of("cyc-1"), Some(ActivationReason::DirectMatch));
    assert_eq!(
        reason_of("cyc-2"),
        Some(ActivationReason::Recursive { step: 1 })
    );

    // Build a 12-hop chain with max_recursion_steps = 99: hard clamp at 10 steps stops at hop 10.
    let mut chain_entries = Vec::new();
    for i in 0..=12u32 {
        let key = format!("hop{i}");
        let content = format!("next hop{}", i + 1);
        chain_entries.push(make_entry(&format!("c-{i}"), &[&key], &content));
    }
    let clamp_book = WorldInfoData {
        name: "Clamp Book".to_owned(),
        recursive_scanning: true,
        max_recursion_steps: 99,
        entries: chain_entries,
        ..WorldInfoData::default()
    };
    let clamp_eval = evaluate_world_info(&WorldInfoScanInput {
        books: &[clamp_book],
        history_texts: &["hop0"],
        character_description: "",
        character_personality: "",
        scenario: "",
        persona: "",
        author_note: "",
        config: WorldInfoScanConfig::default(),
    });
    assert_eq!(MAX_WORLD_INFO_RECURSION_STEPS, 10);
    assert!(clamp_eval.activated.iter().any(
        |e| e.uid == "c-10" && e.activation_reason == ActivationReason::Recursive { step: 10 }
    ));
    assert!(!clamp_eval.activated.iter().any(|e| e.uid == "c-11"));
}

#[test]
fn world_info_temporal_delay_sticky_cooldown_and_branch_rollback() {
    let mut entry = make_entry("temp-dragon", &["dragon"], "Dragon lore.");
    entry.delay = 2;
    entry.sticky = 2;
    entry.cooldown = 3;

    let book = WorldInfoData {
        name: "Temporal Book".to_owned(),
        scan_depth: 1,
        entries: vec![entry],
        ..WorldInfoData::default()
    };

    let run = |hist: &[&str]| {
        evaluate_world_info(&WorldInfoScanInput {
            books: std::slice::from_ref(&book),
            history_texts: hist,
            character_description: "",
            character_personality: "",
            scenario: "",
            persona: "",
            author_note: "",
            config: WorldInfoScanConfig::default(),
        })
    };

    // Turn 1: delay=2 suppresses even though keyword is present.
    let e1 = run(&["dragon"]);
    assert!(e1.activated.is_empty());
    assert_eq!(e1.suppressed_temporal.len(), 1);
    assert_eq!(
        e1.suppressed_temporal[0].reason,
        TemporalSuppressionReason::Delay
    );
    assert_eq!(e1.suppressed_temporal[0].remaining_turns, 1);

    // Turn 2: delay satisfied -> natural match.
    let e2 = run(&["dragon", "dragon"]);
    assert_eq!(e2.activated.len(), 1);
    assert_eq!(
        e2.activated[0].activation_reason,
        ActivationReason::DirectMatch
    );

    // Turn 3: sticky (1st sticky turn, remaining=2), even without keyword.
    let e3 = run(&["dragon", "dragon", "quiet"]);
    assert_eq!(e3.activated.len(), 1);
    assert_eq!(
        e3.activated[0].activation_reason,
        ActivationReason::Sticky { remaining_turns: 2 }
    );

    // Turn 4: sticky (2nd sticky turn, remaining=1).
    let e4 = run(&["dragon", "dragon", "quiet", "quiet"]);
    assert_eq!(e4.activated.len(), 1);
    assert_eq!(
        e4.activated[0].activation_reason,
        ActivationReason::Sticky { remaining_turns: 1 }
    );

    // Turn 5: cooldown (1st cooldown turn, remaining=3) suppresses even with keyword present!
    let e5 = run(&["dragon", "dragon", "quiet", "quiet", "dragon"]);
    assert!(e5.activated.is_empty());
    assert_eq!(e5.suppressed_temporal.len(), 1);
    assert_eq!(
        e5.suppressed_temporal[0].reason,
        TemporalSuppressionReason::Cooldown
    );
    assert_eq!(e5.suppressed_temporal[0].remaining_turns, 3);

    // Turn 7: cooldown (last cooldown turn, remaining=1).
    let e7 = run(&[
        "dragon", "dragon", "quiet", "quiet", "dragon", "dragon", "dragon",
    ]);
    assert!(e7.activated.is_empty());
    assert_eq!(e7.suppressed_temporal[0].remaining_turns, 1);

    // Turn 8: recovered! Natural match activates again.
    let e8 = run(&[
        "dragon", "dragon", "quiet", "quiet", "dragon", "dragon", "dragon", "dragon",
    ]);
    assert_eq!(e8.activated.len(), 1);
    assert_eq!(
        e8.activated[0].activation_reason,
        ActivationReason::DirectMatch
    );

    // Branch rollback determinism: truncating back to turn 3 restores Sticky(2) identically.
    let rollback = run(&["dragon", "dragon", "quiet"]);
    assert_eq!(rollback, e3);
}

#[test]
fn world_info_probability_zero_hundred_and_seeded_determinism() {
    let mut prob_zero = make_entry("p-0", &["luck"], "Never.");
    prob_zero.probability = 0;

    let mut prob_hundred = make_entry("p-100", &["luck"], "Always.");
    prob_hundred.probability = 100;

    let mut prob_half = make_entry("p-50", &["luck"], "Sometimes.");
    prob_half.probability = 50;

    let mut const_zero = make_entry("const-p0", &[], "Constant ignores probability.");
    const_zero.constant = true;
    const_zero.probability = 0;

    let mut sticky_half = make_entry("sticky-p50", &["luck"], "Sticky ignores probability.");
    sticky_half.probability = 50;
    sticky_half.sticky = 2;

    let book = WorldInfoData {
        name: "Prob Book".to_owned(),
        entries: vec![prob_zero, prob_hundred, prob_half, const_zero, sticky_half],
        ..WorldInfoData::default()
    };

    let run = |hist: &[&str], seed: u64| {
        evaluate_world_info(&WorldInfoScanInput {
            books: std::slice::from_ref(&book),
            history_texts: hist,
            character_description: "",
            character_personality: "",
            scenario: "",
            persona: "",
            author_note: "",
            config: WorldInfoScanConfig {
                rng_seed: Some(seed),
                ..WorldInfoScanConfig::default()
            },
        })
    };

    // Identical seeds always yield identical outcomes; verify both hit and miss occur over seeds.
    let mut saw_hit = false;
    let mut saw_miss = false;
    for seed in 0..40u64 {
        let a = run(&["luck"], seed);
        let b = run(&["luck"], seed);
        assert_eq!(a, b);
        assert!(!a.activated.iter().any(|e| e.uid == "p-0"));
        assert!(a.activated.iter().any(|e| e.uid == "p-100"));
        assert!(a.activated.iter().any(|e| e.uid == "const-p0"));
        if a.activated.iter().any(|e| e.uid == "p-50") {
            saw_hit = true;
        } else {
            saw_miss = true;
        }
    }
    assert!(
        saw_hit && saw_miss,
        "50% probability should both hit and miss across seeds"
    );

    // Sticky continuation turn is NEVER interrupted by probability.
    let sticky_turn = run(&["luck", "quiet"], 999);
    assert!(sticky_turn.activated.iter().any(|e| e.uid == "sticky-p50"
        && e.activation_reason == ActivationReason::Sticky { remaining_turns: 2 }));
}

#[test]
fn prompt_build_applies_world_info_regex_pipeline_in_order_and_isolates_display_only() {
    let wi_entry = make_entry("wi-rx", &["gate"], "The gate opens for {{char}}.");
    let book = WorldInfoData {
        name: "WI Regex Book".to_owned(),
        entries: vec![wi_entry],
        ..WorldInfoData::default()
    };

    let preset_rx = RegexScript {
        id: "p-wi".to_owned(),
        script_name: "p-wi".to_owned(),
        find_regex: "/Aria/g".to_owned(),
        replace_string: "Lady Aria".to_owned(),
        placement: vec![RegexPlacement::WorldInfo],
        disabled: false,
        display_only: false,
        prompt_only: true,
        min_depth: None,
        max_depth: None,
        extensions: Map::new(),
    };
    let char_rx = RegexScript {
        id: "c-wi".to_owned(),
        script_name: "c-wi".to_owned(),
        find_regex: "/Lady Aria/g".to_owned(),
        replace_string: "Archmage Aria".to_owned(),
        placement: vec![RegexPlacement::WorldInfo],
        disabled: false,
        display_only: false,
        prompt_only: true,
        min_depth: None,
        max_depth: None,
        extensions: Map::new(),
    };
    let display_only_rx = RegexScript {
        id: "d-wi".to_owned(),
        script_name: "d-wi".to_owned(),
        find_regex: "/gate/g".to_owned(),
        replace_string: "DISPLAY_ONLY_GATE".to_owned(),
        placement: vec![RegexPlacement::WorldInfo],
        disabled: false,
        display_only: true,
        prompt_only: false,
        min_depth: None,
        max_depth: None,
        extensions: Map::new(),
    };

    let out = build_prompt(&PromptAssemblyInput {
        preset: PresetData {
            regex_scripts: vec![preset_rx, display_only_rx],
            ..PresetData::default()
        },
        character: CharacterData {
            name: "Aria".to_owned(),
            regex_scripts: vec![char_rx],
            ..CharacterData::default()
        },
        world_infos: vec![book],
        history: vec![PromptHistoryMessage::new(PromptRole::User, "Open the gate")],
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt should succeed");

    let wi_msg = out
        .messages
        .iter()
        .find(|m| m.source_tag == "world_info:wi-rx")
        .expect("wi-rx must be present");
    assert_eq!(wi_msg.content, "The gate opens for Archmage Aria.");
    assert!(out.diagnostics.is_empty(), "diag: {:?}", out.diagnostics);
}
