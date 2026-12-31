//! Local HTTP mock server integration tests for WebDAV and S3 SigV4 sync backends.
//!
//! Aligned with `docs/plans/v0.3-execution-plan.md` TASK 7 test requirements.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dusk_core::domain::common::DuskErrorCode;
use dusk_core::sync::{
    build_canonical_query_string, probe_backend_capabilities, sign_aws_v4, PutCondition, S3Backend,
    S3Config, SyncBackend, SyncConcurrencyMode, WebDavAuthScheme, WebDavBackend, WebDavConfig,
};
use hmac::{Hmac, Mac};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zeroize::Zeroizing;

type ObjectStore = Arc<Mutex<BTreeMap<String, (Vec<u8>, String)>>>;

#[derive(Debug, Clone)]
struct HttpReq {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug, Clone)]
struct HttpResp {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResp {
    fn new(status: u16, reason: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            reason,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Option<HttpReq> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 256 * 1024 {
            return None;
        }
    };

    let head = std::str::from_utf8(&buf[..header_end - 4]).ok()?;
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    let mut expect_continue = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key == "expect" && val.eq_ignore_ascii_case("100-continue") {
                expect_continue = true;
            }
            headers.insert(key, val);
        }
    }

    if expect_continue {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);

    Some(HttpReq {
        method,
        path,
        query,
        headers,
        body,
    })
}

async fn write_http_response(stream: &mut TcpStream, resp: HttpResp) {
    let mut raw = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        resp.reason,
        resp.body.len()
    );
    for (k, v) in resp.headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str("\r\n");
    let _ = stream.write_all(raw.as_bytes()).await;
    if !resp.body.is_empty() {
        let _ = stream.write_all(&resp.body).await;
    }
    let _ = stream.flush().await;
}

async fn spawn_mock_server<F, Fut>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(HttpReq) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = HttpResp> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let base_url = format!("http://{addr}");
    let handler = Arc::new(handler);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                if let Some(req) = read_http_request(&mut stream).await {
                    let resp = h(req).await;
                    write_http_response(&mut stream, resp).await;
                }
            });
        }
    });

    (base_url, handle)
}

