//! Dual-route update checker (GitHub Releases & configurable EdgeOne/Pages mirror)
//! and SHA-256 verified streaming downloader.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::domain::{new_uuid_v7, DuskError, DuskErrorCode};
use crate::update::manifest::{
    is_update_available, parse_sha256_sums, resolve_asset_url, select_asset_for_platform,
    PagesUpdatesIndex, UpdateAsset, UpdateAssetPart, UpdateChannel, UpdateManifest,
    PAGES_UPDATES_SCHEMA, UPDATE_MANIFEST_SCHEMA,
};
use crate::update::mirror::{
    is_allowed_mirror_download_url, normalize_mirror_base_url, UpdateSource,
};

pub const DEFAULT_GITHUB_REPO: &str = "mcxiaochenn/DuskTavern";
pub const UPDATES_DIR_NAME: &str = "updates";
pub const MAX_UPDATE_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckRequest {
    pub channel: UpdateChannel,
    pub local_version: String,
    pub local_build: u64,
    pub platform: String,
    pub arch: String,
    #[serde(default)]
    pub source: UpdateSource,
    /// Optional `owner/repo` slug override (defaults to `DEFAULT_GITHUB_REPO`).
    #[serde(default)]
    pub github_repo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub has_update: bool,
    pub channel: UpdateChannel,
    pub reason: String,
    pub latest: Option<UpdateManifest>,
    pub selected_asset: Option<UpdateAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDownloadProgress {
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub done: bool,
    pub file_path: Option<String>,
}

pub fn updates_dir(local_root: &Path) -> PathBuf {
    local_root.join(UPDATES_DIR_NAME)
}

fn resolve_repo_slug(raw: Option<&str>) -> String {
    let candidate = raw.unwrap_or("").trim();
    if is_valid_repo_slug(candidate) {
        candidate.to_owned()
    } else {
        DEFAULT_GITHUB_REPO.to_owned()
    }
}

fn is_valid_repo_slug(slug: &str) -> bool {
    let mut parts = slug.split('/');
    let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_windows_reserved_stem(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn validate_asset_filename(raw: &str) -> Result<String, DuskError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.ends_with('.')
        || trimmed.ends_with(' ')
        || is_windows_reserved_stem(trimmed)
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_asset_name",
            "asset filename is invalid",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

fn is_allowed_github_download_url(url: &Url, repo: &str) -> bool {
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
    if host == "github.com" {
        let lower_path = url.path().to_ascii_lowercase();
        let expected_prefix = format!("/{}/releases/download/", repo.to_ascii_lowercase());
        return lower_path.starts_with(&expected_prefix);
    }
    host == "objects.githubusercontent.com" || host == "release-assets.githubusercontent.com"
}

fn is_allowed_download_url_for_context(
    url: &Url,
    repo: &str,
    allowed_mirror: Option<&Url>,
    strict_https: bool,
) -> bool {
    if is_allowed_github_download_url(url, repo) {
        return true;
    }
    if let Some(mirror_base) = allowed_mirror {
        if is_allowed_mirror_download_url(url, mirror_base, strict_https) {
            return true;
        }
    }
    false
}

fn is_allowed_release_html_url(raw_url: &str, repo: &str, allowed_mirror: Option<&Url>) -> bool {
    let Ok(url) = Url::parse(raw_url.trim()) else {
        return false;
    };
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
    if host == "github.com" {
        let lower_path = url.path().to_ascii_lowercase();
        let expected_prefix = format!("/{}/releases/", repo.to_ascii_lowercase());
        return lower_path.starts_with(&expected_prefix);
    }
    if let Some(mirror_base) = allowed_mirror {
        if let Some(m_host) = mirror_base.host_str().map(str::to_ascii_lowercase) {
            return host == m_host;
        }
    }
    false
}

/// Validates that an update download URL points exclusively to official GitHub release hosts.
pub fn is_allowed_download_host(raw_url: &str) -> Result<Url, DuskError> {
    is_allowed_download_host_with_mirror(raw_url, None, true)
}

/// Validates that an update download URL points either to official GitHub release hosts
/// or to the authorized `allowed_mirror` origin under `/files/`.
pub fn is_allowed_download_host_with_mirror(
    raw_url: &str,
    allowed_mirror: Option<&Url>,
    strict_https: bool,
) -> Result<Url, DuskError> {
    let url = Url::parse(raw_url.trim()).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_url",
            "update download URL is invalid",
            false,
        )
    })?;
    if !is_allowed_download_url_for_context(&url, DEFAULT_GITHUB_REPO, allowed_mirror, strict_https)
    {
        let host = url.host_str().unwrap_or("");
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.disallowed_host",
            format!("refusing to download update from disallowed host '{host}'"),
            false,
        ));
    }
    Ok(url)
}

