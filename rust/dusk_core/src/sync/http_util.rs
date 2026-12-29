//! Shared HTTP, encoding, retry/backoff, XML, and secret-redaction helpers for sync backends.
//!
//! Security invariants:
//! - Automatic HTTP redirects are disabled so `Authorization` headers are never forwarded across
//!   origins or downgraded to plaintext HTTP.
//! - URLs containing embedded userinfo credentials, queries, or fragments are rejected.
//! - Error details pass through [`sanitize_sync_error_text`] before surfacing in [`DuskError`].

use std::time::Duration;

use rand::Rng;
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_LENGTH, ETAG, LAST_MODIFIED, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, Url};

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::sync::backend::{RemoteObjectMeta, SyncBackendError};

/// Maximum retries on HTTP 429 / 503 (5 total attempts including initial send).
pub(crate) const MAX_SYNC_RETRY_ATTEMPTS: u32 = 4;

/// Maximum `Retry-After` delay honored in seconds.
pub(crate) const MAX_RETRY_AFTER_SECS: u64 = 60;

/// Base delay for exponential backoff (milliseconds).
const BASE_RETRY_BACKOFF_MS: u64 = 200;

/// Hard upper bound for computed retry backoff (milliseconds).
const MAX_RETRY_BACKOFF_MS: u64 = 30_000;

/// Maximum random jitter added to exponential backoff (milliseconds).
const RETRY_JITTER_MAX_MS: u64 = 100;

/// Maximum error response body bytes drained for diagnostics.
pub(crate) const MAX_ERROR_BODY_BYTES: usize = 8 * 1024;

/// Maximum UTF-8 bytes kept in sanitized error details.
const MAX_ERROR_DETAIL_BYTES: usize = 512;

/// Default request timeout in seconds.
pub(crate) const DEFAULT_SYNC_TIMEOUT_SECS: u64 = 30;

/// Builds a rustls-backed `reqwest::Client` with redirects disabled.
pub(crate) fn build_sync_http_client(
    timeout_secs: u64,
    no_proxy: bool,
) -> Result<Client, DuskError> {
    let effective_secs = if timeout_secs == 0 {
        DEFAULT_SYNC_TIMEOUT_SECS
    } else {
        timeout_secs.clamp(1, 300)
    };
    let timeout = Duration::from_secs(effective_secs);
    let connect_timeout = timeout.min(Duration::from_secs(15));

    let mut builder = Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(timeout)
        .redirect(Policy::none());
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.sync.client_init_failed",
            format!("failed to build sync HTTP client: {err}"),
            false,
        )
    })
}

/// Validates a sync backend base URL / endpoint (`http` or `https`, host present, no userinfo,
/// no query string, no fragment).
pub(crate) fn parse_sync_base_url(raw: &str, label: &str) -> Result<Url, DuskError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            format!("{label} must not be empty"),
            false,
        ));
    }

    let url = Url::parse(trimmed).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            format!("{label} is not a valid HTTP/HTTPS URL"),
            false,
        )
    })?;

    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            format!("{label} must use http:// or https:// with a valid host"),
            false,
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            format!("{label} must not contain embedded credentials"),
            false,
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            format!("{label} must not contain query parameters or fragments"),
            false,
        ));
    }

    Ok(url)
}

/// Constructs a sensitive [`HeaderValue`] so reqwest suppresses it in debug formatting.
pub(crate) fn header_value_sensitive(raw: &str, label: &str) -> Result<HeaderValue, DuskError> {
    let mut val = HeaderValue::from_str(raw).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_header",
            format!("{label} contains invalid HTTP header characters"),
            false,
        )
    })?;
    val.set_sensitive(true);
    Ok(val)
}

/// Encodes bytes using RFC 3986 / AWS SigV4 rules:
/// only `A-Z`, `a-z`, `0-9`, `-`, `_`, `.`, `~` remain unencoded; space becomes `%20` (never `+`).
pub(crate) fn aws_uri_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(nibble_to_upper_hex(b >> 4));
            out.push(nibble_to_upper_hex(b & 0x0f));
        }
    }
    out
}

fn nibble_to_upper_hex(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Strictly percent-decodes a URL path string into valid UTF-8.
///
/// Always run this **before** [`crate::sync::backend::normalize_remote_path`] so encoded
/// traversal segments such as `%2e%2e`, `%5c`, or `%00` are caught and rejected.
pub(crate) fn percent_decode_strict(input: &str) -> Result<String, SyncBackendError> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(SyncBackendError::InvalidPath {
                    detail: "truncated percent-encoding in remote path".to_string(),
                });
            }
            let hi = hex_nibble(bytes[i + 1]).ok_or_else(|| SyncBackendError::InvalidPath {
                detail: "invalid percent-encoding hex digit in remote path".to_string(),
            })?;
            let lo = hex_nibble(bytes[i + 2]).ok_or_else(|| SyncBackendError::InvalidPath {
                detail: "invalid percent-encoding hex digit in remote path".to_string(),
            })?;
            decoded.push((hi << 4) | lo);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| SyncBackendError::InvalidPath {
        detail: "remote path is not valid UTF-8 after percent-decoding".to_string(),
    })
}

