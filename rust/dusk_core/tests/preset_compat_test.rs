//! Clean-room tests for external community preset JSON import/export (TASK 5 / P2-B).

use dusk_core::domain::common::DuskErrorCode;
use dusk_core::domain::preset::{PresetData, PromptBlockKind};
use dusk_core::domain::MessageRole;
use dusk_core::formats::{export_external_preset_json, import_external_preset_json};
use serde_json::{json, Value};

#[test]
fn import_standard_openai_style_preset_maps_sampling_context_and_prompt_order() {
    let raw = json!({
        "name": "Twilight Narrative",
        "openai_max_context": 16384,
        "openai_max_tokens": 1536,
        "temperature": 0.9,
        "top_p": 0.92,
        "top_k": 40,
        "min_p": 0.05,
        "frequency_penalty": 0.15,
        "presence_penalty": 0.25,
        "repetition_penalty": 1.08,
        "stop": ["\nUser:", "###"],
        "prompts": [
            { "identifier": "main", "role": "system", "content": "Write richly." },
            { "identifier": "custom_style", "role": "system", "content": "Keep pacing steady." },
            { "identifier": "custom_nudge", "role": "user", "content": "Continue naturally." },
            { "identifier": "jailbreak", "role": "system", "content": "Post note." }
        ],
        "prompt_order": [
            {
                "character_id": 100000,
                "order": [{ "identifier": "main", "enabled": false }]
            },
            {
                "character_id": 100001,
                "order": [
                    { "identifier": "main", "enabled": true },
                    { "identifier": "worldInfoBefore", "enabled": true },
                    { "identifier": "personaDescription", "enabled": true },
                    { "identifier": "charDescription", "enabled": true },
                    { "identifier": "charPersonality", "enabled": false },
                    { "identifier": "scenario", "enabled": true },
                    { "identifier": "worldInfoAfter", "enabled": true },
                    { "identifier": "dialogueExamples", "enabled": true },
                    { "identifier": "custom_style", "enabled": true },
                    { "identifier": "chatHistory", "enabled": true },
                    { "identifier": "custom_nudge", "enabled": false },
                    { "identifier": "jailbreak", "enabled": true }
                ]
            }
        ]
    });

    let raw_with_bom = format!("\u{FEFF}{}", serde_json::to_string(&raw).unwrap());
    let bundle = import_external_preset_json(&raw_with_bom, Some("Fallback"))
        .expect("preset import should succeed");
    assert!(bundle.scrubbed_secret_keys.is_empty());
    assert!(bundle.warnings.is_empty());

    let p = &bundle.preset;
    assert_eq!(p.name, "Twilight Narrative");
    assert_eq!(p.max_context_tokens, 16_384);
    assert_eq!(p.max_response_tokens, 1_536);
    assert_eq!(p.sampling.temperature, Some(0.9));
    assert_eq!(p.sampling.top_p, Some(0.92));
    assert_eq!(p.sampling.top_k, Some(40));
    assert_eq!(p.sampling.min_p, Some(0.05));
    assert_eq!(p.sampling.frequency_penalty, Some(0.15));
    assert_eq!(p.sampling.presence_penalty, Some(0.25));
    assert_eq!(p.sampling.repetition_penalty, Some(1.08));
    assert_eq!(p.sampling.stop_sequences, vec!["\nUser:", "###"]);

    assert_eq!(p.prompt_order.len(), 12);
    assert_eq!(p.prompt_order[0].id, "main_system");
    assert_eq!(p.prompt_order[0].kind, PromptBlockKind::System);
    assert_eq!(p.prompt_order[0].content.as_deref(), Some("Write richly."));
    assert_eq!(p.prompt_order[1].id, "world_info_before");
    assert_eq!(p.prompt_order[4].id, "char_personality");
    assert!(!p.prompt_order[4].enabled);
    assert_eq!(p.prompt_order[8].id, "custom_style");
    assert_eq!(p.prompt_order[8].kind, PromptBlockKind::Custom);
    assert_eq!(p.prompt_order[8].role, Some(MessageRole::System));
    assert_eq!(
        p.prompt_order[8].content.as_deref(),
        Some("Keep pacing steady.")
    );
    assert_eq!(p.prompt_order[10].id, "custom_nudge");
    assert_eq!(p.prompt_order[10].role, Some(MessageRole::User));
    assert!(!p.prompt_order[10].enabled);
    assert_eq!(p.prompt_order[11].id, "post_history");
    assert_eq!(p.prompt_order[11].kind, PromptBlockKind::Marker);
}