fn build_redirect_policy(
    enforce_hosts: bool,
    repo: String,
    allowed_mirror: Option<Url>,
    strict_https: bool,
) -> Policy {
    if !enforce_hosts {
        return Policy::limited(6);
    }
    Policy::custom(move |attempt| {
        if attempt.previous().len() >= 6 {
            attempt.error("too many redirects while contacting update server")
        } else if !is_allowed_download_url_for_context(
            attempt.url(),
            &repo,
            allowed_mirror.as_ref(),
            strict_https,
        ) {
            attempt.error("blocked redirect to disallowed update host or non-HTTPS scheme")
        } else {
            attempt.follow()
        }
    })
}

fn build_metadata_client(
    app_version: &str,
    enforce_hosts: bool,
    repo: String,
    allowed_mirror: Option<Url>,
    strict_https: bool,
) -> Result<Client, DuskError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(build_redirect_policy(
            enforce_hosts,
            repo,
            allowed_mirror,
            strict_https,
        ))
        .user_agent(format!("DuskTavern/{app_version}"))
        .build()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.update.client_init_failed",
                format!("failed to create update HTTP client: {err}"),
                false,
            )
        })
}

fn build_download_client(
    app_version: &str,
    enforce_hosts: bool,
    repo: String,
    allowed_mirror: Option<Url>,
    strict_https: bool,
) -> Result<Client, DuskError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .redirect(build_redirect_policy(
            enforce_hosts,
            repo,
            allowed_mirror,
            strict_https,
        ))
        .user_agent(format!("DuskTavern/{app_version}"))
        .build()
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::InternalError,
                "error.update.client_init_failed",
                format!("failed to create update download HTTP client: {err}"),
                false,
            )
        })
}

