//! Cross-platform S3-compatible sync backend with pure-Rust AWS SigV4 signing.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §5.1–§5.2 and `docs/plans/v0.3-execution-plan.md` TASK 7:
//! - Supports AWS S3, Cloudflare R2, MinIO, and Aliyun OSS endpoints (both `path_style` and
//!   virtual-host style).
//! - Pure-Rust `AWS4-HMAC-SHA256` signer with RFC 3986 encoding (spaces encoded as `%20`, never
//!   `+`), byte-sorted canonical query strings, and signed conditional headers.
//! - Properly distinguishes `412`/`409` (`SyncConflict`), `400`/`501` on conditional requests
//!   (`FormatUnsupported`, allowing `probe.rs` to downgrade OSS-like servers), `401`/`403`
//!   (`AuthFailed`), and `429`/`503` (exponential backoff + jitter, then `RateLimited`).
//! - Holds `secret_access_key` inside [`Zeroizing<String>`] with redacted `Debug` output.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use hmac::{Hmac, Mac};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::header::{HeaderMap, HeaderName, AUTHORIZATION, HOST, IF_MATCH, IF_NONE_MATCH};
use reqwest::{Client, Method, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::sync::backend::{
    normalize_remote_path, normalize_remote_prefix, BoxFuture, PutCondition, RemoteObjectMeta,
    SyncBackend, SyncBackendError,
};
use crate::sync::http_util::{
    aws_uri_encode, build_sync_http_client, compute_retry_delay, encode_canonical_uri_path,
    extract_response_meta, format_host_header, header_value_sensitive, map_sync_reqwest_error,
    parse_retry_after_secs, parse_sync_base_url, read_sanitized_error_body,
    split_decoded_base_segments, xml_local_name_eq, DEFAULT_SYNC_TIMEOUT_SECS,
    MAX_SYNC_RETRY_ATTEMPTS,
};

type HmacSha256 = Hmac<Sha256>;

/// Safety cap for `ListObjectsV2` pagination loops.
const MAX_LIST_PAGES: usize = 10_000;

/// Header name for AWS SigV4 UTC timestamp.
pub const X_AMZ_DATE: &str = "x-amz-date";

/// Header name for AWS SigV4 SHA-256 payload digest.
pub const X_AMZ_CONTENT_SHA256: &str = "x-amz-content-sha256";

/// Non-secret configuration for [`S3Backend`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Config {
    pub endpoint: String,
    #[serde(default = "default_s3_region")]
    pub region: String,
    pub bucket: String,
    #[serde(default)]
    pub root_prefix: String,
    pub access_key_id: String,
    #[serde(default = "default_path_style")]
    pub path_style: bool,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

impl fmt::Debug for S3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("root_prefix", &self.root_prefix)
            .field("access_key_id", &"[REDACTED]")
            .field("path_style", &self.path_style)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

fn default_s3_region() -> String {
    "auto".to_string()
}

fn default_path_style() -> bool {
    true
}

fn default_timeout_secs() -> u64 {
    DEFAULT_SYNC_TIMEOUT_SECS
}

impl Default for S3Config {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            region: default_s3_region(),
            bucket: String::new(),
            root_prefix: String::new(),
            access_key_id: String::new(),
            path_style: default_path_style(),
            timeout_secs: default_timeout_secs(),
        }
    }
}

/// Output of pure-Rust AWS SigV4 request signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigV4Output {
    pub amz_date: String,
    pub date_stamp: String,
    pub payload_sha256: String,
    pub canonical_uri: String,
    pub canonical_query: String,
    pub signed_headers: String,
    pub canonical_request: String,
    pub string_to_sign: String,
    pub signature: String,
    pub authorization: String,
}

/// Asynchronous S3-compatible client implementing [`SyncBackend`].
pub struct S3Backend {
    client: Client,
    endpoint_url: Url,
    endpoint_base_segments: Vec<String>,
    root_segments: Vec<String>,
    config: S3Config,
    secret_access_key: Zeroizing<String>,
}

