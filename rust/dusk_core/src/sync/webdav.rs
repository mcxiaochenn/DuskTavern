//! Cross-platform WebDAV sync backend (NAS / Nutstore / Alist / Nextcloud).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5.1–§5.2 and `docs/plans/v0.3-execution-plan.md` TASK 7:
//! - Uses shallow `PROPFIND` (`Depth: 1`) traversal only (never relies on `Depth: infinity`).
//! - Parses XML responses via `quick-xml` ignoring namespace prefixes (`d:`, `D:`, `dav:`, default).
//! - Percent-decodes `<href>` **before** calling [`normalize_remote_path`] to block encoded traversal.
//! - Limits concurrency via a Tokio [`Semaphore`] (default `2` for Nutstore) and retries `429`/`503`
//!   with `Retry-After` honoring and exponential backoff + jitter.
//! - Stores credentials in [`Zeroizing<String>`] and redacts all `Debug` and error outputs.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::header::{HeaderMap, AUTHORIZATION, CONTENT_TYPE, IF_MATCH, IF_NONE_MATCH};
use reqwest::{Client, Method, StatusCode, Url};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::sync::backend::{
    normalize_remote_path, normalize_remote_prefix, BoxFuture, PutCondition, RemoteObjectMeta,
    SyncBackend, SyncBackendError,
};
use crate::sync::http_util::{
    build_sync_http_client, compute_retry_delay, encode_canonical_uri_path, extract_response_meta,
    header_value_sensitive, map_sync_reqwest_error, parse_retry_after_secs, parse_sync_base_url,
    percent_decode_strict, read_sanitized_error_body, split_decoded_base_segments,
    xml_local_name_eq, DEFAULT_SYNC_TIMEOUT_SECS, MAX_SYNC_RETRY_ATTEMPTS,
};

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getetag/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;

/// Maximum directories visited during a single `list()` traversal (guards against malformed loops).
const MAX_LIST_DIRS: usize = 10_000;

/// HTTP authentication scheme used for WebDAV requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDavAuthScheme {
    #[default]
    Basic,
    Bearer,
}

/// Non-secret configuration for [`WebDavBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebDavConfig {
    pub base_url: String,
    #[serde(default)]
    pub root_prefix: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub auth_scheme: WebDavAuthScheme,
    #[serde(default = "default_webdav_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_webdav_concurrency() -> usize {
    2
}

fn default_timeout_secs() -> u64 {
    DEFAULT_SYNC_TIMEOUT_SECS
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            root_prefix: String::new(),
            username: String::new(),
            auth_scheme: WebDavAuthScheme::Basic,
            max_concurrency: default_webdav_concurrency(),
            timeout_secs: default_timeout_secs(),
        }
    }
}

/// Asynchronous WebDAV client implementing [`SyncBackend`].
pub struct WebDavBackend {
    client: Client,
    base_url: Url,
    base_segments: Vec<String>,
    root_segments: Vec<String>,
    config: WebDavConfig,
    secret: Zeroizing<String>,
    auth_header: Zeroizing<String>,
    auth_token: Zeroizing<String>,
    semaphore: Arc<Semaphore>,
    known_dirs: Arc<Mutex<HashSet<String>>>,
}

impl fmt::Debug for WebDavBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebDavBackend")
            .field("base_url", &self.config.base_url)
            .field("root_prefix", &self.config.root_prefix)
            .field("username", &self.config.username)
            .field("auth_scheme", &self.config.auth_scheme)
            .field("max_concurrency", &self.config.max_concurrency.clamp(1, 8))
            .field("timeout_secs", &self.config.timeout_secs)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

impl WebDavBackend {
    /// Creates a new WebDAV backend using system proxy settings and rustls-webpki TLS.
    pub fn new(
        config: WebDavConfig,
        secret: impl Into<Zeroizing<String>>,
    ) -> Result<Self, DuskError> {
        Self::with_no_proxy(config, secret, false)
    }