fn sha256_hex_ref(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

fn hmac_sha256_ref(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac");
    mac.update(data);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// Independent AWS SigV4 verification routine executed by the S3 mock server.
fn verify_sigv4_request(
    req: &HttpReq,
    expected_access_key: &str,
    secret_key: &str,
    region: &str,
) -> Result<(), String> {
    let auth = req
        .headers
        .get("authorization")
        .ok_or_else(|| "missing Authorization header".to_string())?;
    let amz_date = req
        .headers
        .get("x-amz-date")
        .ok_or_else(|| "missing x-amz-date header".to_string())?;
    let payload_hash = req
        .headers
        .get("x-amz-content-sha256")
        .ok_or_else(|| "missing x-amz-content-sha256 header".to_string())?;

    let expected_payload_hash = sha256_hex_ref(&req.body);
    if payload_hash != &expected_payload_hash {
        return Err(format!(
            "payload hash mismatch: got {payload_hash}, want {expected_payload_hash}"
        ));
    }

    let rest = auth
        .strip_prefix("AWS4-HMAC-SHA256 ")
        .ok_or_else(|| format!("unexpected auth scheme: {auth}"))?;
    let mut credential = None;
    let mut signed_headers = None;
    let mut signature = None;
    for part in rest.split(", ") {
        if let Some(v) = part.strip_prefix("Credential=") {
            credential = Some(v);
        } else if let Some(v) = part.strip_prefix("SignedHeaders=") {
            signed_headers = Some(v);
        } else if let Some(v) = part.strip_prefix("Signature=") {
            signature = Some(v);
        }
    }
    let credential = credential.ok_or("missing Credential")?;
    let signed_headers = signed_headers.ok_or("missing SignedHeaders")?;
    let signature = signature.ok_or("missing Signature")?;

    let date_stamp = &amz_date[..8];
    let expected_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let expected_cred = format!("{expected_access_key}/{expected_scope}");
    if credential != expected_cred {
        return Err(format!(
            "credential mismatch: got {credential}, want {expected_cred}"
        ));
    }

    let mut canon_headers = String::new();
    for hname in signed_headers.split(';') {
        let val = req
            .headers
            .get(hname)
            .ok_or_else(|| format!("signed header '{hname}' missing from request"))?;
        canon_headers.push_str(hname);
        canon_headers.push(':');
        canon_headers.push_str(val.trim());
        canon_headers.push('\n');
    }

    let canon_req = format!(
        "{}\n{}\n{}\n{canon_headers}\n{signed_headers}\n{payload_hash}",
        req.method.to_ascii_uppercase(),
        req.path,
        req.query
    );
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{expected_scope}\n{}",
        sha256_hex_ref(canon_req.as_bytes())
    );

    let k_date = hmac_sha256_ref(
        format!("AWS4{secret_key}").as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256_ref(&k_date, region.as_bytes());
    let k_service = hmac_sha256_ref(&k_region, b"s3");
    let k_signing = hmac_sha256_ref(&k_service, b"aws4_request");
    let expected_sig = hex::encode(hmac_sha256_ref(&k_signing, string_to_sign.as_bytes()));

    if signature != expected_sig {
        return Err(format!(
            "signature mismatch: got {signature}, want {expected_sig}\ncanon_req={canon_req:?}"
        ));
    }
    Ok(())
}

#[tokio::test]
async fn webdav_propfind_multi_namespace_unicode_and_base_path_strip() {
    let seen_depths = Arc::new(Mutex::new(Vec::<String>::new()));
    let depths_clone = Arc::clone(&seen_depths);

    let (base_url, handle) = spawn_mock_server(move |req: HttpReq| {
        let depths_clone = Arc::clone(&depths_clone);
        async move {
            assert_eq!(req.method, "PROPFIND");
            if let Some(d) = req.headers.get("depth") {
                depths_clone.lock().unwrap().push(d.clone());
            }
            assert_eq!(
                req.headers.get("authorization").map(String::as_str),
                Some("Basic YWxpY2U6c3VwZXItc2VjcmV0LXB3")
            );

            // Root listing with D:, d:, dav:, and default XML namespace + Chinese/space path.
            let body = if req.path == "/dav/dusk/vault/" {
                r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/dav/dusk/vault/</D:href>
    <D:propstat>
      <D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <d:response xmlns:d="DAV:">
    <d:href>/dav/dusk/vault/characters/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <response xmlns="DAV:">
    <href>/dav/dusk/vault/%E4%B8%AD%E6%96%87%20%E7%AC%94%E8%AE%B0&amp;1.json</href>
    <propstat>
      <prop>
        <resourcetype/>
        <getetag>"etag-root"</getetag>
        <getcontentlength>123</getcontentlength>
        <getlastmodified>Tue, 29 Dec 2026 06:00:00 GMT</getlastmodified>
      </prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
    <propstat>
      <prop><getetag>"wrong-404-etag"</getetag></prop>
      <status>HTTP/1.1 404 Not Found</status>
    </propstat>
  </response>
  <response xmlns="DAV:">
    <href>/dav/dusk/vault/gone-without-propstat.json</href>
    <status>HTTP/1.1 404 Not Found</status>
  </response>
  <response xmlns="DAV:">
    <href>/dav/dusk/vault_backup/escape.json</href>
    <propstat>
      <prop><resourcetype/><getcontentlength>99</getcontentlength></prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
  </response>
  <response xmlns="DAV:">
    <href>https://evil.example.com/dav/dusk/vault/spoof.json</href>
    <propstat>
      <prop><resourcetype/><getcontentlength>99</getcontentlength></prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
  </response>
</D:multistatus>"#
            } else if req.path == "/dav/dusk/vault/characters/" {
                r#"<?xml version="1.0" encoding="utf-8"?>
<dav:multistatus xmlns:dav="DAV:">
  <dav:response>
    <dav:href>/dav/dusk/vault/characters/</dav:href>
    <dav:propstat>
      <dav:prop><dav:resourcetype><dav:collection/></dav:resourcetype></dav:prop>
      <dav:status>HTTP/1.1 200 OK</dav:status>
    </dav:propstat>
  </dav:response>
  <dav:response>
    <dav:href>/dav/dusk/vault/characters/hero%201.json</dav:href>
    <dav:propstat>
      <dav:prop>
        <dav:resourcetype/>
        <dav:getetag>"etag-hero"</dav:getetag>
        <dav:getcontentlength>456</dav:getcontentlength>
      </dav:prop>
      <dav:status>HTTP/1.1 200 OK</dav:status>
    </dav:propstat>
  </dav:response>
</dav:multistatus>"#
            } else {
                return HttpResp::new(404, "Not Found", "");
            };

            HttpResp::new(207, "Multi-Status", body)
                .with_header("Content-Type", "application/xml; charset=utf-8")
        }
    })
    .await;

    let backend = WebDavBackend::with_no_proxy(
        WebDavConfig {
            base_url: format!("{base_url}/dav"),
            root_prefix: "dusk".to_string(),
            username: "alice".to_string(),
            auth_scheme: WebDavAuthScheme::Basic,
            max_concurrency: 2,
            timeout_secs: 10,
        },
        Zeroizing::new("super-secret-pw".to_string()),
        true,
    )
    .expect("build webdav");

    // Debug output must never leak password.
    let dbg = format!("{backend:?}");
    assert!(!dbg.contains("super-secret-pw"));
    assert!(dbg.contains("[REDACTED]"));

    let entries = backend.list("vault").await.expect("list");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "vault/characters/hero 1.json");
    assert_eq!(entries[0].etag.as_deref(), Some("\"etag-hero\""));
    assert_eq!(entries[0].size_bytes, 456);
    assert_eq!(entries[1].path, "vault/中文 笔记&1.json");
    assert_eq!(entries[1].etag.as_deref(), Some("\"etag-root\""));
    assert_eq!(entries[1].size_bytes, 123);

    let depths = seen_depths.lock().unwrap().clone();
    assert!(depths.len() >= 2);
    assert!(depths.iter().all(|d| d == "1"));

    handle.abort();
}

#[tokio::test]
async fn webdav_rejects_percent_encoded_traversal_in_href() {
    let (base_url, handle) = spawn_mock_server(|_req: HttpReq| async move {
        let body = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/vault/%2e%2e/etc/passwd</D:href>
    <D:propstat>
      <D:prop><D:resourcetype/><D:getcontentlength>10</D:getcontentlength></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;
        HttpResp::new(207, "Multi-Status", body)
    })
    .await;

    let backend = WebDavBackend::with_no_proxy(
        WebDavConfig {
            base_url,
            root_prefix: String::new(),
            username: "u".to_string(),
            auth_scheme: WebDavAuthScheme::Basic,
            max_concurrency: 2,
            timeout_secs: 10,
        },
        Zeroizing::new("pw".to_string()),
        true,
    )
    .expect("build");

    let err = backend.list("vault").await.expect_err("must reject %2e%2e");
    assert_eq!(err.code, DuskErrorCode::InvalidInput);

    handle.abort();
}

#[tokio::test]
async fn webdav_mkcol_caching_concurrency_limit_and_429_retry() {
    let mkcol_paths = Arc::new(Mutex::new(Vec::<String>::new()));
    let put_attempts = Arc::new(AtomicUsize::new(0));
    let active_in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));

    let mkcol_c = Arc::clone(&mkcol_paths);
    let attempts_c = Arc::clone(&put_attempts);
    let active_c = Arc::clone(&active_in_flight);
    let max_c = Arc::clone(&max_in_flight);

    let (base_url, handle) = spawn_mock_server(move |req: HttpReq| {
        let mkcol_c = Arc::clone(&mkcol_c);
        let attempts_c = Arc::clone(&attempts_c);
        let active_c = Arc::clone(&active_c);
        let max_c = Arc::clone(&max_c);
        async move {
            let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
            max_c.fetch_max(cur, Ordering::SeqCst);

            let resp = match req.method.as_str() {
                "MKCOL" => {
                    mkcol_c.lock().unwrap().push(req.path);
                    HttpResp::new(201, "Created", "")
                }
                "PUT" => {
                    let n = attempts_c.fetch_add(1, Ordering::SeqCst);
                    if n < 2 {
                        HttpResp::new(429, "Too Many Requests", "slow down")
                            .with_header("Retry-After", "0")
                    } else if req.headers.get("if-none-match").map(String::as_str) == Some("*")
                        && req.path.ends_with("conflict.json")
                    {
                        HttpResp::new(412, "Precondition Failed", "exists")
                    } else {
                        HttpResp::new(201, "Created", "")
                        // Intentionally omit ETag to exercise HEAD fallback.
                    }
                }
                "HEAD" => HttpResp::new(200, "OK", "")
                    .with_header("ETag", "\"head-etag-1\"")
                    .with_header("Content-Length", "5"),
                "GET" => {
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                    HttpResp::new(200, "OK", "hello")
                }
                "DELETE" => {
                    if req.headers.get("if-match").map(String::as_str) == Some("\"stale\"") {
                        HttpResp::new(412, "Precondition Failed", "stale")
                    } else {
                        HttpResp::new(404, "Not Found", "")
                    }
                }
                _ => HttpResp::new(405, "Method Not Allowed", ""),
            };

            active_c.fetch_sub(1, Ordering::SeqCst);
            resp
        }
    })
    .await;

    let backend = Arc::new(
        WebDavBackend::with_no_proxy(
            WebDavConfig {
                base_url,
                root_prefix: "app".to_string(),
                username: "user".to_string(),
                auth_scheme: WebDavAuthScheme::Basic,
                max_concurrency: 2,
                timeout_secs: 10,
            },
            Zeroizing::new("secret".to_string()),
            true,
        )
        .expect("build"),
    );

    // First PUT creates app/, app/vault/, app/vault/chats/, retries 429 twice, falls back to HEAD.
    let meta = backend
        .put(
            "vault/chats/a.json",
            b"hello".to_vec(),
            PutCondition::Unconditional,
        )
        .await
        .expect("put succeeds after 429 retries");
    assert_eq!(meta.etag.as_deref(), Some("\"head-etag-1\""));
    assert_eq!(
        *mkcol_paths.lock().unwrap(),
        vec!["/app/", "/app/vault/", "/app/vault/chats/"]
    );
    assert_eq!(put_attempts.load(Ordering::SeqCst), 3);

    // Second PUT into the same dir skips cached MKCOL calls and checks 412 -> SyncConflict.
    let err = backend
        .put(
            "vault/chats/conflict.json",
            b"hello".to_vec(),
            PutCondition::IfNoneMatchAny,
        )
        .await
        .expect_err("412 must map to SyncConflict");
    assert_eq!(err.code, DuskErrorCode::SyncConflict);
    assert_eq!(mkcol_paths.lock().unwrap().len(), 3);

    // DELETE 412 -> SyncConflict; DELETE 404 -> Ok(())
    let del_err = backend
        .delete("vault/chats/a.json", Some("\"stale\""))
        .await
        .expect_err("412 delete");
    assert_eq!(del_err.code, DuskErrorCode::SyncConflict);
    backend
        .delete("vault/chats/missing.json", None)
        .await
        .expect("404 delete idempotent");

    // Verify Semaphore caps concurrency at 2 across 6 simultaneous GETs.
    let mut joins = Vec::new();
    for _ in 0..6 {
        let b = Arc::clone(&backend);
        joins.push(tokio::spawn(
            async move { b.get("vault/chats/a.json").await },
        ));
    }
    for j in joins {
        assert_eq!(j.await.unwrap().unwrap(), b"hello".to_vec());
    }
    assert!(
        max_in_flight.load(Ordering::SeqCst) <= 2,
        "observed concurrency {} > 2",
        max_in_flight.load(Ordering::SeqCst)
    );

    handle.abort();
}

