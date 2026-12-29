//! Integration tests for Task V1-6:
//! Native Anthropic Claude (`/v1/messages`) and Google Gemini
//! (`/v1beta/models/{model}:streamGenerateContent?alt=sse`) SSE adapters,
//! URL normalization, header authentication, role alternation normalization,
//! thinking/thought delta separation, usage tracking, cancellation, and error redaction.

use std::time::Duration;

use dusk_core::domain::{DuskErrorCode, SamplingParams};
use dusk_core::engine::{AssembledMessage, PromptRole};
use dusk_core::llm::{
    normalize_claude_messages_url, normalize_gemini_stream_url, ClaudeClientConfig, ClaudeProvider,
    GeminiClientConfig, GeminiProvider, LlmProvider, LlmProviderKind, LlmRequest, LlmStreamChunk,
    SecretApiKey, DEFAULT_ANTHROPIC_VERSION, SYNTHETIC_CONTINUE_TURN, SYNTHETIC_USER_TURN,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const CLAUDE_SECRET_KEY: &str = "sk-ant-api03-dusk-super-secret-445566";
const GEMINI_SECRET_KEY: &str = "AIzaSyDuskTavernSecretKey99887766";

fn test_claude_provider() -> ClaudeProvider {
    ClaudeProvider::with_config(ClaudeClientConfig {
        connect_timeout: Duration::from_secs(5),
        chunk_timeout: Duration::from_secs(5),
        anthropic_version: DEFAULT_ANTHROPIC_VERSION.to_owned(),
        no_proxy: true,
    })
    .expect("create localhost Claude test provider")
}

fn test_gemini_provider() -> GeminiProvider {
    GeminiProvider::with_config(GeminiClientConfig {
        connect_timeout: Duration::from_secs(5),
        chunk_timeout: Duration::from_secs(5),
        no_proxy: true,
    })
    .expect("create localhost Gemini test provider")
}

fn msg(role: PromptRole, content: &str) -> AssembledMessage {
    AssembledMessage {
        role,
        content: content.to_owned(),
        source_tag: "test".to_owned(),
    }
}

fn rich_sampling() -> SamplingParams {
    SamplingParams {
        temperature: Some(0.8),
        top_p: Some(0.92),
        top_k: Some(40),
        min_p: Some(0.05),
        frequency_penalty: Some(0.1),
        presence_penalty: Some(0.2),
        repetition_penalty: Some(1.05),
        stop_sequences: vec!["".to_owned(), "###".to_owned(), "END".to_owned()],
    }
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;

    loop {
        let n = socket.read(&mut tmp).await.expect("read request bytes");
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

#[test]
fn normalize_claude_and_gemini_urls_handle_variants_and_reject_unsafe_inputs() {
    let claude_cases = [
        (
            "https://api.anthropic.com",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://api.anthropic.com/",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://api.anthropic.com/v1",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://api.anthropic.com/v1/",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://api.anthropic.com/v1/messages",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://proxy.example.com/anthropic#frag",
            "https://proxy.example.com/anthropic/v1/messages",
        ),
    ];

    for (input, expected) in claude_cases {
        let got = normalize_claude_messages_url(input).expect("valid Claude url");
        assert_eq!(got.as_str(), expected, "claude input={input}");
    }

    assert_eq!(
        normalize_claude_messages_url("https://user:pw@api.anthropic.com")
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );

    let gemini_cases = [
        (
            "https://generativelanguage.googleapis.com",
            "gemini-2.5-pro",
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse",
        ),
        (
            "https://generativelanguage.googleapis.com/v1beta/",
            "models/gemini-2.5-flash",
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse",
        ),
        (
            "https://generativelanguage.googleapis.com/v1",
            "gemini-2.0-flash",
            "https://generativelanguage.googleapis.com/v1/models/gemini-2.0-flash:streamGenerateContent?alt=sse",
        ),
        (
            "https://generativelanguage.googleapis.com/v1beta/models",
            "gemini-2.5-pro",
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse",
        ),
        (
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse",
            "gemini-2.5-pro",
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse",
        ),
        (
            "https://proxy.example.com/gemini?region=us#section",
            "gemini-2.5-pro",
            "https://proxy.example.com/gemini/v1beta/models/gemini-2.5-pro:streamGenerateContent?region=us&alt=sse",
        ),
    ];

    for (base, model, expected) in gemini_cases {
        let got = normalize_gemini_stream_url(base, model).expect("valid Gemini url");
        assert_eq!(got.as_str(), expected, "gemini base={base} model={model}");
    }

    // Reject API key passed in URL query string or userinfo.
    for bad_url in [
        "https://generativelanguage.googleapis.com/v1beta?key=secret_leaked",
        "https://generativelanguage.googleapis.com/v1beta?x-goog-api-key=secret_leaked",
    ] {
        let err_query = normalize_gemini_stream_url(bad_url, "gemini-2.5-pro").unwrap_err();
        assert_eq!(err_query.code, DuskErrorCode::InvalidInput);
        assert!(!err_query.detail.contains("secret_leaked"));
    }

    assert_eq!(
        normalize_gemini_stream_url(
            "https://u:p@generativelanguage.googleapis.com",
            "gemini-2.5-pro",
        )
        .unwrap_err()
        .code,
        DuskErrorCode::InvalidInput
    );

    // Reject path traversal, non-ASCII, or delimiter injection in Gemini model_id.
    for bad_model in [
        "",
        "   ",
        ".",
        ".hidden",
        "../other",
        "gemini/../../admin",
        "gemini?key=abc",
        "gemini:generateContent",
        "gemini 2.5",
        "gemini-暮光",
    ] {
        assert_eq!(
            normalize_gemini_stream_url("https://generativelanguage.googleapis.com", bad_model)
                .unwrap_err()
                .code,
            DuskErrorCode::InvalidInput,
            "bad_model={bad_model}"
        );
    }
}

#[tokio::test]
async fn claude_sse_normalizes_roles_streams_thinking_text_and_usage() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (req_tx, req_rx) = oneshot::channel::<String>();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let raw_req = read_http_request(&mut socket).await;
        let _ = req_tx.send(raw_req);

        let header = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream; charset=utf-8\r\n",
            "Connection: close\r\n",
            "\r\n"
        );
        socket.write_all(header.as_bytes()).await.unwrap();

        let frames: &[&[u8]] = &[
            b"event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"usage\":{\"input_tokens\":120,\"cache_read_input_tokens\":30,\"output_tokens\":1}}}\r\n\r\n",
            b"event: ping\r\ndata: {\"type\":\"ping\"}\r\n\r\n",
            b"event: content_block_start\r\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"Init \"}}\r\n\r\n",
            b"event: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"plan.\"}}\r\n\r\n",
            b"event: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig_xyz\"}}\r\n\r\n",
            b"event: content_block_stop\r\ndata: {\"type\":\"content_block_stop\",\"index\":0}\r\n\r\n",
            b"event: content_block_start\r\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\r\n\r\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"暮光酒馆\"}}\n\n"
                .as_bytes(),
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"欢迎你！\"}}\n\n"
                .as_bytes(),
            b"event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{},\"usage\":{\"output_tokens\":10}}\n\n",
            b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":28}}\n\n",
            b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ];

        for frame in frames {
            socket.write_all(frame).await.unwrap();
            socket.flush().await.unwrap();
        }
    });

    // Starts with assistant greeting, contains multiple system blocks (including one between
    // two user messages) and consecutive assistant messages.
    let req = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: format!("http://{addr}/v1/"),
        api_key: SecretApiKey::new(CLAUDE_SECRET_KEY),
        model_id: "  claude-sonnet-4-20250514  ".to_owned(),
        messages: vec![
            msg(PromptRole::System, "System A"),
            msg(PromptRole::Assistant, "Greeting 1"),
            msg(PromptRole::Assistant, "Greeting 2"),
            msg(PromptRole::User, "User 1"),
            msg(PromptRole::System, "System B"),
            msg(PromptRole::User, "User 2"),
            msg(PromptRole::User, "   "),
        ],
        sampling: rich_sampling(),
        max_response_tokens: 512,
        reasoning: None,
    };

    let provider = test_claude_provider();
    let (tx, mut rx) = mpsc::channel(32);
    provider
        .stream_chat(&req, CancellationToken::new(), tx)
        .await
        .expect("Claude stream succeeds");
    server.await.unwrap();

    // Verify outbound HTTP request line, headers, and normalized JSON body.
    let raw_req = req_rx.await.unwrap();
    assert!(raw_req.starts_with("POST /v1/messages HTTP/1.1\r\n"));
    let lower_req = raw_req.to_ascii_lowercase();
    assert!(lower_req.contains(&format!(
        "x-api-key: {}",
        CLAUDE_SECRET_KEY.to_ascii_lowercase()
    )));
    assert!(lower_req.contains("anthropic-version: 2023-06-01"));
    assert!(!lower_req.contains("authorization:"));

    let body_start = raw_req.find("\r\n\r\n").unwrap() + 4;
    let body: Value = serde_json::from_str(&raw_req[body_start..]).unwrap();
    assert_eq!(body["model"], "claude-sonnet-4-20250514");
    assert_eq!(body["max_tokens"], 512);
    assert_eq!(body["stream"], true);
    assert_eq!(body["system"], "System A\n\nSystem B");
    assert_eq!(body["temperature"], 0.8);
    assert!(
        body.get("top_p").is_none(),
        "Claude must not send both temperature and top_p together"
    );
    assert_eq!(body["top_k"], 40);
    assert_eq!(body["stop_sequences"], serde_json::json!(["###", "END"]));
    assert!(body.get("frequency_penalty").is_none());
    assert!(body.get("presence_penalty").is_none());
    assert!(body.get("min_p").is_none());

    let sent_msgs = body["messages"].as_array().unwrap();
    assert_eq!(sent_msgs.len(), 3);
    assert_eq!(sent_msgs[0]["role"], "user");
    assert_eq!(sent_msgs[0]["content"], SYNTHETIC_USER_TURN);
    assert_eq!(sent_msgs[1]["role"], "assistant");
    assert_eq!(sent_msgs[1]["content"], "Greeting 1\n\nGreeting 2");
    assert_eq!(sent_msgs[2]["role"], "user");
    assert_eq!(sent_msgs[2]["content"], "User 1\n\nUser 2");

    // Verify parsed chunks: multiple message_delta events emit one consolidated Usage before Done.
    let mut reasoning = String::new();
    let mut content = String::new();
    let mut usages = Vec::new();
    let mut done_count = 0usize;

    while let Some(chunk) = rx.recv().await {
        match chunk {
            LlmStreamChunk::ReasoningDelta(r) => reasoning.push_str(&r),
            LlmStreamChunk::ContentDelta(c) => content.push_str(&c),
            LlmStreamChunk::Usage {
                prompt_tokens,
                completion_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            } => usages.push((
                prompt_tokens,
                completion_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            )),
            LlmStreamChunk::Done => done_count += 1,
        }
    }

    assert_eq!(reasoning, "Init plan.");
    assert_eq!(content, "暮光酒馆欢迎你！");
    assert_eq!(usages, vec![(150, 28, Some(30), None)]);
    assert_eq!(done_count, 1);
}