    /// Creates a new WebDAV backend with optional proxy bypass (for localhost mock tests).
    pub fn with_no_proxy(
        mut config: WebDavConfig,
        secret: impl Into<Zeroizing<String>>,
        no_proxy: bool,
    ) -> Result<Self, DuskError> {
        let base_url = parse_sync_base_url(&config.base_url, "WebDAV base_url")?;
        let base_segments = split_decoded_base_segments(&base_url)?;
        let normalized_root = normalize_remote_prefix(&config.root_prefix)?;
        let root_segments: Vec<String> = if normalized_root.is_empty() {
            Vec::new()
        } else {
            normalized_root.split('/').map(str::to_owned).collect()
        };
        config.root_prefix = normalized_root;
        config.max_concurrency = config.max_concurrency.clamp(1, 8);
        if config.timeout_secs == 0 {
            config.timeout_secs = DEFAULT_SYNC_TIMEOUT_SECS;
        }

        let secret = secret.into();
        let (auth_header, auth_token) =
            build_auth_header(config.auth_scheme, &config.username, &secret)?;
        // Validate header characters upfront before storing/using.
        let _ = header_value_sensitive(&auth_header, "WebDAV Authorization")?;

        let client = build_sync_http_client(config.timeout_secs, no_proxy)?;
        let semaphore = Arc::new(Semaphore::new(config.max_concurrency));

        Ok(Self {
            client,
            base_url,
            base_segments,
            root_segments,
            config,
            secret,
            auth_header,
            auth_token,
            semaphore,
            known_dirs: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    fn secret_slice(&self) -> [&str; 3] {
        [
            self.secret.as_str(),
            self.auth_header.as_str(),
            self.auth_token.as_str(),
        ]
    }

    fn build_url(&self, rel_path: &str, trailing_slash: bool) -> Result<Url, DuskError> {
        let mut all_segments: Vec<&str> = Vec::with_capacity(
            self.base_segments.len() + self.root_segments.len() + rel_path.split('/').count(),
        );
        for seg in &self.base_segments {
            all_segments.push(seg.as_str());
        }
        for seg in &self.root_segments {
            all_segments.push(seg.as_str());
        }
        if !rel_path.is_empty() {
            for seg in rel_path.split('/') {
                if !seg.is_empty() {
                    all_segments.push(seg);
                }
            }
        }
        let encoded_path = encode_canonical_uri_path(&all_segments, trailing_slash);
        let mut url = self.base_url.clone();
        url.set_path(&encoded_path);
        Ok(url)
    }

    fn build_dir_url_from_segments(
        &self,
        root_and_rel_segments: &[&str],
    ) -> Result<Url, DuskError> {
        let mut all_segments: Vec<&str> =
            Vec::with_capacity(self.base_segments.len() + root_and_rel_segments.len());
        for seg in &self.base_segments {
            all_segments.push(seg.as_str());
        }
        all_segments.extend_from_slice(root_and_rel_segments);
        let encoded_path = encode_canonical_uri_path(&all_segments, true);
        let mut url = self.base_url.clone();
        url.set_path(&encoded_path);
        Ok(url)
    }

    fn base_headers(&self) -> Result<HeaderMap, DuskError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            header_value_sensitive(&self.auth_header, "WebDAV Authorization")?,
        );
        Ok(headers)
    }

    async fn send_with_retry<F>(&self, mut build_req: F) -> Result<reqwest::Response, DuskError>
    where
        F: FnMut(&Client) -> Result<reqwest::RequestBuilder, DuskError>,
    {
        let secrets = self.secret_slice();
        for attempt in 0..=MAX_SYNC_RETRY_ATTEMPTS {
            let permit = self.semaphore.clone().acquire_owned().await.map_err(|_| {
                DuskError::new(
                    DuskErrorCode::InternalError,
                    "error.sync.semaphore_closed",
                    "WebDAV concurrency limiter closed",
                    false,
                )
            })?;
            let req = build_req(&self.client)?;
            let res = req.send().await;
            drop(permit);

            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if matches!(
                        status,
                        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
                    ) {
                        let retry_after = parse_retry_after_secs(resp.headers());
                        if attempt < MAX_SYNC_RETRY_ATTEMPTS {
                            let delay = compute_retry_delay(attempt, retry_after);
                            tokio::time::sleep(delay).await;
                            continue;
                        }
                        let body = read_sanitized_error_body(resp, &secrets).await;
                        let detail = format_status_detail("WebDAV", status, &body);
                        return Err(SyncBackendError::RateLimited {
                            detail,
                            retry_after_secs: retry_after,
                        }
                        .into());
                    }
                    return Ok(resp);
                }
                Err(err) => {
                    return Err(map_sync_reqwest_error(&err, &secrets).into());
                }
            }
        }
        Err(SyncBackendError::RateLimited {
            detail: "WebDAV retry limit exceeded".to_string(),
            retry_after_secs: None,
        }
        .into())
    }

    fn is_dir_cached(&self, key: &str) -> bool {
        self.known_dirs
            .lock()
            .map(|guard| guard.contains(key))
            .unwrap_or(false)
    }

    fn mark_dir_cached(&self, key: String) {
        if let Ok(mut guard) = self.known_dirs.lock() {
            guard.insert(key);
        }
    }

    fn invalidate_dirs(&self, keys: &[String]) {
        if let Ok(mut guard) = self.known_dirs.lock() {
            for key in keys {
                guard.remove(key);
            }
        }
    }

    fn parent_dir_keys(&self, rel_path: &str) -> Vec<(Vec<String>, String)> {
        let mut out = Vec::new();
        let mut acc: Vec<String> = Vec::new();

        for seg in &self.root_segments {
            acc.push(seg.clone());
            out.push((acc.clone(), acc.join("/")));
        }

        let parts: Vec<&str> = rel_path.split('/').collect();
        if parts.len() > 1 {
            for parent_seg in &parts[..parts.len() - 1] {
                acc.push((*parent_seg).to_owned());
                out.push((acc.clone(), acc.join("/")));
            }
        }
        out
    }

    async fn ensure_parent_dirs(&self, rel_path: &str) -> Result<(), DuskError> {
        let mkcol = Method::from_bytes(b"MKCOL").map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.invalid_method",
                "failed to construct MKCOL HTTP method",
                false,
            )
        })?;
        let secrets = self.secret_slice();
        for (segments, cache_key) in self.parent_dir_keys(rel_path) {
            if self.is_dir_cached(&cache_key) {
                continue;
            }
            let seg_refs: Vec<&str> = segments.iter().map(String::as_str).collect();
            let dir_url = self.build_dir_url_from_segments(&seg_refs)?;
            let resp = self
                .send_with_retry(|client| {
                    let headers = self.base_headers()?;
                    Ok(client
                        .request(mkcol.clone(), dir_url.clone())
                        .headers(headers))
                })
                .await?;
            let status = resp.status();
            match status {
                StatusCode::CREATED
                | StatusCode::NO_CONTENT
                | StatusCode::OK
                | StatusCode::METHOD_NOT_ALLOWED => {
                    self.mark_dir_cached(cache_key);
                }
                StatusCode::CONFLICT => {
                    // Ancestor missing or concurrent creation; do not cache yet.
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    return Err(SyncBackendError::AuthFailed {
                        detail: format_status_detail("WebDAV MKCOL", status, &body),
                    }
                    .into());
                }
                _ => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    return Err(SyncBackendError::Protocol {
                        detail: format_status_detail("WebDAV MKCOL", status, &body),
                    }
                    .into());
                }
            }
        }
        Ok(())
    }

    async fn propfind_dir(&self, rel_dir: &str) -> Result<Option<Vec<DavEntry>>, DuskError> {
        let propfind = Method::from_bytes(b"PROPFIND").map_err(|_| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.sync.invalid_method",
                "failed to construct PROPFIND HTTP method",
                false,
            )
        })?;
        let url = self.build_url(rel_dir, true)?;
        let secrets = self.secret_slice();
        let resp = self
            .send_with_retry(|client| {
                let mut headers = self.base_headers()?;
                headers.insert("Depth", header_value_sensitive("1", "Depth")?);
                headers.insert(
                    CONTENT_TYPE,
                    header_value_sensitive("application/xml; charset=utf-8", "Content-Type")?,
                );
                Ok(client
                    .request(propfind.clone(), url.clone())
                    .headers(headers)
                    .body(PROPFIND_BODY))
            })
            .await?;

        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            let body = read_sanitized_error_body(resp, &secrets).await;
            return Err(SyncBackendError::AuthFailed {
                detail: format_status_detail("WebDAV PROPFIND", status, &body),
            }
            .into());
        }
        if !status.is_success() && status != StatusCode::MULTI_STATUS {
            let body = read_sanitized_error_body(resp, &secrets).await;
            return Err(SyncBackendError::Protocol {
                detail: format_status_detail("WebDAV PROPFIND", status, &body),
            }
            .into());
        }

        let body_bytes = resp
            .bytes()
            .await
            .map_err(|err| map_sync_reqwest_error(&err, &secrets))?;
        let xml_text =
            std::str::from_utf8(&body_bytes).map_err(|_| SyncBackendError::Protocol {
                detail: "WebDAV PROPFIND response is not valid UTF-8 XML".to_string(),
            })?;
        let entries = parse_multistatus_xml(xml_text)?;
        Ok(Some(entries))
    }

    fn strip_href_to_rel_path(&self, raw_href: &str) -> Result<Option<String>, DuskError> {
        let trimmed = raw_href.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        let raw_path = if trimmed.contains("://") {
            let parsed = Url::parse(trimmed).map_err(|_| SyncBackendError::Protocol {
                detail: "WebDAV PROPFIND href is not a valid URL".to_string(),
            })?;
            // Compare host/port against configured base_url (scheme may differ behind TLS proxy).
            let same_host = parsed
                .host_str()
                .zip(self.base_url.host_str())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
            let same_port = if parsed.scheme() == self.base_url.scheme() {
                parsed.port_or_known_default() == self.base_url.port_or_known_default()
            } else {
                // Behind a TLS-terminating proxy the href scheme can differ from the configured
                // base URL, so two implicit ports (http/80 vs https/443) must not be read as a
                // mismatch — otherwise every such entry would be silently skipped.
                match (parsed.port(), self.base_url.port()) {
                    (Some(a), Some(b)) => a == b,
                    (None, None) => true,
                    _ => false,
                }
            };
            if !same_host || !same_port {
                return Ok(None);
            }
            parsed.path().to_string()
        } else {
            trimmed
                .split(['?', '#'])
                .next()
                .unwrap_or(trimmed)
                .to_string()
        };

        // Percent-decode BEFORE normalization so `%2e%2e`, `%5c`, and `%00` are caught.
        let decoded = percent_decode_strict(&raw_path)?;
        if decoded.contains('\\') || decoded.chars().any(char::is_control) {
            return Err(SyncBackendError::InvalidPath {
                detail: "WebDAV href contains backslash or control character".to_string(),
            }
            .into());
        }

        let mut segs: Vec<&str> = decoded
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        // Reject traversal segments before stripping base/root prefixes.
        for seg in &segs {
            if *seg == "." || *seg == ".." {
                return Err(SyncBackendError::InvalidPath {
                    detail: format!("WebDAV href contains disallowed segment '{seg}'"),
                }
                .into());
            }
        }

        // Strip configured server base path prefix on exact segment boundaries.
        if !self.base_segments.is_empty() {
            if segs.len() < self.base_segments.len() {
                return Ok(None);
            }
            for (i, base_seg) in self.base_segments.iter().enumerate() {
                if segs[i] != base_seg.as_str() {
                    return Ok(None);
                }
            }
            segs.drain(..self.base_segments.len());
        }

        // Strip configured root_prefix on exact segment boundaries.
        if !self.root_segments.is_empty() {
            if segs.len() < self.root_segments.len() {
                return Ok(None);
            }
            for (i, root_seg) in self.root_segments.iter().enumerate() {
                if segs[i] != root_seg.as_str() {
                    return Ok(None);
                }
            }
            segs.drain(..self.root_segments.len());
        }

        if segs.is_empty() {
            return Ok(Some(String::new()));
        }

        let rel = normalize_remote_path(&segs.join("/"))?;
        Ok(Some(rel))
    }

    async fn put_once(
        &self,
        rel_path: &str,
        bytes: &[u8],
        condition: &PutCondition,
    ) -> Result<reqwest::Response, DuskError> {
        let url = self.build_url(rel_path, false)?;
        let payload = bytes.to_vec();
        let cond = condition.clone();
        self.send_with_retry(|client| {
            let mut headers = self.base_headers()?;
            match &cond {
                PutCondition::Unconditional => {}
                PutCondition::IfNoneMatchAny => {
                    headers.insert(IF_NONE_MATCH, header_value_sensitive("*", "If-None-Match")?);
                }
                PutCondition::IfMatch(etag) => {
                    headers.insert(IF_MATCH, header_value_sensitive(etag.trim(), "If-Match")?);
                }
            }
            Ok(client
                .put(url.clone())
                .headers(headers)
                .body(payload.clone()))
        })
        .await
    }
}

