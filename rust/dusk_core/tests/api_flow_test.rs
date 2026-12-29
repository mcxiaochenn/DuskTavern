//! End-to-end integration tests for Task V1-7 FFI business APIs.
//!
//! Exercises the complete DuskTavern Rust core pipeline through the public `api::*` layer:
//! `init_core` -> Character PNG/JSON import & export -> Blobs -> Personas -> World Info ->
//! Presets -> Chat creation with macro-expanded greetings -> Author's Note -> Streaming send &
//! regeneration via local mock SSE servers -> Swipes -> Branches -> Edit & soft-delete ->
//! Cooperative cancellation -> Secret redaction -> Lossless `rebuild_local_index`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use dusk_core::api::chat::{stream_regenerate_swipe_to_channel, stream_send_message_to_channel};
use dusk_core::api::{
    append_client_audit_log, append_group_user_message, apply_display_regex_batch, cancel_job,
    clear_audit_logs, create_chat, create_group_chat, delete_character, delete_chat,
    delete_group_chat, delete_message_soft, delete_persona, delete_preset, delete_world_info,
    edit_message_content, export_audit_logs_jsonl, export_character_charx, export_character_png,
    export_external_preset_json, get_audit_log_policy, get_blob_bytes, get_character,
    get_chat_tree, get_conflict_detail, get_core_status, get_group_chat, get_world_info,
    import_character_bytes, import_external_preset_json, init_core, list_audit_logs,
    list_characters, list_chats, list_conflicts, list_group_chats, list_personas, list_presets,
    list_sync_devices, list_world_infos, preview_chat_prompt, put_blob_bytes, rebuild_local_index,
    resolve_conflict, set_active_branch, set_active_swipe, test_regex_script,
    update_audit_log_policy, update_author_note, update_group_chat_meta, upsert_character,
    upsert_persona, upsert_preset, upsert_world_info, AuditLogPolicyDto, AuthorNoteDto,
    CharacterAssetDto, ChatStreamEventDto, ChatStreamEventKindDto, ClientAuditLogInputDto,
    ConflictResolutionDto, CoreInitConfig, CreateGroupChatRequestDto, DisplayRegexBatchRequestDto,
    DisplayRegexItemDto, GroupActivationStrategyDto, GroupGenerationModeDto, LlmProviderKindDto,
    MessageRoleDto, PersonaDto, PersonaInjectionPositionDto, PresetDto, PromptBlockKindDto,
    PromptOrderItemDto, PromptPreviewRequestDto, RegenerateRequestDto, RegexPlacementDto,
    RegexScriptDto, SamplingParamsDto, SelectiveLogicDto, SendMessageRequestDto,
    UpdateGroupChatMetaRequestDto, WorldInfoEntryDto, WorldInfoPositionDto,
};
use dusk_core::domain::{CharacterData, DuskErrorCode, WorldInfoData, WorldInfoEntry};
use dusk_core::formats::{export_character_to_png, PngExportOptions};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

const TEST_API_KEY: &str = "sk-dusk-ffi-e2e-secret-99887766";

fn build_sample_png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer
            .write_image_data(&[0x14, 0xB8, 0xA6, 0xFF].repeat(4))
            .expect("png pixels");
    }
    out
}

fn build_test_v3_card_png() -> Vec<u8> {
    let mut extensions = serde_json::Map::new();
    extensions.insert(
        "community_plugin".to_owned(),
        json!({ "tier": "dusk", "keep": true }),
    );

    let char_data = CharacterData {
        name: "Lyra".to_owned(),
        nickname: Some("Starlight Keeper".to_owned()),
        description: "Keeper of DuskTavern.".to_owned(),
        personality: "Warm, observant, witty.".to_owned(),
        scenario: "A lantern-lit evening at DuskTavern.".to_owned(),
        first_mes: "Welcome to the tavern, {{user}}! I am {{char}}.".to_owned(),
        alternate_greetings: vec!["Back so soon, {{user}}? The hearth is warm.".to_owned()],
        system_prompt: "Always stay in character as {{char}}.".to_owned(),
        tags: vec!["Fantasy".to_owned(), "Tavern".to_owned()],
        extensions,
        ..CharacterData::default()
    };

    let embedded_wi = WorldInfoData {
        name: "Tavern Lore".to_owned(),
        scan_depth: 4,
        token_budget: 512,
        entries: vec![WorldInfoEntry {
            uid: "wi-dragon-01".to_owned(),
            comment: "Dragon rumor".to_owned(),
            enabled: true,
            keys: vec!["dragon".to_owned()],
            content: "An ancient silver dragon sleeps beneath DuskTavern.".to_owned(),
            ..WorldInfoEntry::default()
        }],
        ..WorldInfoData::default()
    };

    let base_png = build_sample_png_bytes();
    export_character_to_png(
        &char_data,
        Some(&embedded_wi),
        &base_png,
        PngExportOptions {
            write_v2_backfill_chunk: true,
        },
    )
    .expect("build fixture v3 png")
    .png_bytes
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;

    loop {
        let n = socket.read(&mut tmp).await.expect("read http bytes");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);

        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers_str = String::from_utf8_lossy(&buf[..pos]);
                for line in headers_str.lines() {
                    let lower = line.to_ascii_lowercase();
                    if let Some(val) = lower.strip_prefix("content-length:") {
                        content_length = val.trim().parse::<usize>().unwrap_or(0);
                    }
                }
            }
        }

        if let Some(end) = header_end {
            if buf.len() >= end + content_length {
                break;
            }
        }
    }

    String::from_utf8_lossy(&buf).into_owned()
}

fn dir_contains_secret(root: &Path, secret: &str) -> bool {
    let Ok(entries) = fs::read_dir(root) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if dir_contains_secret(&path, secret) {
                return true;
            }
        } else if let Ok(bytes) = fs::read(&path) {
            if bytes.windows(secret.len()).any(|w| w == secret.as_bytes()) {
                return true;
            }
        }
    }
    false
}