#[tokio::test]
async fn claude_system_only_messages_inject_synthetic_user_and_handle_errors_and_cancel() {
    // 1. System-only prompt still inserts synthetic user turn, and inline `overloaded_error` maps cleanly.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    let (req_tx, req_rx) = oneshot::channel::<String>();

    let server1 = tokio::spawn(async move {
        let (mut socket, _) = listener1.accept().await.unwrap();
        let raw_req = read_http_request(&mut socket).await;
        let _ = req_tx.send(raw_req);

        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: error\ndata: {{\"type\":\"error\",\"error\":{{\"type\":\"overloaded_error\",\"message\":\"Overloaded for x-api-key: {CLAUDE_SECRET_KEY}\"}}}}\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let req1 = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: format!("http://{addr1}"),
        api_key: SecretApiKey::new(CLAUDE_SECRET_KEY),
        model_id: "claude-sonnet-4".to_owned(),
        messages: vec![msg(PromptRole::System, "Only system prompt")],
        sampling: SamplingParams::default(),
        max_response_tokens: 128,
        reasoning: None,
    };

    let provider = test_claude_provider();
    let (tx1, _rx1) = mpsc::channel(8);
    let err1 = provider
        .stream_chat(&req1, CancellationToken::new(), tx1)
        .await
        .expect_err("overloaded_error SSE frame must fail");
    server1.await.unwrap();

    assert_eq!(err1.code, DuskErrorCode::ProviderError);
    assert!(err1.retryable);
    assert!(!err1.detail.contains(CLAUDE_SECRET_KEY));

    let raw_req = req_rx.await.unwrap();
    let body_start = raw_req.find("\r\n\r\n").unwrap() + 4;
    let body: Value = serde_json::from_str(&raw_req[body_start..]).unwrap();
    assert_eq!(body["system"], "Only system prompt");
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], SYNTHETIC_USER_TURN);

    // 2. HTTP 401 maps to AuthFailed and redacts API key.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let err_body = format!(
            "{{\"type\":\"error\",\"error\":{{\"type\":\"authentication_error\",\"message\":\"Invalid key {CLAUDE_SECRET_KEY}\"}}}}"
        );
        let resp = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut req2 = req1.clone();
    req2.base_url = format!("http://{addr2}");
    let (tx2, _rx2) = mpsc::channel(4);
    let err2 = provider
        .stream_chat(&req2, CancellationToken::new(), tx2)
        .await
        .unwrap_err();
    server2.await.unwrap();
    assert_eq!(err2.code, DuskErrorCode::AuthFailed);
    assert!(!err2.retryable);
    assert!(!err2.detail.contains(CLAUDE_SECRET_KEY));

    // 3. Mid-stream cancellation disconnects promptly and does not emit `Done`.
    let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr3 = listener3.local_addr().unwrap();
    let (disc_tx, disc_rx) = oneshot::channel::<bool>();

    let server3 = tokio::spawn(async move {
        let (mut socket, _) = listener3.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let first = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Chunk 1\"}}\n\n"
        );
        socket.write_all(first.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();

        let mut probe = [0u8; 16];
        let disconnected = matches!(
            tokio::time::timeout(Duration::from_secs(3), socket.read(&mut probe)).await,
            Ok(Ok(0)) | Ok(Err(_))
        );
        let _ = disc_tx.send(disconnected);
    });

    let mut req3 = req1;
    req3.base_url = format!("http://{addr3}");
    let (tx3, mut rx3) = mpsc::channel(8);
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();

    let handle = tokio::spawn(async move { provider.stream_chat(&req3, cancel, tx3).await });
    let first_chunk = tokio::time::timeout(Duration::from_secs(2), rx3.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        first_chunk,
        LlmStreamChunk::ContentDelta("Chunk 1".to_owned())
    );

    cancel_trigger.cancel();
    let err3 = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(err3.code, DuskErrorCode::Cancelled);
    let remaining: Vec<LlmStreamChunk> = std::iter::from_fn(|| rx3.try_recv().ok()).collect();
    assert!(!remaining.contains(&LlmStreamChunk::Done));
    assert!(disc_rx.await.unwrap());
    server3.await.unwrap();
}