impl fmt::Debug for S3Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3Backend")
            .field("endpoint", &self.config.endpoint)
            .field("region", &self.config.region)
            .field("bucket", &self.config.bucket)
            .field("root_prefix", &self.config.root_prefix)
            .field("access_key_id", &"[REDACTED]")
            .field("path_style", &self.config.path_style)
            .field("timeout_secs", &self.config.timeout_secs)
            .field("secret_access_key", &"[REDACTED]")
            .finish()
    }
}

impl S3Backend {
    /// Creates a new S3-compatible backend using system proxy settings and rustls-webpki TLS.
    pub fn new(
        config: S3Config,
        secret_access_key: impl Into<Zeroizing<String>>,
    ) -> Result<Self, DuskError> {
        Self::with_no_proxy(config, secret_access_key, false)
    }

    /// Creates a new S3-compatible backend with optional proxy bypass (for localhost mock tests).
    pub fn with_no_proxy(
        mut config: S3Config,
        secret_access_key: impl Into<Zeroizing<String>>,
        no_proxy: bool,
    ) -> Result<Self, DuskError> {
        let endpoint_url = parse_sync_base_url(&config.endpoint, "S3 endpoint")?;
        if !config.path_style {
            if let Some(host) = endpoint_url.host_str() {
                let bare_host = host.trim_matches(['[', ']']);
                if bare_host.parse::<std::net::IpAddr>().is_ok() {
                    return Err(DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.sync.invalid_endpoint",
                        "S3 virtual-host style requires a domain name; use path_style for IP endpoints",
                        false,
                    ));
                }
            }
        }
        let endpoint_base_segments = split_decoded_base_segments(&endpoint_url)?;

