//! Integration & unit tests for PR-1 Chat Quick Actions:
//! - Hide / unhide message from LLM context & World Info scanning (single & group chat)
//! - Continue assistant message (appends merged swipe while preserving original swipe)
//! - Impersonate user reply (streams draft without persisting any message node)

use std::collections::BTreeMap;

use dusk_core::api::chat::{
    stream_continue_message_to_channel, stream_impersonate_to_channel,
    stream_send_message_to_channel,
};
use dusk_core::api::{
    append_group_user_message, create_chat, create_group_chat, get_chat_tree, get_group_chat,
    init_core, preview_chat_prompt, set_message_hidden, stream_group_chat_turn, upsert_character,
    upsert_persona, upsert_world_info, CharacterDetailDto, ChatStreamEventDto,
    ChatStreamEventKindDto, ContinueMessageRequestDto, CoreInitConfig, CreateGroupChatRequestDto,
    GroupActivationStrategyDto, GroupGenerationModeDto, ImpersonateRequestDto, LlmProviderKindDto,
    MessageRoleDto, PersonaDto, PersonaInjectionPositionDto, PromptPreviewRequestDto,
    ReasoningEffortDto, ReasoningModeDto, ReasoningOverrideDto, SelectiveLogicDto,
    SendMessageRequestDto, WorldInfoDto, WorldInfoEntryDto, WorldInfoPositionDto,
};
use dusk_core::domain::chat::{ChatMessage, GroupActivationStrategy, GroupMember, MessageSwipe};
use dusk_core::domain::{DuskErrorCode, MessageRole, Timestamp};
use dusk_core::engine::{
    apply_continue_prompt, apply_impersonate_prompt, merge_continued_text, schedule_next_speaker,
    AssembledMessage, GroupScheduleInput, GroupScheduleOutcome, GroupScheduleReason,
    PromptHistoryMessage, PromptRole,
};
use serde_json::{json, Map, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

fn make_test_msg(
    id: &str,
    role: MessageRole,
    speaker_id: Option<&str>,
    speaker_name: &str,
    content: &str,
) -> ChatMessage {
    let mut msg = ChatMessage {
        schema_version: 1,
        id: id.to_owned(),
        parent_id: None,
        rev: 1,
        hlc: format!("1766106544123-0001-{id}"),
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
            swipe_id: format!("sw-{id}"),
            content: content.to_owned(),
            reasoning: None,
            model: None,
            token_count: None,
            created_at: Timestamp::UNIX_EPOCH,
            conflict_origin: None,
        }],
        extra: Map::new(),
    };
    msg.refresh_content_hash().expect("hash msg");
    msg
}

#[test]
fn hidden_flag_round_trips_content_hash_and_filters_prompt_and_group_scheduler() {
    let mut msg = make_test_msg("m1", MessageRole::User, None, "User", "找一下艾琳");
    let orig_hash = msg.content_hash.clone();
    assert!(!msg.is_hidden());

    msg.set_hidden(true);
    assert!(msg.is_hidden());
    let hidden_hash = msg.refresh_content_hash().expect("hidden hash");
    assert_ne!(hidden_hash, orig_hash);

    // Filtered out of PromptHistoryMessage
    let visible = make_test_msg("m2", MessageRole::Assistant, Some("bob"), "Bob", "我在吧台");
    let history = PromptHistoryMessage::from_chat_messages(&[msg.clone(), visible.clone()]);
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, "m2");

    // Filtered out of group natural mention scheduling (hidden user mention of 艾琳 must be ignored)
    let members = vec![
        GroupMember {
            character_id: "bob".to_owned(),
            enabled: true,
            muted: false,
            talkativeness: 0.5,
            order: 0,
        },
        GroupMember {
            character_id: "irin".to_owned(),
            enabled: true,
            muted: false,
            talkativeness: 0.5,
            order: 1,
        },
    ];
    let names = BTreeMap::from([
        ("bob".to_owned(), ("Bob".to_owned(), None)),
        ("irin".to_owned(), ("艾琳".to_owned(), None)),
    ]);
    let outcome = schedule_next_speaker(&GroupScheduleInput {
        members: &members,
        character_names: &names,
        strategy: GroupActivationStrategy::Natural,
        allow_self_response: false,
        recent_messages: &[visible, msg.clone()],
        manual_character_id: None,
        rng_seed: Some(7),
    });
    assert_eq!(
        outcome,
        GroupScheduleOutcome::Selected {
            character_id: "irin".to_owned(),
            reason: GroupScheduleReason::TalkativenessWeighted,
        }
    );

    // Unhiding removes extra["hidden"] and restores exact canonical content_hash
    msg.set_hidden(false);
    assert!(!msg.is_hidden());
    let restored_hash = msg.refresh_content_hash().expect("restored hash");
    assert_eq!(restored_hash, orig_hash);
}