impl SyncBackend for WebDavBackend {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>> {
        let prefix = prefix.to_owned();
        Box::pin(async move {
            let start_dir = normalize_remote_prefix(&prefix)?;
            let start_prefix_with_slash = if start_dir.is_empty() {
                None
            } else {
                Some(format!("{start_dir}/"))
            };
            let mut queue: VecDeque<String> = VecDeque::new();
            let mut visited: HashSet<String> = HashSet::new();
            let mut files: Vec<RemoteObjectMeta> = Vec::new();
            let mut seen_files: HashSet<String> = HashSet::new();

            queue.push_back(start_dir.clone());
            visited.insert(start_dir);

            let mut dir_count = 0usize;
            while let Some(current_dir) = queue.pop_front() {
                dir_count += 1;
                if dir_count > MAX_LIST_DIRS {
                    return Err(SyncBackendError::Protocol {
                        detail: format!("WebDAV directory traversal exceeded {MAX_LIST_DIRS} dirs"),
                    }
                    .into());
                }

                let Some(entries) = self.propfind_dir(&current_dir).await? else {
                    continue;
                };

                for entry in entries {
                    let Some(rel) = self.strip_href_to_rel_path(&entry.href)? else {
                        continue;
                    };
                    // Skip the directory itself returned in Depth: 1 PROPFIND responses.
                    if rel == current_dir {
                        continue;
                    }
                    // Enforce strict containment within `start_dir` on segment boundaries.
                    if let Some(ref prefix_slash) = start_prefix_with_slash {
                        if !rel.starts_with(prefix_slash) {
                            continue;
                        }
                    }
                    if entry.is_collection {
                        if !rel.is_empty() && visited.insert(rel.clone()) {
                            queue.push_back(rel);
                        }
                    } else if !rel.is_empty() && seen_files.insert(rel.clone()) {
                        files.push(RemoteObjectMeta {
                            path: rel,
                            etag: entry.etag,
                            size_bytes: entry.size_bytes,
                            last_modified: entry.last_modified,
                        });
                    }
                }
            }

            files.sort_by(|a, b| a.path.cmp(&b.path));
            Ok(files)
        })
    }

    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let rel = normalize_remote_path(&path)?;
            let url = self.build_url(&rel, false)?;
            let secrets = self.secret_slice();
            let resp = self
                .send_with_retry(|client| {
                    let headers = self.base_headers()?;
                    Ok(client.head(url.clone()).headers(headers))
                })
                .await?;

