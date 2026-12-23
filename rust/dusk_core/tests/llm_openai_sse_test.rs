//! Integration tests for Task V1-5:
//! Zero-dep SSE framing, `<think>` tag splitting, URL normalization, OpenAI-compatible
//! streaming via local `tokio::net::TcpListener`, HTTP error mapping, cancellation,
//! and strict API key redaction.

use std::time::Duration;

use dusk_core::domain::{DuskErrorCode, SamplingParams};
use dusk_core::engine::{AssembledMessage, PromptRole};
use dusk_core::llm::{
    normalize_openai_chat_completions_url, sanitize_secret_text, LlmProvider, LlmProviderKind,
    LlmRequest, LlmStreamChunk, OpenAiClientConfig, OpenAiCompatibleProvider, SecretApiKey,
    SplitSegment, SseParser, ThinkTagSplitter, MAX_SSE_LINE_BYTES,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const TEST_SECRET_KEY: &str = "sk-dusk-super-secret-token-99887766";

fn test_provider() -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::with_config(OpenAiClientConfig {
        connect_timeout: Duration::from_secs(5),
        chunk_timeout: Duration::from_secs(5),
        include_stream_usage: true,
        no_proxy: true,
    })
    .expect("create localhost test provider")
}

fn sample_request(base_url: String) -> LlmRequest {
    LlmRequest {
        provider: LlmProviderKind::OpenAiCompatible,
        base_url,
        api_key: SecretApiKey::new(TEST_SECRET_KEY),
        model_id: "dusk-test-model".to_owned(),
        messages: vec![
            AssembledMessage {
                role: PromptRole::System,
                content: "Stay in character.".to_owned(),
                source_tag: "main_system".to_owned(),
            },
            AssembledMessage {
                role: PromptRole::User,
                content: "Hello tavern!".to_owned(),
                source_tag: "chat_history".to_owned(),
            },
        ],
        sampling: SamplingParams {
            temperature: Some(0.7),
            top_p: Some(0.9),
            top_k: Some(40), // non-OpenAI param: must be filtered out
            min_p: Some(0.05),
            frequency_penalty: Some(0.1),
            presence_penalty: Some(0.2),
            repetition_penalty: Some(1.1),
            stop_sequences: vec!["###".to_owned()],
        },
        max_response_tokens: 256,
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
fn sse_parser_handles_fragmented_chunks_crlf_utf8_multiline_and_comments() {
    let mut parser = SseParser::new();

    // Feed BOM, keep-alive comment, multi-line UTF-8 data with CRLF split across chunks,
    // and an event split mid-UTF-8 character ("暮" = [0xE6, 0x9A, 0xAE]).
    let full = concat!(
        "\u{FEFF}: keep-alive heartbeat\r\n",
        "event: message\r\n",
        "id: ev-1\r\n",
        "data: line1 暮光\r\n",
        "data: line2 酒馆\r\n",
        "\r\n",
        "data: [DONE]\n\n"
    );
    let raw_bytes = full.as_bytes();

    // Push 1 byte at a time to stress every possible UTF-8 and `\r` / `\n` split boundary.
    let mut events = Vec::new();
    for byte in raw_bytes {
        events.extend(parser.push_bytes(&[*byte]).expect("parse 1-byte chunk"));
    }
    events.extend(parser.finish().expect("finish parser"));

    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event.as_deref(), Some("message"));
    assert_eq!(events[0].id.as_deref(), Some("ev-1"));
    assert_eq!(events[0].data, "line1 暮光\nline2 酒馆");
    assert_eq!(events[1].data, "[DONE]");

    // Oversized single line without newline must be rejected with FormatCorrupted.
    let mut bounded = SseParser::new();
    let oversized = vec![b'a'; MAX_SSE_LINE_BYTES + 1];
    let err = bounded.push_bytes(&oversized).unwrap_err();
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err.message_key, "error.llm.sse_frame_too_large");
}

