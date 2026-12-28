//! GitHub Releases update checker & SHA-256 verified downloader.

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

use crate::domain::{DuskError, DuskErrorCode};
use crate::update::manifest::{
    is_update_available, parse_sha256_sums, select_asset_for_platform, UpdateAsset, UpdateChannel,
    UpdateManifest,
};
use crate::update::mirror::{resolve_mirror_download_url, UpdateSource};

pub const DEFAULT_GITHUB_REPO: &str = "mcxiaochenn/DuskTavern";
pub const UPDATES_DIR_NAME: &str = "updates";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckRequest {
    pub channel: UpdateChannel,
    pub local_version: String,
    pub local_build: u64,
    pub platform: String,
    pub arch: String,
    #[serde(default)]
    pub source: UpdateSource,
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

/// Validates that an update download URL points exclusively to official GitHub release hosts.
pub fn is_allowed_download_host(raw_url: &str) -> Result<Url, DuskError> {
    let url = Url::parse(raw_url.trim()).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_url",
            "update download URL is invalid",
            false,
        )
    })?;
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let is_https = url.scheme() == "https";
    let is_github = host == "github.com"
        || host == "objects.githubusercontent.com"
        || host == "release-assets.githubusercontent.com"
        || host.ends_with(".githubusercontent.com");
    if !is_https || !is_github {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.disallowed_host",
            format!("refusing to download update from disallowed host '{host}'"),
            false,
        ));
    }
    Ok(url)
}

fn build_update_client(app_version: &str) -> Result<Client, DuskError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .redirect(Policy::limited(6))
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

/// Checks GitHub Releases (or a custom mock base URL in tests) for updates on the selected channel.
pub async fn check_update_with_base(
    api_base: &str,
    req: &UpdateCheckRequest,
) -> Result<UpdateCheckResult, DuskError> {
    if matches!(req.source, UpdateSource::Mirror { .. }) {
        let _ = resolve_mirror_download_url(&req.source, "", "", "", "", "")?;
    }

    let endpoint = match req.channel {
        UpdateChannel::Stable => format!("{api_base}/repos/{DEFAULT_GITHUB_REPO}/releases/latest"),
        UpdateChannel::Dev => {
            format!("{api_base}/repos/{DEFAULT_GITHUB_REPO}/releases/tags/dev-latest")
        }
    };

    let client = build_update_client(&req.local_version)?;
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

    let release_json: Value = resp.json().await.map_err(|err| {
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
        if let Ok(m_resp) = client.get(&m_url).send().await {
            if m_resp.status().is_success() {
                if let Ok(mut parsed) = m_resp.json::<UpdateManifest>().await {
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

    let manifest = match manifest_opt {
        Some(m) => m,
        None => {
            // Fallback synthesis from GitHub release metadata + SHA256SUMS.txt
            let sha_map = match sha_sums_url {
                Some(s_url) => match client.get(&s_url).send().await {
                    Ok(r) if r.status().is_success() => r
                        .text()
                        .await
                        .map(|t| parse_sha256_sums(&t))
                        .unwrap_or_default(),
                    _ => std::collections::BTreeMap::new(),
                },
                None => std::collections::BTreeMap::new(),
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
                let (platform, arch) = if name.ends_with(".apk") && name.contains("arm64") {
                    ("android", "arm64")
                } else if name.ends_with(".zip") && name.contains("windows") {
                    ("windows", "x64")
                } else if name.ends_with(".tar.gz") && name.contains("linux") {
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
                });
            }

            UpdateManifest {
                schema: 1,
                channel: req.channel,
                version: tag.trim_start_matches('v').to_owned(),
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
    check_update_with_base("https://api.github.com", req).await
}

/// Downloads an update asset into `local/updates/<name>.part`, verifies SHA-256 while streaming,
/// and atomically renames it to its final filename.
pub async fn download_update(
    local_root: &Path,
    asset: &UpdateAsset,
    app_version: &str,
    cancel: CancellationToken,
    progress_tx: Option<mpsc::Sender<UpdateDownloadProgress>>,
    enforce_github_host: bool,
) -> Result<String, DuskError> {
    let url = if enforce_github_host {
        is_allowed_download_host(&asset.download_url)?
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

    let safe_name = Path::new(&asset.name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.update.invalid_asset_name",
                "asset filename is invalid",
                false,
            )
        })?;

    let dir = updates_dir(local_root);
    fs::create_dir_all(&dir).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.update.dir_create_failed",
            format!("failed to create local/updates/: {err}"),
            false,
        )
    })?;

    let part_path = dir.join(format!("{safe_name}.part"));
    let final_path = dir.join(&safe_name);

    let client = build_update_client(app_version)?;
    let resp = client.get(url).send().await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::NetworkUnreachable,
            "error.update.download_failed",
            format!("failed to start download: {err}"),
            true,
        )
    })?;
    if !resp.status().is_success() {
        return Err(DuskError::new(
            DuskErrorCode::ProviderError,
            "error.update.download_http_error",
            format!("download returned HTTP {}", resp.status().as_u16()),
            true,
        ));
    }
    if enforce_github_host {
        let _ = is_allowed_download_host(resp.url().as_str())?;
    }

    let total_bytes = resp.content_length().unwrap_or(asset.size);
    let mut file = File::create(&part_path).map_err(|err| {
        DuskError::new(
            DuskErrorCode::IoFailure,
            "error.update.file_create_failed",
            format!("failed to create temp update file: {err}"),
            false,
        )
    })?;

    let mut hasher = Sha256::new();
    let mut received = 0u64;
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
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|err| {
            let _ = fs::remove_file(&part_path);
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.update.write_failed",
                format!("failed to write update chunk: {err}"),
                false,
            )
        })?;
        received = received.saturating_add(chunk.len() as u64);
        if let Some(ref tx) = progress_tx {
            let _ = tx.try_send(UpdateDownloadProgress {
                received_bytes: received,
                total_bytes,
                done: false,
                file_path: None,
            });
        }
    }

    let _ = file.sync_all();
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    let expected_sha = asset.sha256.trim().to_ascii_lowercase();
    if !expected_sha.is_empty() && actual_sha != expected_sha {
        let _ = fs::remove_file(&part_path);
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.update.checksum_mismatch",
            format!("SHA-256 mismatch (expected {expected_sha}, got {actual_sha})"),
            false,
        ));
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

    let final_str = final_path.to_string_lossy().into_owned();
    if let Some(ref tx) = progress_tx {
        let _ = tx.try_send(UpdateDownloadProgress {
            received_bytes: received,
            total_bytes: received.max(total_bytes),
            done: true,
            file_path: Some(final_str.clone()),
        });
    }
    Ok(final_str)
}
