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
    cancel_job, create_chat, delete_character, delete_message_soft, edit_message_content,
    export_character_png, get_blob_bytes, get_character, get_chat_tree, get_core_status,
    get_world_info, import_character_bytes, init_core, list_characters, list_chats, list_personas,
    list_presets, list_world_infos, rebuild_local_index, set_active_branch, set_active_swipe,
    update_author_note, upsert_character, upsert_persona, upsert_preset, upsert_world_info,
    AuthorNoteDto, ChatStreamEventDto, ChatStreamEventKindDto, CoreInitConfig, LlmProviderKindDto,
    MessageRoleDto, PersonaDto, PersonaInjectionPositionDto, PresetDto, PromptBlockKindDto,
    PromptOrderItemDto, RegenerateRequestDto, SamplingParamsDto, SelectiveLogicDto,
    SendMessageRequestDto, WorldInfoDto, WorldInfoEntryDto, WorldInfoPositionDto,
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

    set_active_branch(chat_id.clone(), assistant_msg_id.clone())
        .await
        .expect("switch to branch A");
    let tree_a = get_chat_tree(chat_id.clone()).await.expect("tree A");
    assert_eq!(
        tree_a.active_leaf_msg_id.as_deref(),
        Some(assistant_msg_id.as_str())
    );

    set_active_branch(chat_id.clone(), branch_b_leaf.clone())
        .await
        .expect("switch to branch B");
    delete_message_soft(chat_id.clone(), branch_b_leaf.clone())
        .await
        .expect("soft-delete branch B leaf");
    let tree_after_del = get_chat_tree(chat_id.clone())
        .await
        .expect("tree after delete");
    assert!(
        !tree_after_del
            .messages
            .iter()
            .any(|m| m.id == branch_b_leaf),
        "soft-deleted leaf must be hidden from active tree"
    );
    assert!(
        tree_after_del.active_leaf_msg_id.is_some(),
        "active_leaf_msg_id must re-anchor to parent after deleting active leaf"
    );

    // 9. Mid-stream cooperative cancellation via `cancel_job(job_id)` + single Error event.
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

    // 10. Upstream HTTP 401 emits single AuthFailed error with redacted API key.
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
            user_content: "Test auth error".to_owned(),
            parent_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: format!("http://{addr5}"),
            api_key: TEST_API_KEY.to_owned(),
            model_id: "dusk-v1".to_owned(),
            utc_offset_seconds: None,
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

    // 11. Security invariant: API key must NEVER appear anywhere on disk in `vault/` or `local/`.
    assert!(
        !dir_contains_secret(&vault_dir, TEST_API_KEY),
        "API key must never be persisted in vault/"
    );
    assert!(
        !dir_contains_secret(&local_dir, TEST_API_KEY),
        "API key must never be persisted in local/"
    );

    // 12. Rebuild local index and verify chats & entities survive losslessly.
    let rebuild_stats = rebuild_local_index().await.expect("rebuild_local_index");
    assert_eq!(rebuild_stats.characters, 2); // 1 active + 1 soft-deleted tombstone
    assert_eq!(rebuild_stats.personas, 2);
    assert_eq!(rebuild_stats.world_infos, 1);
    assert_eq!(rebuild_stats.presets, 1);
    assert_eq!(rebuild_stats.chats, 1);
    assert!(rebuild_stats.messages_indexed >= 4);

    let chats = list_chats(Some(char_id)).await.expect("list_chats");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].id, chat_id);
}