#[tokio::test]
async fn full_v01_ffi_business_flow_end_to_end() {
    let temp = TempDir::new().expect("create temp root");
    let vault_dir = temp.path().join("vault");
    let local_dir = temp.path().join("local");

    // 1. Initialize core & verify status.
    let status = init_core(CoreInitConfig {
        vault_dir: vault_dir.to_string_lossy().to_string(),
        local_dir: local_dir.to_string_lossy().to_string(),
        device_id: String::new(),
        app_version: "0.1.0".to_owned(),
    })
    .await
    .expect("init_core succeeds");
    assert!(status.initialized);
    assert!(!status.device_id.is_empty());
    assert_eq!(status.active_jobs, 0);

    // 2. Import PNG V3 character card with embedded World Info & unknown extensions.
    let png_card = build_test_v3_card_png();
    let imported = import_character_bytes("lyra.png".to_owned(), png_card)
        .await
        .expect("import_character_bytes succeeds");
    let char_id = imported.character.id.clone();
    assert_eq!(imported.character.name, "Lyra");
    assert!(imported.embedded_world_info_id.is_some());
    let wi_id = imported
        .embedded_world_info_id
        .clone()
        .expect("embedded world info id");
    assert!(imported.character.bound_world_info_ids.contains(&wi_id));
    assert!(imported
        .character
        .extensions_json
        .contains("community_plugin"));

    // Verify blob retrieval and path-traversal rejection.
    let avatar_path = imported
        .character
        .avatar_blob
        .clone()
        .expect("avatar blob stored");
    let avatar_bytes = get_blob_bytes(avatar_path).await.expect("get_blob_bytes");
    assert!(avatar_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let traversal_err = get_blob_bytes("../vault.json".to_owned())
        .await
        .expect_err("path traversal must fail");
    assert_eq!(traversal_err.code, DuskErrorCode::InvalidInput);

    // Verify list_characters filtering by query & tag.
    assert_eq!(
        list_characters(Some("lyr".to_owned()), Some("tavern".to_owned()))
            .await
            .expect("filtered list")
            .len(),
        1
    );
    assert_eq!(
        list_characters(Some("nonexistent".to_owned()), None)
            .await
            .expect("empty filter")
            .len(),
        0
    );

    // Update character via upsert_character & export PNG with V2 backfill warnings.
    let mut detail = get_character(char_id.clone()).await.expect("get_character");
    detail.creator_notes = "Edited via FFI".to_owned();
    let updated_char = upsert_character(detail).await.expect("upsert_character");
    assert_eq!(updated_char.rev, 2);
    assert!(updated_char.extensions_json.contains("community_plugin"));

    let exported_png = export_character_png(char_id.clone(), true)
        .await
        .expect("export_character_png");
    assert!(exported_png.wrote_v2_backfill);
    assert!(exported_png.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(
        !exported_png.warnings.is_empty(),
        "V3 nickname should trigger a V2 backfill downgrade warning"
    );

    // Import JSON-only card, verify placeholder PNG export, then soft-delete it.
    let json_card = br#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"TempBard","description":"Passing through"}}"#;
    let temp_imported = import_character_bytes("bard.json".to_owned(), json_card.to_vec())
        .await
        .expect("import json card");
    let json_export = export_character_png(temp_imported.character.id.clone(), false)
        .await
        .expect("export json-only card to png");
    assert!(json_export.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(!json_export.wrote_v2_backfill);

    delete_character(temp_imported.character.id.clone())
        .await
        .expect("delete_character");
    assert_eq!(
        get_character(temp_imported.character.id)
            .await
            .unwrap_err()
            .code,
        DuskErrorCode::NotFound
    );

    // 3. Personas: single default enforcement.
    let p1 = upsert_persona(PersonaDto {
        id: String::new(),
        name: "Traveler".to_owned(),
        avatar_blob: None,
        description: "A weary traveler.".to_owned(),
        injection_position: PersonaInjectionPositionDto::InPrompt,
        injection_depth: 0,
        is_default: true,
        updated_at: String::new(),
    })
    .await
    .expect("create persona 1");
    assert!(p1.is_default);

    let p2 = upsert_persona(PersonaDto {
        id: String::new(),
        name: "ChenDusk".to_owned(),
        avatar_blob: None,
        description: "A curious developer visiting DuskTavern.".to_owned(),
        injection_position: PersonaInjectionPositionDto::InPrompt,
        injection_depth: 0,
        is_default: true,
        updated_at: String::new(),
    })
    .await
    .expect("create persona 2 as default");
    assert!(p2.is_default);

    let personas = list_personas().await.expect("list_personas");
    assert_eq!(personas.len(), 2);
    assert_eq!(personas[0].id, p2.id);
    assert!(personas[0].is_default);
    assert!(!personas[1].is_default);

    // 4. World Info & Preset CRUD.
    let wi_list = list_world_infos().await.expect("list_world_infos");
    assert_eq!(wi_list.len(), 1);
    let mut wi = get_world_info(wi_id.clone()).await.expect("get_world_info");
    wi.entries.push(WorldInfoEntryDto {
        uid: String::new(),
        comment: "Constant rule".to_owned(),
        enabled: true,
        constant: true,
        keys: Vec::new(),
        secondary_keys: Vec::new(),
        selective_logic: SelectiveLogicDto::AndAny,
        use_regex: false,
        case_sensitive: false,
        match_whole_words: false,
        content: "Moonlight always shimmers through the tavern stained glass.".to_owned(),
        position: WorldInfoPositionDto::BeforeChar,
        depth: 4,
        role: MessageRoleDto::System,
        order: 50,
        priority: 20,
        probability: 100,
        exclude_recursion: false,
        prevent_recursion: false,
        sticky: 0,
        cooldown: 0,
        delay: 0,
        extensions_json: "{}".to_owned(),
    });
    let updated_wi = upsert_world_info(wi).await.expect("upsert_world_info");
    assert_eq!(updated_wi.entries.len(), 2);

    let preset = upsert_preset(PresetDto {
        id: String::new(),
        name: "Dusk Default".to_owned(),
        provider_profile_ref: "profile-local".to_owned(),
        model_id: "dusk-v1".to_owned(),
        max_context_tokens: 4096,
        max_response_tokens: 512,
        sampling: SamplingParamsDto {
            temperature: Some(0.75),
            top_p: Some(0.95),
            top_k: None,
            min_p: None,
            frequency_penalty: Some(0.0),
            presence_penalty: Some(0.0),
            repetition_penalty: None,
            stop_sequences: Vec::new(),
        },
        prompt_order: vec![
            PromptOrderItemDto {
                id: "main_system".to_owned(),
                kind: PromptBlockKindDto::System,
                enabled: true,
                role: Some(MessageRoleDto::System),
                content: Some("You are narrating DuskTavern.".to_owned()),
            },
            PromptOrderItemDto {
                id: "world_info_before".to_owned(),
                kind: PromptBlockKindDto::Marker,
                enabled: true,
                role: None,
                content: None,
            },
            PromptOrderItemDto {
                id: "char_description".to_owned(),
                kind: PromptBlockKindDto::Marker,
                enabled: true,
                role: None,
                content: None,
            },
            PromptOrderItemDto {
                id: "persona".to_owned(),
                kind: PromptBlockKindDto::Marker,
                enabled: true,
                role: None,
                content: None,
            },
            PromptOrderItemDto {
                id: "chat_history".to_owned(),
                kind: PromptBlockKindDto::Marker,
                enabled: true,
                role: None,
                content: None,
            },
        ],
        reasoning: None,
        context: None,
        regex_scripts: Vec::new(),
        extensions_json: "{}".to_owned(),
        updated_at: String::new(),
    })
    .await
    .expect("upsert_preset");
    assert_eq!(list_presets().await.expect("list_presets").len(), 1);

    // 5. Create chat: verifies automatic macro-expanded greeting + alternate_greetings swipes.
    let chat_meta = create_chat(
        char_id.clone(),
        Some(p2.id.clone()),
        Some(preset.id.clone()),
    )
    .await
    .expect("create_chat");
    let chat_id = chat_meta.id.clone();
    assert_eq!(chat_meta.message_count, 1);
    let greeting_id = chat_meta
        .active_leaf_msg_id
        .clone()
        .expect("greeting root id");

    let initial_tree = get_chat_tree(chat_id.clone()).await.expect("get_chat_tree");
    assert_eq!(initial_tree.messages.len(), 1);
    assert_eq!(initial_tree.active_path_ids, vec![greeting_id.clone()]);
    assert_eq!(initial_tree.messages[0].swipes.len(), 2);
    assert_eq!(
        initial_tree.messages[0].swipes[0].content,
        "Welcome to the tavern, ChenDusk! I am Lyra."
    );
    assert_eq!(
        initial_tree.messages[0].swipes[1].content,
        "Back so soon, ChenDusk? The hearth is warm."
    );

    // Update Author's Note.
    let updated_meta = update_author_note(
        chat_id.clone(),
        AuthorNoteDto {
            content: "Keep descriptions vivid and atmospheric.".to_owned(),
            depth: 1,
            role: MessageRoleDto::System,
            enabled: true,
        },
    )
    .await
    .expect("update_author_note");
    assert!(updated_meta.author_note.enabled);

    // 6. Stream send message via mock OpenAI SSE server, asserting World Info + Author's Note + secret safety.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    let (req1_tx, req1_rx) = oneshot::channel::<String>();

    let server1 = tokio::spawn(async move {
        let (mut socket, _) = listener1.accept().await.unwrap();
        let raw_req = read_http_request(&mut socket).await;
        let _ = req1_tx.send(raw_req);

        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Recall dragon lore.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Ah, the silver dragon!\"}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":88,\"completion_tokens\":14}}\n\n",
            "data: [DONE]\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let send_req = SendMessageRequestDto {
        chat_id: chat_id.clone(),
        user_content: "Tell me about the dragon downstairs!".to_owned(),
        parent_msg_id: None,
        provider: LlmProviderKindDto::OpenAiCompatible,
        base_url: format!("http://{addr1}/v1"),
        api_key: TEST_API_KEY.to_owned(),
        model_id: "dusk-v1".to_owned(),
        utc_offset_seconds: Some(28_800),
        provider_profile_id: None,
        reasoning_override: None,
    };
    // Verify Debug output redacts api_key.
    assert!(!format!("{send_req:?}").contains(TEST_API_KEY));

    let (ev_tx1, mut ev_rx1) = mpsc::unbounded_channel::<ChatStreamEventDto>();
    stream_send_message_to_channel(send_req, ev_tx1)
        .await
        .expect("stream_send_message succeeds");
    server1.await.unwrap();

    let mut events1 = Vec::new();
    while let Ok(ev) = ev_rx1.try_recv() {
        events1.push(ev);
    }
    assert_eq!(events1[0].kind, ChatStreamEventKindDto::Started);
    assert!(
        events1[0]
            .activated_world_info_uids
            .iter()
            .any(|uid| uid == "wi-dragon-01"),
        "expected keyword-triggered World Info entry in Started event"
    );
    let assistant_msg_id = events1[0]
        .assistant_msg_id
        .clone()
        .expect("assistant_msg_id");
    assert_eq!(
        events1.last().map(|e| e.kind),
        Some(ChatStreamEventKindDto::Done)
    );

    // Inspect assembled payload sent to mock LLM.
    let raw_llm_req = req1_rx.await.unwrap();
    let body_start = raw_llm_req.find("\r\n\r\n").unwrap() + 4;
    let body: Value = serde_json::from_str(&raw_llm_req[body_start..]).unwrap();
    let prompt_dump = body["messages"].to_string();
    assert!(prompt_dump.contains("silver dragon sleeps beneath DuskTavern"));
    assert!(prompt_dump.contains("Keep descriptions vivid and atmospheric."));
    assert!(prompt_dump.contains("Tell me about the dragon downstairs!"));

    // Verify tree state after turn 1.
    let tree1 = get_chat_tree(chat_id.clone()).await.expect("tree1");
    assert_eq!(tree1.active_path_ids.len(), 3);
    assert_eq!(
        tree1.active_leaf_msg_id.as_deref(),
        Some(assistant_msg_id.as_str())
    );
    let assistant_node = tree1
        .messages
        .iter()
        .find(|m| m.id == assistant_msg_id)
        .expect("assistant node persisted");
    assert_eq!(assistant_node.swipes[0].content, "Ah, the silver dragon!");
    assert_eq!(
        assistant_node.swipes[0].reasoning.as_deref(),
        Some("Recall dragon lore.")
    );
    assert_eq!(assistant_node.swipes[0].token_count, Some(14));

    // 7. Regenerate a second swipe via mock Claude SSE server.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":50}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Swipe two: a quieter legend.\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":9}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let regen_req = RegenerateRequestDto {
        chat_id: chat_id.clone(),
        target_msg_id: Some(assistant_msg_id.clone()),
        provider: LlmProviderKindDto::Claude,
        base_url: format!("http://{addr2}"),
        api_key: TEST_API_KEY.to_owned(),
        model_id: "claude-sonnet-4".to_owned(),
        utc_offset_seconds: Some(0),
        provider_profile_id: None,
        reasoning_override: None,
    };
    assert!(!format!("{regen_req:?}").contains(TEST_API_KEY));

    let (ev_tx2, mut ev_rx2) = mpsc::unbounded_channel();
    stream_regenerate_swipe_to_channel(regen_req, ev_tx2)
        .await
        .expect("stream_regenerate_swipe succeeds");
    server2.await.unwrap();

    let mut regen_done_swipe = None;
    while let Ok(ev) = ev_rx2.try_recv() {
        if ev.kind == ChatStreamEventKindDto::Done {
            regen_done_swipe = ev.swipe_index;
        }
    }
    assert_eq!(regen_done_swipe, Some(1));

    let tree2 = get_chat_tree(chat_id.clone()).await.expect("tree2");
    let regen_node = tree2
        .messages
        .iter()
        .find(|m| m.id == assistant_msg_id)
        .unwrap();
    assert_eq!(regen_node.swipes.len(), 2);
    assert_eq!(regen_node.active_swipe, 1);
    assert_eq!(regen_node.swipes[1].content, "Swipe two: a quieter legend.");

    // Switch swipe back to 0 and edit its content.
    set_active_swipe(chat_id.clone(), assistant_msg_id.clone(), 0)
        .await
        .expect("set_active_swipe");
    let edited = edit_message_content(
        chat_id.clone(),
        assistant_msg_id.clone(),
        0,
        "Edited first swipe content.".to_owned(),
    )
    .await
    .expect("edit_message_content");
    assert_eq!(edited.swipes[0].content, "Edited first swipe content.");
    assert_eq!(edited.active_swipe, 0);

    // 8. Branching: fork from greeting_id, switch branch back and forth, then soft-delete leaf.
    let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr3 = listener3.local_addr().unwrap();
    let server3 = tokio::spawn(async move {
        let (mut socket, _) = listener3.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Branch B reply.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let (ev_tx3, mut ev_rx3) = mpsc::unbounded_channel();
    stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat_id.clone(),
            user_content: "Let's take another path.".to_owned(),
            parent_msg_id: Some(greeting_id.clone()),
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: format!("http://{addr3}"),
            api_key: TEST_API_KEY.to_owned(),
            model_id: "dusk-v1".to_owned(),
            utc_offset_seconds: None,
            provider_profile_id: None,
            reasoning_override: None,
        },
        ev_tx3,
    )
    .await
    .expect("branch B send succeeds");
    server3.await.unwrap();

    let mut branch_b_leaf = None;
    while let Ok(ev) = ev_rx3.try_recv() {
        if ev.kind == ChatStreamEventKindDto::Done {
            branch_b_leaf = ev.assistant_msg_id;
        }
    }
    let branch_b_leaf = branch_b_leaf.expect("branch B leaf id");

    // Verify deleting the active leaf of a NON-LATEST branch (Branch A, older HLC than Branch B)
    // re-anchors strictly to Branch A's parent (`user_a_id`) rather than jumping to Branch B!
    set_active_branch(chat_id.clone(), assistant_msg_id.clone())
        .await
        .expect("switch to branch A");
    let tree_a = get_chat_tree(chat_id.clone()).await.expect("tree A");
    assert_eq!(
        tree_a.active_leaf_msg_id.as_deref(),
        Some(assistant_msg_id.as_str())
    );
    let user_a_id = tree_a
        .messages
        .iter()
        .find(|m| m.id == assistant_msg_id)
        .and_then(|m| m.parent_id.clone())
        .expect("branch A parent user message");

    delete_message_soft(chat_id.clone(), assistant_msg_id.clone())
        .await
        .expect("soft-delete branch A leaf");
    let tree_after_del_a = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after delete A");
    assert!(
        !tree_after_del_a
            .messages
            .iter()
            .any(|m| m.id == assistant_msg_id),
        "soft-deleted leaf must be hidden from active tree"
    );
    assert_eq!(
        tree_after_del_a.active_leaf_msg_id.as_deref(),
        Some(user_a_id.as_str()),
        "deleting non-latest branch leaf must re-anchor to its own parent, not jump to Branch B"
    );

    // Explicitly targeting a User message for regeneration must be rejected;
    // out-of-bounds swipe index must be rejected as well.
    let (ev_tx_bad_regen, _ev_rx_bad_regen) = mpsc::unbounded_channel();
    let bad_regen_err = stream_regenerate_swipe_to_channel(
        RegenerateRequestDto {
            chat_id: chat_id.clone(),
            target_msg_id: Some(user_a_id.clone()),
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: format!("http://{addr3}"),
            api_key: TEST_API_KEY.to_owned(),
            model_id: "dusk-v1".to_owned(),
            utc_offset_seconds: None,
            provider_profile_id: None,
            reasoning_override: None,
        },
        ev_tx_bad_regen,
    )
    .await
    .unwrap_err();
    assert_eq!(bad_regen_err.code, DuskErrorCode::InvalidInput);
    assert_eq!(
        set_active_swipe(chat_id.clone(), greeting_id.clone(), 99)
            .await
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );

    // Switch back to Branch B for remaining streaming tests.
    set_active_branch(chat_id.clone(), branch_b_leaf.clone())
        .await
        .expect("switch to branch B");

    // 9. Mid-stream cooperative cancellation via `cancel_job(job_id)` + single Error event
    //    + verify partial output is persisted on disk.
    let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr4 = listener4.local_addr().unwrap();
    let server4 = tokio::spawn(async move {
        let (mut socket, _) = listener4.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let first = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Partial reply before stop\"}}]}\n\n"
        );
        socket.write_all(first.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
    });

    let (ev_tx4, mut ev_rx4) = mpsc::unbounded_channel();
    let cancel_chat_id = chat_id.clone();
    let stream_handle = tokio::spawn(async move {
        stream_send_message_to_channel(
            SendMessageRequestDto {
                chat_id: cancel_chat_id,
                user_content: "Start a long monologue.".to_owned(),
                parent_msg_id: None,
                provider: LlmProviderKindDto::OpenAiCompatible,
                base_url: format!("http://{addr4}"),
                api_key: TEST_API_KEY.to_owned(),
                model_id: "dusk-v1".to_owned(),
                utc_offset_seconds: None,
                provider_profile_id: None,
                reasoning_override: None,
            },
            ev_tx4,
        )
        .await
    });

    let started_ev = tokio::time::timeout(Duration::from_secs(2), ev_rx4.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(started_ev.kind, ChatStreamEventKindDto::Started);
    let active_job_id = started_ev.job_id.clone();
    let partial_assistant_id = started_ev
        .assistant_msg_id
        .clone()
        .expect("partial assistant id");

    let delta_ev = tokio::time::timeout(Duration::from_secs(2), ev_rx4.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delta_ev.kind, ChatStreamEventKindDto::ContentDelta);

    assert!(cancel_job(active_job_id).await.expect("cancel_job"));
    let cancel_res = tokio::time::timeout(Duration::from_secs(2), stream_handle)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cancel_res.unwrap_err().code, DuskErrorCode::Cancelled);
    server4.abort();

    let mut cancel_error_events = 0usize;
    while let Ok(ev) = ev_rx4.try_recv() {
        if ev.kind == ChatStreamEventKindDto::Error {
            cancel_error_events += 1;
            assert_eq!(
                ev.error.as_ref().map(|e| e.code),
                Some(DuskErrorCode::Cancelled)
            );
        }
    }
    assert_eq!(
        cancel_error_events, 1,
        "must emit exactly one Error event on cancellation"
    );
    assert_eq!(get_core_status().await.expect("status").active_jobs, 0);

    let tree_after_cancel = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after cancel");
    let partial_msg = tree_after_cancel
        .messages
        .iter()
        .find(|m| m.id == partial_assistant_id)
        .expect("partial reply must be persisted after cancellation");
    assert_eq!(partial_msg.swipes[0].content, "Partial reply before stop");

    // 10. Concurrent `update_author_note` during an in-flight stream must NOT be overwritten
    //     by a stale pre-stream ChatMeta snapshot when the stream finishes.
    let listener_conc = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_conc = listener_conc.local_addr().unwrap();
    let (release_tx, release_rx) = oneshot::channel::<()>();
    let server_conc = tokio::spawn(async move {
        let (mut socket, _) = listener_conc.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let part1 = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Mid-stream \"}}]}\n\n"
        );
        socket.write_all(part1.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
        let _ = release_rx.await;
        let part2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"finished.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        socket.write_all(part2.as_bytes()).await.unwrap();
    });

    let (ev_tx_conc, mut ev_rx_conc) = mpsc::unbounded_channel();
    let conc_chat_id = chat_id.clone();
    let conc_handle = tokio::spawn(async move {
        stream_send_message_to_channel(
            SendMessageRequestDto {
                chat_id: conc_chat_id,
                user_content: "Hold the stream open.".to_owned(),
                parent_msg_id: None,
                provider: LlmProviderKindDto::OpenAiCompatible,
                base_url: format!("http://{addr_conc}"),
                api_key: TEST_API_KEY.to_owned(),
                model_id: "dusk-v1".to_owned(),
                utc_offset_seconds: None,
                provider_profile_id: None,
                reasoning_override: None,
            },
            ev_tx_conc,
        )
        .await
    });

    // Wait until first delta arrives, then mutate Author's Note concurrently while stream is open.
    let _ = tokio::time::timeout(Duration::from_secs(2), ev_rx_conc.recv())
        .await
        .unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(2), ev_rx_conc.recv())
        .await
        .unwrap();
    update_author_note(
        chat_id.clone(),
        AuthorNoteDto {
            content: "Concurrent author note update preserved!".to_owned(),
            depth: 2,
            role: MessageRoleDto::System,
            enabled: true,
        },
    )
    .await
    .expect("concurrent update_author_note");
    let _ = release_tx.send(());

    conc_handle
        .await
        .unwrap()
        .expect("concurrent stream completes cleanly");
    server_conc.await.unwrap();

    let tree_after_conc = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after concurrent update");
    assert_eq!(
        tree_after_conc.meta.author_note.content,
        "Concurrent author note update preserved!"
    );

    // 11. Upstream HTTP 401 emits single AuthFailed error with redacted API key, and calling
    //     `stream_regenerate_swipe(target_msg_id: None)` retries cleanly from the trailing User turn.
    let listener5 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr5 = listener5.local_addr().unwrap();
    let server5 = tokio::spawn(async move {
        let (mut socket, _) = listener5.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let body = format!("{{\"error\":{{\"message\":\"Rejected key {TEST_API_KEY}\"}}}}");
        let resp = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let (ev_tx5, mut ev_rx5) = mpsc::unbounded_channel();
    let err5 = stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat_id.clone(),
            user_content: "Test auth error and retry".to_owned(),
            parent_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: format!("http://{addr5}"),
            api_key: TEST_API_KEY.to_owned(),
            model_id: "dusk-v1".to_owned(),
            utc_offset_seconds: None,
            provider_profile_id: None,
            reasoning_override: None,
        },
        ev_tx5,
    )
    .await
    .unwrap_err();
    server5.await.unwrap();
    assert_eq!(err5.code, DuskErrorCode::AuthFailed);
    assert!(!err5.detail.contains(TEST_API_KEY));

    let mut err_events5 = Vec::new();
    while let Ok(ev) = ev_rx5.try_recv() {
        if ev.kind == ChatStreamEventKindDto::Error {
            err_events5.push(ev);
        }
    }
    assert_eq!(err_events5.len(), 1);
    assert!(!err_events5[0]
        .error
        .as_ref()
        .unwrap()
        .detail
        .contains(TEST_API_KEY));

    // Retry from the trailing User turn via `stream_regenerate_swipe(target_msg_id: None)`.
    let listener_retry = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_retry = listener_retry.local_addr().unwrap();
    let server_retry = tokio::spawn(async move {
        let (mut socket, _) = listener_retry.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered after retry!\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let (ev_tx_retry, mut ev_rx_retry) = mpsc::unbounded_channel();
    stream_regenerate_swipe_to_channel(
        RegenerateRequestDto {
            chat_id: chat_id.clone(),
            target_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: format!("http://{addr_retry}"),
            api_key: TEST_API_KEY.to_owned(),
            model_id: "dusk-v1".to_owned(),
            utc_offset_seconds: None,
            provider_profile_id: None,
            reasoning_override: None,
        },
        ev_tx_retry,
    )
    .await
    .expect("retry from trailing user turn succeeds");
    server_retry.await.unwrap();

    let mut retried_id = None;
    while let Ok(ev) = ev_rx_retry.try_recv() {
        if ev.kind == ChatStreamEventKindDto::Done {
            retried_id = ev.assistant_msg_id;
        }
    }
    let tree_after_retry = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after retry");
    assert_eq!(tree_after_retry.active_leaf_msg_id, retried_id);

    // 11b. Soft-deleting an interior node must remap surviving child's `parent_id` in
    // `get_chat_tree` to the nearest active ancestor so the UI never sees dangling parent IDs.
    let active_path_before_del = tree_after_retry.active_path_ids.clone();
    assert!(
        active_path_before_del.len() >= 3,
        "need at least 3 active messages to test interior soft-delete remapping"
    );
    let grandparent_id = active_path_before_del[active_path_before_del.len() - 3].clone();
    let interior_id = active_path_before_del[active_path_before_del.len() - 2].clone();
    let leaf_id_kept = active_path_before_del[active_path_before_del.len() - 1].clone();

    delete_message_soft(chat_id.clone(), interior_id.clone())
        .await
        .expect("soft-delete interior message");
    let tree_after_interior_del = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after interior delete");
    assert!(
        !tree_after_interior_del
            .messages
            .iter()
            .any(|m| m.id == interior_id),
        "soft-deleted interior message must be absent from active tree"
    );
    let remapped_leaf = tree_after_interior_del
        .messages
        .iter()
        .find(|m| m.id == leaf_id_kept)
        .expect("surviving leaf message must remain active");
    assert_eq!(
        remapped_leaf.parent_id.as_deref(),
        Some(grandparent_id.as_str()),
        "surviving child parent_id must remap to nearest active ancestor"
    );
    for msg in &tree_after_interior_del.messages {
        if let Some(pid) = msg.parent_id.as_deref() {
            assert!(
                tree_after_interior_del.messages.iter().any(|m| m.id == pid),
                "every active message parent_id ({pid}) must reference an active message"
            );
        }
    }

    // Verify immutable disk `messages.jsonl` still preserves original `parent_id` (`interior_id`).
    let jsonl_path = vault_dir
        .join("chats")
        .join(&chat_id)
        .join("messages.jsonl");
    let jsonl_raw = fs::read_to_string(&jsonl_path).expect("read messages.jsonl");
    assert!(
        jsonl_raw.contains(&format!("\"parent_id\":\"{interior_id}\"")),
        "immutable messages.jsonl must preserve original parent_id across view remapping"
    );

    // 11c. Dedicated chat testing consecutive multi-level soft-delete, sibling preservation,
    // root deletion, reasoning-only cancel preview fallback, and post-stream persistence error.
    let remap_chat = create_chat(char_id.clone(), None, None)
        .await
        .expect("create remap chat");
    let remap_tree0 = get_chat_tree(remap_chat.id.clone())
        .await
        .expect("initial remap tree");
    let remap_root_id = remap_tree0
        .active_leaf_msg_id
        .clone()
        .expect("root greeting");

    // Send 2 sequential turns (creating root -> u1 -> a1 -> u2 -> a2) plus a sibling branch u2b under a1.
    let send_ok_turn = |target_chat: String,
                        parent: Option<String>,
                        text: String,
                        reply: &'static str| async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut socket).await;
            let resp = format!(
                concat!(
                    "HTTP/1.1 200 OK\r\n",
                    "Content-Type: text/event-stream\r\n",
                    "Connection: close\r\n\r\n",
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{}\"}}}}]}}\n\n",
                    "data: [DONE]\n\n"
                ),
                reply
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        stream_send_message_to_channel(
            SendMessageRequestDto {
                chat_id: target_chat,
                user_content: text,
                parent_msg_id: parent,
                provider: LlmProviderKindDto::OpenAiCompatible,
                base_url: format!("http://{addr}"),
                api_key: TEST_API_KEY.to_owned(),
                model_id: "dusk-v1".to_owned(),
                utc_offset_seconds: None,
                provider_profile_id: None,
                reasoning_override: None,
            },
            tx,
        )
        .await
        .expect("send turn succeeds");
        server.await.unwrap();
        let mut user_id = None;
        let mut assistant_id = None;
        while let Ok(ev) = rx.try_recv() {
            if ev.kind == ChatStreamEventKindDto::Done {
                user_id = ev.user_msg_id;
                assistant_id = ev.assistant_msg_id;
            }
        }
        (
            user_id.expect("user id"),
            assistant_id.expect("assistant id"),
        )
    };

    let (rm_u1, rm_a1) = send_ok_turn(
        remap_chat.id.clone(),
        Some(remap_root_id.clone()),
        "Turn 1".to_owned(),
        "Reply 1",
    )
    .await;
    let (rm_u2a, _rm_a2a) = send_ok_turn(
        remap_chat.id.clone(),
        Some(rm_a1.clone()),
        "Branch A".to_owned(),
        "Reply A",
    )
    .await;
    let (rm_u2b, _rm_a2b) = send_ok_turn(
        remap_chat.id.clone(),
        Some(rm_a1.clone()),
        "Branch B".to_owned(),
        "Reply B",
    )
    .await;

    // Delete TWO consecutive ancestors (`rm_u1` and `rm_a1`): both sibling branches must remap to `remap_root_id`.
    delete_message_soft(remap_chat.id.clone(), rm_u1)
        .await
        .expect("delete u1");
    delete_message_soft(remap_chat.id.clone(), rm_a1)
        .await
        .expect("delete a1");
    let tree_multi_del = get_chat_tree(remap_chat.id.clone())
        .await
        .expect("tree after multi-level delete");
    let node_2a = tree_multi_del
        .messages
        .iter()
        .find(|m| m.id == rm_u2a)
        .expect("branch A present");
    let node_2b = tree_multi_del
        .messages
        .iter()
        .find(|m| m.id == rm_u2b)
        .expect("branch B present");
    assert_eq!(node_2a.parent_id.as_deref(), Some(remap_root_id.as_str()));
    assert_eq!(node_2b.parent_id.as_deref(), Some(remap_root_id.as_str()));

    // Delete the root greeting itself: both sibling branches must remap to `None`.
    delete_message_soft(remap_chat.id.clone(), remap_root_id)
        .await
        .expect("delete root");
    let tree_root_del = get_chat_tree(remap_chat.id.clone())
        .await
        .expect("tree after root delete");
    assert_eq!(
        tree_root_del
            .messages
            .iter()
            .find(|m| m.id == rm_u2a)
            .expect("u2a")
            .parent_id,
        None
    );
    assert_eq!(
        tree_root_del
            .messages
            .iter()
            .find(|m| m.id == rm_u2b)
            .expect("u2b")
            .parent_id,
        None
    );

    // Reasoning-only cancellation must persist reasoning preview in both `get_chat_tree` & `list_chats`.
    let reasoning_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let reasoning_addr = reasoning_listener.local_addr().unwrap();
    let (hold_tx, hold_rx) = oneshot::channel::<()>();
    let reasoning_server = tokio::spawn(async move {
        let (mut socket, _) = reasoning_listener.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let head = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Deep lantern thought\"}}]}\n\n"
        );
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.flush().await;
        let _ = hold_rx.await;
    });
    let (ev_tx_r, mut ev_rx_r) = mpsc::unbounded_channel();
    let r_chat_id = remap_chat.id.clone();
    let r_handle = tokio::spawn(async move {
        stream_send_message_to_channel(
            SendMessageRequestDto {
                chat_id: r_chat_id,
                user_content: "Think silently".to_owned(),
                parent_msg_id: None,
                provider: LlmProviderKindDto::OpenAiCompatible,
                base_url: format!("http://{reasoning_addr}"),
                api_key: TEST_API_KEY.to_owned(),
                model_id: "dusk-v1".to_owned(),
                utc_offset_seconds: None,
                provider_profile_id: None,
                reasoning_override: None,
            },
            ev_tx_r,
        )
        .await
    });
    let mut r_job_id = String::new();
    while let Some(ev) = ev_rx_r.recv().await {
        if ev.kind == ChatStreamEventKindDto::Started {
            r_job_id = ev.job_id.clone();
        }
        if ev.kind == ChatStreamEventKindDto::ReasoningDelta {
            assert!(cancel_job(r_job_id.clone())
                .await
                .expect("cancel reasoning"));
            break;
        }
    }
    let _ = hold_tx.send(());
    let r_err = r_handle.await.unwrap().unwrap_err();
    assert_eq!(r_err.code, DuskErrorCode::Cancelled);
    reasoning_server.await.unwrap();

    let tree_reasoning = get_chat_tree(remap_chat.id.clone())
        .await
        .expect("tree after reasoning-only cancel");
    assert_eq!(
        tree_reasoning.meta.last_message_preview,
        "Deep lantern thought"
    );
    let listed_chats = list_chats(Some(char_id.clone())).await.expect("list chats");
    let remap_summary = listed_chats
        .iter()
        .find(|c| c.id == remap_chat.id)
        .expect("remap chat summary");
    assert_eq!(remap_summary.last_message_preview, "Deep lantern thought");

    // Post-stream persistence failure (chat soft-deleted mid-stream) must emit Error with real
    // `job_id` and `assistant_msg_id` and never emit `Done`.
    let persist_fail_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let persist_fail_addr = persist_fail_listener.local_addr().unwrap();
    let (gate_tx, gate_rx) = oneshot::channel::<()>();
    let persist_fail_server = tokio::spawn(async move {
        let (mut socket, _) = persist_fail_listener.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let head = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Mid-flight\"}}]}\n\n"
        );
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.flush().await;
        let _ = gate_rx.await;
        let _ = socket.write_all(b"data: [DONE]\n\n").await;
        let _ = socket.flush().await;
    });
    let (ev_tx_pf, mut ev_rx_pf) = mpsc::unbounded_channel();
    let pf_chat_id = remap_chat.id.clone();
    let pf_handle = tokio::spawn(async move {
        stream_send_message_to_channel(
            SendMessageRequestDto {
                chat_id: pf_chat_id,
                user_content: "Will be deleted mid-stream".to_owned(),
                parent_msg_id: None,
                provider: LlmProviderKindDto::OpenAiCompatible,
                base_url: format!("http://{persist_fail_addr}"),
                api_key: TEST_API_KEY.to_owned(),
                model_id: "dusk-v1".to_owned(),
                utc_offset_seconds: None,
                provider_profile_id: None,
                reasoning_override: None,
            },
            ev_tx_pf,
        )
        .await
    });
    let mut pf_started_job = String::new();
    let mut pf_started_asst = None;
    let mut pf_events = Vec::new();
    while let Some(ev) = ev_rx_pf.recv().await {
        if ev.kind == ChatStreamEventKindDto::Started {
            pf_started_job = ev.job_id.clone();
            pf_started_asst = ev.assistant_msg_id.clone();
        }
        let saw_delta = ev.kind == ChatStreamEventKindDto::ContentDelta;
        pf_events.push(ev);
        if saw_delta {
            delete_chat(remap_chat.id.clone())
                .await
                .expect("delete chat mid-stream");
            let _ = gate_tx.send(());
            break;
        }
    }
    let pf_err = pf_handle.await.unwrap().unwrap_err();
    assert_eq!(pf_err.code, DuskErrorCode::NotFound);
    persist_fail_server.await.unwrap();
    while let Ok(ev) = ev_rx_pf.try_recv() {
        pf_events.push(ev);
    }
    assert!(
        !pf_events
            .iter()
            .any(|ev| ev.kind == ChatStreamEventKindDto::Done),
        "persistence failure must never emit Done"
    );
    let pf_err_events: Vec<&ChatStreamEventDto> = pf_events
        .iter()
        .filter(|ev| ev.kind == ChatStreamEventKindDto::Error)
        .collect();
    assert_eq!(pf_err_events.len(), 1);
    assert_eq!(pf_err_events[0].job_id, pf_started_job);
    assert_eq!(pf_err_events[0].assistant_msg_id, pf_started_asst);

    // 12. Validation & WorldInfo entry extension preservation & soft-delete CRUD checks.
    let mut wi_preserve = get_world_info(wi_id.clone()).await.expect("get wi");
    wi_preserve.entries[0].extensions_json = r#"{"custom_wi_flag":42}"#.to_owned();
    let wi_saved = upsert_world_info(wi_preserve).await.expect("save wi ext");
    assert!(wi_saved.entries[0]
        .extensions_json
        .contains("custom_wi_flag"));

    let mut wi_empty_ext_form = wi_saved;
    wi_empty_ext_form.entries[0].extensions_json = String::new();
    let wi_reloaded = upsert_world_info(wi_empty_ext_form)
        .await
        .expect("preserve entry ext on empty form");
    assert!(
        wi_reloaded.entries[0]
            .extensions_json
            .contains("custom_wi_flag"),
        "empty entry extensions_json must preserve existing community extensions"
    );

    // Reject invalid asset blob path traversal & non-finite sampling parameter.
    let mut bad_char = get_character(char_id.clone()).await.expect("get char");
    bad_char.assets.push(CharacterAssetDto {
        asset_type: "icon".to_owned(),
        name: "evil".to_owned(),
        blob_path: "../secret.png".to_owned(),
        ext: "png".to_owned(),
    });
    assert_eq!(
        upsert_character(bad_char).await.unwrap_err().code,
        DuskErrorCode::InvalidInput
    );

    let mut bad_preset = preset.clone();
    bad_preset.sampling.temperature = Some(f64::NAN);
    assert_eq!(
        upsert_preset(bad_preset).await.unwrap_err().code,
        DuskErrorCode::InvalidInput
    );

    // Verify soft-delete APIs for persona, world info, preset, and a temporary chat.
    let temp_chat = create_chat(char_id.clone(), None, None)
        .await
        .expect("create temp chat");
    delete_chat(temp_chat.id.clone())
        .await
        .expect("delete_chat");
    assert_eq!(
        get_chat_tree(temp_chat.id).await.unwrap_err().code,
        DuskErrorCode::NotFound
    );
    delete_persona(p1.id.clone()).await.expect("delete_persona");
    assert_eq!(list_personas().await.expect("list_personas").len(), 1);
    delete_world_info(wi_id.clone())
        .await
        .expect("delete_world_info");
    assert_eq!(list_world_infos().await.expect("list_world_infos").len(), 0);
    delete_preset(preset.id.clone())
        .await
        .expect("delete_preset");
    assert_eq!(list_presets().await.expect("list_presets").len(), 0);

    // 13. Security invariant: API key must NEVER appear anywhere on disk in `vault/` or `local/`.
    assert!(
        !dir_contains_secret(&vault_dir, TEST_API_KEY),
        "API key must never be persisted in vault/"
    );
    assert!(
        !dir_contains_secret(&local_dir, TEST_API_KEY),
        "API key must never be persisted in local/"
    );

    // 14. Rebuild local index and verify chats & entities survive losslessly.
    let rebuild_stats = rebuild_local_index().await.expect("rebuild_local_index");
    assert_eq!(rebuild_stats.characters, 2); // 1 active + 1 soft-deleted tombstone
    assert_eq!(rebuild_stats.personas, 2);
    assert_eq!(rebuild_stats.world_infos, 1);
    assert_eq!(rebuild_stats.presets, 1);
    assert_eq!(rebuild_stats.chats, 3); // 1 active + 2 soft-deleted tombstones
    assert!(rebuild_stats.messages_indexed >= 4);

    let chats = list_chats(Some(char_id.clone())).await.expect("list_chats");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].id, chat_id);

    // 15. Verify v0.1.1 put_blob_bytes & sanitized audit log (disabled by default, zero conversation/secret leakage).
    assert!(
        !get_audit_log_policy()
            .await
            .expect("default audit policy")
            .enabled,
        "audit log must default to disabled"
    );
    update_audit_log_policy(AuditLogPolicyDto {
        enabled: true,
        retention_days: Some(30),
        max_entries: Some(50),
    })
    .await
    .expect("enable audit log");

    let uploaded_blob = put_blob_bytes(build_sample_png_bytes(), "png".to_owned())
        .await
        .expect("put_blob_bytes");
    assert!(uploaded_blob.starts_with("blobs/"));
    assert_eq!(
        put_blob_bytes(vec![1, 2, 3], "exe".to_owned())
            .await
            .unwrap_err()
            .code,
        DuskErrorCode::FormatUnsupported
    );

    // Update author note and edit a message with sensitive-looking secret text; audit log must NOT record any body text.
    const SECRET_MESSAGE_TEXT: &str = "PRIVATE_USER_DIARY_CONTENT_NEVER_LOG_THIS";
    const SECRET_NOTE_TEXT: &str = "PRIVATE_AUTHOR_NOTE_NEVER_LOG_THIS";
    update_author_note(
        chat_id.clone(),
        AuthorNoteDto {
            content: SECRET_NOTE_TEXT.to_owned(),
            depth: 2,
            role: MessageRoleDto::System,
            enabled: true,
        },
    )
    .await
    .expect("update author note under audit log");
    edit_message_content(
        chat_id.clone(),
        greeting_id.clone(),
        0,
        SECRET_MESSAGE_TEXT.to_owned(),
    )
    .await
    .expect("edit message under audit log");

    append_client_audit_log(ClientAuditLogInputDto {
        category: "provider".to_owned(),
        action: "update".to_owned(),
        target_id: Some("prof-1".to_owned()),
        summary: format!("保存模型端点，禁止泄露 {TEST_API_KEY}"),
        changed_fields: vec!["base_url".to_owned()],
        outcome: "success".to_owned(),
        error_code: None,
    })
    .await
    .expect("append client audit log");

    let audit_page = list_audit_logs(None, 50, 0).await.expect("list audit logs");
    assert!(audit_page.total_count >= 4);

    let exported_logs = export_audit_logs_jsonl().await.expect("export audit logs");
    assert!(!exported_logs.contains(SECRET_MESSAGE_TEXT));
    assert!(!exported_logs.contains(SECRET_NOTE_TEXT));
    assert!(!exported_logs.contains(TEST_API_KEY));
    assert!(exported_logs.contains("[REDACTED]"));

    let cleared = clear_audit_logs().await.expect("clear audit logs");
    assert!(cleared >= 4);
    assert_eq!(
        list_audit_logs(None, 50, 0)
            .await
            .expect("empty after clear")
            .total_count,
        0
    );

    // ========================================================================
    // 9. v0.3 FFI extensions: Regex sandbox & batch display, CharX export,
    //    External preset JSON IO, Group Chat CRUD, Prompt Inspector,
    //    Conflict Center, Sync device listing, and sanitized audit logs.
    // ========================================================================
    let v03_script = RegexScriptDto {
        id: "rx-display-1".to_owned(),
        script_name: "Mask secret tag".to_owned(),
        find_regex: "/<secret>([\\s\\S]*?)<\\/secret>/gi".to_owned(),
        replace_string: "[REDACTED:$1]".to_owned(),
        placement: vec![RegexPlacementDto::AiOutput],
        disabled: false,
        display_only: true,
        prompt_only: false,
        min_depth: None,
        max_depth: None,
        extensions_json: "{}".to_owned(),
    };
    let rx_ok = test_regex_script(
        v03_script.clone(),
        "Hi <secret>key</secret>!".to_owned(),
        RegexPlacementDto::AiOutput,
        0,
    )
    .await
    .expect("test_regex_script ok");
    assert!(rx_ok.matched);
    assert_eq!(rx_ok.output_text, "Hi [REDACTED:key]!");
    assert!(rx_ok.diagnostics.is_empty());

    let rx_bad = test_regex_script(
        RegexScriptDto {
            find_regex: "/abc/xyz".to_owned(),
            ..v03_script.clone()
        },
        "abc".to_owned(),
        RegexPlacementDto::AiOutput,
        0,
    )
    .await
    .expect("test_regex_script unsupported returns diagnostic");
    assert!(!rx_bad.matched);
    assert_eq!(rx_bad.diagnostics[0].code, "RegexUnsupported");

    // External preset JSON import (scrubbing secret keys) + export round-trip.
    let imported_preset = import_external_preset_json(
        json!({
            "name": "Community RP v0.3",
            "openai_max_context": 8192,
            "openai_max_tokens": 1024,
            "temperature": 0.9,
            "api_key": "sk-must-be-scrubbed-12345",
            "custom_vendor_flag": true
        })
        .to_string(),
        None,
    )
    .await
    .expect("import_external_preset_json");
    assert!(imported_preset
        .scrubbed_secret_keys
        .iter()
        .any(|k| k == "api_key"));
    let exported_preset_json = export_external_preset_json(imported_preset.preset.id.clone())
        .await
        .expect("export_external_preset_json");
    assert!(!exported_preset_json.contains("sk-must-be-scrubbed-12345"));
    assert!(exported_preset_json.contains("custom_vendor_flag"));

    // Attach regex_scripts to preset & character, verify display-only batch projection.
    let mut preset_with_rx = imported_preset.preset.clone();
    preset_with_rx.regex_scripts = vec![v03_script.clone()];
    let preset_with_rx = upsert_preset(preset_with_rx)
        .await
        .expect("upsert preset with regex_scripts");
    assert_eq!(preset_with_rx.regex_scripts.len(), 1);

    let batch = apply_display_regex_batch(DisplayRegexBatchRequestDto {
        preset_id: Some(preset_with_rx.id.clone()),
        character_id: None,
        items: vec![DisplayRegexItemDto {
            id: "m1".to_owned(),
            text: "Reply <secret>moon</secret>".to_owned(),
            placement: RegexPlacementDto::AiOutput,
            depth: 0,
        }],
    })
    .await
    .expect("apply_display_regex_batch");
    assert_eq!(batch.items[0].text, "Reply [REDACTED:moon]");

    // Export character as `.charx` (also verifying character-level regex_scripts round-trip) and re-import.
    let rx_prompt = test_regex_script(
        RegexScriptDto {
            display_only: false,
            prompt_only: true,
            ..v03_script.clone()
        },
        "Send <secret>tok</secret>".to_owned(),
        RegexPlacementDto::AiOutput,
        0,
    )
    .await
    .expect("test_regex_script prompt_only");
    assert!(rx_prompt.matched);
    assert_eq!(rx_prompt.output_text, "Send [REDACTED:tok]");

    let mut member_a = get_character(char_id.clone()).await.expect("get member_a");
    member_a.regex_scripts = vec![v03_script.clone()];
    let member_a = upsert_character(member_a).await.expect("save member_a");
    assert_eq!(
        get_character(member_a.id.clone())
            .await
            .expect("reload member_a")
            .regex_scripts
            .len(),
        1
    );
    let charx_export = export_character_charx(member_a.id.clone())
        .await
        .expect("export_character_charx");
    assert!(!charx_export.charx_bytes.is_empty());
    let reimported = import_character_bytes("roundtrip.charx".to_owned(), charx_export.charx_bytes)
        .await
        .expect("reimport charx");
    assert_eq!(reimported.character.name, member_a.name);

    // Group chat CRUD + prompt inspector (single & group).
    let member_b_id = reimported.character.id.clone();
    let group_meta = create_group_chat(CreateGroupChatRequestDto {
        title: "Council Chamber".to_owned(),
        member_character_ids: vec![member_a.id.clone(), member_b_id.clone()],
        persona_id: None,
        preset_id: Some(preset_with_rx.id.clone()),
        extra_world_info_ids: Vec::new(),
        activation_strategy: GroupActivationStrategyDto::List,
        allow_self_response: false,
        generation_mode: GroupGenerationModeDto::Join,
    })
    .await
    .expect("create_group_chat");
    assert_eq!(group_meta.members.len(), 2);
    assert_eq!(list_group_chats().await.expect("list_group_chats").len(), 1);

    let g_user = append_group_user_message(
        group_meta.id.clone(),
        "Private group message body".to_owned(),
        None,
    )
    .await
    .expect("append_group_user_message");
    assert_eq!(g_user.role, MessageRoleDto::User);

    let g_tree = get_group_chat(group_meta.id.clone())
        .await
        .expect("get_group_chat");
    assert_eq!(g_tree.messages.len(), 1);

    let preview = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: group_meta.id.clone(),
        is_group: true,
        pending_user_input: Some("Inspecting now".to_owned()),
        speaker_character_id: Some(member_a.id.clone()),
        utc_offset_seconds: Some(0),
        reasoning_override: None,
    })
    .await
    .expect("preview_chat_prompt (group)");
    assert_eq!(
        preview.resolved_speaker_id.as_deref(),
        Some(member_a.id.as_str())
    );
    assert!(preview.token_breakdown.total_prompt > 0);
    assert!(preview
        .diagnostics
        .iter()
        .any(|d| d.code == "FormatUnsupported" && d.source_id == "group_generation_mode"));

    // Single-chat prompt preview must be strictly side-effect-free on local/view_state.json.
    let local_dir_ref = temp.path().join("local");
    let view_state_before = fs::read_to_string(local_dir_ref.join("view_state.json")).ok();
    let single_preview = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: chat_id.clone(),
        is_group: false,
        pending_user_input: Some("Side-effect check".to_owned()),
        speaker_character_id: None,
        utc_offset_seconds: Some(0),
        reasoning_override: None,
    })
    .await
    .expect("preview_chat_prompt (single)");
    assert!(single_preview.token_breakdown.total_prompt > 0);
    assert_eq!(
        fs::read_to_string(local_dir_ref.join("view_state.json")).ok(),
        view_state_before
    );

    // update_group_chat_meta rejects duplicate/empty member lists.
    let dup_group_err = update_group_chat_meta(UpdateGroupChatMetaRequestDto {
        group_id: group_meta.id.clone(),
        title: "Invalid Dup".to_owned(),
        persona_id: None,
        preset_id: None,
        extra_world_info_ids: Vec::new(),
        members: vec![group_meta.members[0].clone(), group_meta.members[0].clone()],
        activation_strategy: GroupActivationStrategyDto::Manual,
        allow_self_response: false,
        generation_mode: GroupGenerationModeDto::Swap,
        author_note: AuthorNoteDto {
            content: String::new(),
            depth: 4,
            role: MessageRoleDto::System,
            enabled: false,
        },
    })
    .await
    .expect_err("duplicate member must fail");
    assert_eq!(dup_group_err.code, DuskErrorCode::InvalidInput);

    let mut upd_members = group_meta.members.clone();
    upd_members[1].muted = true;
    let upd_meta = update_group_chat_meta(UpdateGroupChatMetaRequestDto {
        group_id: group_meta.id.clone(),
        title: "Council Updated".to_owned(),
        persona_id: None,
        preset_id: Some(preset_with_rx.id.clone()),
        extra_world_info_ids: Vec::new(),
        members: upd_members,
        activation_strategy: GroupActivationStrategyDto::Manual,
        allow_self_response: true,
        generation_mode: GroupGenerationModeDto::Swap,
        author_note: AuthorNoteDto {
            content: String::new(),
            depth: 4,
            role: MessageRoleDto::System,
            enabled: false,
        },
    })
    .await
    .expect("update_group_chat_meta");
    assert_eq!(upd_meta.title, "Council Updated");

    // Conflict Center: synthesize a character conflict archive, inspect, reject traversal, resolve.
    let conflict_fname = format!(
        "character_{}.conflict.devb.20261229T000000000Z.json",
        member_a.id
    );
    let current_path = vault_dir
        .join("characters")
        .join(format!("{}.json", member_a.id));
    let mut incoming_val: Value =
        serde_json::from_slice(&fs::read(&current_path).expect("read current char"))
            .expect("parse char json");
    incoming_val["data"]["name"] = json!("Lyra Conflict Copy");
    fs::write(
        vault_dir.join("conflicts").join(&conflict_fname),
        serde_json::to_vec(&incoming_val).expect("serialize incoming"),
    )
    .expect("write conflict file");
    rebuild_local_index().await.expect("rebuild for conflict");

    let conflicts = list_conflicts().await.expect("list_conflicts");
    assert_eq!(conflicts.len(), 1);
    let bad_detail = get_conflict_detail("../evil.json".to_owned())
        .await
        .expect_err("path traversal must fail");
    assert_eq!(bad_detail.code, DuskErrorCode::InvalidInput);
    let detail = get_conflict_detail(conflict_fname.clone())
        .await
        .expect("get_conflict_detail");
    assert_eq!(detail.incoming_name.as_deref(), Some("Lyra Conflict Copy"));
    resolve_conflict(conflict_fname, ConflictResolutionDto::DuplicateAsNew)
        .await
        .expect("resolve_conflict duplicate");
    assert!(list_conflicts().await.expect("conflicts empty").is_empty());

    // KeepCurrent & chatmsg refusal (must keep conflict archive intact).
    let keep_fname = format!(
        "character_{}.conflict.devc.20261229T000000001Z.json",
        member_a.id
    );
    fs::write(
        vault_dir.join("conflicts").join(&keep_fname),
        serde_json::to_vec(&incoming_val).expect("serialize keep"),
    )
    .expect("write keep conflict");
    let chatmsg_fname = format!("chatmsg_{}.conflict.devc.20261229T000000002Z.json", chat_id);
    fs::write(vault_dir.join("conflicts").join(&chatmsg_fname), b"{}")
        .expect("write chatmsg conflict");
    rebuild_local_index()
        .await
        .expect("rebuild extra conflicts");
    resolve_conflict(keep_fname, ConflictResolutionDto::KeepCurrent)
        .await
        .expect("resolve keep current");
    let refused = resolve_conflict(chatmsg_fname.clone(), ConflictResolutionDto::AcceptIncoming)
        .await
        .expect_err("chatmsg AcceptIncoming must be refused");
    assert_eq!(refused.code, DuskErrorCode::FormatUnsupported);
    assert!(vault_dir.join("conflicts").join(&chatmsg_fname).is_file());
    resolve_conflict(chatmsg_fname, ConflictResolutionDto::KeepCurrent)
        .await
        .expect("cleanup chatmsg conflict");

    // DuplicateAsNew on persona clears is_default.
    let persona_id = p2.id.clone();
    let persona_path = vault_dir
        .join("personas")
        .join(format!("{persona_id}.json"));
    let mut inc_persona: Value =
        serde_json::from_slice(&fs::read(&persona_path).expect("read persona"))
            .expect("parse persona");
    inc_persona["data"]["name"] = json!("Default Conflict Copy");
    inc_persona["data"]["is_default"] = json!(true);
    let p_dup_fname = format!("persona_{persona_id}.conflict.devd.20261229T000000003Z.json");
    fs::write(
        vault_dir.join("conflicts").join(&p_dup_fname),
        serde_json::to_vec(&inc_persona).expect("serialize persona conflict"),
    )
    .expect("write persona conflict");
    rebuild_local_index()
        .await
        .expect("rebuild persona conflict");
    resolve_conflict(p_dup_fname, ConflictResolutionDto::DuplicateAsNew)
        .await
        .expect("duplicate persona conflict");
    let dup_persona = list_personas()
        .await
        .expect("list personas")
        .into_iter()
        .find(|p| p.name == "Default Conflict Copy (冲突副本)")
        .expect("duplicated persona present");
    assert!(!dup_persona.is_default);

    // Local sync devices list works cleanly without remote endpoint.
    let _devices = list_sync_devices(None, None)
        .await
        .expect("list_sync_devices local");

    delete_group_chat(group_meta.id.clone())
        .await
        .expect("delete_group_chat");
    assert!(list_group_chats()
        .await
        .expect("groups empty after delete")
        .is_empty());

    // Audit log captured v0.3 actions without leaking scrubbed secret or group message body.
    let v03_logs = export_audit_logs_jsonl().await.expect("export v03 logs");
    assert!(v03_logs.contains("import_external"));
    assert!(v03_logs.contains("export_charx"));
    assert!(v03_logs.contains("group_chat"));
    assert!(v03_logs.contains("resolve_conflict"));
    assert!(!v03_logs.contains("sk-must-be-scrubbed-12345"));
    assert!(!v03_logs.contains("Private group message body"));
}