/// Formats an HTTP `Host` header value from a parsed [`Url`], omitting default ports and
/// preserving brackets around IPv6 addresses.
pub(crate) fn format_host_header(url: &Url) -> Result<String, DuskError> {
    let host = url.host_str().ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.sync.invalid_endpoint",
            "URL is missing host component",
            false,
        )
    })?;
    let default_port = match url.scheme() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    match url.port() {
        Some(port) if Some(port) != default_port => Ok(format!("{host}:{port}")),
        _ => Ok(host.to_string()),
    }
}

/// Splits a URL path into non-empty decoded segments, rejecting invalid percent-encoding.
pub(crate) fn split_decoded_base_segments(url: &Url) -> Result<Vec<String>, DuskError> {
    let mut segments = Vec::new();
    for raw in url.path().split('/') {
        if raw.is_empty() {
            continue;
        }
        let decoded = percent_decode_strict(raw)?;
        if decoded == "." || decoded == ".." || decoded.contains('\\') || decoded.contains('\0') {
            return Err(SyncBackendError::InvalidPath {
                detail: "base URL path contains unsafe segment".to_string(),
            }
            .into());
        }
        segments.push(decoded);
    }
    Ok(segments)
}

/// Joins decoded path segments into a canonical RFC-3986-encoded URI path (always starting with `/`).
pub(crate) fn encode_canonical_uri_path(segments: &[&str], trailing_slash: bool) -> String {
    if segments.is_empty() {
        return "/".to_string();
    }
    let mut out = String::new();
    for seg in segments {
        out.push('/');
        out.push_str(&aws_uri_encode(seg));
    }
    if trailing_slash {
        out.push('/');
    }
    out
}

/// Parses an integer-seconds `Retry-After` HTTP header, clamped to [`MAX_RETRY_AFTER_SECS`].
pub(crate) fn parse_retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    raw.parse::<u64>()
        .ok()
        .map(|secs| secs.min(MAX_RETRY_AFTER_SECS))
}

/// Computes the backoff delay before retry `attempt` (0-indexed).
pub(crate) fn compute_retry_delay(attempt: u32, retry_after_secs: Option<u64>) -> Duration {
    let jitter_ms = rand::thread_rng().gen_range(0..=RETRY_JITTER_MAX_MS);
    if let Some(secs) = retry_after_secs {
        if secs == 0 {
            return Duration::from_millis(jitter_ms.min(20));
        }
        return Duration::from_secs(secs.min(MAX_RETRY_AFTER_SECS));
    }
    let exp = BASE_RETRY_BACKOFF_MS.saturating_mul(1u64 << attempt.min(10));
    let capped = exp.min(MAX_RETRY_BACKOFF_MS);
    Duration::from_millis(capped.saturating_add(jitter_ms))
}

/// Extracts [`RemoteObjectMeta`] from HTTP response headers.
pub(crate) fn extract_response_meta(
    path: String,
    headers: &HeaderMap,
    fallback_size: u64,
) -> RemoteObjectMeta {
    let etag = headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let size_bytes = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(fallback_size);
    let last_modified = headers
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    RemoteObjectMeta {
        path,
        etag,
        size_bytes,
        last_modified,
    }
}

/// Compares an XML element local name against an ASCII literal, ignoring case and namespace prefix.
pub(crate) fn xml_local_name_eq(local_name: &[u8], expected_ascii: &[u8]) -> bool {
    local_name.eq_ignore_ascii_case(expected_ascii)
}

/// Maps a [`reqwest::Error`] into a sanitized [`SyncBackendError`].
pub(crate) fn map_sync_reqwest_error(err: &reqwest::Error, secrets: &[&str]) -> SyncBackendError {
    let detail = sanitize_sync_error_text(&err.to_string(), secrets);
    let retryable = err.is_timeout() || err.is_connect() || err.is_request();
    SyncBackendError::Network { detail, retryable }
}

