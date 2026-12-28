//! Integration tests for LLM model discovery, API key verification, and Hitokoto quote fetching.

use dusk_core::domain::DuskErrorCode;
use dusk_core::llm::{
    fetch_hitokoto_from_url, list_provider_models_with_config, normalize_claude_models_url,
    normalize_gemini_generate_url, normalize_gemini_models_url, normalize_openai_models_url,
    verify_provider_connection_with_config, DiscoveryClientConfig, LlmProviderKind,
    ProviderProbeRequest, ProviderVerifyMode, SecretApiKey,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const SECRET_KEY: &str = "sk-verify-secret-key-do-not-leak-889900";

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;

    loop {
        let n = socket.read(&mut tmp).await.expect("read request");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);

        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines() {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_length = v.trim().parse::<usize>().unwrap_or(0);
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

fn local_test_config() -> DiscoveryClientConfig {
    DiscoveryClientConfig {
        no_proxy: true,
        ..DiscoveryClientConfig::default()
    }
}

#[test]
fn normalizes_models_and_verify_urls_cleanly() {
    assert_eq!(
        normalize_openai_models_url("https://api.openai.com")
            .unwrap()
            .as_str(),
        "https://api.openai.com/v1/models"
    );
    assert_eq!(
        normalize_openai_models_url("https://open.bigmodel.cn/api/paas/v4/")
            .unwrap()
            .as_str(),
        "https://open.bigmodel.cn/api/paas/v4/models"
    );
    assert_eq!(
        normalize_openai_models_url("https://api.example.com/v1/chat/completions")
            .unwrap()
            .as_str(),
        "https://api.example.com/v1/models"
    );

    assert_eq!(
        normalize_gemini_models_url("https://generativelanguage.googleapis.com", None)
            .unwrap()
            .as_str(),
        "https://generativelanguage.googleapis.com/v1beta/models?pageSize=200"
    );
    assert_eq!(
        normalize_gemini_generate_url(
            "https://generativelanguage.googleapis.com",
            "models/gemini-2.5-flash"
        )
        .unwrap()
        .as_str(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
    );
    assert_eq!(
        normalize_gemini_models_url("https://generativelanguage.googleapis.com?key=abc", None)
            .unwrap_err()
            .code,
        DuskErrorCode::InvalidInput
    );

    assert_eq!(
        normalize_claude_models_url("https://api.anthropic.com", None)
            .unwrap()
            .as_str(),
        "https://api.anthropic.com/v1/models?limit=100"
    );
}

#[tokio::test]
async fn openai_lists_models_verifies_completion_with_fallback_and_redacts_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 1. GET /v1/models
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.starts_with("GET /v1/models "));
            assert!(req.contains(&format!("authorization: Bearer {SECRET_KEY}")));
            let body = r#"{"data":[{"id":"gpt-4o-mini","owned_by":"openai"},{"id":"deepseek-chat","owned_by":"deepseek"},{"id":"gpt-4o-mini"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
        // 2. POST /v1/chat/completions -> first rejects max_tokens, expects max_completion_tokens retry
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.contains("\"max_tokens\":16"));
            let body = r#"{"error":{"message":"Use max_completion_tokens instead of max_tokens"}}"#;
            let resp = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.contains("\"max_completion_tokens\":16"));
            let body =
                r#"{"id":"cmpl-1","choices":[{"message":{"role":"assistant","content":"pong"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
        // 3. POST /v1/chat/completions -> 401 leaking key in body must be redacted
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = read_request(&mut sock).await;
            let body = format!(r#"{{"error":{{"message":"Invalid key {SECRET_KEY}"}}}}"#);
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let cfg = local_test_config();
    let list_res = list_provider_models_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::OpenAiCompatible,
            base_url: format!("http://{addr}/v1"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: None,
        },
        &cfg,
    )
    .await
    .expect("list openai models");
    assert_eq!(list_res.models.len(), 2);
    assert_eq!(list_res.models[0].id, "deepseek-chat");
    assert_eq!(list_res.models[1].id, "gpt-4o-mini");

    let verify_ok = verify_provider_connection_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::OpenAiCompatible,
            base_url: format!("http://{addr}/v1"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: Some("o3-mini".to_owned()),
        },
        &cfg,
    )
    .await
    .expect("verify with max_completion_tokens retry");
    assert!(verify_ok.ok);
    assert_eq!(verify_ok.check_mode, ProviderVerifyMode::ChatCompletion);

    let verify_err = verify_provider_connection_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::OpenAiCompatible,
            base_url: format!("http://{addr}/v1"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: Some("gpt-4o-mini".to_owned()),
        },
        &cfg,
    )
    .await
    .expect_err("401 must fail");
    assert_eq!(verify_err.code, DuskErrorCode::AuthFailed);
    assert!(
        !verify_err.detail.contains(SECRET_KEY),
        "error detail must never expose secret API key"
    );

    server.await.unwrap();
}

