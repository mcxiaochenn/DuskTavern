//! Lightweight Hitokoto (一言) public quote fetcher for the About screen.
//!
//! Runs through Rust's `reqwest` (`rustls-tls-webpki-roots`, `redirect(Policy::none())`)
//! with strict timeout and byte limits so Android arm64 certificate verification and
//! network isolation remain consistent with the rest of `dusk_core`.

use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, USER_AGENT};
use serde_json::Value;

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::llm::build_http_client;

/// Official Hitokoto v1 JSON API endpoint.
pub const DEFAULT_HITOKOTO_URL: &str = "https://v1.hitokoto.cn/?encode=json";

const HITOKOTO_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const HITOKOTO_TOTAL_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_HITOKOTO_BODY_BYTES: usize = 16 * 1024;

/// Parsed Hitokoto quote returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HitokotoQuote {
    pub text: String,
    pub from: Option<String>,
    pub from_who: Option<String>,
}

/// Fetches a quote from the official Hitokoto API (`https://v1.hitokoto.cn/?encode=json`).
pub async fn fetch_hitokoto() -> Result<HitokotoQuote, DuskError> {
    fetch_hitokoto_from_url(DEFAULT_HITOKOTO_URL, false).await
}

/// Fetches a Hitokoto-compatible JSON payload from `url` (separated for offline mock tests).
pub async fn fetch_hitokoto_from_url(
    url: &str,
    no_proxy: bool,
) -> Result<HitokotoQuote, DuskError> {
    let client = build_http_client(HITOKOTO_CONNECT_TIMEOUT, no_proxy)?;
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static(concat!("DuskTavern/", env!("CARGO_PKG_VERSION"))),
    );

    let deadline = tokio::time::Instant::now() + HITOKOTO_TOTAL_TIMEOUT;
    let response = tokio::time::timeout_at(deadline, client.get(url).headers(headers).send())
        .await
        .map_err(|_| {
            DuskError::new(
                DuskErrorCode::NetworkTimeout,
                "error.hitokoto.timeout",
                "timed out fetching Hitokoto quote",
                true,
            )
        })?
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.hitokoto.transport",
                format!("failed to reach Hitokoto API: {err}"),
                true,
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.hitokoto.http_error",
            format!("Hitokoto API returned HTTP {}", status.as_u16()),
            true,
        ));
    }

    let mut stream = response.bytes_stream();
    let mut collected = Vec::new();
    loop {
        let next = tokio::time::timeout_at(deadline, stream.next())
            .await
            .map_err(|_| {
                DuskError::new(
                    DuskErrorCode::NetworkTimeout,
                    "error.hitokoto.timeout",
                    "timed out reading Hitokoto quote body",
                    true,
                )
            })?;
        let Some(chunk_res) = next else {
            break;
        };
        let chunk = chunk_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.hitokoto.transport",
                format!("failed reading Hitokoto response: {err}"),
                true,
            )
        })?;
        let remaining = MAX_HITOKOTO_BODY_BYTES.saturating_sub(collected.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        collected.extend_from_slice(&chunk[..take]);
        if collected.len() >= MAX_HITOKOTO_BODY_BYTES {
            break;
        }
    }

    let parsed: Value = serde_json::from_slice(&collected).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.hitokoto.invalid_json",
            format!("invalid Hitokoto JSON payload: {err}"),
            false,
        )
    })?;

    let text = parsed
        .get("hitokoto")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.hitokoto.empty_quote",
                "Hitokoto payload missing non-empty `hitokoto` field",
                false,
            )
        })?
        .to_owned();

    let from = parsed
        .get("from")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let from_who = parsed
        .get("from_who")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    Ok(HitokotoQuote {
        text,
        from,
        from_who,
    })
}