/// Reads at most [`MAX_ERROR_BODY_BYTES`] incrementally from a response body and sanitizes it.
pub(crate) async fn read_sanitized_error_body(
    mut response: reqwest::Response,
    secrets: &[&str],
) -> String {
    let mut buf = Vec::with_capacity(MAX_ERROR_BODY_BYTES.min(1024));
    while buf.len() < MAX_ERROR_BODY_BYTES {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = MAX_ERROR_BODY_BYTES - buf.len();
                if chunk.len() >= remaining {
                    buf.extend_from_slice(&chunk[..remaining]);
                    break;
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) | Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    sanitize_sync_error_text(text.trim(), secrets)
}

/// Strips raw secrets, URL userinfo, auth headers, and SigV4 credential/signature tokens from text.
pub(crate) fn sanitize_sync_error_text(input: &str, secrets: &[&str]) -> String {
    let mut out = input.to_owned();
    for raw in secrets {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        out = out.replace(raw, "[REDACTED]");
        if trimmed != *raw {
            out = out.replace(trimmed, "[REDACTED]");
        }
        let encoded = aws_uri_encode(trimmed);
        if encoded != trimmed {
            out = out.replace(&encoded, "[REDACTED]");
        }
    }

    out = redact_url_userinfo(&out);
    out = redact_header_line(&out, "authorization:");
    out = redact_header_line(&out, "x-amz-security-token:");
    out = redact_header_line(&out, "set-cookie:");
    out = redact_header_line(&out, "cookie:");
    out = redact_auth_scheme_token(&out, "bearer");
    out = redact_auth_scheme_token(&out, "basic");
    out = redact_token_after_prefix(&out, "credential=");
    out = redact_token_after_prefix(&out, "signature=");
    out = redact_token_after_prefix(&out, "x-amz-credential=");
    out = redact_token_after_prefix(&out, "x-amz-signature=");

    truncate_utf8(&out, MAX_ERROR_DETAIL_BYTES)
}

fn redact_url_userinfo(input: &str) -> String {
    if !input.contains("://") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = input[cursor..].find("://") else {
            out.push_str(&input[cursor..]);
            break;
        };
        let authority_start = cursor + rel + 3;
        out.push_str(&input[cursor..authority_start]);
        let authority_end = input[authority_start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')'))
            .map_or(input.len(), |offset| authority_start + offset);
        let authority = &input[authority_start..authority_end];
        if let Some(at_pos) = authority.rfind('@') {
            out.push_str("[REDACTED]@");
            out.push_str(&authority[at_pos + 1..]);
        } else {
            out.push_str(authority);
        }
        cursor = authority_end;
    }
    out
}

fn redact_header_line(input: &str, header_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains(header_lower) {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(header_lower) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let start = cursor + rel;
        let val_start = start + header_lower.len();
        let boundary_ok = start == 0
            || !matches!(
                input.as_bytes()[start - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_'
            );
        if !boundary_ok {
            out.push_str(&input[cursor..val_start]);
            cursor = val_start;
            continue;
        }
        out.push_str(&input[cursor..val_start]);
        let line_end = input[val_start..]
            .find(['\r', '\n'])
            .map_or(input.len(), |offset| val_start + offset);
        out.push_str(" [REDACTED]");
        cursor = line_end;
    }
    out
}

fn redact_auth_scheme_token(input: &str, scheme_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains(scheme_lower) {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(scheme_lower) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let start = cursor + rel;
        let after_scheme = start + scheme_lower.len();
        let left_ok = start == 0
            || !matches!(
                input.as_bytes()[start - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-'
            );
        let ws_len = input[after_scheme..]
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        if !left_ok || ws_len == 0 {
            out.push_str(&input[cursor..after_scheme]);
            cursor = after_scheme;
            continue;
        }
        let val_start = after_scheme + ws_len;
        out.push_str(&input[cursor..val_start]);
        let val_end = input[val_start..]
            .find(|c: char| {
                c.is_whitespace() || matches!(c, ',' | ';' | '&' | '"' | '\'' | ')' | '}' | '#')
            })
            .map_or(input.len(), |offset| val_start + offset);
        if val_end > val_start {
            out.push_str("[REDACTED]");
        }
        cursor = val_end;
    }
    out
}

fn redact_token_after_prefix(input: &str, prefix_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains(prefix_lower) {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while cursor < input.len() {
        let Some(rel) = lower[cursor..].find(prefix_lower) else {
            out.push_str(&input[cursor..]);
            break;
        };
        let start = cursor + rel;
        let val_start = start + prefix_lower.len();
        let boundary_ok = start == 0
            || !matches!(
                input.as_bytes()[start - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-'
            );
        if !boundary_ok {
            out.push_str(&input[cursor..val_start]);
            cursor = val_start;
            continue;
        }
        out.push_str(&input[cursor..val_start]);
        let val_end = input[val_start..]
            .find(|c: char| {
                c.is_whitespace() || matches!(c, ',' | ';' | '&' | '"' | '\'' | ')' | '}' | '#')
            })
            .map_or(input.len(), |offset| val_start + offset);
        if val_end > val_start {
            out.push_str("[REDACTED]");
        }
        cursor = val_end;
    }
    out
}

fn truncate_utf8(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    let mut truncated = input[..end].to_owned();
    truncated.push_str("...[truncated]");
    truncated
}