#[test]
fn think_tag_splitter_handles_cross_chunk_tags_and_trailing_fragments() {
    let mut splitter = ThinkTagSplitter::new();
    let chunks = [
        "Intro <th",
        "ink>first thought",
        "</t",
        "hink> middle <THINK>second",
        "</think> end <thi",
    ];

    let mut all = Vec::new();
    for c in chunks {
        all.extend(splitter.push(c));
    }
    all.extend(splitter.finish());

    let mut reasoning = String::new();
    let mut content = String::new();
    for seg in all {
        match seg {
            SplitSegment::Reasoning(s) => reasoning.push_str(&s),
            SplitSegment::Content(s) => content.push_str(&s),
        }
    }

    assert_eq!(reasoning, "first thoughtsecond");
    assert_eq!(content, "Intro  middle  end <thi");
}

#[test]
fn normalize_openai_base_url_handles_variants_without_duplication() {
    let cases = [
        (
            "https://api.openai.com",
            "https://api.openai.com/v1/chat/completions",
        ),
        (
            "https://api.openai.com/",
            "https://api.openai.com/v1/chat/completions",
        ),
        (
            "https://api.openai.com/v1",
            "https://api.openai.com/v1/chat/completions",
        ),
        (
            "https://api.openai.com/v1/",
            "https://api.openai.com/v1/chat/completions",
        ),
        (
            "https://api.openai.com/v1/chat/completions",
            "https://api.openai.com/v1/chat/completions",
        ),
        (
            "https://open.bigmodel.cn/api/paas/v4/",
            "https://open.bigmodel.cn/api/paas/v4/chat/completions",
        ),
        (
            "https://proxy.example.com/openai?api-version=2024-06-01",
            "https://proxy.example.com/openai/v1/chat/completions?api-version=2024-06-01",
        ),
    ];

    for (input, expected) in cases {
        let got = normalize_openai_chat_completions_url(input).expect("valid url");
        assert_eq!(got.as_str(), expected, "input={input}");
    }

    assert_eq!(
        normalize_openai_chat_completions_url("   ")
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );
    assert_eq!(
        normalize_openai_chat_completions_url("ftp://example.com/v1")
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );
}

