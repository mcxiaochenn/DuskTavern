//! Update manifest schemas (v1 per-release & v2 aggregated Pages index), platform asset matching,
//! relative URL resolution, and version comparison rules.

use std::collections::BTreeMap;

use semver::Version;
use serde::{Deserialize, Serialize};

pub const UPDATE_MANIFEST_SCHEMA: u32 = 1;
pub const PAGES_UPDATES_SCHEMA: u32 = 2;

/// Release channel selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Dev,
}

impl UpdateChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Dev => "dev",
        }
    }
}

/// Ordered binary chunk belonging to an oversized [`UpdateAsset`] hosted on a Pages mirror
/// (e.g. EdgeOne Pages with a 25 MB per-file deployment limit).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAssetPart {
    pub index: u32,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub download_url: String,
}

/// Downloadable binary asset entry inside `update-manifest.json` or `files/updates.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAsset {
    pub platform: String,
    pub arch: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub parts: Vec<UpdateAssetPart>,
}

/// Canonical `update-manifest.json` schema v1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub schema: u32,
    pub channel: UpdateChannel,
    pub version: String,
    pub build: u64,
    #[serde(default)]
    pub git_sha: String,
    pub tag: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<UpdateAsset>,
    /// Reserved for future Ed25519 manifest signature verification.
    #[serde(default)]
    pub signature: Option<String>,
}

/// Aggregated multi-channel index hosted at `<base_url>/files/updates.json` on the `pages` branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagesUpdatesIndex {
    pub schema: u32,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub channels: BTreeMap<String, UpdateManifest>,
}

/// Resolves an asset download URL that may be either an absolute `http(s)://` URL or a
/// relative path (e.g. `files/stable/DuskTavern-v0.2.0-android-arm64.apk`) against `base_url`.
pub fn resolve_asset_url(base_url: &str, raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return trimmed.to_owned();
    }
    let clean_base = base_url.trim().trim_end_matches('/');
    let clean_rel = trimmed.trim_start_matches("./").trim_start_matches('/');
    if clean_base.is_empty() {
        return clean_rel.to_owned();
    }
    format!("{clean_base}/{clean_rel}")
}

/// Parses a `SHA256SUMS.txt` file into `(filename, lowercase_hex_sha256)` pairs.
pub fn parse_sha256_sums(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        if let (Some(hash), Some(name)) = (parts.next(), parts.next()) {
            let clean_name = name.trim_start_matches('*');
            if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                map.insert(clean_name.to_owned(), hash.to_ascii_lowercase());
            }
        }
    }
    map
}

/// Ranks packaging forms so a platform that ships several artifacts for the same
/// architecture (e.g. portable `.zip` plus an Inno Setup `-setup.exe`) always resolves to
/// the same asset. Lower values win.
///
/// Portable archives keep the historical in-app update behaviour; single-file installers and
/// AppImages are used only when no archive is published; unknown extensions rank last.
fn asset_form_rank(name: &str) -> u8 {
    let lower = name.trim().to_ascii_lowercase();
    if lower.ends_with(".apk") || lower.ends_with(".zip") || lower.ends_with(".tar.gz") {
        0
    } else if lower.ends_with(".exe") || lower.ends_with(".appimage") {
        1
    } else {
        2
    }
}

/// Selects the matching asset for the current platform & architecture.
///
/// Selection is deterministic and independent of manifest ordering: among all assets matching
/// `platform` + `arch`, the preferred packaging form wins and equal ranks are broken by
/// asset name.
pub fn select_asset_for_platform<'a>(
    assets: &'a [UpdateAsset],
    platform: &str,
    arch: &str,
) -> Option<&'a UpdateAsset> {
    let p = platform.trim().to_ascii_lowercase();
    let a = arch.trim().to_ascii_lowercase();
    assets
        .iter()
        .filter(|asset| {
            asset.platform.eq_ignore_ascii_case(&p) && asset.arch.eq_ignore_ascii_case(&a)
        })
        .min_by(|x, y| {
            let x_key = (asset_form_rank(&x.name), x.name.as_str());
            let y_key = (asset_form_rank(&y.name), y.name.as_str());
            x_key.cmp(&y_key)
        })
}

/// Evaluates whether a remote release is strictly newer than the installed build
/// while never prompting a downgrade (Android `versionCode` protection).
pub fn is_update_available(
    channel: UpdateChannel,
    local_version: &str,
    local_build: u64,
    remote_version: &str,
    remote_build: u64,
) -> (bool, String) {
    // Hard downgrade guard: never offer an update whose build number is <= installed build.
    if remote_build > 0 && local_build > 0 && remote_build <= local_build {
        return (false, "up_to_date_or_newer_local_build".to_owned());
    }

    let clean_local = local_version.trim().trim_start_matches(['v', 'V']);
    let clean_remote = remote_version.trim().trim_start_matches(['v', 'V']);
    let parsed_versions = (Version::parse(clean_local), Version::parse(clean_remote));

    match channel {
        UpdateChannel::Dev => {
            if let (Ok(lv), Ok(rv)) = &parsed_versions {
                let l_core = (lv.major, lv.minor, lv.patch);
                let r_core = (rv.major, rv.minor, rv.patch);
                if r_core < l_core {
                    return (false, "dev_version_downgrade_blocked".to_owned());
                }
            }
            if remote_build > local_build {
                (true, "newer_dev_build".to_owned())
            } else {
                (false, "up_to_date".to_owned())
            }
        }
        UpdateChannel::Stable => match parsed_versions {
            (Ok(lv), Ok(rv)) => {
                if !rv.pre.is_empty() {
                    return (false, "stable_ignores_prerelease".to_owned());
                }
                let l_core = (lv.major, lv.minor, lv.patch);
                let r_core = (rv.major, rv.minor, rv.patch);
                if r_core > l_core {
                    (true, "newer_stable_version".to_owned())
                } else if r_core == l_core && remote_build > local_build {
                    (true, "newer_stable_build".to_owned())
                } else {
                    (false, "up_to_date".to_owned())
                }
            }
            _ => {
                if remote_build > local_build {
                    (true, "newer_build_fallback".to_owned())
                } else {
                    (false, "version_parse_fallback_equal".to_owned())
                }
            }
        },
    }
}