async fn read_bounded_bytes(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, DuskError> {
    if resp.content_length().is_some_and(|n| n > max_bytes as u64) {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.metadata_too_large",
            "update metadata response exceeds size limit",
            false,
        ));
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|err| {
            DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.update.network_failed",
                format!("failed to read update metadata: {err}"),
                true,
            )
        })?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.update.metadata_too_large",
                "update metadata response exceeds size limit",
                false,
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Checks the configured Pages mirror (`<base_url>/files/updates.json`) for updates on the
/// selected channel.
pub async fn check_update_from_pages_mirror(
    base_url: &str,
    req: &UpdateCheckRequest,
    strict_https: bool,
) -> Result<UpdateCheckResult, DuskError> {
    let repo = resolve_repo_slug(req.github_repo.as_deref());
    let normalized_base = normalize_mirror_base_url(base_url, strict_https)?;
    let base_str = normalized_base.as_str().trim_end_matches('/').to_owned();
    let endpoint = format!("{base_str}/files/updates.json");

    let client = build_metadata_client(
        &req.local_version,
        strict_https,
        repo.clone(),
        Some(normalized_base.clone()),
        strict_https,
    )?;

    let resp = client.get(&endpoint).send().await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.update.network_failed",
            format!("failed to contact mirror update server: {err}"),
            true,
        )
    })?;

    if resp.status().as_u16() == 403 || resp.status().as_u16() == 429 {
        return Err(DuskError::new(
            DuskErrorCode::RateLimited,
            "error.update.rate_limited",
            "update mirror rate limit reached; please try again later",
            true,
        ));
    }
    if resp.status().as_u16() == 404 {
        return Ok(UpdateCheckResult {
            has_update: false,
            channel: req.channel,
            reason: "no_release_found".to_owned(),
            latest: None,
            selected_asset: None,
        });
    }
    if !resp.status().is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.update.http_error",
            format!("update mirror returned HTTP {}", resp.status().as_u16()),
            true,
        ));
    }

    let bytes = read_bounded_bytes(resp, MAX_METADATA_BODY_BYTES).await?;
    let index: PagesUpdatesIndex = serde_json::from_slice(&bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.invalid_json",
            format!("failed to parse updates.json: {err}"),
            false,
        )
    })?;

    if index.schema < 1 || index.schema > PAGES_UPDATES_SCHEMA {
        return Err(DuskError::new(
            DuskErrorCode::FormatUnsupported,
            "error.update.unsupported_schema",
            format!("unsupported updates index schema {}", index.schema),
            false,
        ));
    }

    let Some(mut manifest) = index.channels.get(req.channel.as_str()).cloned() else {
        return Ok(UpdateCheckResult {
            has_update: false,
            channel: req.channel,
            reason: "no_release_found".to_owned(),
            latest: None,
            selected_asset: None,
        });
    };

    for asset in &mut manifest.assets {
        asset.download_url = resolve_asset_url(&base_str, &asset.download_url);
        for part in &mut asset.parts {
            part.download_url = resolve_asset_url(&base_str, &part.download_url);
        }
    }

    if manifest.html_url.trim().is_empty()
        || (strict_https
            && !is_allowed_release_html_url(&manifest.html_url, &repo, Some(&normalized_base)))
    {
        manifest.html_url = format!("{base_str}/");
    }

    let (has_update, reason) = is_update_available(
        req.channel,
        &req.local_version,
        req.local_build,
        &manifest.version,
        manifest.build,
    );
    let selected_asset =
        select_asset_for_platform(&manifest.assets, &req.platform, &req.arch).cloned();

    Ok(UpdateCheckResult {
        has_update,
        channel: req.channel,
        reason,
        latest: Some(manifest),
        selected_asset,
    })
}