#[tokio::test]
async fn gemini_and_claude_list_models_and_verify() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        // 1. Gemini models (filtered to generateContent)
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.starts_with("GET /v1beta/models?pageSize=200 "));
            assert!(req.contains(&format!("x-goog-api-key: {SECRET_KEY}")));
            let body = r#"{"models":[{"name":"models/gemini-2.5-flash","displayName":"Gemini 2.5 Flash","supportedGenerationMethods":["generateContent"]},{"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
        // 2. Gemini verify generateContent
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.starts_with("POST /v1beta/models/gemini-2.5-flash:generateContent "));
            let body = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"pong"}]}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
        // 3. Claude models (no model_id verify fallback -> ModelsEndpoint)
        {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            assert!(req.starts_with("GET /v1/models?limit=100 "));
            assert!(req.contains(&format!("x-api-key: {SECRET_KEY}")));
            assert!(req.contains("anthropic-version: 2023-06-01"));
            let body = r#"{"data":[{"id":"claude-sonnet-4-20250514","display_name":"Claude Sonnet 4"}],"has_more":false}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let cfg = local_test_config();
    let gemini_models = list_provider_models_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::Gemini,
            base_url: format!("http://{addr}"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: None,
        },
        &cfg,
    )
    .await
    .expect("gemini list");
    assert_eq!(gemini_models.models.len(), 1);
    assert_eq!(gemini_models.models[0].id, "gemini-2.5-flash");
    assert_eq!(
        gemini_models.models[0].display_name.as_deref(),
        Some("Gemini 2.5 Flash")
    );

    let gemini_verify = verify_provider_connection_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::Gemini,
            base_url: format!("http://{addr}"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: Some("gemini-2.5-flash".to_owned()),
        },
        &cfg,
    )
    .await
    .expect("gemini verify");
    assert!(gemini_verify.ok);
    assert_eq!(gemini_verify.check_mode, ProviderVerifyMode::ChatCompletion);

    let claude_verify = verify_provider_connection_with_config(
        &ProviderProbeRequest {
            provider: LlmProviderKind::Claude,
            base_url: format!("http://{addr}"),
            api_key: SecretApiKey::new(SECRET_KEY),
            model_id: None,
        },
        &cfg,
    )
    .await
    .expect("claude verify via models");
    assert!(claude_verify.ok);
    assert_eq!(claude_verify.check_mode, ProviderVerifyMode::ModelsEndpoint);
    assert_eq!(claude_verify.detected_model_count, Some(1));

    server.await.unwrap();
}

#[tokio::test]
async fn hitokoto_fetcher_parses_quote_from_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let _ = read_request(&mut sock).await;
        let body = r#"{"hitokoto":"心事周而复始","from":"暮光札记","from_who":"旅人"}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let quote = fetch_hitokoto_from_url(&format!("http://{addr}/?encode=json"), true)
        .await
        .expect("fetch hitokoto");
    assert_eq!(quote.text, "心事周而复始");
    assert_eq!(quote.from.as_deref(), Some("暮光札记"));
    assert_eq!(quote.from_who.as_deref(), Some("旅人"));

    server.await.unwrap();
}