            let status = resp.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::AuthFailed {
                    detail: format_status_detail("WebDAV HEAD", status, &body),
                }
                .into());
            }
            if !status.is_success() {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::Protocol {
                    detail: format_status_detail("WebDAV HEAD", status, &body),
                }
                .into());
            }

            Ok(Some(extract_response_meta(rel, resp.headers(), 0)))
        })
    }

    fn get(&self, path: &str) -> BoxFuture<'_, Result<Vec<u8>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let rel = normalize_remote_path(&path)?;
            let url = self.build_url(&rel, false)?;
            let secrets = self.secret_slice();
            let resp = self
                .send_with_retry(|client| {
                    let headers = self.base_headers()?;
                    Ok(client.get(url.clone()).headers(headers))
                })
                .await?;

            let status = resp.status();
            if status == StatusCode::NOT_FOUND {
                return Err(SyncBackendError::NotFound { path: rel }.into());
            }
            if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::AuthFailed {
                    detail: format_status_detail("WebDAV GET", status, &body),
                }
                .into());
            }
            if !status.is_success() {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::Protocol {
                    detail: format_status_detail("WebDAV GET", status, &body),
                }
                .into());
            }

            let bytes = resp
                .bytes()
                .await
                .map_err(|err| map_sync_reqwest_error(&err, &secrets))?;
            Ok(bytes.to_vec())
        })
    }

    fn put(
        &self,
        path: &str,
        bytes: Vec<u8>,
        condition: PutCondition,
    ) -> BoxFuture<'_, Result<RemoteObjectMeta, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let rel = normalize_remote_path(&path)?;
            let size = bytes.len() as u64;
            let secrets = self.secret_slice();

            self.ensure_parent_dirs(&rel).await?;
            let mut resp = self.put_once(&rel, &bytes, &condition).await?;

            // Retry once after invalidating cached parent directories if server evicted them.
            if resp.status() == StatusCode::NOT_FOUND {
                let keys: Vec<String> = self
                    .parent_dir_keys(&rel)
                    .into_iter()
                    .map(|(_, k)| k)
                    .collect();
                self.invalidate_dirs(&keys);
                self.ensure_parent_dirs(&rel).await?;
                resp = self.put_once(&rel, &bytes, &condition).await?;
            }

            let status = resp.status();
            match status {
                s if s.is_success() => {
                    let mut meta = extract_response_meta(rel.clone(), resp.headers(), size);
                    if meta.etag.is_none() {
                        if let Some(head_meta) = self.head(&rel).await? {
                            meta.etag = head_meta.etag;
                            if meta.last_modified.is_none() {
                                meta.last_modified = head_meta.last_modified;
                            }
                        }
                    }
                    Ok(meta)
                }
                StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::PreconditionFailed {
                        detail: format_status_detail("WebDAV PUT", status, &body),
                    }
                    .into())
                }
                StatusCode::BAD_REQUEST | StatusCode::NOT_IMPLEMENTED
                    if condition != PutCondition::Unconditional =>
                {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::UnsupportedCondition {
                        detail: format_status_detail("WebDAV PUT", status, &body),
                    }
                    .into())
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::AuthFailed {
                        detail: format_status_detail("WebDAV PUT", status, &body),
                    }
                    .into())
                }
                _ => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::Protocol {
                        detail: format_status_detail("WebDAV PUT", status, &body),
                    }
                    .into())
                }
            }
        })
    }

    fn delete(
        &self,
        path: &str,
        expected_etag: Option<&str>,
    ) -> BoxFuture<'_, Result<(), DuskError>> {
        let path = path.to_owned();
        let expected_etag = expected_etag.map(str::to_owned);
        Box::pin(async move {
            let rel = normalize_remote_path(&path)?;
            let url = self.build_url(&rel, false)?;
            let secrets = self.secret_slice();
            let resp = self
                .send_with_retry(|client| {
                    let mut headers = self.base_headers()?;
                    if let Some(ref etag) = expected_etag {
                        headers.insert(IF_MATCH, header_value_sensitive(etag.trim(), "If-Match")?);
                    }
                    Ok(client.delete(url.clone()).headers(headers))
                })
                .await?;

            let status = resp.status();
            match status {
                s if s.is_success() || s == StatusCode::NOT_FOUND => Ok(()),
                StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::PreconditionFailed {
                        detail: format_status_detail("WebDAV DELETE", status, &body),
                    }
                    .into())
                }
                StatusCode::BAD_REQUEST | StatusCode::NOT_IMPLEMENTED
                    if expected_etag.is_some() =>
                {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::UnsupportedCondition {
                        detail: format_status_detail("WebDAV DELETE", status, &body),
                    }
                    .into())
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::AuthFailed {
                        detail: format_status_detail("WebDAV DELETE", status, &body),
                    }
                    .into())
                }
                _ => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::Protocol {
                        detail: format_status_detail("WebDAV DELETE", status, &body),
                    }
                    .into())
                }
            }
        })
    }
}