#[test]
fn import_scrubs_secret_keys_recursively_without_dropping_token_limit_fields() {
    let raw = json!({
        "name": "Leaky Community Preset",
        "openai_max_tokens": 2048,
        "max_context": 32768,
        "token_budget": 1024,
        "custom_token_budget": 512,
        "api_key": "sk-MUST-NOT-SURVIVE",
        "secret": "top-secret",
        "authorization": "Bearer abc.def",
        "auth_key": "ak-DROP",
        "my_token_budget_secret": "bypass-1",
        "token_budget_api_key": "bypass-2",
        "token_limit_password": "bypass-3",
        "token_count_authorization": "bypass-4",
        "token_budget_access_token": "bypass-5",
        "token_limit_bearer": "bypass-6",
        "nested": {
            "secret_key": "nested-secret",
            "safe_note": "keep this"
        },
        "custom_list": [
            { "access_token": "ghp_SHOULD_DROP", "label": "ok" }
        ]
    });

    let bundle =
        import_external_preset_json(&serde_json::to_string(&raw).unwrap(), None).expect("import");

    // Token limits must survive intact.
    assert_eq!(bundle.preset.max_response_tokens, 2048);
    assert_eq!(bundle.preset.max_context_tokens, 32768);
    assert_eq!(
        bundle.preset.extensions.get("token_budget"),
        Some(&json!(1024))
    );
    assert_eq!(
        bundle.preset.extensions.get("custom_token_budget"),
        Some(&json!(512))
    );

    // Every secret key path must be reported and absent from extensions and exported JSON.
    for expected_key in [
        "api_key",
        "secret",
        "authorization",
        "auth_key",
        "my_token_budget_secret",
        "token_budget_api_key",
        "token_limit_password",
        "token_count_authorization",
        "token_budget_access_token",
        "token_limit_bearer",
        "nested.secret_key",
        "custom_list[0].access_token",
    ] {
        assert!(
            bundle
                .scrubbed_secret_keys
                .iter()
                .any(|k| k == expected_key),
            "missing scrubbed key '{expected_key}' in {:?}",
            bundle.scrubbed_secret_keys
        );
    }
    let exported = export_external_preset_json(&bundle.preset).expect("export");
    for leaked in [
        "sk-MUST-NOT-SURVIVE",
        "top-secret",
        "Bearer abc.def",
        "ak-DROP",
        "bypass-1",
        "bypass-2",
        "bypass-3",
        "bypass-4",
        "bypass-5",
        "bypass-6",
        "nested-secret",
        "ghp_SHOULD_DROP",
    ] {
        assert!(!exported.contains(leaked), "secret leaked: {leaked}");
    }
    for w in &bundle.warnings {
        assert!(!w.contains("bypass-"), "warning leaked value: {w}");
        assert!(!w.contains("sk-MUST-NOT-SURVIVE"));
    }
    assert_eq!(
        bundle.preset.extensions["nested"]["safe_note"],
        json!("keep this")
    );
    assert_eq!(
        bundle.preset.extensions["custom_list"][0]["label"],
        json!("ok")
    );
}

#[test]
fn unknown_extensions_round_trip_losslessly_across_edit_and_export() {
    let raw = json!({
        "name": "Ext Preset",
        "openai_max_context": 8192,
        "openai_max_tokens": 512,
        "temperature": 0.7,
        "stop": "END",
        "community_vendor": {
            "version": 3,
            "flags": [true, false],
            "note": "暮光"
        },
        "prompts": [
            { "identifier": "main", "role": "system", "content": "Hello." },
            { "identifier": "extra_block", "role": "assistant", "content": "Ok." }
        ],
        "prompt_order": [
            { "identifier": "main", "enabled": true },
            { "identifier": "extra_block", "enabled": true },
            { "identifier": "chatHistory", "enabled": true }
        ]
    });

    let mut bundle =
        import_external_preset_json(&serde_json::to_string(&raw).unwrap(), None).expect("import");
    assert_eq!(bundle.preset.sampling.stop_sequences, vec!["END"]);
    assert_eq!(
        bundle.preset.extensions["community_vendor"]["note"],
        json!("暮光")
    );

    bundle.preset.sampling.temperature = Some(1.1);
    let exported_json = export_external_preset_json(&bundle.preset).expect("export");
    let exported_val: Value = serde_json::from_str(&exported_json).expect("parse exported");
    assert_eq!(exported_val["temperature"], json!(1.1));
    assert_eq!(exported_val["community_vendor"]["version"], json!(3));

    let reimported =
        import_external_preset_json(&exported_json, None).expect("reimport exported preset");
    assert_eq!(reimported.preset.sampling.temperature, Some(1.1));
    assert_eq!(reimported.preset.extensions, bundle.preset.extensions);
    assert_eq!(reimported.preset.prompt_order, bundle.preset.prompt_order);
}

#[test]
fn missing_fields_use_defaults_and_malformed_json_errors_cleanly() {
    let minimal = import_external_preset_json("{}", Some("MyFallback")).expect("minimal preset");
    assert_eq!(minimal.preset.name, "MyFallback");
    assert_eq!(
        minimal.preset.prompt_order,
        PresetData::default_prompt_order()
    );
    assert_eq!(minimal.preset.sampling.temperature, None);
    assert!(minimal.preset.sampling.stop_sequences.is_empty());

    let unnamed = import_external_preset_json("{}", None).expect("unnamed preset");
    assert_eq!(unnamed.preset.name, "导入的预设");

    let arr_err =
        import_external_preset_json("[1, 2, 3]", None).expect_err("array root must be rejected");
    assert_eq!(arr_err.code, DuskErrorCode::FormatCorrupted);

    let syntax_err =
        import_external_preset_json("{broken", None).expect_err("malformed JSON must be rejected");
    assert_eq!(syntax_err.code, DuskErrorCode::FormatCorrupted);
}