#[tokio::test]
async fn openai_sse_reassembles_fragmented_reasoning_think_tags_and_usage() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local mock server");
    let addr = listener.local_addr().expect("local addr");
    let (req_tx, req_rx) = oneshot::channel::<String>();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept client");
        let raw_req = read_http_request(&mut socket).await;
        let _ = req_tx.send(raw_req);

        let header = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream; charset=utf-8\r\n",
            "Cache-Control: no-cache\r\n",
            "Connection: close\r\n",
            "\r\n"
        );
        socket.write_all(header.as_bytes()).await.unwrap();

        // Fragmented SSE frames exercising `delta.reasoning_content`, split `<think>` tags,
        // UTF-8 multi-byte characters, usage event, and `[DONE]`.
        let frames: &[&[u8]] = &[
            b": ping\r\n\r\n",
            b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Step 1: \"}}]}\r",
            b"\n\r\n",
            b"data: {\"choices\":[{\"delta\":{\"content\":\"<thi\"}}]}\n\n",
            b"data: {\"choices\":[{\"delta\":{\"content\":\"nk>Step 2</th\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"ink>欢迎来到暮光酒馆！\"}}]}\n\n"
                .as_bytes(),
            b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":42,\"completion_tokens\":19}}\n\n",
            b"data: [DONE]\n\n",
        ];

        for frame in frames {
            socket.write_all(frame).await.unwrap();
            socket.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });

    let provider = test_provider();
    let req = sample_request(format!("http://{addr}/v1/"));
    let (tx, mut rx) = mpsc::channel(32);
    let cancel = CancellationToken::new();

    provider
        .stream_chat(&req, cancel, tx)
        .await
        .expect("stream_chat succeeds");
    server.await.expect("server completes cleanly");

    // Verify outbound HTTP request line, Authorization header, and filtered JSON body.
    let raw_req = req_rx.await.expect("captured request");
    assert!(raw_req.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
    let lower_headers = raw_req.to_ascii_lowercase();
    assert!(lower_headers.contains(&format!(
        "authorization: bearer {}",
        TEST_SECRET_KEY.to_ascii_lowercase()
    )));

    let body_start = raw_req.find("\r\n\r\n").expect("header terminator") + 4;
    let body_json: Value = serde_json::from_str(&raw_req[body_start..]).expect("valid JSON body");
    assert_eq!(body_json["model"], "dusk-test-model");
    assert_eq!(body_json["stream"], true);
    assert_eq!(body_json["max_tokens"], 256);
    assert_eq!(body_json["temperature"], 0.7);
    assert_eq!(body_json["top_p"], 0.9);
    assert_eq!(body_json["stop"][0], "###");
    assert!(
        body_json.get("top_k").is_none(),
        "non-OpenAI sampling keys must not be sent"
    );
    assert!(body_json.get("min_p").is_none());

    let mut reasoning = String::new();
    let mut content = String::new();
    let mut usage = None;
    let mut done_count = 0usize;

    while let Some(chunk) = rx.recv().await {
        match chunk {
            LlmStreamChunk::ReasoningDelta(r) => reasoning.push_str(&r),
            LlmStreamChunk::ContentDelta(c) => content.push_str(&c),
            LlmStreamChunk::Usage {
                prompt_tokens,
                completion_tokens,
            } => usage = Some((prompt_tokens, completion_tokens)),
            LlmStreamChunk::Done => done_count += 1,
        }
    }

    assert_eq!(reasoning, "Step 1: Step 2");
    assert_eq!(content, "欢迎来到暮光酒馆！");
    assert_eq!(usage, Some((42, 19)));
    assert_eq!(done_count, 1);
}

#[tokio::test]
async fn openai_http_errors_map_status_codes_and_redact_api_key() {
    // Debug formatting of LlmRequest / SecretApiKey must never reveal the plaintext key.
    let debug_dump = format!("{:?}", sample_request("http://127.0.0.1:9".to_owned()));
    assert!(!debug_dump.contains(TEST_SECRET_KEY));
    assert!(debug_dump.contains("[REDACTED]"));

    let test_cases = [
        (
            401u16,
            format!(
                "{{\"error\":{{\"message\":\"Invalid key {TEST_SECRET_KEY} in Authorization: Bearer {TEST_SECRET_KEY}\"}}}}"
            ),
            DuskErrorCode::AuthFailed,
            false,
        ),
        (
            429u16,
            format!("Rate limited for Bearer {TEST_SECRET_KEY}"),
            DuskErrorCode::RateLimited,
            true,
        ),
        (
            503u16,
            "Upstream temporarily overloaded".to_owned(),
            DuskErrorCode::ProviderError,
            true,
        ),
    ];

    for (status, body, expected_code, expected_retryable) in test_cases {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let body_clone = body.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut socket).await;
            let resp = format!(
                "HTTP/1.1 {status} ERR\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_clone.len(),
                body_clone
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let provider = test_provider();
        let req = sample_request(format!("http://{addr}"));
        let (tx, _rx) = mpsc::channel(8);
        let err = provider
            .stream_chat(&req, CancellationToken::new(), tx)
            .await
            .expect_err("non-2xx must fail");
        server.await.unwrap();

        assert_eq!(err.code, expected_code, "status={status}");
        assert_eq!(err.retryable, expected_retryable, "status={status}");
        assert!(
            !err.detail.contains(TEST_SECRET_KEY),
            "API key leaked into error detail: {}",
            err.detail
        );
        assert!(
            !err.to_string().contains(TEST_SECRET_KEY),
            "API key leaked into Display: {err}"
        );
    }

    // Verify helper redacts query key params and x-api-key headers as well.
    let key = SecretApiKey::new(TEST_SECRET_KEY);
    let cleaned = sanitize_secret_text(
        "https://host/v1?key=abc123&x=1\nx-api-key: secret-hdr-val\nBearer tok_999",
        &key,
    );
    assert!(!cleaned.contains("abc123"));
    assert!(!cleaned.contains("secret-hdr-val"));
    assert!(!cleaned.contains("tok_999"));
}

