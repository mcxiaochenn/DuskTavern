//! GitHub avatar fetcher with 7-day local cache (`local/cache/avatars/<login>.png`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::Client;

use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::vault::atomic_write_bytes;

const MAX_AVATAR_BYTES: usize = 512 * 1024;
const AVATAR_CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const AVATAR_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

pub fn avatars_cache_dir(local_root: &Path) -> PathBuf {
    local_root.join("cache").join("avatars")
}

fn validate_github_login(login: &str) -> Result<String, DuskError> {
    let trimmed = login.trim();
    if trimmed.is_empty()
        || trimmed.len() > 39
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.avatar.invalid_login",
            "GitHub login must contain only ASCII alphanumeric characters and '-'",
            false,
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn is_png_or_jpeg(bytes: &[u8]) -> bool {
    let is_png = bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n";
    let is_jpeg = bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF;
    is_png || is_jpeg
}

/// Fetches a GitHub user's avatar PNG/JPEG, caching locally for 7 days.
/// Falls back to stale cached bytes when offline.
pub async fn fetch_github_avatar(
    local_root: &Path,
    login: &str,
    size: u32,
) -> Result<Vec<u8>, DuskError> {
    let safe_login = validate_github_login(login)?;
    let clamped_size = size.clamp(32, 256);
    let cache_path = avatars_cache_dir(local_root).join(format!("{safe_login}.png"));

    let cached = fs::read(&cache_path).ok().filter(|b| is_png_or_jpeg(b));
    if let Some(ref bytes) = cached {
        if let Ok(meta) = fs::metadata(&cache_path) {
            if let Ok(modified) = meta.modified() {
                if SystemTime::now()
                    .duration_since(modified)
                    .map(|age| age < AVATAR_CACHE_TTL)
                    .unwrap_or(false)
                {
                    return Ok(bytes.clone());
                }
            }
        }
    }

    let url = format!("https://github.com/{safe_login}.png?size={clamped_size}");
    match fetch_avatar_bytes(&url).await {
        Ok(bytes) => {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = atomic_write_bytes(&cache_path, &bytes, "local/cache/avatars/<login>.png");
            Ok(bytes)
        }
        Err(err) => {
            if let Some(stale) = cached {
                Ok(stale)
            } else {
                Err(err)
            }
        }
    }
}

async fn fetch_avatar_bytes(url: &str) -> Result<Vec<u8>, DuskError> {
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(AVATAR_FETCH_TIMEOUT)
        .redirect(Policy::limited(5))
        .user_agent("DuskTavern/0.2.0")
        .build()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.avatar.client_init_failed",
                format!("failed to initialize HTTP client: {err}"),
                false,
            )
        })?;

    let resp = client.get(url).send().await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.avatar.fetch_failed",
            format!("failed to fetch GitHub avatar: {err}"),
            true,
        )
    })?;

    if !resp.status().is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.avatar.http_error",
            format!("GitHub avatar returned HTTP {}", resp.status().as_u16()),
            true,
        ));
    }

    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.avatar.read_failed",
                format!("failed to read avatar bytes: {err}"),
                true,
            )
        })?;
        if out.len() + chunk.len() > MAX_AVATAR_BYTES {
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.avatar.too_large",
                "avatar image exceeds 512 KB limit",
                false,
            ));
        }
        out.extend_from_slice(&chunk);
    }

    if !is_png_or_jpeg(&out) {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.avatar.invalid_image",
            "fetched avatar is not a valid PNG or JPEG image",
            false,
        ));
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_validation_rejects_traversal_and_symbols() {
        assert!(validate_github_login("mcxiaochenn").is_ok());
        assert!(validate_github_login("../etc").is_err());
        assert!(validate_github_login("a/b").is_err());
        assert!(validate_github_login("").is_err());
    }
}