#[test]
fn continue_and_impersonate_prompt_helpers_and_merge_spacing() {
    let mut msgs = vec![
        AssembledMessage {
            role: PromptRole::User,
            content: "Hello".to_owned(),
            source_tag: "chat_history".to_owned(),
        },
        AssembledMessage {
            role: PromptRole::Assistant,
            content: "She looked up and said".to_owned(),
            source_tag: "chat_history".to_owned(),
        },
        AssembledMessage {
            role: PromptRole::System,
            content: "Stay concise.".to_owned(),
            source_tag: "post_history".to_owned(),
        },
    ];
    apply_continue_prompt(&mut msgs, "Lyra");
    assert_eq!(msgs.len(), 4);
    assert_eq!(msgs[1].source_tag, "post_history");
    assert_eq!(msgs[2].role, PromptRole::System);
    assert_eq!(msgs[2].source_tag, "continue_instruction");
    assert_eq!(msgs[3].role, PromptRole::Assistant);

    apply_impersonate_prompt(&mut msgs, "Chen", "A traveler", Some("问问酒馆老板"));
    let last = msgs.last().expect("impersonate msg");
    assert_eq!(last.role, PromptRole::User);
    assert_eq!(last.source_tag, "impersonate_instruction");
    assert!(last.content.contains("Chen"));
    assert!(last.content.contains("问问酒馆老板"));

    // Mid-word English continuation must not insert synthetic space
    assert_eq!(merge_continued_text("Hello wor", "ld!"), "Hello world!");
    assert_eq!(merge_continued_text("Hello ", "world"), "Hello world");
    assert_eq!(
        merge_continued_text("她抬起头，", "微笑着说。"),
        "她抬起头，微笑着说。"
    );
    assert_eq!(merge_continued_text("abc", ""), "abc");
    assert_eq!(merge_continued_text("", "xyz"), "xyz");
}

async fn spawn_mock_openai_sse_server(
    reply_chunks: Vec<String>,
) -> (String, oneshot::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock sse server");
    let addr = listener.local_addr().expect("local addr");
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;

        loop {
            let n = socket.read(&mut chunk).await.expect("read req");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if header_end.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if buf.len() >= end + content_len {
                    break;
                }
            }
        }

        let body_bytes = header_end.map(|end| &buf[end..]).unwrap_or(&[]);
        let parsed: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);
        let _ = tx.send(parsed);

        let mut sse = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        );
        for part in reply_chunks {
            let frame = json!({
                "id": "chatcmpl-test",
                "object": "chat.completion.chunk",
                "choices": [{
                    "index": 0,
                    "delta": { "content": part },
                    "finish_reason": null
                }]
            });
            sse.push_str(&format!("data: {frame}\n\n"));
        }
        sse.push_str("data: [DONE]\n\n");
        let _ = socket.write_all(sse.as_bytes()).await;
        let _ = socket.shutdown().await;
    });

    (format!("http://127.0.0.1:{}", addr.port()), rx)
}

