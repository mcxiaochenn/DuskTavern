//! Comprehensive tests for the dual-path scoped regex pipeline (TASK 2 / P1-A).

use std::time::Instant;

use dusk_core::domain::character::{CharacterData, RegexPlacement, RegexScript};
use dusk_core::domain::common::DuskErrorCode;
use dusk_core::domain::preset::{Preset, PresetData};
use dusk_core::domain::{EntityMeta, Timestamp};
use dusk_core::engine::prompt_build::{
    build_prompt, PromptAssemblyInput, PromptHistoryMessage, PromptRole,
};
use dusk_core::engine::regex_pipe::{
    apply_regex_scripts, collect_ordered_scripts, compile_and_match_regex, RegexExecutionTrack,
    RegexLimits, DEFAULT_MAX_REGEX_INPUT_BYTES,
};
use serde_json::{Map, Value};

fn make_script(
    id: &str,
    find_regex: &str,
    replace_string: &str,
    placement: Vec<RegexPlacement>,
) -> RegexScript {
    RegexScript {
        id: id.to_owned(),
        script_name: id.to_owned(),
        find_regex: find_regex.to_owned(),
        replace_string: replace_string.to_owned(),
        placement,
        disabled: false,
        display_only: false,
        prompt_only: false,
        min_depth: None,
        max_depth: None,
        extensions: Map::new(),
    }
}

#[test]
fn legacy_preset_without_regex_scripts_preserves_exact_content_hash() {
    let mut preset = Preset {
        meta: EntityMeta::new(
            "preset-legacy-v02",
            "1000-0000-dev",
            Timestamp::UNIX_EPOCH,
            "",
        ),
        data: PresetData {
            name: "Legacy Preset".to_owned(),
            ..PresetData::default()
        },
    };
    let hash_before = preset.refresh_content_hash().expect("hash before");

    let serialized = serde_json::to_value(&preset).expect("serialize preset");
    let data_obj = serialized.get("data").and_then(Value::as_object).unwrap();
    assert!(
        !data_obj.contains_key("regex_scripts"),
        "empty regex_scripts must be omitted to preserve legacy content_hash"
    );

    let roundtrip: Preset = serde_json::from_value(serialized).expect("deserialize preset");
    assert!(roundtrip.data.regex_scripts.is_empty());
    assert_eq!(roundtrip.compute_content_hash().unwrap(), hash_before);
}