#[tokio::test]
async fn s3_sigv4_verification_path_style_and_virtual_host_style() {
    let secret = "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY";
    let access_key = "AKIAIOSFODNN7EXAMPLE";
    let region = "us-east-1";

    // 1. Verify canonical query sorting and RFC 3986 encoding (space => %20, never +).
    let canon_q = build_canonical_query_string(&[
        ("prefix".to_string(), "vault/中文 笔记".to_string()),
        ("list-type".to_string(), "2".to_string()),
        ("a b".to_string(), "c~d_e-f.g".to_string()),
    ]);
    assert_eq!(
        canon_q,
        "a%20b=c~d_e-f.g&list-type=2&prefix=vault%2F%E4%B8%AD%E6%96%87%20%E7%AC%94%E8%AE%B0"
    );

    // 2. Verify virtual-host-style target URL, Host header, and SigV4 output directly.
    let vhost_backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: "https://s3.us-east-1.amazonaws.com".to_string(),
            region: region.to_string(),
            bucket: "my-dusk-bucket".to_string(),
            root_prefix: "sync root".to_string(),
            access_key_id: access_key.to_string(),
            path_style: false,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("vhost backend");
    let (vurl, vuri, vhost) = vhost_backend
        .build_target_url_and_host(Some("sync root/vault/file name.json"))
        .expect("vhost target");
    assert_eq!(vhost, "my-dusk-bucket.s3.us-east-1.amazonaws.com");
    assert_eq!(vuri, "/sync%20root/vault/file%20name.json");
    assert_eq!(
        vurl.as_str(),
        "https://my-dusk-bucket.s3.us-east-1.amazonaws.com/sync%20root/vault/file%20name.json"
    );

    let ts: Timestamp = "2026-12-29T06:15:30Z".parse().expect("ts");
    let sig = sign_aws_v4(
        "PUT",
        &vuri,
        "",
        &[
            ("host".to_string(), vhost.clone()),
            ("if-none-match".to_string(), "*".to_string()),
        ],
        b"payload",
        access_key,
        secret,
        region,
        "s3",
        ts,
    );
    assert_eq!(sig.amz_date, "20261229T061530Z");
    assert_eq!(
        sig.signed_headers,
        "host;if-none-match;x-amz-content-sha256;x-amz-date"
    );
    let check_req = HttpReq {
        method: "PUT".to_string(),
        path: vuri,
        query: String::new(),
        headers: HashMap::from([
            ("host".to_string(), vhost),
            ("if-none-match".to_string(), "*".to_string()),
            ("x-amz-date".to_string(), sig.amz_date.clone()),
            (
                "x-amz-content-sha256".to_string(),
                sig.payload_sha256.clone(),
            ),
            ("authorization".to_string(), sig.authorization.clone()),
        ]),
        body: b"payload".to_vec(),
    };
    verify_sigv4_request(&check_req, access_key, secret, region)
        .expect("virtual-host SigV4 must verify");

    // 3. Live HTTP round-trip verification for path-style S3Backend + pagination + redacted Debug.
    let store: ObjectStore = Arc::new(Mutex::new(BTreeMap::new()));
    let store_c = Arc::clone(&store);
    let verify_errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let errs_c = Arc::clone(&verify_errors);

    let (base_url, handle) = spawn_mock_server(move |req: HttpReq| {
        let store_c = Arc::clone(&store_c);
        let errs_c = Arc::clone(&errs_c);
        async move {
            if let Err(e) = verify_sigv4_request(&req, access_key, secret, region) {
                errs_c.lock().unwrap().push(e);
                return HttpResp::new(
                    403,
                    "Forbidden",
                    "<Error><Code>SignatureDoesNotMatch</Code></Error>",
                );
            }

            if req.method == "PUT" {
                let mut map = store_c.lock().unwrap();
                if req.headers.get("if-none-match").map(String::as_str) == Some("*")
                    && map.contains_key(&req.path)
                {
                    return HttpResp::new(412, "Precondition Failed", "");
                }
                if let Some(expected) = req.headers.get("if-match") {
                    match map.get(&req.path) {
                        Some((_, cur)) if cur == expected => {}
                        _ => return HttpResp::new(412, "Precondition Failed", ""),
                    }
                }
                let etag = format!("\"{}\"", &sha256_hex_ref(&req.body)[..12]);
                map.insert(req.path, (req.body, etag.clone()));
                return HttpResp::new(200, "OK", "").with_header("ETag", etag);
            }

            if req.method == "GET" && req.query.contains("list-type=2") {
                if !req.query.contains("continuation-token=page2") {
                    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>page2</NextContinuationToken>
  <Contents>
    <Key>dusk/</Key>
    <ETag>"dir"</ETag>
    <Size>0</Size>
  </Contents>
  <Contents>
    <Key>dusk/vault/a.json</Key>
    <ETag>"etag-a"</ETag>
    <Size>11</Size>
    <LastModified>2026-12-29T06:00:00.000Z</LastModified>
  </Contents>
</ListBucketResult>"#;
                    return HttpResp::new(200, "OK", xml);
                } else {
                    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <IsTruncated>false</IsTruncated>
  <Contents>
    <Key>dusk/vault/b&amp;2.json</Key>
    <ETag>"etag-b"</ETag>
    <Size>22</Size>
  </Contents>
</ListBucketResult>"#;
                    return HttpResp::new(200, "OK", xml);
                }
            }

            if req.method == "GET" {
                let map = store_c.lock().unwrap();
                return match map.get(&req.path) {
                    Some((bytes, etag)) => {
                        HttpResp::new(200, "OK", bytes.clone()).with_header("ETag", etag.clone())
                    }
                    None => HttpResp::new(404, "Not Found", ""),
                };
            }

            HttpResp::new(404, "Not Found", "")
        }
    })
    .await;

    // Debug must never reveal secret_access_key or access_key_id.
    let cfg = S3Config {
        endpoint: base_url,
        region: region.to_string(),
        bucket: "test-bucket".to_string(),
        root_prefix: "dusk".to_string(),
        access_key_id: access_key.to_string(),
        path_style: true,
        timeout_secs: 10,
    };
    let cfg_dbg = format!("{cfg:?}");
    assert!(!cfg_dbg.contains(access_key));
    assert!(cfg_dbg.contains("[REDACTED]"));

    let backend = S3Backend::with_no_proxy(cfg, Zeroizing::new(secret.to_string()), true)
        .expect("s3 backend");

    let dbg = format!("{backend:?}");
    assert!(!dbg.contains(secret));
    assert!(!dbg.contains(access_key));
    assert!(dbg.contains("[REDACTED]"));

    let meta = backend
        .put(
            "vault/item 1.json",
            b"{\"ok\":true}".to_vec(),
            PutCondition::IfNoneMatchAny,
        )
        .await
        .expect("put");
    assert!(meta.etag.is_some());
    assert_eq!(
        backend.get("vault/item 1.json").await.expect("get"),
        b"{\"ok\":true}".to_vec()
    );

    let listed = backend.list("vault").await.expect("paginated list");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].path, "vault/a.json");
    assert_eq!(listed[1].path, "vault/b&2.json");

    assert!(
        verify_errors.lock().unwrap().is_empty(),
        "SigV4 verification errors: {:?}",
        *verify_errors.lock().unwrap()
    );

    handle.abort();
}