#[tokio::test]
async fn gemini_sse_maps_roles_uses_header_key_separates_thought_parts_and_usage() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (req_tx, req_rx) = oneshot::channel::<String>();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let raw_req = read_http_request(&mut socket).await;
        let _ = req_tx.send(raw_req);

        let header = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream; charset=utf-8\r\n",
            "Connection: close\r\n",
            "\r\n"
        );
        socket.write_all(header.as_bytes()).await.unwrap();

        let frames: &[&[u8]] = &[
            b"data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Thinking step 1\",\"thought\":true}]}}],\"usageMetadata\":{\"promptTokenCount\":64,\"thoughtsTokenCount\":12}}\r\n\r\n",
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\" + step 2\",\"thought\":true},{\"text\":\"星光\"}]}}],\"usageMetadata\":{\"promptTokenCount\":64,\"candidatesTokenCount\":5,\"thoughtsTokenCount\":18}}\n\n"
                .as_bytes(),
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"酒馆！\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":64,\"candidatesTokenCount\":15,\"thoughtsTokenCount\":18}}\n\n"
                .as_bytes(),
        ];

        for frame in frames {
            socket.write_all(frame).await.unwrap();
            socket.flush().await.unwrap();
        }
    });

    let req = LlmRequest {
        provider: LlmProviderKind::Gemini,
        base_url: format!("http://{addr}"),
        api_key: SecretApiKey::new(GEMINI_SECRET_KEY),
        model_id: "models/gemini-2.5-pro".to_owned(),
        messages: vec![
            msg(PromptRole::System, "World rule 1"),
            msg(PromptRole::System, "World rule 2"),
            msg(PromptRole::User, "Hello"),
            msg(PromptRole::User, "Are you open?"),
            msg(PromptRole::Assistant, "Yes,"),
            msg(PromptRole::Assistant, "come in!"),
            msg(PromptRole::User, "Order a drink."),
        ],
        sampling: rich_sampling(),
        max_response_tokens: 1024,
        reasoning: None,
    };

    let provider = test_gemini_provider();
    let (tx, mut rx) = mpsc::channel(32);
    provider
        .stream_chat(&req, CancellationToken::new(), tx)
        .await
        .expect("Gemini stream succeeds");
    server.await.unwrap();

    // Verify request line uses `?alt=sse`, NEVER leaks API key in URL, and sends `x-goog-api-key`.
    let raw_req = req_rx.await.unwrap();
    let request_line = raw_req.lines().next().unwrap_or("");
    assert_eq!(
        request_line,
        "POST /v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse HTTP/1.1"
    );
    assert!(
        !request_line.contains(GEMINI_SECRET_KEY),
        "Gemini API key must never appear in request URL"
    );
    let lower_req = raw_req.to_ascii_lowercase();
    assert!(lower_req.contains(&format!(
        "x-goog-api-key: {}",
        GEMINI_SECRET_KEY.to_ascii_lowercase()
    )));
    assert!(!lower_req.contains("authorization:"));

    let body_start = raw_req.find("\r\n\r\n").unwrap() + 4;
    let body: Value = serde_json::from_str(&raw_req[body_start..]).unwrap();
    assert_eq!(
        body["systemInstruction"]["parts"][0]["text"],
        "World rule 1\n\nWorld rule 2"
    );

    let contents = body["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 3);
    assert_eq!(contents[0]["role"], "user");
    assert_eq!(contents[0]["parts"][0]["text"], "Hello\n\nAre you open?");
    assert_eq!(contents[1]["role"], "model");
    assert_eq!(contents[1]["parts"][0]["text"], "Yes,\n\ncome in!");
    assert_eq!(contents[2]["role"], "user");
    assert_eq!(contents[2]["parts"][0]["text"], "Order a drink.");

    let gen_cfg = &body["generationConfig"];
    assert_eq!(gen_cfg["maxOutputTokens"], 1024);
    assert_eq!(gen_cfg["temperature"], 0.8);
    assert_eq!(gen_cfg["topP"], 0.92);
    assert_eq!(gen_cfg["topK"], 40);
    assert_eq!(gen_cfg["stopSequences"], serde_json::json!(["###", "END"]));
    assert!(gen_cfg.get("frequencyPenalty").is_none());
    assert!(gen_cfg.get("presencePenalty").is_none());

    // Verify parsed chunks: single consolidated final Usage before single Done.
    let mut reasoning = String::new();
    let mut content = String::new();
    let mut usages = Vec::new();
    let mut done_count = 0usize;

    while let Some(chunk) = rx.recv().await {
        match chunk {
            LlmStreamChunk::ReasoningDelta(r) => reasoning.push_str(&r),
            LlmStreamChunk::ContentDelta(c) => content.push_str(&c),
            LlmStreamChunk::Usage {
                prompt_tokens,
                completion_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            } => usages.push((
                prompt_tokens,
                completion_tokens,
                cached_prompt_tokens,
                reasoning_tokens,
            )),
            LlmStreamChunk::Done => done_count += 1,
        }
    }

    assert_eq!(reasoning, "Thinking step 1 + step 2");
    assert_eq!(content, "星光酒馆！");
    assert_eq!(usages, vec![(64, 33, None, Some(18))]);
    assert_eq!(done_count, 1);
}