#[test]
fn fast_path_and_placeholders_expand_in_single_pass() {
    let script = make_script(
        "s-fast",
        r"/\[(\w+):(\d+)\]/g",
        "$$$1=$2 ($& / {{match}} / $0)",
        vec![RegexPlacement::AiOutput],
    );
    let scripts = vec![&script];
    let res = apply_regex_scripts(
        "Stats: [hp:50] and [mp:20]",
        &scripts,
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert!(res.diagnostics.is_empty());
    assert_eq!(
        res.text,
        "Stats: $hp=50 ([hp:50] / [hp:50] / [hp:50]) and $mp=20 ([mp:20] / [mp:20] / [mp:20])"
    );

    // Ensure captured content containing `$1` or `{{match}}` is not recursively re-expanded.
    let no_reexpand = make_script(
        "s-no-reexpand",
        r"/<raw>(.*?)<\/raw>/g",
        "[$1]",
        vec![RegexPlacement::AiOutput],
    );
    let res2 = apply_regex_scripts(
        "<raw>$1 {{match}}</raw>",
        &[&no_reexpand],
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert!(res2.diagnostics.is_empty());
    assert_eq!(res2.text, "[$1 {{match}}]");
}

#[test]
fn extended_path_supports_lookaround_and_backreferences() {
    // Positive lookahead
    let lookahead = make_script(
        "s-la",
        r"/\bfoo(?=\s+bar)/g",
        "baz",
        vec![RegexPlacement::AiOutput],
    );
    // Positive lookbehind
    let lookbehind = make_script(
        "s-lb",
        r"/(?<=ID-)\d+/g",
        "XXXX",
        vec![RegexPlacement::AiOutput],
    );
    // Backreference (exact literal backref match; `fancy-regex` 0.14 compares backrefs
    // case-sensitively even when `/i` is present, while the rest of the pattern honors `/i`).
    let backref = make_script(
        "s-br",
        r"/\b(\w+)\s+\1\b/g",
        "$1",
        vec![RegexPlacement::AiOutput],
    );

    let scripts = vec![&lookahead, &lookbehind, &backref];
    let res = apply_regex_scripts(
        "foo bar, foo qux, ID-9876, hello hello!",
        &scripts,
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert!(
        res.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        res.diagnostics
    );
    assert_eq!(res.text, "baz bar, foo qux, ID-XXXX, hello!");
}

#[test]
fn flags_g_i_m_s_and_unsupported_flags_behave_properly() {
    // Without `g`, only first match is replaced.
    let single = make_script("s-single", "/cat/", "dog", vec![RegexPlacement::UserInput]);
    let r1 = apply_regex_scripts(
        "cat and cat",
        &[&single],
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(r1.text, "dog and cat");
    assert!(r1.diagnostics.is_empty());

    // `i` case-insensitive + `g` global
    let ci = make_script("s-ci", "/cat/gi", "dog", vec![RegexPlacement::UserInput]);
    let r2 = apply_regex_scripts(
        "Cat and CAT",
        &[&ci],
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(r2.text, "dog and dog");

    // `m` multiline anchor
    let ml = make_script("s-ml", "/^item/gm", "ITEM", vec![RegexPlacement::UserInput]);
    let r3 = apply_regex_scripts(
        "item 1\nitem 2",
        &[&ml],
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(r3.text, "ITEM 1\nITEM 2");

    // `s` dot matches newline
    let dotall = make_script(
        "s-dotall",
        "/<think>.*?<\\/think>/gs",
        "",
        vec![RegexPlacement::AiOutput],
    );
    let r4 = apply_regex_scripts(
        "<think>\nline1\nline2\n</think>answer",
        &[&dotall],
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(r4.text, "answer");

    // Extended path with `m` and `s` inline flags
    let fancy_ms = make_script(
        "s-fancy-ms",
        "/(?<=^TAG:)\\s*.+?\\s*(?=END$)/gms",
        " OK ",
        vec![RegexPlacement::AiOutput],
    );
    let r5 = apply_regex_scripts(
        "TAG:line1\nline2 END",
        &[&fancy_ms],
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert!(r5.diagnostics.is_empty(), "diag: {:?}", r5.diagnostics);
    assert_eq!(r5.text, "TAG: OK END");

    // Unsupported flags (`y`, `d`) must report RegexUnsupported and preserve original text.
    let bad_flag = make_script("s-sticky", "/abc/y", "XYZ", vec![RegexPlacement::UserInput]);
    let r6 = apply_regex_scripts(
        "abc",
        &[&bad_flag],
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(r6.text, "abc");
    assert_eq!(r6.diagnostics.len(), 1);
    assert_eq!(r6.diagnostics[0].code, DuskErrorCode::RegexUnsupported);
    assert_eq!(r6.diagnostics[0].source_id, "s-sticky");
}

#[test]
fn redos_backtracking_pattern_trips_budget_quickly_and_keeps_original_text() {
    // Referencing capture group 1 via `\1` forces `fancy-regex`'s backtracking VM on the nested
    // quantifier `((a+)+)`, producing exponential backtracking on `"a".repeat(40) + "!"` unless
    // halted by `backtrack_limit = 100_000`.
    let evil = make_script(
        "s-evil",
        r"/((a+)+)\1$/g",
        "X",
        vec![RegexPlacement::AiOutput],
    );
    let input = format!("{}!", "a".repeat(40));

    let started = Instant::now();
    let res = apply_regex_scripts(
        &input,
        &[&evil],
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    let elapsed = started.elapsed();

    assert_eq!(res.text, input);
    assert_eq!(res.diagnostics.len(), 1);
    assert_eq!(res.diagnostics[0].code, DuskErrorCode::RegexBudgetExceeded);
    assert_eq!(res.diagnostics[0].source_id, "s-evil");
    assert!(
        elapsed.as_secs() < 2,
        "expected ReDoS protection to abort quickly, took {elapsed:?}"
    );
}

#[test]
fn oversized_input_exceeds_max_input_bytes_and_keeps_original_text() {
    let script = make_script("s-ok", "/foo/g", "bar", vec![RegexPlacement::AiOutput]);
    let oversized = format!("foo{}", "x".repeat(DEFAULT_MAX_REGEX_INPUT_BYTES));

    let res = apply_regex_scripts(
        &oversized,
        &[&script],
        RegexPlacement::AiOutput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(res.text, oversized);
    assert_eq!(res.diagnostics.len(), 1);
    assert_eq!(res.diagnostics[0].code, DuskErrorCode::RegexBudgetExceeded);

    let match_err = compile_and_match_regex("/foo/", false, &oversized, RegexLimits::default())
        .expect_err("oversized haystack must fail budget check");
    assert_eq!(match_err.code, DuskErrorCode::RegexBudgetExceeded);
}

#[test]
fn tracks_depth_bounds_and_preset_before_character_order_are_enforced() {
    let mut preset_script =
        make_script("p-1", "/hello/g", "world", vec![RegexPlacement::UserInput]);
    preset_script.prompt_only = true;

    let mut char_script = make_script("c-1", "/world/g", "DUSK", vec![RegexPlacement::UserInput]);
    char_script.prompt_only = true;
    char_script.min_depth = Some(1);
    char_script.max_depth = Some(2);

    let mut display_script = make_script(
        "d-1",
        "/hello/g",
        "✨hello✨",
        vec![RegexPlacement::UserInput],
    );
    display_script.display_only = true;

    let mut both_script = make_script("b-1", "/!/g", "?", vec![RegexPlacement::UserInput]);
    both_script.display_only = true;
    both_script.prompt_only = true;

    let persist_script = make_script(
        "persist-1",
        "/hello/g",
        "saved",
        vec![RegexPlacement::UserInput],
    );
    let mut disabled_script =
        make_script("disabled-1", "/./g", "X", vec![RegexPlacement::UserInput]);
    disabled_script.disabled = true;
    disabled_script.prompt_only = true;

    let preset_scripts = [
        preset_script,
        display_script,
        both_script,
        persist_script,
        disabled_script,
    ];
    let char_scripts = [char_script];
    let ordered = collect_ordered_scripts(&preset_scripts, &char_scripts);

    // Depth 0 on Prompt track: preset runs ("hello"->"world"), char skipped (min_depth=1),
    // display skipped, both runs ("!"->"?"), persist skipped, disabled skipped.
    let p0 = apply_regex_scripts(
        "hello!",
        &ordered,
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Prompt,
        RegexLimits::default(),
    );
    assert_eq!(p0.text, "world?");
    assert!(p0.diagnostics.is_empty());

    // Depth 1 on Prompt track: preset ("hello"->"world") THEN char ("world"->"DUSK") + both ("!"->"?").
    let p1 = apply_regex_scripts(
        "hello!",
        &ordered,
        RegexPlacement::UserInput,
        Some(1),
        RegexExecutionTrack::Prompt,
        RegexLimits::default(),
    );
    assert_eq!(p1.text, "DUSK?");

    // Display track: only display_only scripts (`d-1` and `b-1`).
    let disp = apply_regex_scripts(
        "hello!",
        &ordered,
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Display,
        RegexLimits::default(),
    );
    assert_eq!(disp.text, "✨hello✨?");

    // Persist track: only scripts with !display_only && !prompt_only (`persist-1`).
    let pers = apply_regex_scripts(
        "hello!",
        &ordered,
        RegexPlacement::UserInput,
        Some(0),
        RegexExecutionTrack::Persist,
        RegexLimits::default(),
    );
    assert_eq!(pers.text, "saved!");
}

#[test]
fn build_prompt_runs_prompt_only_regex_isolates_display_only_and_surfaces_diagnostics() {
    let mut prompt_user = make_script(
        "p-user",
        "/secret/gi",
        "[REDACTED]",
        vec![RegexPlacement::UserInput],
    );
    prompt_user.prompt_only = true;

    let mut display_ai = make_script(
        "d-ai",
        "/hello/gi",
        "DISPLAY_ONLY",
        vec![RegexPlacement::AiOutput],
    );
    display_ai.display_only = true;

    let mut broken_ai = make_script("bad-ai", "/[/g", "X", vec![RegexPlacement::AiOutput]);
    broken_ai.prompt_only = true;

    let mut recent_only = make_script("recent-ai", "/old/g", "NEW", vec![RegexPlacement::AiOutput]);
    recent_only.prompt_only = true;
    recent_only.max_depth = Some(0);

    let preset = PresetData {
        max_context_tokens: 4096,
        max_response_tokens: 512,
        regex_scripts: vec![prompt_user, display_ai],
        ..PresetData::default()
    };
    let character = CharacterData {
        name: "Aria".to_owned(),
        regex_scripts: vec![broken_ai, recent_only],
        ..CharacterData::default()
    };

    let history = vec![
        PromptHistoryMessage::new(PromptRole::User, "My Secret word"),
        PromptHistoryMessage::new(PromptRole::Assistant, "old hello"),
        PromptHistoryMessage::new(PromptRole::Assistant, "old hello again"),
    ];

    let out = build_prompt(&PromptAssemblyInput {
        preset,
        character,
        history,
        ..PromptAssemblyInput::default()
    })
    .expect("build_prompt should succeed");

    let chat_msgs: Vec<&str> = out
        .messages
        .iter()
        .filter(|m| m.source_tag == "chat_history")
        .map(|m| m.content.as_str())
        .collect();

    assert_eq!(
        chat_msgs,
        vec![
            "My [REDACTED] word",
            "old hello", // depth 1: `recent-ai` (max_depth=0) skipped; `display_ai` skipped
            "NEW hello again", // depth 0: `recent-ai` applied; `display_ai` skipped
        ]
    );
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.code == DuskErrorCode::RegexUnsupported && d.source_id == "bad-ai"),
        "expected bad-ai diagnostic in {:?}",
        out.diagnostics
    );
}

#[test]
fn compile_and_match_regex_respects_case_default_escaped_slash_and_errors() {
    // Default case-insensitive when `case_sensitive_default == false`.
    assert!(
        compile_and_match_regex("/dragon/", false, "Ancient DRAGON", RegexLimits::default())
            .expect("should match case-insensitively")
    );
    // Respects `case_sensitive_default == true` unless `/i` is explicitly set.
    assert!(
        !compile_and_match_regex("/dragon/", true, "Ancient DRAGON", RegexLimits::default())
            .expect("should not match when case sensitive")
    );
    assert!(
        compile_and_match_regex("/dragon/i", true, "Ancient DRAGON", RegexLimits::default())
            .expect("explicit /i overrides default")
    );
    // Escaped slash inside `/pattern/flags`.
    assert!(compile_and_match_regex(
        r"/foo\/bar/g",
        true,
        "path foo/bar ok",
        RegexLimits::default()
    )
    .expect("escaped slash should match literal slash"));
    // Empty pattern rejected explicitly.
    let empty_err = compile_and_match_regex("//g", false, "abc", RegexLimits::default())
        .expect_err("empty regex must be rejected");
    assert_eq!(empty_err.code, DuskErrorCode::RegexUnsupported);
}