        let bucket = config.bucket.trim().to_string();
        if bucket.is_empty()
            || bucket.contains('/')
            || bucket.contains('\\')
            || bucket == "."
            || bucket == ".."
            || bucket.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.sync.invalid_bucket",
                "S3 bucket name is invalid",
                false,
            ));
        }
        config.bucket = bucket;

        let region = config.region.trim().to_string();
        let region = if region.is_empty() {
            default_s3_region()
        } else {
            region
        };
        if region.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.sync.invalid_region",
                "S3 region must not contain whitespace or control characters",
                false,
            ));
        }
        config.region = region;

        let access_key = config.access_key_id.trim().to_string();
        if access_key.is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.sync.empty_access_key",
                "S3 access_key_id must not be empty",
                false,
            ));
        }
        config.access_key_id = access_key;

        let normalized_root = normalize_remote_prefix(&config.root_prefix)?;
        let root_segments: Vec<String> = if normalized_root.is_empty() {
            Vec::new()
        } else {
            normalized_root.split('/').map(str::to_owned).collect()
        };
        config.root_prefix = normalized_root;

        if config.timeout_secs == 0 {
            config.timeout_secs = DEFAULT_SYNC_TIMEOUT_SECS;
        }

        let secret_access_key = secret_access_key.into();
        if secret_access_key.trim().is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.sync.empty_secret_key",
                "S3 secret_access_key must not be empty",
                false,
            ));
        }

        let client = build_sync_http_client(config.timeout_secs, no_proxy)?;

        Ok(Self {
            client,
            endpoint_url,
            endpoint_base_segments,
            root_segments,
            config,
            secret_access_key,
        })
    }

    fn secret_slice(&self) -> [&str; 2] {
        [
            self.secret_access_key.as_str(),
            self.config.access_key_id.as_str(),
        ]
    }

    /// Computes target URL, canonical URI, and HTTP `Host` value for an S3 object key (or bucket root).
    pub fn build_target_url_and_host(
        &self,
        key: Option<&str>,
    ) -> Result<(Url, String, String), DuskError> {
        let mut url = self.endpoint_url.clone();
        let mut path_segments: Vec<&str> = self
            .endpoint_base_segments
            .iter()
            .map(String::as_str)
            .collect();

        if self.config.path_style {
            path_segments.push(&self.config.bucket);
        } else {
            let base_host = url.host_str().ok_or_else(|| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.invalid_endpoint",
                    "S3 endpoint is missing host",
                    false,
                )
            })?;
            let bare_host = base_host.trim_matches(['[', ']']);
            if bare_host.parse::<std::net::IpAddr>().is_ok() {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.invalid_endpoint",
                    "S3 virtual-host style requires a domain name; use path_style for IP endpoints",
                    false,
                ));
            }
            let vhost = format!("{}.{bare_host}", self.config.bucket);
            url.set_host(Some(&vhost)).map_err(|_| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.sync.invalid_bucket",
                    "failed to form virtual-hosted S3 bucket domain",
                    false,
                )
            })?;
        }

        if let Some(object_key) = key {
            for seg in object_key.split('/') {
                if !seg.is_empty() {
                    path_segments.push(seg);
                }
            }
        }

        let canonical_uri = encode_canonical_uri_path(&path_segments, false);
        url.set_path(&canonical_uri);
        let host = format_host_header(&url)?;
        Ok((url, canonical_uri, host))
    }

    fn full_key_for_path(&self, rel_path: &str) -> String {
        if self.root_segments.is_empty() {
            rel_path.to_owned()
        } else if rel_path.is_empty() {
            self.root_segments.join("/")
        } else {
            format!("{}/{}", self.root_segments.join("/"), rel_path)
        }
    }

    fn strip_key_to_rel_path(&self, raw_key: &str) -> Result<Option<String>, DuskError> {
        if raw_key.ends_with('/') {
            // Directory placeholder marker.
            return Ok(None);
        }
        let normalized = normalize_remote_path(raw_key)?;
        if self.root_segments.is_empty() {
            return Ok(Some(normalized));
        }
        let root_with_slash = format!("{}/", self.root_segments.join("/"));
        match normalized.strip_prefix(&root_with_slash) {
            Some(rel) if !rel.is_empty() => Ok(Some(rel.to_owned())),
            _ => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_signed(
        &self,
        method: Method,
        object_key: Option<&str>,
        query_params: &[(String, String)],
        extra_headers: &[(String, String)],
        body: &[u8],
    ) -> Result<reqwest::Response, DuskError> {
        let (mut url, canonical_uri, host) = self.build_target_url_and_host(object_key)?;
        let canonical_query = build_canonical_query_string(query_params);
        if !canonical_query.is_empty() {
            url.set_query(Some(&canonical_query));
        }

        let secrets = self.secret_slice();
        for attempt in 0..=MAX_SYNC_RETRY_ATTEMPTS {
            let now = Timestamp::now();
            let mut headers_to_sign: Vec<(String, String)> =
                Vec::with_capacity(extra_headers.len() + 1);
            headers_to_sign.push(("host".to_string(), host.clone()));
            for (k, v) in extra_headers {
                headers_to_sign.push((k.clone(), v.clone()));
            }

            let sig = sign_aws_v4(
                method.as_str(),
                &canonical_uri,
                &canonical_query,
                &headers_to_sign,
                body,
                &self.config.access_key_id,
                self.secret_access_key.as_str(),
                &self.config.region,
                "s3",
                now,
            );

            let mut header_map = HeaderMap::new();
            header_map.insert(HOST, header_value_sensitive(&host, "Host")?);
            header_map.insert(
                HeaderName::from_static(X_AMZ_DATE),
                header_value_sensitive(&sig.amz_date, X_AMZ_DATE)?,
            );
            header_map.insert(
                HeaderName::from_static(X_AMZ_CONTENT_SHA256),
                header_value_sensitive(&sig.payload_sha256, X_AMZ_CONTENT_SHA256)?,
            );
            header_map.insert(
                AUTHORIZATION,
                header_value_sensitive(&sig.authorization, "Authorization")?,
            );
            for (k, v) in extra_headers {
                let name = HeaderName::from_bytes(k.as_bytes()).map_err(|_| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.sync.invalid_header",
                        format!("invalid HTTP header name '{k}'"),
                        false,
                    )
                })?;
                let val = header_value_sensitive(v, k)?;
                header_map.insert(name, val);
            }

            let req = self
                .client
                .request(method.clone(), url.clone())
                .headers(header_map)
                .body(body.to_vec());

            let resp = match req.send().await {
                Ok(r) => r,
                Err(err) => return Err(map_sync_reqwest_error(&err, &secrets).into()),
            };

            let status = resp.status();
            if matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
            ) {
                let retry_after = parse_retry_after_secs(resp.headers());
                if attempt < MAX_SYNC_RETRY_ATTEMPTS {
                    tokio::time::sleep(compute_retry_delay(attempt, retry_after)).await;
                    continue;
                }
                let err_body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::RateLimited {
                    detail: format_s3_status_detail(method.as_str(), status, &err_body),
                    retry_after_secs: retry_after,
                }
                .into());
            }

            return Ok(resp);
        }

        Err(SyncBackendError::RateLimited {
            detail: "S3 retry limit exceeded".to_string(),
            retry_after_secs: None,
        }
        .into())
    }
}