/// Checks GitHub Releases (or a custom mock base URL in tests) for updates on the selected channel.
pub async fn check_update_with_base(
    api_base: &str,
    req: &UpdateCheckRequest,
) -> Result<UpdateCheckResult, DuskError> {
    if let UpdateSource::PagesMirror { ref base_url } = req.source {
        let strict_https = !api_base.starts_with("http://127.0.0.1");
        return check_update_from_pages_mirror(base_url, req, strict_https).await;
    }

    let repo = resolve_repo_slug(req.github_repo.as_deref());
    let enforce_github = api_base
        .trim()
        .eq_ignore_ascii_case("https://api.github.com");
    let endpoint = match req.channel {
        UpdateChannel::Stable => format!("{api_base}/repos/{repo}/releases/latest"),
        UpdateChannel::Dev => format!("{api_base}/repos/{repo}/releases/tags/dev-latest"),
    };

    let client =
        build_metadata_client(&req.local_version, enforce_github, repo.clone(), None, true)?;
    let resp = client.get(&endpoint).send().await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.update.network_failed",
            format!("failed to contact update server: {err}"),
            true,
        )
    })?;

    if resp.status().as_u16() == 403 || resp.status().as_u16() == 429 {
        return Err(DuskError::new(
            DuskErrorCode::RateLimited,
            "error.update.rate_limited",
            "GitHub API rate limit reached; please try again later",
            true,
        ));
    }
    if resp.status().as_u16() == 404 {
        return Ok(UpdateCheckResult {
            has_update: false,
            channel: req.channel,
            reason: "no_release_found".to_owned(),
            latest: None,
            selected_asset: None,
        });
    }
    if !resp.status().is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.update.http_error",
            format!("update endpoint returned HTTP {}", resp.status().as_u16()),
            true,
        ));
    }

    let release_bytes = read_bounded_bytes(resp, MAX_METADATA_BODY_BYTES).await?;
    let release_json: Value = serde_json::from_slice(&release_bytes).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.invalid_json",
            format!("failed to parse release JSON: {err}"),
            false,
        )
    })?;

    let assets_arr = release_json
        .get("assets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut manifest_url: Option<String> = None;
    let mut sha_sums_url: Option<String> = None;
    let mut url_by_name = std::collections::BTreeMap::new();
    let mut size_by_name = std::collections::BTreeMap::new();

    for asset in &assets_arr {
        let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        let dl = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let sz = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        if name == "update-manifest.json" && !dl.is_empty() {
            manifest_url = Some(dl.to_owned());
        } else if name == "SHA256SUMS.txt" && !dl.is_empty() {
            sha_sums_url = Some(dl.to_owned());
        }
        if !name.is_empty() && !dl.is_empty() {
            url_by_name.insert(name.to_owned(), dl.to_owned());
            size_by_name.insert(name.to_owned(), sz);
        }
    }

    let mut manifest_opt: Option<UpdateManifest> = None;
    if let Some(m_url) = manifest_url {
        let url_ok = !enforce_github
            || Url::parse(&m_url)
                .map(|u| is_allowed_github_download_url(&u, &repo))
                .unwrap_or(false);
        if url_ok {
            if let Ok(m_resp) = client.get(&m_url).send().await {
                if m_resp.status().is_success() {
                    if let Ok(m_bytes) = read_bounded_bytes(m_resp, MAX_METADATA_BODY_BYTES).await {
                        if let Ok(mut parsed) = serde_json::from_slice::<UpdateManifest>(&m_bytes) {
                            if parsed.schema >= 1
                                && parsed.schema <= UPDATE_MANIFEST_SCHEMA
                                && parsed.channel == req.channel
                            {
                                for asset in &mut parsed.assets {
                                    if asset.download_url.is_empty() {
                                        if let Some(dl) = url_by_name.get(&asset.name) {
                                            asset.download_url = dl.clone();
                                        }
                                    }
                                    if asset.size == 0 {
                                        if let Some(sz) = size_by_name.get(&asset.name) {
                                            asset.size = *sz;
                                        }
                                    }
                                }
                                manifest_opt = Some(parsed);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut manifest = match manifest_opt {
        Some(m) => m,
        None => {
            // Fallback synthesis from GitHub release metadata + SHA256SUMS.txt
            let sha_map = match sha_sums_url {
                Some(s_url)
                    if !enforce_github
                        || Url::parse(&s_url)
                            .map(|u| is_allowed_github_download_url(&u, &repo))
                            .unwrap_or(false) =>
                {
                    match client.get(&s_url).send().await {
                        Ok(r) if r.status().is_success() => {
                            read_bounded_bytes(r, MAX_METADATA_BODY_BYTES)
                                .await
                                .ok()
                                .and_then(|b| String::from_utf8(b).ok())
                                .map(|t| parse_sha256_sums(&t))
                                .unwrap_or_default()
                        }
                        _ => std::collections::BTreeMap::new(),
                    }
                }
                _ => std::collections::BTreeMap::new(),
            };
            let tag = release_json
                .get("tag_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let notes = release_json
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let html_url = release_json
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let published_at = release_json
                .get("published_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();

            let mut parsed_assets = Vec::new();
            for (name, dl) in &url_by_name {
                let lower = name.to_ascii_lowercase();
                let is_windows = lower.contains("windows");
                let is_linux = lower.contains("linux");
                let (platform, arch) = if lower.ends_with(".apk") && lower.contains("arm64") {
                    ("android", "arm64")
                } else if is_windows && (lower.ends_with(".zip") || lower.ends_with(".exe")) {
                    ("windows", "x64")
                } else if is_linux && (lower.ends_with(".tar.gz") || lower.ends_with(".appimage")) {
                    ("linux", "x64")
                } else {
                    continue;
                };
                parsed_assets.push(UpdateAsset {
                    platform: platform.to_owned(),
                    arch: arch.to_owned(),
                    name: name.clone(),
                    size: size_by_name.get(name).copied().unwrap_or(0),
                    sha256: sha_map.get(name).cloned().unwrap_or_default(),
                    download_url: dl.clone(),
                    parts: Vec::new(),
                });
            }

            UpdateManifest {
                schema: 1,
                channel: req.channel,
                version: tag.trim_start_matches(['v', 'V']).to_owned(),
                build: 0,
                git_sha: String::new(),
                tag,
                published_at,
                notes,
                html_url,
                assets: parsed_assets,
                signature: None,
            }
        }
    };

    if enforce_github
        && !manifest.html_url.is_empty()
        && !is_allowed_release_html_url(&manifest.html_url, &repo, None)
    {
        manifest.html_url = format!("https://github.com/{repo}/releases");
    }

    let (has_update, reason) = is_update_available(
        req.channel,
        &req.local_version,
        req.local_build,
        &manifest.version,
        manifest.build,
    );
    let selected_asset =
        select_asset_for_platform(&manifest.assets, &req.platform, &req.arch).cloned();

    Ok(UpdateCheckResult {
        has_update,
        channel: req.channel,
        reason,
        latest: Some(manifest),
        selected_asset,
    })
}

pub async fn check_update(req: &UpdateCheckRequest) -> Result<UpdateCheckResult, DuskError> {
    match &req.source {
        UpdateSource::Github => check_update_with_base("https://api.github.com", req).await,
        UpdateSource::PagesMirror { base_url } => {
            check_update_from_pages_mirror(base_url, req, true).await
        }
    }
}

/// Downloads an update asset into a unique `.part` file under `local/updates/`, verifies
/// mandatory SHA-256 while streaming, and atomically renames it to its final filename.
pub async fn download_update(
    local_root: &Path,
    asset: &UpdateAsset,
    app_version: &str,
    cancel: CancellationToken,
    progress_tx: Option<mpsc::Sender<UpdateDownloadProgress>>,
    enforce_allowed_hosts: bool,
    allowed_mirror_base: Option<&str>,
) -> Result<String, DuskError> {
    let expected_sha = asset.sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected_sha) {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.missing_checksum",
            "update asset is missing a valid 64-character SHA-256 checksum",
            false,
        ));
    }

    let mirror_url = match allowed_mirror_base.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(normalize_mirror_base_url(raw, enforce_allowed_hosts)?),
        None => None,
    };

    let safe_name = validate_asset_filename(&asset.name)?;

    // Build ordered download segments: either multi-part chunks (when `asset.parts` is present)
    // or a single full-file segment.
    let mut ordered_parts: Vec<(Url, Option<String>)> = Vec::new();
    if !asset.parts.is_empty() {
        let mut sorted_parts: Vec<&UpdateAssetPart> = asset.parts.iter().collect();
        sorted_parts.sort_by_key(|p| p.index);
        for part in sorted_parts {
            let part_sha = part.sha256.trim().to_ascii_lowercase();
            if !part_sha.is_empty() && !is_valid_sha256_hex(&part_sha) {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.update.missing_checksum",
                    "update asset part has an invalid SHA-256 checksum",
                    false,
                ));
            }
            let part_url = if enforce_allowed_hosts {
                is_allowed_download_host_with_mirror(&part.download_url, mirror_url.as_ref(), true)?
            } else {
                Url::parse(&part.download_url).map_err(|_| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.update.invalid_url",
                        "invalid download part URL",
                        false,
                    )
                })?
            };
            ordered_parts.push((part_url, (!part_sha.is_empty()).then_some(part_sha)));
        }
    } else {
        let url = if enforce_allowed_hosts {
            is_allowed_download_host_with_mirror(&asset.download_url, mirror_url.as_ref(), true)?
        } else {
            Url::parse(&asset.download_url).map_err(|_| {
                DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.update.invalid_url",
                    "invalid download URL",
                    false,
                )
            })?
        };
        ordered_parts.push((url, None));
    }

    let dir = updates_dir(local_root);
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.update.dir_create_failed",
            format!("failed to create local/updates/: {err}"),
            false,
        )
    })?;

    let part_path = dir.join(format!("{safe_name}.part.{}", new_uuid_v7()));
    let final_path = dir.join(&safe_name);

    let client = build_download_client(
        app_version,
        enforce_allowed_hosts,
        DEFAULT_GITHUB_REPO.to_owned(),
        mirror_url.clone(),
        enforce_allowed_hosts,
    )?;

    let mut file = File::create(&part_path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.update.file_create_failed",
            format!("failed to create temp update file: {err}"),
            false,
        )
    })?;

    let mut full_hasher = Sha256::new();
    let mut received = 0u64;
    let total_bytes = if asset.size > 0 {
        asset.size
    } else {
        asset.parts.iter().map(|p| p.size).sum()
    };

    for (seg_url, expected_part_sha) in ordered_parts {
        let resp = client.get(seg_url).send().await.map_err(|err| {
            let _ = fs::remove_file(&part_path);
            DuskError::new(
                DuskErrorCode::NetworkUnreachable,
                "error.update.download_failed",
                format!("failed to start download: {err}"),
                true,
            )
        })?;
        if !resp.status().is_success() {
            let _ = fs::remove_file(&part_path);
            return Err(DuskError::new(
                DuskErrorCode::ProviderError,
                "error.update.download_http_error",
                format!("download returned HTTP {}", resp.status().as_u16()),
                true,
            ));
        }
        if enforce_allowed_hosts {
            if let Err(err) =
                is_allowed_download_host_with_mirror(resp.url().as_str(), mirror_url.as_ref(), true)
            {
                let _ = fs::remove_file(&part_path);
                return Err(err);
            }
        }
        if resp
            .content_length()
            .is_some_and(|n| received.saturating_add(n) > MAX_UPDATE_DOWNLOAD_BYTES)
        {
            let _ = fs::remove_file(&part_path);
            return Err(DuskError::new(
                DuskErrorCode::FormatUnsupported,
                "error.update.download_too_large",
                "update asset exceeds maximum allowed download size",
                false,
            ));
        }

        let effective_total = if total_bytes > 0 {
            total_bytes
        } else {
            resp.content_length().unwrap_or(0)
        };

        let mut part_hasher = expected_part_sha.as_ref().map(|_| Sha256::new());
        let mut stream = resp.bytes_stream();

        loop {
            let next = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    drop(file);
                    let _ = fs::remove_file(&part_path);
                    return Err(crate::llm::cancelled_error());
                }
                item = stream.next() => item,
            };
            let Some(chunk_res) = next else {
                break;
            };
            let chunk = chunk_res.map_err(|err| {
                let _ = fs::remove_file(&part_path);
                DuskError::new(
                    DuskErrorCode::NetworkUnreachable,
                    "error.update.download_failed",
                    format!("download stream interrupted: {err}"),
                    true,
                )
            })?;
            received = received.saturating_add(chunk.len() as u64);
            if received > MAX_UPDATE_DOWNLOAD_BYTES {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err(DuskError::new(
                    DuskErrorCode::FormatUnsupported,
                    "error.update.download_too_large",
                    "update asset exceeded maximum allowed download size",
                    false,
                ));
            }
            full_hasher.update(&chunk);
            if let Some(ref mut ph) = part_hasher {
                ph.update(&chunk);
            }
            file.write_all(&chunk).map_err(|err| {
                let _ = fs::remove_file(&part_path);
                DuskError::new(
                    DuskErrorCode::IoFailure,
                    "error.update.write_failed",
                    format!("failed to write update chunk: {err}"),
                    false,
                )
            })?;
            if let Some(ref tx) = progress_tx {
                let _ = tx.try_send(UpdateDownloadProgress {
                    received_bytes: received,
                    total_bytes: effective_total,
                    done: false,
                    file_path: None,
                });
            }
        }

        if let (Some(exp_part), Some(ph)) = (expected_part_sha, part_hasher) {
            let got_part = hex::encode(ph.finalize());
            if got_part != exp_part {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.update.checksum_mismatch",
                    format!("part SHA-256 mismatch (expected {exp_part}, got {got_part})"),
                    false,
                ));
            }
        }
    }

    let _ = file.sync_all();
    drop(file);

    let actual_sha = hex::encode(full_hasher.finalize());
    if actual_sha != expected_sha {
        let _ = fs::remove_file(&part_path);
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.checksum_mismatch",
            format!("SHA-256 mismatch (expected {expected_sha}, got {actual_sha})"),
            false,
        ));
    }

    #[cfg(windows)]
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }

    fs::rename(&part_path, &final_path).map_err(|err| {
        let _ = fs::remove_file(&part_path);
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.update.rename_failed",
            format!("failed to finalize downloaded update: {err}"),
            false,
        )
    })?;

    Ok(final_path.to_string_lossy().into_owned())
}