fn build_auth_header(
    scheme: WebDavAuthScheme,
    username: &str,
    secret: &Zeroizing<String>,
) -> Result<(Zeroizing<String>, Zeroizing<String>), DuskError> {
    match scheme {
        WebDavAuthScheme::Basic => {
            if username.contains(':') {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.invalid_username",
                    "WebDAV Basic auth username must not contain ':'",
                    false,
                ));
            }
            let raw = Zeroizing::new(format!("{username}:{}", secret.as_str()));
            let encoded = Zeroizing::new(BASE64_STANDARD.encode(raw.as_bytes()));
            let header = Zeroizing::new(format!("Basic {}", encoded.as_str()));
            Ok((header, encoded))
        }
        WebDavAuthScheme::Bearer => {
            let trimmed = secret.trim();
            if trimmed.is_empty() {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.empty_token",
                    "WebDAV Bearer token must not be empty",
                    false,
                ));
            }
            let token = Zeroizing::new(trimmed.to_string());
            let header = Zeroizing::new(format!("Bearer {trimmed}"));
            Ok((header, token))
        }
    }
}

fn format_status_detail(op: &str, status: StatusCode, body: &str) -> String {
    if body.is_empty() {
        format!("{op} HTTP {}", status.as_u16())
    } else {
        format!("{op} HTTP {}: {body}", status.as_u16())
    }
}