impl SyncBackend for S3Backend {
    fn list(&self, prefix: &str) -> BoxFuture<'_, Result<Vec<RemoteObjectMeta>, DuskError>> {
        let prefix = prefix.to_owned();
        Box::pin(async move {
            let rel_prefix = normalize_remote_prefix(&prefix)?;
            let base_prefix = self.full_key_for_path(&rel_prefix);
            let full_prefix = if base_prefix.is_empty() {
                String::new()
            } else {
                format!("{base_prefix}/")
            };
            let secrets = self.secret_slice();

            let mut results: Vec<RemoteObjectMeta> = Vec::new();
            let mut seen_paths: HashSet<String> = HashSet::new();
            let mut continuation_token: Option<String> = None;
            let mut seen_tokens: HashSet<String> = HashSet::new();

            for _page in 0..MAX_LIST_PAGES {
                let mut query = vec![("list-type".to_string(), "2".to_string())];
                if !full_prefix.is_empty() {
                    query.push(("prefix".to_string(), full_prefix.clone()));
                }
                if let Some(ref token) = continuation_token {
                    query.push(("continuation-token".to_string(), token.clone()));
                }

                let resp = self
                    .send_signed(Method::GET, None, &query, &[], &[])
                    .await?;
                let status = resp.status();
                if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    return Err(SyncBackendError::AuthFailed {
                        detail: format_s3_status_detail("ListObjectsV2", status, &body),
                    }
                    .into());
                }
                if status == StatusCode::NOT_FOUND {
                    return Ok(Vec::new());
                }
                if !status.is_success() {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    return Err(SyncBackendError::Protocol {
                        detail: format_s3_status_detail("ListObjectsV2", status, &body),
                    }
                    .into());
                }

                let body_bytes = resp
                    .bytes()
                    .await
                    .map_err(|err| map_sync_reqwest_error(&err, &secrets))?;
                let xml =
                    std::str::from_utf8(&body_bytes).map_err(|_| SyncBackendError::Protocol {
                        detail: "S3 ListObjectsV2 response is not valid UTF-8 XML".to_string(),
                    })?;

                let page = parse_list_objects_v2_xml(xml)?;
                for obj in page.objects {
                    if let Some(rel) = self.strip_key_to_rel_path(&obj.key)? {
                        if seen_paths.insert(rel.clone()) {
                            results.push(RemoteObjectMeta {
                                path: rel,
                                etag: obj.etag,
                                size_bytes: obj.size_bytes,
                                last_modified: obj.last_modified,
                            });
                        }
                    }
                }

                if !page.is_truncated {
                    results.sort_by(|a, b| a.path.cmp(&b.path));
                    return Ok(results);
                }

                let Some(next_tok) = page.next_continuation_token else {
                    return Err(SyncBackendError::Protocol {
                        detail: "S3 ListObjectsV2 reported IsTruncated=true without NextContinuationToken"
                            .to_string(),
                    }
                    .into());
                };
                if !seen_tokens.insert(next_tok.clone()) {
                    return Err(SyncBackendError::Protocol {
                        detail: "S3 ListObjectsV2 returned repeated NextContinuationToken"
                            .to_string(),
                    }
                    .into());
                }
                continuation_token = Some(next_tok);
            }

            Err(SyncBackendError::Protocol {
                detail: format!("S3 ListObjectsV2 exceeded {MAX_LIST_PAGES} pages"),
            }
            .into())
        })
    }

    fn head(&self, path: &str) -> BoxFuture<'_, Result<Option<RemoteObjectMeta>, DuskError>> {
        let path = path.to_owned();
        Box::pin(async move {
            let rel = normalize_remote_path(&path)?;
            let key = self.full_key_for_path(&rel);
            let secrets = self.secret_slice();
            let resp = self
                .send_signed(Method::HEAD, Some(&key), &[], &[], &[])
                .await?;
            let status = resp.status();
            if status == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::AuthFailed {
                    detail: format_s3_status_detail("HeadObject", status, &body),
                }
                .into());
            }
            if !status.is_success() {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::Protocol {
                    detail: format_s3_status_detail("HeadObject", status, &body),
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
            let key = self.full_key_for_path(&rel);
            let secrets = self.secret_slice();
            let resp = self
                .send_signed(Method::GET, Some(&key), &[], &[], &[])
                .await?;
            let status = resp.status();
            if status == StatusCode::NOT_FOUND {
                return Err(SyncBackendError::NotFound { path: rel }.into());
            }
            if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::AuthFailed {
                    detail: format_s3_status_detail("GetObject", status, &body),
                }
                .into());
            }
            if !status.is_success() {
                let body = read_sanitized_error_body(resp, &secrets).await;
                return Err(SyncBackendError::Protocol {
                    detail: format_s3_status_detail("GetObject", status, &body),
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
            let key = self.full_key_for_path(&rel);
            let size = bytes.len() as u64;
            let secrets = self.secret_slice();

            let mut extra_headers = Vec::new();
            match &condition {
                PutCondition::Unconditional => {}
                PutCondition::IfNoneMatchAny => {
                    extra_headers.push((IF_NONE_MATCH.as_str().to_string(), "*".to_string()));
                }
                PutCondition::IfMatch(etag) => {
                    extra_headers.push((IF_MATCH.as_str().to_string(), etag.trim().to_string()));
                }
            }

            let resp = self
                .send_signed(Method::PUT, Some(&key), &[], &extra_headers, &bytes)
                .await?;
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
                        detail: format_s3_status_detail("PutObject", status, &body),
                    }
                    .into())
                }
                StatusCode::BAD_REQUEST | StatusCode::NOT_IMPLEMENTED
                    if condition != PutCondition::Unconditional =>
                {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::UnsupportedCondition {
                        detail: format_s3_status_detail("PutObject", status, &body),
                    }
                    .into())
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::AuthFailed {
                        detail: format_s3_status_detail("PutObject", status, &body),
                    }
                    .into())
                }
                _ => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::Protocol {
                        detail: format_s3_status_detail("PutObject", status, &body),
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
            let key = self.full_key_for_path(&rel);
            let secrets = self.secret_slice();

            let mut extra_headers = Vec::new();
            if let Some(ref etag) = expected_etag {
                extra_headers.push((IF_MATCH.as_str().to_string(), etag.trim().to_string()));
            }

            let resp = self
                .send_signed(Method::DELETE, Some(&key), &[], &extra_headers, &[])
                .await?;
            let status = resp.status();
            match status {
                s if s.is_success() || s == StatusCode::NOT_FOUND => Ok(()),
                StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::PreconditionFailed {
                        detail: format_s3_status_detail("DeleteObject", status, &body),
                    }
                    .into())
                }
                StatusCode::BAD_REQUEST | StatusCode::NOT_IMPLEMENTED
                    if expected_etag.is_some() =>
                {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::UnsupportedCondition {
                        detail: format_s3_status_detail("DeleteObject", status, &body),
                    }
                    .into())
                }
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::AuthFailed {
                        detail: format_s3_status_detail("DeleteObject", status, &body),
                    }
                    .into())
                }
                _ => {
                    let body = read_sanitized_error_body(resp, &secrets).await;
                    Err(SyncBackendError::Protocol {
                        detail: format_s3_status_detail("DeleteObject", status, &body),
                    }
                    .into())
                }
            }
        })
    }
}

