//! GitHub avatar fetcher with 7-day local cache (`local/cache/avatars/<login>.png`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, Url};

use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::vault::atomic_write_bytes;

const MAX_AVATAR_BYTES: usize = 512 * 1024;
const AVATAR_CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const AVATAR_FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const AVATAR_USER_AGENT: &str = concat!("DuskTavern/", env!("CARGO_PKG_VERSION"));

static AVATAR_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();

pub fn avatars_cache_dir(local_root: &Path) -> PathBuf {
    local_root.join("cache").join("avatars")
}

fn validate_github_login(login: &str) -> Result<String, DuskError> {
    let trimmed = login.trim();
    if trimmed.is_empty()
        || trimmed.len() > 39
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || trimmed.contains("--")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.avatar.invalid_login",
            "GitHub login must be a valid ASCII username",
            false,
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn is_allowed_avatar_url(url: &Url) -> bool {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    host == "github.com"
        || host == "avatars.githubusercontent.com"
        || host == "identicons.github.com"
        || host.ends_with(".githubusercontent.com")
}

fn get_avatar_client() -> Result<&'static Client, DuskError> {
    let res = AVATAR_CLIENT.get_or_init(|| {
        let policy = Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                attempt.error("too many redirects while fetching GitHub avatar")
            } else if !is_allowed_avatar_url(attempt.url()) {
                attempt.error("blocked redirect to disallowed host or non-HTTPS scheme")
            } else {
                attempt.follow()
            }
        });
        Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(AVATAR_FETCH_TIMEOUT)
            .redirect(policy)
            .user_agent(AVATAR_USER_AGENT)
            .build()
            .map_err(|err| err.to_string())
    });
    res.as_ref().map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.avatar.client_init_failed",
            format!("failed to initialize HTTP client: {err}"),
            false,
        )
    })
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

    let read_path = cache_path.clone();
    let (cached, is_fresh) = tokio::task::spawn_blocking(move || {
        let cached = fs::read(&read_path).ok().filter(|b| is_png_or_jpeg(b));
        let fresh = cached.is_some()
            && fs::metadata(&read_path)
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                .is_some_and(|age| age < AVATAR_CACHE_TTL);
        (cached, fresh)
    })
    .await
    .unwrap_or((None, false));

    if is_fresh {
        if let Some(bytes) = cached {
            return Ok(bytes);
        }
    }

    let url = format!("https://github.com/{safe_login}.png?size={clamped_size}");
    match fetch_avatar_bytes(&url).await {
        Ok(bytes) => {
            let write_path = cache_path.clone();
            let write_bytes = bytes.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(parent) = write_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = atomic_write_bytes(
                    &write_path,
                    &write_bytes,
                    "local/cache/avatars/<login>.png",
                );
            })
            .await;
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
    let parsed = Url::parse(url).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.avatar.invalid_url",
            "invalid GitHub avatar URL",
            false,
        )
    })?;
    if !is_allowed_avatar_url(&parsed) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.avatar.disallowed_host",
            "GitHub avatar URL host is not allowed",
            false,
        ));
    }

    let client = get_avatar_client()?;
    let resp = client.get(parsed).send().await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.avatar.fetch_failed",
            format!("failed to fetch GitHub avatar: {err}"),
            true,
        )
    })?;

    if !is_allowed_avatar_url(resp.url()) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.avatar.disallowed_host",
            "GitHub avatar redirected to disallowed host",
            false,
        ));
    }

    if !resp.status().is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.avatar.http_error",
            format!("GitHub avatar returned HTTP {}", resp.status().as_u16()),
            true,
        ));
    }

    if resp
        .content_length()
        .is_some_and(|n| n > MAX_AVATAR_BYTES as u64)
    {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.avatar.too_large",
            "avatar image exceeds 512 KB limit",
            false,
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
        if out.len().saturating_add(chunk.len()) > MAX_AVATAR_BYTES {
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
        assert!(validate_github_login("my-user-1").is_ok());
        assert!(validate_github_login("-leading").is_err());
        assert!(validate_github_login("trailing-").is_err());
        assert!(validate_github_login("double--dash").is_err());
        assert!(validate_github_login("../etc").is_err());
        assert!(validate_github_login("a/b").is_err());
        assert!(validate_github_login("").is_err());
    }

    #[test]
    fn avatar_url_allowlist_blocks_http_and_non_github_hosts() {
        assert!(is_allowed_avatar_url(
            &Url::parse("https://github.com/mcxiaochenn.png").unwrap()
        ));
        assert!(is_allowed_avatar_url(
            &Url::parse("https://avatars.githubusercontent.com/u/12345").unwrap()
        ));
        assert!(!is_allowed_avatar_url(
            &Url::parse("http://avatars.githubusercontent.com/u/12345").unwrap()
        ));
        assert!(!is_allowed_avatar_url(
            &Url::parse("https://127.0.0.1/avatar.png").unwrap()
        ));
        assert!(!is_allowed_avatar_url(
            &Url::parse("https://evil.example/avatar.png").unwrap()
        ));
    }
}