#[tokio::test]
async fn gemini_handles_http_errors_prompt_block_inline_error_and_cancellation() {
    let provider = test_gemini_provider();

    // 1. HTTP 429 rate limit with secret redaction.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    let server1 = tokio::spawn(async move {
        let (mut socket, _) = listener1.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let err_body = format!(
            "[{{\"error\":{{\"code\":429,\"message\":\"Quota exceeded for x-goog-api-key: {GEMINI_SECRET_KEY}\",\"status\":\"RESOURCE_EXHAUSTED\"}}}}]"
        );
        let resp = format!(
            "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let base_req = LlmRequest {
        provider: LlmProviderKind::Gemini,
        base_url: format!("http://{addr1}"),
        api_key: SecretApiKey::new(GEMINI_SECRET_KEY),
        model_id: "gemini-2.5-flash".to_owned(),
        messages: vec![msg(PromptRole::User, "Hi")],
        sampling: SamplingParams::default(),
        max_response_tokens: 256,
        reasoning: None,
    };

    let (tx1, _rx1) = mpsc::channel(4);
    let err1 = provider
        .stream_chat(&base_req, CancellationToken::new(), tx1)
        .await
        .unwrap_err();
    server1.await.unwrap();
    assert_eq!(err1.code, DuskErrorCode::RateLimited);
    assert!(err1.retryable);
    assert!(!err1.detail.contains(GEMINI_SECRET_KEY));

    // 2. HTTP 200 JSON array error body (`application/json`) is intercepted and mapped.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let err_body = format!(
            "[{{\"error\":{{\"code\":403,\"message\":\"API key not valid: {GEMINI_SECRET_KEY}\",\"status\":\"PERMISSION_DENIED\"}}}}]"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut req2 = base_req.clone();
    req2.base_url = format!("http://{addr2}");
    let (tx2, _rx2) = mpsc::channel(4);
    let err2 = provider
        .stream_chat(&req2, CancellationToken::new(), tx2)
        .await
        .unwrap_err();
    server2.await.unwrap();
    assert_eq!(err2.code, DuskErrorCode::AuthFailed);
    assert!(!err2.retryable);
    assert!(!err2.detail.contains(GEMINI_SECRET_KEY));

    // 3. `promptFeedback.blockReason` without candidates AND with empty candidates returns content_blocked.
    for sse_payload in [
        "data: {\"promptFeedback\":{\"blockReason\":\"SAFETY\"}}\n\n",
        "data: {\"candidates\":[{}],\"promptFeedback\":{\"blockReason\":\"PROHIBITED_CONTENT\"}}\n\n",
        "data: {\"candidates\":[{\"finishReason\":\"SAFETY\"}]}\n\n",
    ] {
        let listener_blk = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_blk = listener_blk.local_addr().unwrap();
        let payload_owned = sse_payload.to_owned();
        let server_blk = tokio::spawn(async move {
            let (mut socket, _) = listener_blk.accept().await.unwrap();
            let _ = read_http_request(&mut socket).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{payload_owned}"
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let mut req_blk = base_req.clone();
        req_blk.base_url = format!("http://{addr_blk}");
        let (tx_blk, _rx_blk) = mpsc::channel(4);
        let err_blk = provider
            .stream_chat(&req_blk, CancellationToken::new(), tx_blk)
            .await
            .unwrap_err();
        server_blk.await.unwrap();
        assert_eq!(err_blk.code, DuskErrorCode::ProviderError);
        assert_eq!(err_blk.message_key, "error.llm.content_blocked");
    }

    // 4. Inline SSE `data: {"error": ...}` frame under `text/event-stream` maps and redacts key.
    let listener_inline = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_inline = listener_inline.local_addr().unwrap();
    let server_inline = tokio::spawn(async move {
        let (mut socket, _) = listener_inline.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {{\"error\":{{\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\",\"message\":\"Rate hit for {GEMINI_SECRET_KEY}\"}}}}\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut req_inline = base_req.clone();
    req_inline.base_url = format!("http://{addr_inline}");
    let (tx_inline, _rx_inline) = mpsc::channel(4);
    let err_inline = provider
        .stream_chat(&req_inline, CancellationToken::new(), tx_inline)
        .await
        .unwrap_err();
    server_inline.await.unwrap();
    assert_eq!(err_inline.code, DuskErrorCode::RateLimited);
    assert!(err_inline.retryable);
    assert!(!err_inline.detail.contains(GEMINI_SECRET_KEY));

    // 5. Mid-stream cancellation closes TCP connection immediately.
    let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr4 = listener4.local_addr().unwrap();
    let (disc_tx, disc_rx) = oneshot::channel::<bool>();

    let server4 = tokio::spawn(async move {
        let (mut socket, _) = listener4.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let first = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"First part\"}]}}]}\n\n"
        );
        socket.write_all(first.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();

        let mut probe = [0u8; 16];
        let disconnected = matches!(
            tokio::time::timeout(Duration::from_secs(3), socket.read(&mut probe)).await,
            Ok(Ok(0)) | Ok(Err(_))
        );
        let _ = disc_tx.send(disconnected);
    });

    let mut req4 = base_req;
    req4.base_url = format!("http://{addr4}");
    let (tx4, mut rx4) = mpsc::channel(8);
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();

    let handle = tokio::spawn(async move { provider.stream_chat(&req4, cancel, tx4).await });
    let first = tokio::time::timeout(Duration::from_secs(2), rx4.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first, LlmStreamChunk::ContentDelta("First part".to_owned()));

    cancel_trigger.cancel();
    let err4 = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(err4.code, DuskErrorCode::Cancelled);
    let remaining: Vec<LlmStreamChunk> = std::iter::from_fn(|| rx4.try_recv().ok()).collect();
    assert!(!remaining.contains(&LlmStreamChunk::Done));
    assert!(disc_rx.await.unwrap());
    server4.await.unwrap();
}

#[tokio::test]
async fn unified_stream_llm_dispatches_claude_and_gemini_without_format_unsupported() {
    // Verify `stream_llm` routes both `Claude` and `Gemini` into their native adapters
    // (using pre-cancelled tokens so no real network call is needed even if a system proxy exists).
    for kind in [LlmProviderKind::Claude, LlmProviderKind::Gemini] {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let req = LlmRequest {
            provider: kind,
            base_url: "http://127.0.0.1:1".to_owned(),
            api_key: SecretApiKey::new("test-key"),
            model_id: "test-model".to_owned(),
            messages: vec![msg(PromptRole::User, "Hello")],
            sampling: SamplingParams::default(),
            max_response_tokens: 64,
            reasoning: None,
        };
        let (tx, _rx) = mpsc::channel(4);
        let err = dusk_core::llm::stream_llm(req, cancel, tx)
            .await
            .expect_err("pre-cancelled dispatch should fail with Cancelled");
        assert_eq!(
            err.code,
            DuskErrorCode::Cancelled,
            "expected Cancelled instead of FormatUnsupported for {kind:?}"
        );
    }
}

#[tokio::test]
async fn claude_top_p_fallback_assistant_prefill_trim_http200_json_and_validation() {
    // 1. Invalid `anthropic_version` config is rejected upfront.
    let bad_cfg = ClaudeClientConfig {
        anthropic_version: "2023-06-01\r\nX-Injected: 1".to_owned(),
        ..ClaudeClientConfig::default()
    };
    assert_eq!(
        ClaudeProvider::with_config(bad_cfg).unwrap_err().code,
        DuskErrorCode::InvalidInput
    );

    let provider = test_claude_provider();

    // 2. CRLF injection in API key is rejected before network I/O.
    let bad_key_req = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: "http://127.0.0.1:1".to_owned(),
        api_key: SecretApiKey::new("sk-ant-bad\r\nX-Evil: 1"),
        model_id: "claude-sonnet-4".to_owned(),
        messages: vec![msg(PromptRole::User, "Hi")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx_bad, _rx_bad) = mpsc::channel(4);
    assert_eq!(
        provider
            .stream_chat(&bad_key_req, CancellationToken::new(), tx_bad)
            .await
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );

    // 3. `temperature: None` forwards `top_p`, and final `assistant` turn trims trailing whitespace.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap();
    let (req_tx, req_rx) = oneshot::channel::<String>();

    let server1 = tokio::spawn(async move {
        let (mut socket, _) = listener1.accept().await.unwrap();
        let raw_req = read_http_request(&mut socket).await;
        let _ = req_tx.send(raw_req);

        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let sampling = SamplingParams {
        temperature: None,
        top_p: Some(0.91),
        ..SamplingParams::default()
    };

    let req1 = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: format!("http://{addr1}"),
        api_key: SecretApiKey::new(CLAUDE_SECRET_KEY),
        model_id: "claude-sonnet-4".to_owned(),
        messages: vec![
            msg(PromptRole::User, "Tell me a story"),
            msg(PromptRole::Assistant, "Once upon a dusk...   \n\t "),
        ],
        sampling,
        max_response_tokens: 128,
        reasoning: None,
    };

    let (tx1, _rx1) = mpsc::channel(8);
    provider
        .stream_chat(&req1, CancellationToken::new(), tx1)
        .await
        .expect("stream succeeds");
    server1.await.unwrap();

    let raw_req = req_rx.await.unwrap();
    let body_start = raw_req.find("\r\n\r\n").unwrap() + 4;
    let body: Value = serde_json::from_str(&raw_req[body_start..]).unwrap();
    assert!(body.get("temperature").is_none());
    assert_eq!(body["top_p"], 0.91);
    assert_eq!(body["messages"][1]["role"], "assistant");
    assert_eq!(body["messages"][1]["content"], "Once upon a dusk...");

    // 4. HTTP 200 bare `application/json` error payload is intercepted and redacted.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let err_body = format!(
            "{{\"type\":\"error\",\"error\":{{\"type\":\"authentication_error\",\"message\":\"Bad token {CLAUDE_SECRET_KEY}\"}}}}"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let mut req2 = req1;
    req2.base_url = format!("http://{addr2}");
    let (tx2, _rx2) = mpsc::channel(4);
    let err2 = provider
        .stream_chat(&req2, CancellationToken::new(), tx2)
        .await
        .unwrap_err();
    server2.await.unwrap();
    assert_eq!(err2.code, DuskErrorCode::AuthFailed);
    assert!(!err2.detail.contains(CLAUDE_SECRET_KEY));
}

#[tokio::test]
async fn gemini_normalizes_leading_and_trailing_assistant_turns_for_first_mes() {
    let provider = test_gemini_provider();

    // CRLF header injection in API key is rejected before network I/O.
    let bad_key_req = LlmRequest {
        provider: LlmProviderKind::Gemini,
        base_url: "http://127.0.0.1:1".to_owned(),
        api_key: SecretApiKey::new("AIza-bad\r\nX-Evil: 1"),
        model_id: "gemini-2.5-pro".to_owned(),
        messages: vec![msg(PromptRole::User, "Hi")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx_bad, _rx_bad) = mpsc::channel(4);
    assert_eq!(
        provider
            .stream_chat(&bad_key_req, CancellationToken::new(), tx_bad)
            .await
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );

    let cases = [
        (
            "leading_first_mes_then_user",
            vec![
                msg(PromptRole::System, "Tavern rules"),
                msg(PromptRole::Assistant, "Welcome, traveler!"),
                msg(PromptRole::User, "Pour me an ale."),
            ],
            vec![
                ("user", SYNTHETIC_USER_TURN),
                ("model", "Welcome, traveler!"),
                ("user", "Pour me an ale."),
            ],
        ),
        (
            "leading_and_trailing_assistant",
            vec![
                msg(PromptRole::System, "Tavern rules"),
                msg(PromptRole::Assistant, "Welcome, traveler!"),
            ],
            vec![
                ("user", SYNTHETIC_USER_TURN),
                ("model", "Welcome, traveler!"),
                ("user", SYNTHETIC_CONTINUE_TURN),
            ],
        ),
        (
            "system_only",
            vec![msg(PromptRole::System, "Only system")],
            vec![("user", SYNTHETIC_USER_TURN)],
        ),
    ];

    for (label, input_msgs, expected_turns) in cases {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (req_tx, req_rx) = oneshot::channel::<String>();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let raw_req = read_http_request(&mut socket).await;
            let _ = req_tx.send(raw_req);
            let resp = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream\r\n",
                "Connection: close\r\n",
                "\r\n",
                "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"ok\"}]}}]}\n\n"
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let req = LlmRequest {
            provider: LlmProviderKind::Gemini,
            base_url: format!("http://{addr}"),
            api_key: SecretApiKey::new(GEMINI_SECRET_KEY),
            model_id: "gemini-2.5-pro".to_owned(),
            messages: input_msgs,
            sampling: SamplingParams::default(),
            max_response_tokens: 128,
            reasoning: None,
        };
        let (tx, _rx) = mpsc::channel(8);
        provider
            .stream_chat(&req, CancellationToken::new(), tx)
            .await
            .expect("Gemini stream succeeds");
        server.await.unwrap();

        let raw_req = req_rx.await.unwrap();
        let body_start = raw_req.find("\r\n\r\n").unwrap() + 4;
        let body: Value = serde_json::from_str(&raw_req[body_start..]).unwrap();
        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), expected_turns.len(), "case={label}");
        for (idx, (exp_role, exp_text)) in expected_turns.iter().enumerate() {
            assert_eq!(contents[idx]["role"], *exp_role, "case={label} idx={idx}");
            assert_eq!(
                contents[idx]["parts"][0]["text"], *exp_text,
                "case={label} idx={idx}"
            );
        }
    }
}

async fn spawn_redirect_origin(
    attacker_addr: std::net::SocketAddr,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin_addr = origin.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = origin.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{attacker_addr}/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });
    (origin_addr, handle)
}

#[tokio::test]
async fn claude_and_gemini_block_cross_origin_redirects_without_leaking_keys() {
    let attacker = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let attacker_addr = attacker.local_addr().unwrap();

    // 1. Claude must NOT follow 307 redirect.
    let (origin1, h1) = spawn_redirect_origin(attacker_addr).await;
    let claude = test_claude_provider();
    let req_c = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: format!("http://{origin1}"),
        api_key: SecretApiKey::new(CLAUDE_SECRET_KEY),
        model_id: "claude-sonnet-4".to_owned(),
        messages: vec![msg(PromptRole::User, "Hello")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx_c, _rx_c) = mpsc::channel(4);
    let err_c = claude
        .stream_chat(&req_c, CancellationToken::new(), tx_c)
        .await
        .expect_err("307 redirect must not be followed");
    h1.await.unwrap();
    assert_eq!(err_c.code, DuskErrorCode::ProviderError);
    assert!(!err_c.detail.contains(CLAUDE_SECRET_KEY));

    // 2. Gemini must NOT follow 307 redirect.
    let (origin2, h2) = spawn_redirect_origin(attacker_addr).await;
    let gemini = test_gemini_provider();
    let req_g = LlmRequest {
        provider: LlmProviderKind::Gemini,
        base_url: format!("http://{origin2}"),
        api_key: SecretApiKey::new(GEMINI_SECRET_KEY),
        model_id: "gemini-2.5-pro".to_owned(),
        messages: vec![msg(PromptRole::User, "Hello")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx_g, _rx_g) = mpsc::channel(4);
    let err_g = gemini
        .stream_chat(&req_g, CancellationToken::new(), tx_g)
        .await
        .expect_err("307 redirect must not be followed");
    h2.await.unwrap();
    assert_eq!(err_g.code, DuskErrorCode::ProviderError);
    assert!(!err_g.detail.contains(GEMINI_SECRET_KEY));

    // Confirm the attacker listener received ZERO incoming connections.
    let leaked = tokio::time::timeout(Duration::from_millis(100), attacker.accept()).await;
    assert!(
        leaked.is_err(),
        "redirect target must never receive redirected auth headers"
    );
}

#[tokio::test]
async fn claude_and_gemini_enforce_header_and_stream_idle_timeouts() {
    let fast_claude = ClaudeProvider::with_config(ClaudeClientConfig {
        connect_timeout: Duration::from_secs(2),
        chunk_timeout: Duration::from_millis(120),
        anthropic_version: DEFAULT_ANTHROPIC_VERSION.to_owned(),
        no_proxy: true,
    })
    .unwrap();
    let fast_gemini = GeminiProvider::with_config(GeminiClientConfig {
        connect_timeout: Duration::from_secs(2),
        chunk_timeout: Duration::from_millis(120),
        no_proxy: true,
    })
    .unwrap();

    // 1. Claude header stall + mid-stream idle stall.
    let l1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a1 = l1.local_addr().unwrap();
    let s1 = tokio::spawn(async move {
        let (mut socket, _) = l1.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let req_c1 = LlmRequest {
        provider: LlmProviderKind::Claude,
        base_url: format!("http://{a1}"),
        api_key: SecretApiKey::new(CLAUDE_SECRET_KEY),
        model_id: "claude-sonnet-4".to_owned(),
        messages: vec![msg(PromptRole::User, "Hi")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx1, _rx1) = mpsc::channel(4);
    let err_c1 = fast_claude
        .stream_chat(&req_c1, CancellationToken::new(), tx1)
        .await
        .unwrap_err();
    assert_eq!(err_c1.code, DuskErrorCode::NetworkTimeout);
    assert!(err_c1.retryable);
    s1.abort();

    let l2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a2 = l2.local_addr().unwrap();
    let s2 = tokio::spawn(async move {
        let (mut socket, _) = l2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let part = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n"
        );
        socket.write_all(part.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let mut req_c2 = req_c1;
    req_c2.base_url = format!("http://{a2}");
    let (tx2, _rx2) = mpsc::channel(4);
    let err_c2 = fast_claude
        .stream_chat(&req_c2, CancellationToken::new(), tx2)
        .await
        .unwrap_err();
    assert_eq!(err_c2.code, DuskErrorCode::NetworkTimeout);
    assert!(err_c2.retryable);
    s2.abort();

    // 2. Gemini header stall + mid-stream idle stall.
    let l3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a3 = l3.local_addr().unwrap();
    let s3 = tokio::spawn(async move {
        let (mut socket, _) = l3.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let req_g1 = LlmRequest {
        provider: LlmProviderKind::Gemini,
        base_url: format!("http://{a3}"),
        api_key: SecretApiKey::new(GEMINI_SECRET_KEY),
        model_id: "gemini-2.5-pro".to_owned(),
        messages: vec![msg(PromptRole::User, "Hi")],
        sampling: SamplingParams::default(),
        max_response_tokens: 64,
        reasoning: None,
    };
    let (tx3, _rx3) = mpsc::channel(4);
    let err_g1 = fast_gemini
        .stream_chat(&req_g1, CancellationToken::new(), tx3)
        .await
        .unwrap_err();
    assert_eq!(err_g1.code, DuskErrorCode::NetworkTimeout);
    assert!(err_g1.retryable);
    s3.abort();

    let l4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a4 = l4.local_addr().unwrap();
    let s4 = tokio::spawn(async move {
        let (mut socket, _) = l4.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let part = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"partial\"}]}}]}\n\n"
        );
        socket.write_all(part.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let mut req_g2 = req_g1;
    req_g2.base_url = format!("http://{a4}");
    let (tx4, _rx4) = mpsc::channel(4);
    let err_g2 = fast_gemini
        .stream_chat(&req_g2, CancellationToken::new(), tx4)
        .await
        .unwrap_err();
    assert_eq!(err_g2.code, DuskErrorCode::NetworkTimeout);
    assert!(err_g2.retryable);
    s4.abort();
}