#[derive(Debug, Default)]
struct DavEntry {
    href: String,
    is_collection: bool,
    etag: Option<String>,
    size_bytes: u64,
    last_modified: Option<String>,
}

#[derive(Debug, Default)]
struct PropStatBlock {
    status: String,
    is_collection: bool,
    etag: Option<String>,
    size_bytes: Option<u64>,
    last_modified: Option<String>,
}

fn propstat_is_ok(status: &str) -> bool {
    let trimmed = status.trim();
    if trimmed.is_empty() {
        return true;
    }
    // RFC 4918 status line format: "HTTP/1.1 200 OK"
    trimmed
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .is_some_and(|code| (200..300).contains(&code))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DavField {
    None,
    Href,
    Status,
    Etag,
    ContentLength,
    LastModified,
}

/// Parses a WebDAV `<multistatus>` XML document regardless of namespace prefix
/// (`d:`, `D:`, `dav:`, or default namespace).
fn parse_multistatus_xml(xml: &str) -> Result<Vec<DavEntry>, SyncBackendError> {
    let mut reader = Reader::from_str(xml);

    let mut entries = Vec::new();
    let mut in_response = false;
    let mut in_propstat = false;
    let mut in_prop = false;
    let mut in_resourcetype = false;
    let mut field = DavField::None;

    let mut current_href = String::new();
    let mut response_status = String::new();
    let mut propstats: Vec<PropStatBlock> = Vec::new();
    let mut current_ps = PropStatBlock::default();
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name();
                let local = name.as_ref();
                if xml_local_name_eq(local, b"response") {
                    in_response = true;
                    in_propstat = false;
                    in_prop = false;
                    in_resourcetype = false;
                    field = DavField::None;
                    current_href.clear();
                    response_status.clear();
                    propstats.clear();
                    text_buf.clear();
                } else if in_response && xml_local_name_eq(local, b"href") && !in_propstat {
                    field = DavField::Href;
                    text_buf.clear();
                } else if in_response && xml_local_name_eq(local, b"status") && !in_propstat {
                    field = DavField::Status;
                    text_buf.clear();
                } else if in_response && xml_local_name_eq(local, b"propstat") {
                    in_propstat = true;
                    current_ps = PropStatBlock::default();
                } else if in_propstat && xml_local_name_eq(local, b"status") {
                    field = DavField::Status;
                    text_buf.clear();
                } else if in_propstat && xml_local_name_eq(local, b"prop") {
                    in_prop = true;
                } else if in_prop && xml_local_name_eq(local, b"resourcetype") {
                    in_resourcetype = true;
                } else if in_resourcetype && xml_local_name_eq(local, b"collection") {
                    current_ps.is_collection = true;
                } else if in_prop && xml_local_name_eq(local, b"getetag") {
                    field = DavField::Etag;
                    text_buf.clear();
                } else if in_prop && xml_local_name_eq(local, b"getcontentlength") {
                    field = DavField::ContentLength;
                    text_buf.clear();
                } else if in_prop && xml_local_name_eq(local, b"getlastmodified") {
                    field = DavField::LastModified;
                    text_buf.clear();
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.local_name();
                let local = name.as_ref();
                if in_resourcetype && xml_local_name_eq(local, b"collection") {
                    current_ps.is_collection = true;
                }
            }
            Ok(Event::Text(e)) => {
                if field != DavField::None {
                    let raw = e.decode().map_err(|err| SyncBackendError::Protocol {
                        detail: format!("invalid encoding in WebDAV multistatus: {err}"),
                    })?;
                    let decoded = quick_xml::escape::unescape(&raw).map_err(|err| {
                        SyncBackendError::Protocol {
                            detail: format!("invalid XML entity in WebDAV multistatus: {err}"),
                        }
                    })?;
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if field != DavField::None {
                    let name = e.decode().map_err(|err| SyncBackendError::Protocol {
                        detail: format!("invalid encoding in WebDAV multistatus: {err}"),
                    })?;
                    let raw = format!("&{name};");
                    let decoded = quick_xml::escape::unescape(&raw).map_err(|err| {
                        SyncBackendError::Protocol {
                            detail: format!("invalid XML entity in WebDAV multistatus: {err}"),
                        }
                    })?;
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) => {
                if field != DavField::None {
                    let s = std::str::from_utf8(e.as_ref()).map_err(|_| {
                        SyncBackendError::Protocol {
                            detail: "invalid UTF-8 in WebDAV multistatus CDATA".to_string(),
                        }
                    })?;
                    text_buf.push_str(s);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name();
                let local = name.as_ref();
                if field == DavField::Href && xml_local_name_eq(local, b"href") {
                    current_href = text_buf.trim().to_string();
                    field = DavField::None;
                } else if field == DavField::Status && xml_local_name_eq(local, b"status") {
                    if in_propstat {
                        current_ps.status = text_buf.trim().to_string();
                    } else {
                        response_status = text_buf.trim().to_string();
                    }
                    field = DavField::None;
                } else if field == DavField::Etag && xml_local_name_eq(local, b"getetag") {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        current_ps.etag = Some(val.to_string());
                    }
                    field = DavField::None;
                } else if field == DavField::ContentLength
                    && xml_local_name_eq(local, b"getcontentlength")
                {
                    if let Ok(size) = text_buf.trim().parse::<u64>() {
                        current_ps.size_bytes = Some(size);
                    }
                    field = DavField::None;
                } else if field == DavField::LastModified
                    && xml_local_name_eq(local, b"getlastmodified")
                {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        current_ps.last_modified = Some(val.to_string());
                    }
                    field = DavField::None;
                } else if in_resourcetype && xml_local_name_eq(local, b"resourcetype") {
                    in_resourcetype = false;
                } else if in_prop && xml_local_name_eq(local, b"prop") {
                    in_prop = false;
                } else if in_propstat && xml_local_name_eq(local, b"propstat") {
                    propstats.push(std::mem::take(&mut current_ps));
                    in_propstat = false;
                } else if in_response && xml_local_name_eq(local, b"response") {
                    let response_ok =
                        response_status.is_empty() || propstat_is_ok(&response_status);
                    if response_ok && !current_href.is_empty() {
                        let mut entry = DavEntry {
                            href: std::mem::take(&mut current_href),
                            ..DavEntry::default()
                        };
                        let mut has_ok_propstat = false;
                        for ps in &propstats {
                            if !propstat_is_ok(&ps.status) {
                                continue;
                            }
                            has_ok_propstat = true;
                            if ps.is_collection {
                                entry.is_collection = true;
                            }
                            if entry.etag.is_none() {
                                entry.etag.clone_from(&ps.etag);
                            }
                            if let Some(sz) = ps.size_bytes {
                                entry.size_bytes = sz;
                            }
                            if entry.last_modified.is_none() {
                                entry.last_modified.clone_from(&ps.last_modified);
                            }
                        }
                        if has_ok_propstat {
                            entries.push(entry);
                        }
                    }
                    in_response = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(SyncBackendError::Protocol {
                    detail: format!("failed to parse WebDAV multistatus XML: {err}"),
                });
            }
            _ => {}
        }
    }

    Ok(entries)
}