/// Formats a UTC [`Timestamp`] into `(amz_date, date_stamp)` (`YYYYMMDDTHHMMSSZ`, `YYYYMMDD`).
pub fn format_amz_timestamps(ts: Timestamp) -> (String, String) {
    let dt = TimeZone::UTC.to_datetime(ts);
    let date_stamp = format!("{:04}{:02}{:02}", dt.year(), dt.month(), dt.day());
    let amz_date = format!(
        "{date_stamp}T{:02}{:02}{:02}Z",
        dt.hour(),
        dt.minute(),
        dt.second()
    );
    (amz_date, date_stamp)
}

/// Computes an RFC 3986 encoded, byte-sorted AWS SigV4 canonical query string.
pub fn build_canonical_query_string(params: &[(String, String)]) -> String {
    let mut encoded: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (aws_uri_encode(k), aws_uri_encode(v)))
        .collect();
    encoded.sort_by(|a, b| {
        a.0.as_bytes()
            .cmp(b.0.as_bytes())
            .then_with(|| a.1.as_bytes().cmp(b.1.as_bytes()))
    });
    encoded
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Pure-Rust AWS Signature Version 4 (`AWS4-HMAC-SHA256`) signer.
#[allow(clippy::too_many_arguments)]
pub fn sign_aws_v4(
    method: &str,
    canonical_uri: &str,
    canonical_query: &str,
    headers: &[(String, String)],
    payload: &[u8],
    access_key_id: &str,
    secret_access_key: &str,
    region: &str,
    service: &str,
    timestamp: Timestamp,
) -> SigV4Output {
    let (amz_date, date_stamp) = format_amz_timestamps(timestamp);
    let payload_sha256 = sha256_hex(payload);

    // Lowercase, normalize internal whitespace, sort canonically by name, comma-join duplicates.
    let mut canon_map: BTreeMap<String, String> = BTreeMap::new();
    for (name, val) in headers {
        let lower_name = name.trim().to_ascii_lowercase();
        let norm_val = collapse_ws(val.trim());
        canon_map
            .entry(lower_name)
            .and_modify(|existing| {
                existing.push(',');
                existing.push_str(&norm_val);
            })
            .or_insert(norm_val);
    }
    canon_map.insert(X_AMZ_DATE.to_string(), amz_date.clone());
    canon_map.insert(X_AMZ_CONTENT_SHA256.to_string(), payload_sha256.clone());

    let mut canonical_headers = String::new();
    let mut signed_header_names = Vec::with_capacity(canon_map.len());
    for (k, v) in &canon_map {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v);
        canonical_headers.push('\n');
        signed_header_names.push(k.as_str());
    }
    let signed_headers = signed_header_names.join(";");

    let canonical_request = format!(
        "{}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_sha256}",
        method.to_ascii_uppercase()
    );
    let canonical_request_hash = sha256_hex(canonical_request.as_bytes());
    let scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_request_hash}");

    let k_secret = Zeroizing::new(format!("AWS4{secret_access_key}"));
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    SigV4Output {
        amz_date,
        date_stamp,
        payload_sha256,
        canonical_uri: canonical_uri.to_string(),
        canonical_query: canonical_query.to_string(),
        signed_headers,
        canonical_request,
        string_to_sign,
        signature,
        authorization,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    // HMAC-SHA256 accepts keys of any length; this cannot fail.
    let mut mac = match HmacSha256::new_from_slice(key) {
        Ok(m) => m,
        Err(_) => unreachable!("HMAC-SHA256 accepts arbitrary key length"),
    };
    mac.update(data);
    let result = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

fn collapse_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn format_s3_status_detail(op: &str, status: StatusCode, body: &str) -> String {
    if body.is_empty() {
        format!("S3 {op} HTTP {}", status.as_u16())
    } else {
        format!("S3 {op} HTTP {}: {body}", status.as_u16())
    }
}

#[derive(Debug, Default)]
struct S3ListObject {
    key: String,
    etag: Option<String>,
    size_bytes: u64,
    last_modified: Option<String>,
}

#[derive(Debug, Default)]
struct ListObjectsV2Page {
    objects: Vec<S3ListObject>,
    is_truncated: bool,
    next_continuation_token: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListField {
    None,
    Key,
    Etag,
    Size,
    LastModified,
    IsTruncated,
    NextContinuationToken,
}

fn parse_list_objects_v2_xml(xml: &str) -> Result<ListObjectsV2Page, SyncBackendError> {
    let mut reader = Reader::from_str(xml);

    let mut page = ListObjectsV2Page::default();
    let mut in_contents = false;
    let mut current = S3ListObject::default();
    let mut field = ListField::None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name();
                let local = name.as_ref();
                if xml_local_name_eq(local, b"Contents") {
                    in_contents = true;
                    current = S3ListObject::default();
                } else if in_contents && xml_local_name_eq(local, b"Key") {
                    field = ListField::Key;
                    text_buf.clear();
                } else if in_contents && xml_local_name_eq(local, b"ETag") {
                    field = ListField::Etag;
                    text_buf.clear();
                } else if in_contents && xml_local_name_eq(local, b"Size") {
                    field = ListField::Size;
                    text_buf.clear();
                } else if in_contents && xml_local_name_eq(local, b"LastModified") {
                    field = ListField::LastModified;
                    text_buf.clear();
                } else if !in_contents && xml_local_name_eq(local, b"IsTruncated") {
                    field = ListField::IsTruncated;
                    text_buf.clear();
                } else if !in_contents && xml_local_name_eq(local, b"NextContinuationToken") {
                    field = ListField::NextContinuationToken;
                    text_buf.clear();
                }
            }
            Ok(Event::Text(e)) => {
                if field != ListField::None {
                    let raw = e.decode().map_err(|err| SyncBackendError::Protocol {
                        detail: format!("invalid encoding in S3 ListObjectsV2 response: {err}"),
                    })?;
                    let decoded = quick_xml::escape::unescape(&raw).map_err(|err| {
                        SyncBackendError::Protocol {
                            detail: format!(
                                "invalid XML entity in S3 ListObjectsV2 response: {err}"
                            ),
                        }
                    })?;
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if field != ListField::None {
                    let name = e.decode().map_err(|err| SyncBackendError::Protocol {
                        detail: format!("invalid encoding in S3 ListObjectsV2 response: {err}"),
                    })?;
                    let raw = format!("&{name};");
                    let decoded = quick_xml::escape::unescape(&raw).map_err(|err| {
                        SyncBackendError::Protocol {
                            detail: format!(
                                "invalid XML entity in S3 ListObjectsV2 response: {err}"
                            ),
                        }
                    })?;
                    text_buf.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) => {
                if field != ListField::None {
                    let s = std::str::from_utf8(e.as_ref()).map_err(|_| {
                        SyncBackendError::Protocol {
                            detail: "invalid UTF-8 in S3 ListObjectsV2 CDATA".to_string(),
                        }
                    })?;
                    text_buf.push_str(s);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name();
                let local = name.as_ref();
                if field == ListField::Key && xml_local_name_eq(local, b"Key") {
                    current.key = text_buf.clone();
                    field = ListField::None;
                } else if field == ListField::Etag && xml_local_name_eq(local, b"ETag") {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        current.etag = Some(val.to_string());
                    }
                    field = ListField::None;
                } else if field == ListField::Size && xml_local_name_eq(local, b"Size") {
                    if let Ok(sz) = text_buf.trim().parse::<u64>() {
                        current.size_bytes = sz;
                    }
                    field = ListField::None;
                } else if field == ListField::LastModified
                    && xml_local_name_eq(local, b"LastModified")
                {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        current.last_modified = Some(val.to_string());
                    }
                    field = ListField::None;
                } else if field == ListField::IsTruncated
                    && xml_local_name_eq(local, b"IsTruncated")
                {
                    page.is_truncated = text_buf.trim().eq_ignore_ascii_case("true");
                    field = ListField::None;
                } else if field == ListField::NextContinuationToken
                    && xml_local_name_eq(local, b"NextContinuationToken")
                {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        page.next_continuation_token = Some(val.to_string());
                    }
                    field = ListField::None;
                } else if in_contents && xml_local_name_eq(local, b"Contents") {
                    if !current.key.is_empty() {
                        page.objects.push(std::mem::take(&mut current));
                    }
                    in_contents = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(SyncBackendError::Protocol {
                    detail: format!("failed to parse S3 ListObjectsV2 XML: {err}"),
                });
            }
            _ => {}
        }
    }

    Ok(page)
}
