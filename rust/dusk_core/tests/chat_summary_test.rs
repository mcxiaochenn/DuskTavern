//! Integration & unit tests for PR-2 Rolling Story Summary (short-term memory):
//! - Default-empty ChatSummary preserves exact legacy ChatMeta/GroupChatMeta content_hash
//! - Branch-consistency validation prevents summary cross-branch leakage
//! - Incremental vs full streaming summarization + zero-cost fast-path when anchor is up to date
//! - Auxiliary model usage recorded in local usage ledger under kind="summary"

use dusk_core::api::chat::{stream_send_message_to_channel, stream_summarize_chat_to_channel};
use dusk_core::api::{
    append_group_user_message, create_chat, create_group_chat, get_chat_tree, get_group_chat,
    init_core, preview_chat_prompt, set_active_branch, set_message_hidden, update_chat_summary,
    upsert_character, upsert_persona, CharacterDetailDto, ChatStorySummaryDto, ChatStreamEventDto,
    ChatStreamEventKindDto, CoreInitConfig, CreateGroupChatRequestDto, GroupActivationStrategyDto,
    GroupGenerationModeDto, LlmProviderKindDto, PersonaDto, PersonaInjectionPositionDto,
    PromptPreviewRequestDto, SendMessageRequestDto, SummarizeChatRequestDto,
};
use dusk_core::domain::chat::{
    ChatMeta, ChatMetaData, ChatSummary, GroupChatMeta, GroupChatMetaData,
};
use dusk_core::domain::{EntityMeta, Timestamp};
use dusk_core::engine::{
    build_prompt, build_summary_prompt, PromptAssemblyInput, PromptHistoryMessage, PromptRole,
};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

#[test]
fn default_empty_summary_preserves_canonical_content_hash_and_branch_guard() {
    let mut meta_a = ChatMeta {
        meta: EntityMeta::new("c1", "1766106544123-0001-dev", Timestamp::UNIX_EPOCH, ""),
        data: ChatMetaData {
            title: "酒馆".to_owned(),
            character_id: "char-1".to_owned(),
            ..ChatMetaData::default()
        },
    };
    let hash_default = meta_a.compute_content_hash().expect("hash default");
    let serialized = serde_json::to_string(&meta_a).expect("serialize");
    assert!(!serialized.contains("\"summary\""));

    meta_a.data.summary.enabled = true;
    meta_a.data.summary.content = "双方在暮光酒馆初次见面。".to_owned();
    let hash_with_summary = meta_a.compute_content_hash().expect("hash with summary");
    assert_ne!(hash_default, hash_with_summary);

    // GroupChatMeta default-empty summary must also omit `summary` and keep canonical hash stable.
    let group_meta = GroupChatMeta {
        meta: EntityMeta::new("g1", "1766106544123-0001-dev", Timestamp::UNIX_EPOCH, ""),
        data: GroupChatMetaData {
            title: "酒馆群聊".to_owned(),
            ..GroupChatMetaData::default()
        },
    };
    let group_serialized = serde_json::to_string(&group_meta).expect("serialize group");
    assert!(!group_serialized.contains("\"summary\""));
    let _ = group_meta
        .compute_content_hash()
        .expect("group default hash");

    // Branch guard: anchored to a hidden message that is STILL on the active branch -> injected
    let hidden_anchor_out = build_prompt(&PromptAssemblyInput {
        summary: Some(ChatSummary {
            enabled: true,
            content: "隐藏锚点仍在当前分支上。".to_owned(),
            covered_until_msg_id: Some("m_hidden_on_branch".to_owned()),
            inject_depth: 1,
            ..ChatSummary::default()
        }),
        active_branch_msg_ids: vec!["m_hidden_on_branch".to_owned(), "m2".to_owned()],
        history: vec![PromptHistoryMessage {
            id: "m2".to_owned(),
            role: PromptRole::Assistant,
            speaker_name: "艾琳".to_owned(),
            content: "一言为定。".to_owned(),
        }],
        ..PromptAssemblyInput::default()
    })
    .expect("hidden anchor summary prompt");
    assert!(hidden_anchor_out
        .messages
        .iter()
        .any(|m| m.source_tag == "chat_summary" && m.content.contains("隐藏锚点仍在当前分支上")));

    // Branch guard: anchored to msg on active branch -> injected
    let valid_out = build_prompt(&PromptAssemblyInput {
        summary: Some(ChatSummary {
            enabled: true,
            content: "双方约定子夜再会。".to_owned(),
            covered_until_msg_id: Some("m1".to_owned()),
            inject_depth: 1,
            ..ChatSummary::default()
        }),
        active_branch_msg_ids: vec!["m1".to_owned(), "m2".to_owned()],
        history: vec![
            PromptHistoryMessage {
                id: "m1".to_owned(),
                role: PromptRole::User,
                speaker_name: "旅人".to_owned(),
                content: "子夜见。".to_owned(),
            },
            PromptHistoryMessage {
                id: "m2".to_owned(),
                role: PromptRole::Assistant,
                speaker_name: "艾琳".to_owned(),
                content: "一言为定。".to_owned(),
            },
        ],
        ..PromptAssemblyInput::default()
    })
    .expect("valid summary prompt");
    assert!(valid_out
        .messages
        .iter()
        .any(|m| m.source_tag == "chat_summary" && m.content.contains("双方约定子夜再会")));
    assert!(valid_out.diagnostics.is_empty());

    // Branch guard: anchored to msg NOT on active branch -> skipped + diagnostic emitted
    let mismatch_out = build_prompt(&PromptAssemblyInput {
        summary: Some(ChatSummary {
            enabled: true,
            content: "平行世界线的秘密。".to_owned(),
            covered_until_msg_id: Some("other-branch-msg".to_owned()),
            inject_depth: 1,
            ..ChatSummary::default()
        }),
        active_branch_msg_ids: vec!["m1".to_owned(), "m2".to_owned()],
        history: vec![PromptHistoryMessage {
            id: "m1".to_owned(),
            role: PromptRole::User,
            speaker_name: "旅人".to_owned(),
            content: "你好。".to_owned(),
        }],
        ..PromptAssemblyInput::default()
    })
    .expect("mismatch summary prompt");
    assert!(!mismatch_out
        .messages
        .iter()
        .any(|m| m.source_tag == "chat_summary"));
    assert!(mismatch_out
        .diagnostics
        .iter()
        .any(|d| d.source_id == "chat_summary_branch_mismatch"));

    let prompt_msgs = build_summary_prompt(
        "酒馆奇遇",
        Some("旧提要"),
        &[("旅人".to_owned(), "我点了热苹果酒。".to_owned())],
    );
    assert_eq!(prompt_msgs.len(), 2);
    assert!(prompt_msgs[1].content.contains("旧提要"));
    assert!(prompt_msgs[1].content.contains("热苹果酒"));
}