#[tokio::test]
async fn openai_mid_stream_cancellation_aborts_immediately_without_key_leak() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (disconnect_tx, disconnect_rx) = oneshot::channel::<()>();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;

        let initial = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"First chunk\"}}]}\n\n"
        );
        socket.write_all(initial.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();

        // Wait for the client to drop the TCP connection upon cancellation.
        let mut probe = [0u8; 16];
        let _ = tokio::time::timeout(Duration::from_secs(3), socket.read(&mut probe)).await;
        let _ = disconnect_tx.send(());
    });

    let provider = test_provider();
    let req = sample_request(format!("http://{addr}"));
    let (tx, mut rx) = mpsc::channel(16);
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();

    let client_handle = tokio::spawn(async move { provider.stream_chat(&req, cancel, tx).await });

    // Receive the first chunk, then immediately cancel the stream.
    let first = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("receive first chunk promptly")
        .expect("stream yielded first chunk");
    assert_eq!(
        first,
        LlmStreamChunk::ContentDelta("First chunk".to_owned())
    );

    cancel_trigger.cancel();

    let result = tokio::time::timeout(Duration::from_secs(2), client_handle)
        .await
        .expect("stream must abort promptly after cancellation")
        .expect("task did not panic");

    let err = result.expect_err("cancelled stream must return Cancelled error");
    assert_eq!(err.code, DuskErrorCode::Cancelled);
    assert!(!err.detail.contains(TEST_SECRET_KEY));

    // Must not emit `Done` after cancellation.
    let remaining: Vec<LlmStreamChunk> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(!remaining.contains(&LlmStreamChunk::Done));

    // Confirm TCP stream was closed by the client promptly.
    tokio::time::timeout(Duration::from_secs(2), disconnect_rx)
        .await
        .expect("server observes TCP disconnect")
        .unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn openai_handles_eof_without_done_and_inline_error_event() {
    // 1. Stream closes cleanly without `[DONE]` -> trailing buffer flushes and single `Done` emitted.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "Content-Type: text/event-stream\r\n",
            "Connection: close\r\n",
            "\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Final without done\"}}]}"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let provider = test_provider();
    let req = sample_request(format!("http://{addr}"));
    let (tx, mut rx) = mpsc::channel(8);
    provider
        .stream_chat(&req, CancellationToken::new(), tx)
        .await
        .expect("EOF without [DONE] completes cleanly");
    server.await.unwrap();

    let mut chunks = Vec::new();
    while let Some(c) = rx.recv().await {
        chunks.push(c);
    }
    assert_eq!(
        chunks,
        vec![
            LlmStreamChunk::ContentDelta("Final without done".to_owned()),
            LlmStreamChunk::Done,
        ]
    );

    // 2. HTTP 200 inline JSON `{"error": ...}` maps to error and redacts API key.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let server2 = tokio::spawn(async move {
        let (mut socket, _) = listener2.accept().await.unwrap();
        let _ = read_http_request(&mut socket).await;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {{\"error\":{{\"code\":429,\"message\":\"Quota exceeded for {TEST_SECRET_KEY}\"}}}}\n\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let req2 = sample_request(format!("http://{addr2}"));
    let (tx2, _rx2) = mpsc::channel(8);
    let err = provider
        .stream_chat(&req2, CancellationToken::new(), tx2)
        .await
        .expect_err("inline error frame must fail");
    server2.await.unwrap();

    assert_eq!(err.code, DuskErrorCode::RateLimited);
    assert!(err.retryable);
    assert!(!err.detail.contains(TEST_SECRET_KEY));
}