#[tokio::test]
async fn s3_probe_native_cas_and_oss_downgrade_end_to_end() {
    let secret = "secret-key-for-probe";
    let access_key = "AKPROBE";
    let region = "auto";

    // A. Standard S3 mock supporting strong ETags + If-None-Match + If-Match.
    let std_store: ObjectStore = Arc::new(Mutex::new(BTreeMap::new()));
    let std_seq = Arc::new(AtomicUsize::new(0));
    let s1 = Arc::clone(&std_store);
    let q1 = Arc::clone(&std_seq);

    let (std_url, std_handle) = spawn_mock_server(move |req: HttpReq| {
        let s1 = Arc::clone(&s1);
        let q1 = Arc::clone(&q1);
        async move {
            if verify_sigv4_request(&req, access_key, secret, region).is_err() {
                return HttpResp::new(403, "Forbidden", "");
            }
            match req.method.as_str() {
                "PUT" => {
                    let mut map = s1.lock().unwrap();
                    if req.headers.get("if-none-match").map(String::as_str) == Some("*")
                        && map.contains_key(&req.path)
                    {
                        return HttpResp::new(412, "Precondition Failed", "");
                    }
                    if let Some(expect) = req.headers.get("if-match") {
                        match map.get(&req.path) {
                            Some((_, cur)) if cur == expect => {}
                            _ => return HttpResp::new(412, "Precondition Failed", ""),
                        }
                    }
                    let rev = q1.fetch_add(1, Ordering::SeqCst) + 1;
                    let etag = format!("\"s3-etag-{rev}\"");
                    map.insert(req.path, (req.body, etag.clone()));
                    HttpResp::new(200, "OK", "").with_header("ETag", etag)
                }
                "DELETE" => {
                    let mut map = s1.lock().unwrap();
                    if map.remove(&req.path).is_some() {
                        HttpResp::new(204, "No Content", "")
                    } else {
                        HttpResp::new(404, "Not Found", "")
                    }
                }
                _ => HttpResp::new(404, "Not Found", ""),
            }
        }
    })
    .await;

    let std_backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: std_url,
            region: region.to_string(),
            bucket: "cas-bucket".to_string(),
            root_prefix: String::new(),
            access_key_id: access_key.to_string(),
            path_style: true,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("std s3");

    let std_report = probe_backend_capabilities(&std_backend, "dev1")
        .await
        .expect("probe std s3");
    assert_eq!(std_report.recommended_mode, SyncConcurrencyMode::NativeCas);
    assert!(std_report.supports_strong_etag);
    assert!(std_report.supports_if_none_match);
    assert!(std_report.supports_if_match);
    assert!(std_store.lock().unwrap().is_empty(), "probe object cleaned");
    std_handle.abort();

    // B. Simulated Aliyun OSS mock: rejects conditional PutObject with 400 InvalidArgument.
    let oss_store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
    let o1 = Arc::clone(&oss_store);

    let (oss_url, oss_handle) = spawn_mock_server(move |req: HttpReq| {
        let o1 = Arc::clone(&o1);
        async move {
            if verify_sigv4_request(&req, access_key, secret, region).is_err() {
                return HttpResp::new(403, "Forbidden", "");
            }
            match req.method.as_str() {
                "PUT" => {
                    if req.headers.contains_key("if-none-match")
                        || req.headers.contains_key("if-match")
                    {
                        return HttpResp::new(
                            400,
                            "Bad Request",
                            "<Error><Code>InvalidArgument</Code><Message>conditional header unsupported</Message></Error>",
                        );
                    }
                    o1.lock().unwrap().insert(req.path, req.body);
                    HttpResp::new(200, "OK", "").with_header("ETag", "\"oss-etag-1\"")
                }
                "DELETE" => {
                    o1.lock().unwrap().remove(&req.path);
                    HttpResp::new(204, "No Content", "")
                }
                _ => HttpResp::new(404, "Not Found", ""),
            }
        }
    })
    .await;

    let oss_backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: oss_url,
            region: region.to_string(),
            bucket: "oss-bucket".to_string(),
            root_prefix: String::new(),
            access_key_id: access_key.to_string(),
            path_style: true,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("oss s3");

    let oss_report = probe_backend_capabilities(&oss_backend, "dev2")
        .await
        .expect("probe oss");
    assert_eq!(
        oss_report.recommended_mode,
        SyncConcurrencyMode::ImmutableManifestLog
    );
    assert!(!oss_report.supports_if_none_match);
    assert!(!oss_report.supports_if_match);
    assert!(oss_store.lock().unwrap().is_empty(), "oss probe cleaned");
    oss_handle.abort();
}