async fn spawn_mock_claude_sse_server(reply_text: String) -> (String, oneshot::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock claude sse server");
    let addr = listener.local_addr().expect("local addr");
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;

        loop {
            let n = socket.read(&mut chunk).await.expect("read req");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if header_end.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if buf.len() >= end + content_len {
                    break;
                }
            }
        }

        let body_bytes = header_end.map(|end| &buf[end..]).unwrap_or(&[]);
        let parsed: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);
        let _ = tx.send(parsed);

        let delta = json!({
            "type": "content_block_delta",
            "index": 0,
            "delta": { "type": "text_delta", "text": reply_text }
        });
        let sse = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\nevent: content_block_delta\ndata: {delta}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
        );
        let _ = socket.write_all(sse.as_bytes()).await;
        let _ = socket.shutdown().await;
    });

    (format!("http://127.0.0.1:{}", addr.port()), rx)
}

async fn drain_events(
    mut rx: mpsc::UnboundedReceiver<ChatStreamEventDto>,
) -> Vec<ChatStreamEventDto> {
    let mut out = Vec::new();
    while let Some(ev) = rx.recv().await {
        out.push(ev);
    }
    out
}

#[tokio::test]
async fn end_to_end_hide_continue_and_impersonate_in_single_and_group_chats() {
    let tmp = TempDir::new().expect("tempdir");
    init_core(CoreInitConfig {
        vault_dir: tmp.path().join("vault").to_string_lossy().into_owned(),
        local_dir: tmp.path().join("local").to_string_lossy().into_owned(),
        device_id: "quick-actions-test-dev".to_owned(),
        app_version: "0.3.2".to_owned(),
    })
    .await
    .expect("init_core");

    let persona = upsert_persona(PersonaDto {
        id: String::new(),
        name: "旅人".to_owned(),
        avatar_blob: None,
        description: "喜欢在暮光酒馆听故事的旅人。".to_owned(),
        injection_position: PersonaInjectionPositionDto::InPrompt,
        injection_depth: 0,
        is_default: true,
        updated_at: String::new(),
    })
    .await
    .expect("upsert persona");

    let wi = upsert_world_info(WorldInfoDto {
        id: String::new(),
        name: "酒馆传闻".to_owned(),
        description: String::new(),
        scan_depth: 4,
        token_budget: 512,
        recursive_scanning: false,
        max_recursion_steps: 3,
        entries: vec![WorldInfoEntryDto {
            uid: "wi-dragon".to_owned(),
            comment: "银龙".to_owned(),
            enabled: true,
            constant: false,
            keys: vec!["银龙".to_owned()],
            secondary_keys: Vec::new(),
            selective_logic: SelectiveLogicDto::AndAny,
            use_regex: false,
            case_sensitive: false,
            match_whole_words: false,
            content: "酒馆地下沉睡着一条古老的银龙。".to_owned(),
            position: WorldInfoPositionDto::BeforeChar,
            depth: 0,
            role: MessageRoleDto::System,
            order: 100,
            priority: 100,
            probability: 100,
            exclude_recursion: false,
            prevent_recursion: false,
            sticky: 0,
            cooldown: 0,
            delay: 0,
            extensions_json: "{}".to_owned(),
        }],
        extensions_json: "{}".to_owned(),
        updated_at: String::new(),
    })
    .await
    .expect("upsert wi");

    let char_a = upsert_character(CharacterDetailDto {
        id: String::new(),
        rev: 0,
        updated_at: String::new(),
        name: "艾琳".to_owned(),
        nickname: None,
        avatar_blob: None,
        description: "暮光酒馆老板娘。".to_owned(),
        personality: "温柔且机敏。".to_owned(),
        scenario: "傍晚的酒馆。".to_owned(),
        first_mes: "欢迎来到暮光酒馆，{{user}}。".to_owned(),
        mes_example: String::new(),
        system_prompt: String::new(),
        post_history_instructions: String::new(),
        alternate_greetings: Vec::new(),
        group_only_greetings: Vec::new(),
        creator: String::new(),
        character_version: String::new(),
        creator_notes: String::new(),
        tags: Vec::new(),
        source_spec: "chara_card_v3".to_owned(),
        bound_world_info_ids: vec![wi.id.clone()],
        assets: Vec::new(),
        regex_scripts: Vec::new(),
        extensions_json: "{}".to_owned(),
    })
    .await
    .expect("upsert char_a");

    let char_b = upsert_character(CharacterDetailDto {
        id: String::new(),
        rev: 0,
        updated_at: String::new(),
        name: "巴德".to_owned(),
        nickname: None,
        avatar_blob: None,
        description: "吟游诗人。".to_owned(),
        personality: "健谈。".to_owned(),
        scenario: String::new(),
        first_mes: "来听一首歌吧。".to_owned(),
        mes_example: String::new(),
        system_prompt: String::new(),
        post_history_instructions: String::new(),
        alternate_greetings: Vec::new(),
        group_only_greetings: Vec::new(),
        creator: String::new(),
        character_version: String::new(),
        creator_notes: String::new(),
        tags: Vec::new(),
        source_spec: "chara_card_v3".to_owned(),
        bound_world_info_ids: Vec::new(),
        assets: Vec::new(),
        regex_scripts: Vec::new(),
        extensions_json: "{}".to_owned(),
    })
    .await
    .expect("upsert char_b");

    // 1. Single chat: send a message mentioning "银龙", then test Hide / Unhide
    let chat = create_chat(char_a.id.clone(), Some(persona.id.clone()), None)
        .await
        .expect("create_chat");
    let (send_url, _send_req) = spawn_mock_openai_sse_server(vec![
        "她压低声音说道：".to_owned(),
        "这事别外传。".to_owned(),
    ])
    .await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat.id.clone(),
            user_content: "听说地下有银龙？".to_owned(),
            parent_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: send_url,
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("send message");
    let events = drain_events(rx).await;
    assert!(events
        .iter()
        .any(|e| e.kind == ChatStreamEventKindDto::Done));

    let tree = get_chat_tree(chat.id.clone()).await.expect("tree");
    let user_msg = tree
        .messages
        .iter()
        .find(|m| m.role == MessageRoleDto::User)
        .expect("user msg");
    let assistant_msg = tree
        .messages
        .iter()
        .find(|m| m.id == tree.active_leaf_msg_id.as_deref().unwrap())
        .expect("assistant leaf");
    assert_eq!(
        assistant_msg.swipes[0].content,
        "她压低声音说道：这事别外传。"
    );

    // Before hiding: prompt preview activates wi-dragon
    let preview_before = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: chat.id.clone(),
        is_group: false,
        pending_user_input: None,
        speaker_character_id: None,
        utc_offset_seconds: Some(28800),
        reasoning_override: None,
    })
    .await
    .expect("preview before");
    assert!(preview_before
        .world_info_activated
        .iter()
        .any(|w| w.uid == "wi-dragon"));

    // Hide user message -> removed from prompt & World Info no longer triggers
    let hidden_dto = set_message_hidden(chat.id.clone(), user_msg.id.clone(), true, false)
        .await
        .expect("hide user msg");
    assert!(hidden_dto.is_hidden);

    let preview_hidden = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: chat.id.clone(),
        is_group: false,
        pending_user_input: None,
        speaker_character_id: None,
        utc_offset_seconds: Some(28800),
        reasoning_override: None,
    })
    .await
    .expect("preview hidden");
    assert!(!preview_hidden
        .world_info_activated
        .iter()
        .any(|w| w.uid == "wi-dragon"));
    assert!(!preview_hidden
        .assembled_messages
        .iter()
        .any(|m| m.content.contains("听说地下有银龙")));

    // Unhide user message -> restored in prompt
    let unhidden_dto = set_message_hidden(chat.id.clone(), user_msg.id.clone(), false, false)
        .await
        .expect("unhide user msg");
    assert!(!unhidden_dto.is_hidden);

    // 2. Continue on assistant message -> creates new merged swipe, preserves swipe 0
    let (cont_url, cont_req_rx) =
        spawn_mock_openai_sse_server(vec!["说完她又给你续了一杯。".to_owned()]).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_continue_message_to_channel(
        ContinueMessageRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            target_msg_id: Some(assistant_msg.id.clone()),
            base_swipe_index: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: cont_url,
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("continue message");
    let cont_events = drain_events(rx).await;
    assert!(cont_events
        .iter()
        .any(|e| e.kind == ChatStreamEventKindDto::Done && e.swipe_index == Some(1)));

    let sent_payload = cont_req_rx.await.expect("captured continue payload");
    let sent_msgs = sent_payload["messages"].as_array().expect("messages array");
    assert_eq!(
        sent_msgs.last().unwrap()["role"].as_str(),
        Some("assistant")
    );
    assert_eq!(
        sent_msgs[sent_msgs.len() - 2]["role"].as_str(),
        Some("system")
    );

    let tree_after_cont = get_chat_tree(chat.id.clone())
        .await
        .expect("tree after cont");
    let updated_assistant = tree_after_cont
        .messages
        .iter()
        .find(|m| m.id == assistant_msg.id)
        .expect("updated assistant");
    assert_eq!(updated_assistant.swipes.len(), 2);
    assert_eq!(updated_assistant.active_swipe, 1);
    assert_eq!(
        updated_assistant.swipes[0].content,
        "她压低声音说道：这事别外传。"
    );
    assert_eq!(
        updated_assistant.swipes[1].content,
        "她压低声音说道：这事别外传。说完她又给你续了一杯。"
    );

    // 2b. Continuing with explicit base_swipe_index=0 uses swipe 0 as baseline
    // AND Claude with extended thinking enabled automatically appends user-last turn
    // (avoiding Anthropic 400 error on thinking + assistant prefill).
    let (claude_url, claude_req_rx) =
        spawn_mock_claude_sse_server("（基于首版续写）".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_continue_message_to_channel(
        ContinueMessageRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            target_msg_id: Some(assistant_msg.id.clone()),
            base_swipe_index: Some(0),
            provider: LlmProviderKindDto::Claude,
            base_url: claude_url,
            api_key: "sk-ant-test".to_owned(),
            model_id: "claude-sonnet-4-5".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: Some(ReasoningOverrideDto {
                mode: Some(ReasoningModeDto::Enabled),
                effort: Some(ReasoningEffortDto::Medium),
                budget_tokens: Some(1024),
            }),
        },
        tx,
    )
    .await
    .expect("claude thinking continue");
    let _ = drain_events(rx).await;
    let claude_payload = claude_req_rx.await.expect("captured claude payload");
    assert_eq!(claude_payload["thinking"]["type"].as_str(), Some("enabled"));
    let claude_msgs = claude_payload["messages"].as_array().expect("claude msgs");
    assert_eq!(
        claude_msgs.last().unwrap()["role"].as_str(),
        Some("user"),
        "Claude with extended thinking must not end with assistant prefill"
    );
    let tree_after_base0 = get_chat_tree(chat.id.clone()).await.expect("tree base0");
    let updated_base0 = tree_after_base0
        .messages
        .iter()
        .find(|m| m.id == assistant_msg.id)
        .expect("updated base0");
    assert_eq!(updated_base0.swipes.len(), 3);
    assert_eq!(
        updated_base0.swipes[2].content,
        "她压低声音说道：这事别外传。（基于首版续写）"
    );

    // 2c. Continuing a historical (non-leaf) message must NEVER truncate active_leaf_msg_id
    let root_greeting_id = tree_after_base0.active_path_ids[0].clone();
    let leaf_before_hist_cont = tree_after_base0.active_leaf_msg_id.clone();
    let path_len_before_hist_cont = tree_after_base0.active_path_ids.len();
    let (hist_url, _) = spawn_mock_openai_sse_server(vec!["今晚风很轻。".to_owned()]).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_continue_message_to_channel(
        ContinueMessageRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            target_msg_id: Some(root_greeting_id.clone()),
            base_swipe_index: Some(0),
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: hist_url,
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("continue historical greeting");
    let _ = drain_events(rx).await;
    let tree_after_hist = get_chat_tree(chat.id.clone())
        .await
        .expect("tree after hist cont");
    assert_eq!(tree_after_hist.active_leaf_msg_id, leaf_before_hist_cont);
    assert_eq!(
        tree_after_hist.active_path_ids.len(),
        path_len_before_hist_cont
    );

    // Continuing a hidden assistant message must be rejected
    let _ = set_message_hidden(chat.id.clone(), assistant_msg.id.clone(), true, false)
        .await
        .expect("hide assistant");
    let (tx, _rx) = mpsc::unbounded_channel();
    let hidden_cont_err = stream_continue_message_to_channel(
        ContinueMessageRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            target_msg_id: Some(assistant_msg.id.clone()),
            base_swipe_index: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: "http://127.0.0.1:9".to_owned(),
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect_err("continuing hidden msg should fail");
    assert_eq!(hidden_cont_err.code, DuskErrorCode::InvalidInput);
    let _ = set_message_hidden(chat.id.clone(), assistant_msg.id.clone(), false, false)
        .await
        .expect("unhide assistant");

    // 3. Impersonate -> streams draft without persisting any new message node
    let msg_count_before_imp = get_chat_tree(chat.id.clone())
        .await
        .expect("tree before imp")
        .messages
        .len();
    let (imp_url, imp_req_rx) = spawn_mock_openai_sse_server(vec![
        "我端起酒杯笑道：".to_owned(),
        "放心，我嘴很严。".to_owned(),
    ])
    .await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_impersonate_to_channel(
        ImpersonateRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            draft_hint: Some("表示会保密".to_owned()),
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: imp_url,
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("impersonate");
    let imp_events = drain_events(rx).await;
    let drafted: String = imp_events
        .iter()
        .filter(|e| e.kind == ChatStreamEventKindDto::ContentDelta)
        .filter_map(|e| e.delta.as_deref())
        .collect();
    assert_eq!(drafted, "我端起酒杯笑道：放心，我嘴很严。");
    let imp_payload = imp_req_rx.await.expect("captured imp payload");
    let last_imp_msg = imp_payload["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last_imp_msg["role"].as_str(), Some("user"));
    assert!(last_imp_msg["content"]
        .as_str()
        .unwrap()
        .contains("表示会保密"));
    let msg_count_after_imp = get_chat_tree(chat.id.clone())
        .await
        .expect("tree after imp")
        .messages
        .len();
    assert_eq!(msg_count_before_imp, msg_count_after_imp);

    // 4. Group chat: hide & impersonate work seamlessly
    let group = create_group_chat(CreateGroupChatRequestDto {
        title: "酒馆闲聊".to_owned(),
        member_character_ids: vec![char_a.id.clone(), char_b.id.clone()],
        persona_id: Some(persona.id.clone()),
        preset_id: None,
        extra_world_info_ids: Vec::new(),
        activation_strategy: GroupActivationStrategyDto::Natural,
        allow_self_response: false,
        generation_mode: GroupGenerationModeDto::Swap,
    })
    .await
    .expect("create group");
    let g_user = append_group_user_message(group.id.clone(), "大家晚上好！".to_owned(), None)
        .await
        .expect("append group user");
    let g_hidden = set_message_hidden(group.id.clone(), g_user.id.clone(), true, true)
        .await
        .expect("hide group msg");
    assert!(g_hidden.is_hidden);
    let g_tree = get_group_chat(group.id.clone()).await.expect("group tree");
    assert!(g_tree
        .messages
        .iter()
        .any(|m| m.id == g_user.id && m.is_hidden));

    let (g_imp_url, _) = spawn_mock_openai_sse_server(vec!["今晚真热闹啊。".to_owned()]).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_impersonate_to_channel(
        ImpersonateRequestDto {
            chat_id: group.id.clone(),
            is_group: true,
            draft_hint: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: g_imp_url,
            api_key: "sk-test-key".to_owned(),
            model_id: "gpt-4o-mini".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("group impersonate");
    let g_imp_events = drain_events(rx).await;
    assert!(g_imp_events
        .iter()
        .any(|e| e.kind == ChatStreamEventKindDto::Done));
    let _ = stream_group_chat_turn; // ensure symbol stays imported/reachable
}
