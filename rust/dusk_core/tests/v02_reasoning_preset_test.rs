//! v0.2.0 unit tests: legacy Preset `content_hash` stability & all 7 reasoning dialect mappings.

use dusk_core::domain::{
    EntityMeta, Preset, PresetData, ReasoningDialect, ReasoningEffort, ReasoningMode,
    ReasoningParams, Timestamp,
};
use dusk_core::llm::{
    apply_claude_reasoning, apply_gemini_reasoning, apply_openai_reasoning, resolve_reasoning,
    LlmProviderKind, ResolvedReasoning,
};
use serde_json::{json, Map, Value};

#[test]
fn legacy_preset_without_reasoning_or_context_keeps_exact_content_hash() {
    let mut preset = Preset {
        meta: EntityMeta::new(
            "preset-legacy-1",
            "1000-0000-dev",
            Timestamp::UNIX_EPOCH,
            "",
        ),
        data: PresetData {
            name: "Legacy Default".to_owned(),
            ..PresetData::default()
        },
    };
    let hash_before = preset.refresh_content_hash().expect("hash before");

    // Serialize and assert optional v0.2 fields are omitted completely.
    let serialized = serde_json::to_value(&preset).expect("serialize");
    let data_obj = serialized.get("data").and_then(Value::as_object).unwrap();
    assert!(!data_obj.contains_key("reasoning"));
    assert!(!data_obj.contains_key("context"));

    // Roundtrip back and confirm byte-identical hash.
    let roundtrip: Preset = serde_json::from_value(serialized).expect("deserialize");
    assert_eq!(roundtrip.compute_content_hash().unwrap(), hash_before);
}

#[test]
fn openai_dialects_inject_expected_fields() {
    let cases = [
        (
            ReasoningDialect::OpenAiEffort,
            ReasoningMode::Enabled,
            Some(ReasoningEffort::High),
            json!({ "reasoning_effort": "high" }),
        ),
        (
            ReasoningDialect::OpenRouter,
            ReasoningMode::Enabled,
            Some(ReasoningEffort::Max),
            json!({ "reasoning": { "effort": "xhigh" } }),
        ),
        (
            ReasoningDialect::OpenRouter,
            ReasoningMode::Disabled,
            None,
            json!({ "reasoning": { "enabled": false } }),
        ),
        (
            ReasoningDialect::QwenEnableThinking,
            ReasoningMode::Enabled,
            Some(ReasoningEffort::Low),
            json!({ "enable_thinking": true, "thinking_budget": 2048 }),
        ),
        (
            ReasoningDialect::QwenEnableThinking,
            ReasoningMode::Disabled,
            None,
            json!({ "enable_thinking": false }),
        ),
        (
            ReasoningDialect::GlmThinking,
            ReasoningMode::Enabled,
            None,
            json!({ "thinking": { "type": "enabled" } }),
        ),
        (
            ReasoningDialect::GlmThinking,
            ReasoningMode::Disabled,
            None,
            json!({ "thinking": { "type": "disabled" } }),
        ),
        (
            ReasoningDialect::DeepSeek,
            ReasoningMode::Enabled,
            Some(ReasoningEffort::High),
            json!({ "thinking": { "type": "enabled" }, "reasoning_effort": "high" }),
        ),
        (
            ReasoningDialect::DeepSeek,
            ReasoningMode::Disabled,
            None,
            json!({ "thinking": { "type": "disabled" }, "reasoning_effort": "none" }),
        ),
    ];

    for (dialect, mode, effort, expected) in cases {
        let mut body = Map::new();
        let resolved = ResolvedReasoning {
            mode,
            dialect,
            effort,
            budget_tokens: effort.map(dusk_core::llm::default_budget_for_effort),
        };
        apply_openai_reasoning(&mut body, &resolved);
        assert_eq!(
            Value::Object(body),
            expected,
            "dialect={dialect:?} mode={mode:?}"
        );
    }
}

#[test]
fn claude_reasoning_strips_temperature_and_raises_max_tokens() {
    let mut body = Map::new();
    body.insert("temperature".to_owned(), json!(0.8));
    body.insert("top_k".to_owned(), json!(40));
    body.insert("max_tokens".to_owned(), json!(512));

    let resolved = ResolvedReasoning {
        mode: ReasoningMode::Enabled,
        dialect: ReasoningDialect::Auto,
        effort: Some(ReasoningEffort::Medium),
        budget_tokens: Some(8192),
    };
    apply_claude_reasoning(&mut body, 512, &resolved);

    assert!(!body.contains_key("temperature"));
    assert!(!body.contains_key("top_k"));
    assert_eq!(body["max_tokens"], json!(9216));
    assert_eq!(
        body["thinking"],
        json!({ "type": "enabled", "budget_tokens": 8192 })
    );
}

#[test]
fn gemini_reasoning_uses_level_for_v3_and_budget_for_v2() {
    let mut gen_v2 = Map::new();
    let r = ResolvedReasoning {
        mode: ReasoningMode::Enabled,
        dialect: ReasoningDialect::Auto,
        effort: Some(ReasoningEffort::Low),
        budget_tokens: Some(2048),
    };
    apply_gemini_reasoning(&mut gen_v2, "gemini-2.5-pro", &r);
    assert_eq!(
        gen_v2["thinkingConfig"],
        json!({ "thinkingBudget": 2048, "includeThoughts": true })
    );

    let mut gen_v3 = Map::new();
    apply_gemini_reasoning(&mut gen_v3, "gemini-3.1-pro", &r);
    assert_eq!(
        gen_v3["thinkingConfig"],
        json!({ "thinkingLevel": "LOW", "includeThoughts": true })
    );
}

#[test]
fn resolve_reasoning_returns_none_for_auto_mode() {
    let params = ReasoningParams::default();
    assert!(resolve_reasoning(
        Some(&params),
        None,
        LlmProviderKind::OpenAiCompatible,
        "https://api.deepseek.com",
        "deepseek-flash",
        None
    )
    .is_none());
}