#[tokio::test]
async fn webdav_rate_limit_exhaustion_and_error_redaction() {
    let secret = "wd-top-secret-999";
    let (base_url, handle) = spawn_mock_server(move |_req: HttpReq| async move {
        HttpResp::new(
            429,
            "Too Many Requests",
            format!("rate limited for password={secret} Authorization: Basic leaked"),
        )
        .with_header("Retry-After", "0")
    })
    .await;

    let backend = WebDavBackend::with_no_proxy(
        WebDavConfig {
            base_url,
            root_prefix: String::new(),
            username: "u".to_string(),
            auth_scheme: WebDavAuthScheme::Basic,
            max_concurrency: 2,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("build");

    let err = backend
        .get("vault/a.json")
        .await
        .expect_err("must rate limit");
    assert_eq!(err.code, DuskErrorCode::RateLimited);
    assert!(
        !err.detail.contains(secret),
        "secret leaked: {}",
        err.detail
    );
    assert!(
        !err.detail.contains("leaked"),
        "Authorization leaked: {}",
        err.detail
    );

    handle.abort();
}

#[tokio::test]
async fn s3_auth_failed_redaction_and_repeated_continuation_token() {
    let secret = "s3-top-secret-xyz";
    let access_key = "AKTEST";

    // A. 403 error body echoing secret must be redacted.
    let (auth_url, auth_handle) = spawn_mock_server(move |_req: HttpReq| async move {
        HttpResp::new(
            403,
            "Forbidden",
            format!("Signature mismatch secret={secret} Credential={access_key}/20261229/auto/s3/aws4_request"),
        )
    })
    .await;

    let auth_backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: auth_url,
            region: "auto".to_string(),
            bucket: "b".to_string(),
            root_prefix: String::new(),
            access_key_id: access_key.to_string(),
            path_style: true,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("build");

    let err = auth_backend
        .get("vault/a.json")
        .await
        .expect_err("403 must fail");
    assert_eq!(err.code, DuskErrorCode::AuthFailed);
    assert!(
        !err.detail.contains(secret),
        "secret leaked: {}",
        err.detail
    );
    assert!(
        !err.detail.contains(access_key),
        "access_key leaked: {}",
        err.detail
    );
    auth_handle.abort();

    // B. Repeated NextContinuationToken must error instead of looping forever.
    let (loop_url, loop_handle) = spawn_mock_server(move |_req: HttpReq| async move {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>stuck-token</NextContinuationToken>
</ListBucketResult>"#;
        HttpResp::new(200, "OK", xml)
    })
    .await;

    let loop_backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: loop_url,
            region: "auto".to_string(),
            bucket: "b".to_string(),
            root_prefix: String::new(),
            access_key_id: access_key.to_string(),
            path_style: true,
            timeout_secs: 10,
        },
        Zeroizing::new(secret.to_string()),
        true,
    )
    .expect("build");

    let err = loop_backend
        .list("vault")
        .await
        .expect_err("repeated token must fail");
    assert_eq!(err.code, DuskErrorCode::ProviderError);
    assert!(err.detail.contains("repeated NextContinuationToken"));
    loop_handle.abort();
}