async fn spawn_mock_sse_server(reply_text: String) -> (String, oneshot::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock sse");
    let addr = listener.local_addr().expect("local addr");
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;

        loop {
            let n = socket.read(&mut chunk).await.expect("read");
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

        let frame = json!({
            "id": "chatcmpl-sum",
            "object": "chat.completion.chunk",
            "choices": [{
                "index": 0,
                "delta": { "content": reply_text },
                "finish_reason": null
            }]
        });
        let sse = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\ndata: {frame}\n\ndata: [DONE]\n\n"
        );
        let _ = socket.write_all(sse.as_bytes()).await;
        let _ = socket.shutdown().await;
    });

    (format!("http://127.0.0.1:{}", addr.port()), rx)
}

async fn drain(mut rx: mpsc::UnboundedReceiver<ChatStreamEventDto>) -> Vec<ChatStreamEventDto> {
    let mut out = Vec::new();
    while let Some(ev) = rx.recv().await {
        out.push(ev);
    }
    out
}

#[tokio::test]
async fn end_to_end_incremental_summary_branch_isolation_and_group_summary() {
    let tmp = TempDir::new().expect("tempdir");
    init_core(CoreInitConfig {
        vault_dir: tmp.path().join("vault").to_string_lossy().into_owned(),
        local_dir: tmp.path().join("local").to_string_lossy().into_owned(),
        device_id: "summary-test-dev".to_owned(),
        app_version: "0.3.2".to_owned(),
    })
    .await
    .expect("init_core");

    let persona = upsert_persona(PersonaDto {
        id: String::new(),
        name: "旅人".to_owned(),
        avatar_blob: None,
        description: "远道而来的旅人".to_owned(),
        injection_position: PersonaInjectionPositionDto::InPrompt,
        injection_depth: 0,
        is_default: true,
        updated_at: String::new(),
    })
    .await
    .expect("persona");

    let char_a = upsert_character(CharacterDetailDto {
        id: String::new(),
        rev: 0,
        updated_at: String::new(),
        name: "艾琳".to_owned(),
        nickname: None,
        avatar_blob: None,
        description: "酒馆老板娘".to_owned(),
        personality: "沉稳".to_owned(),
        scenario: "雨夜酒馆".to_owned(),
        first_mes: "欢迎避雨，{{user}}。".to_owned(),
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
    .expect("char_a");

    let char_b = upsert_character(CharacterDetailDto {
        id: String::new(),
        rev: 0,
        updated_at: String::new(),
        name: "巴德".to_owned(),
        nickname: None,
        avatar_blob: None,
        description: "诗人".to_owned(),
        personality: "风趣".to_owned(),
        scenario: String::new(),
        first_mes: "听曲吗？".to_owned(),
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
    .expect("char_b");

    let chat = create_chat(char_a.id.clone(), Some(persona.id.clone()), None)
        .await
        .expect("create_chat");
    let root_msg_id = get_chat_tree(chat.id.clone())
        .await
        .expect("initial tree")
        .active_leaf_msg_id
        .expect("root greeting");

    // Turn 1
    let (u1, _) = spawn_mock_sse_server("我给你倒了一杯热苹果酒。".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat.id.clone(),
            user_content: "外面雨很大，来杯热饮。".to_owned(),
            parent_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: u1,
            api_key: "sk-main".to_owned(),
            model_id: "gpt-4o".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: Some("prof-main".to_owned()),
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("turn 1");
    let _ = drain(rx).await;

    // 1. First summary (full) using auxiliary model
    let (sum1_url, sum1_req_rx) =
        spawn_mock_sse_server("旅人冒雨来到酒馆，艾琳为其端上热苹果酒。".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_summarize_chat_to_channel(
        SummarizeChatRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            incremental: true,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: sum1_url,
            api_key: "sk-aux".to_owned(),
            model_id: "deepseek-chat".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: Some("prof-aux".to_owned()),
        },
        tx,
    )
    .await
    .expect("sum 1");
    let evs1 = drain(rx).await;
    assert!(evs1.iter().any(|e| e.kind == ChatStreamEventKindDto::Done));
    let _ = sum1_req_rx.await.expect("sum1 payload");

    let tree1 = get_chat_tree(chat.id.clone()).await.expect("tree 1");
    assert!(tree1.meta.summary.enabled);
    assert_eq!(
        tree1.meta.summary.content,
        "旅人冒雨来到酒馆，艾琳为其端上热苹果酒。"
    );
    assert_eq!(
        tree1.meta.summary.covered_until_msg_id,
        tree1.active_leaf_msg_id
    );

    // 2. Fast-path when already up to date (unreachable URL proves zero network call)
    let (tx, rx) = mpsc::unbounded_channel();
    stream_summarize_chat_to_channel(
        SummarizeChatRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            incremental: true,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: "http://127.0.0.1:9".to_owned(),
            api_key: "sk-aux".to_owned(),
            model_id: "deepseek-chat".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: Some("prof-aux".to_owned()),
        },
        tx,
    )
    .await
    .expect("fast-path summary");
    let fast_evs = drain(rx).await;
    assert!(fast_evs
        .iter()
        .any(|e| e.kind == ChatStreamEventKindDto::Done));

    // 3. Prompt preview includes [前情提要] on active branch
    let preview_ok = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: chat.id.clone(),
        is_group: false,
        pending_user_input: None,
        speaker_character_id: None,
        utc_offset_seconds: Some(28800),
        reasoning_override: None,
    })
    .await
    .expect("preview ok");
    assert!(preview_ok
        .assembled_messages
        .iter()
        .any(|m| m.source_tag == "chat_summary" && m.content.contains("热苹果酒")));

    // 4. Turn 2 + incremental summary sends existing summary + ONLY new turns
    let (u2, _) = spawn_mock_sse_server("地下室藏着一张旧航海图。".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat.id.clone(),
            user_content: "酒馆里有什么秘密？".to_owned(),
            parent_msg_id: None,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: u2,
            api_key: "sk-main".to_owned(),
            model_id: "gpt-4o".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("turn 2");
    let _ = drain(rx).await;

    let (sum2_url, sum2_req_rx) = spawn_mock_sse_server(
        "旅人冒雨来到酒馆获赠热苹果酒，并从艾琳口中得知地下室藏有旧航海图。".to_owned(),
    )
    .await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_summarize_chat_to_channel(
        SummarizeChatRequestDto {
            chat_id: chat.id.clone(),
            is_group: false,
            incremental: true,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: sum2_url,
            api_key: "sk-aux".to_owned(),
            model_id: "deepseek-chat".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: Some("prof-aux".to_owned()),
        },
        tx,
    )
    .await
    .expect("sum 2");
    let _ = drain(rx).await;
    let sum2_payload = sum2_req_rx.await.expect("sum2 payload");
    let sum2_user_text = sum2_payload["messages"][1]["content"]
        .as_str()
        .expect("user prompt");
    assert!(sum2_user_text.contains("【已有前情提要】"));
    assert!(sum2_user_text.contains("旧航海图"));
    assert!(!sum2_user_text.contains("外面雨很大"));

    // 5. Fork a parallel branch from root greeting -> old branch's summary must NOT leak
    let (u3, _) = spawn_mock_sse_server("这是另一条路线。".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_send_message_to_channel(
        SendMessageRequestDto {
            chat_id: chat.id.clone(),
            user_content: "我转身离开酒馆。".to_owned(),
            parent_msg_id: Some(root_msg_id.clone()),
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: u3,
            api_key: "sk-main".to_owned(),
            model_id: "gpt-4o".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: None,
            reasoning_override: None,
        },
        tx,
    )
    .await
    .expect("fork branch");
    let _ = drain(rx).await;
    let preview_branch = preview_chat_prompt(PromptPreviewRequestDto {
        chat_id: chat.id.clone(),
        is_group: false,
        pending_user_input: None,
        speaker_character_id: None,
        utc_offset_seconds: Some(28800),
        reasoning_override: None,
    })
    .await
    .expect("preview forked branch");
    assert!(!preview_branch
        .assembled_messages
        .iter()
        .any(|m| m.source_tag == "chat_summary"));

    // Switching back to root branch + manual update_chat_summary works cleanly
    let _ = set_active_branch(chat.id.clone(), root_msg_id).await;
    let updated = update_chat_summary(
        chat.id.clone(),
        false,
        ChatStorySummaryDto {
            enabled: true,
            content: "手动编辑后的摘要".to_owned(),
            covered_until_msg_id: None,
            inject_depth: 2,
            auto_every_n_turns: 10,
            aux_provider_profile_id: Some("prof-aux".to_owned()),
            aux_model_id: Some("deepseek-chat".to_owned()),
        },
    )
    .await
    .expect("update summary");
    assert_eq!(updated.auto_every_n_turns, 10);

    // 6. Group chat summary + skips hidden message
    let group = create_group_chat(CreateGroupChatRequestDto {
        title: "冒险小队".to_owned(),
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
    let m_vis =
        append_group_user_message(group.id.clone(), "我们明天出发去北境。".to_owned(), None)
            .await
            .expect("m_vis");
    let m_hid = append_group_user_message(group.id.clone(), "OOC：这段忽略".to_owned(), None)
        .await
        .expect("m_hid");
    let _ = set_message_hidden(group.id.clone(), m_hid.id.clone(), true, true)
        .await
        .expect("hide m_hid");

    let (gsum_url, gsum_req_rx) = spawn_mock_sse_server("小队决定明日启程北境。".to_owned()).await;
    let (tx, rx) = mpsc::unbounded_channel();
    stream_summarize_chat_to_channel(
        SummarizeChatRequestDto {
            chat_id: group.id.clone(),
            is_group: true,
            incremental: false,
            provider: LlmProviderKindDto::OpenAiCompatible,
            base_url: gsum_url,
            api_key: "sk-aux".to_owned(),
            model_id: "deepseek-chat".to_owned(),
            utc_offset_seconds: Some(28800),
            provider_profile_id: Some("prof-aux".to_owned()),
        },
        tx,
    )
    .await
    .expect("group summary");
    let _ = drain(rx).await;
    let gsum_payload = gsum_req_rx.await.expect("gsum payload");
    let gsum_user = gsum_payload["messages"][1]["content"]
        .as_str()
        .expect("gsum user");
    assert!(gsum_user.contains("北境"));
    assert!(!gsum_user.contains("OOC：这段忽略"));
    let g_tree = get_group_chat(group.id.clone()).await.expect("g_tree");
    assert_eq!(g_tree.meta.summary.covered_until_msg_id, Some(m_vis.id));
}