#[test]
fn s3_sigv4_matches_official_aws_doc_vector_and_rejects_bad_endpoints() {
    // Public AWS S3 SigV4 documentation GET Object vector.
    let ts: Timestamp = "2013-05-24T00:00:00Z".parse().expect("ts");
    let sig = sign_aws_v4(
        "GET",
        "/test.txt",
        "",
        &[
            (
                "Host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("Range".to_string(), "bytes=0-9".to_string()),
        ],
        b"",
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "us-east-1",
        "s3",
        ts,
    );
    assert_eq!(
        sig.signature,
        "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
    );

    // Duplicate header names are comma-joined in canonical headers.
    let dup = sign_aws_v4(
        "GET",
        "/test.txt",
        "",
        &[
            (
                "Host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("X-Custom".to_string(), "v1".to_string()),
            ("x-custom".to_string(), "v2".to_string()),
        ],
        b"",
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "us-east-1",
        "s3",
        ts,
    );
    assert!(dup.canonical_request.contains("x-custom:v1,v2\n"));

    // Virtual-host style rejects IP literals with clear endpoint error.
    let ip_err = S3Backend::with_no_proxy(
        S3Config {
            endpoint: "http://127.0.0.1:9000".to_string(),
            region: "auto".to_string(),
            bucket: "b".to_string(),
            root_prefix: String::new(),
            access_key_id: "AK".to_string(),
            path_style: false,
            timeout_secs: 5,
        },
        Zeroizing::new("SK".to_string()),
        true,
    )
    .expect_err("IP endpoint with virtual-host style must fail");
    assert_eq!(ip_err.code, DuskErrorCode::InvalidInput);
    assert_eq!(ip_err.message_key, "error.sync.invalid_endpoint");

    // Base URL validation rejects userinfo, query strings, and fragments.
    for bad in [
        "https://user:pass@example.com/dav",
        "https://example.com/dav?token=1",
        "https://example.com/dav#frag",
    ] {
        let err = WebDavBackend::with_no_proxy(
            WebDavConfig {
                base_url: bad.to_string(),
                ..WebDavConfig::default()
            },
            Zeroizing::new("pw".to_string()),
            true,
        )
        .expect_err("bad URL must fail");
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
    }
}

#[tokio::test]
async fn webdav_put_404_invalidates_dir_cache_and_bounds_error_body() {
    let mkcol_count = Arc::new(AtomicUsize::new(0));
    let put_count = Arc::new(AtomicUsize::new(0));
    let mc = Arc::clone(&mkcol_count);
    let pc = Arc::clone(&put_count);

    let (base_url, handle) = spawn_mock_server(move |req: HttpReq| {
        let mc = Arc::clone(&mc);
        let pc = Arc::clone(&pc);
        async move {
            match req.method.as_str() {
                "MKCOL" => {
                    mc.fetch_add(1, Ordering::SeqCst);
                    HttpResp::new(201, "Created", "")
                }
                "PUT" => {
                    let n = pc.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        // First PUT succeeds and populates cache.
                        HttpResp::new(201, "Created", "").with_header("ETag", "\"e1\"")
                    } else if n == 1 {
                        // Second PUT returns 404 (server evicted dir) -> triggers cache clear & MKCOL.
                        HttpResp::new(404, "Not Found", "")
                    } else {
                        HttpResp::new(201, "Created", "").with_header("ETag", "\"e2\"")
                    }
                }
                "GET" => {
                    // Large error body (> 8 KiB) with multi-space Basic & tab Bearer tokens.
                    let big = format!(
                        "Basic  rawtok123 Bearer\ttabtok456 {}",
                        "x".repeat(32 * 1024)
                    );
                    HttpResp::new(500, "Internal Server Error", big)
                }
                _ => HttpResp::new(404, "Not Found", ""),
            }
        }
    })
    .await;

    let backend = WebDavBackend::with_no_proxy(
        WebDavConfig {
            base_url,
            root_prefix: String::new(),
            username: "alice".to_string(),
            auth_scheme: WebDavAuthScheme::Basic,
            max_concurrency: 2,
            timeout_secs: 10,
        },
        Zeroizing::new("pw123".to_string()),
        true,
    )
    .expect("build");

    backend
        .put("vault/a.json", b"1".to_vec(), PutCondition::Unconditional)
        .await
        .expect("first put");
    assert_eq!(mkcol_count.load(Ordering::SeqCst), 1);

    backend
        .put("vault/b.json", b"2".to_vec(), PutCondition::Unconditional)
        .await
        .expect("second put retries after 404");
    assert_eq!(mkcol_count.load(Ordering::SeqCst), 2);
    assert_eq!(put_count.load(Ordering::SeqCst), 3);

    let err = backend.get("vault/big-err").await.expect_err("500 fails");
    assert!(!err.detail.contains("rawtok123"));
    assert!(!err.detail.contains("tabtok456"));
    assert!(err.detail.len() < 700);

    handle.abort();
}

#[tokio::test]
async fn s3_list_segment_boundary_head_and_delete_conditions() {
    let seen_prefix = Arc::new(Mutex::new(Vec::<String>::new()));
    let sp = Arc::clone(&seen_prefix);

    let (base_url, handle) = spawn_mock_server(move |req: HttpReq| {
        let sp = Arc::clone(&sp);
        async move {
            match req.method.as_str() {
                "GET" if req.query.contains("list-type=2") => {
                    sp.lock().unwrap().push(req.query.clone());
                    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <IsTruncated>false</IsTruncated>
  <Contents><Key>dusk/vault/ok.json</Key><ETag>"e1"</ETag><Size>5</Size></Contents>
</ListBucketResult>"#;
                    HttpResp::new(200, "OK", xml)
                }
                "HEAD" if req.path.ends_with("ok.json") => HttpResp::new(200, "OK", "")
                    .with_header("ETag", "\"e1\"")
                    .with_header("Content-Length", "5"),
                "HEAD" => HttpResp::new(404, "Not Found", ""),
                "DELETE"
                    if req.headers.get("if-match").map(String::as_str) == Some("\"stale\"") =>
                {
                    HttpResp::new(412, "Precondition Failed", "")
                }
                "DELETE"
                    if req.headers.get("if-match").map(String::as_str) == Some("\"unsup\"") =>
                {
                    HttpResp::new(400, "Bad Request", "")
                }
                "DELETE" => HttpResp::new(404, "Not Found", ""),
                _ => HttpResp::new(404, "Not Found", ""),
            }
        }
    })
    .await;

    let backend = S3Backend::with_no_proxy(
        S3Config {
            endpoint: base_url,
            region: "auto".to_string(),
            bucket: "b".to_string(),
            root_prefix: "dusk".to_string(),
            access_key_id: "AK".to_string(),
            path_style: true,
            timeout_secs: 10,
        },
        Zeroizing::new("SK".to_string()),
        true,
    )
    .expect("build");

    let items = backend.list("vault").await.expect("list");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].path, "vault/ok.json");
    assert_eq!(
        seen_prefix.lock().unwrap()[0],
        "list-type=2&prefix=dusk%2Fvault%2F"
    );

    assert!(backend.head("vault/ok.json").await.expect("head").is_some());
    assert!(backend
        .head("vault/missing")
        .await
        .expect("head 404")
        .is_none());

    let e412 = backend
        .delete("vault/ok.json", Some("\"stale\""))
        .await
        .expect_err("412");
    assert_eq!(e412.code, DuskErrorCode::SyncConflict);

    let e400 = backend
        .delete("vault/ok.json", Some("\"unsup\""))
        .await
        .expect_err("400 conditional");
    assert_eq!(e400.code, DuskErrorCode::FormatUnsupported);

    backend
        .delete("vault/missing", None)
        .await
        .expect("404 delete idempotent");

    handle.abort();
}
