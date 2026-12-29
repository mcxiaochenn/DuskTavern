//! Dual-route update source descriptors (`github` official origin vs configurable `pages_mirror`
//! such as EdgeOne Pages) and strict URL safety validation.

use std::net::IpAddr;

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::domain::{DuskError, DuskErrorCode};

/// Update source descriptor (`github` official releases or configurable `pages_mirror` base URL).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateSource {
    #[default]
    Github,
    PagesMirror {
        /// Configurable HTTPS origin hosting `/files/updates.json` and `/files/<channel>/*`.
        base_url: String,
    },
}

fn is_disallowed_private_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
    {
        return true;
    }
    let clean_ip = lower.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = clean_ip.parse::<IpAddr>() {
        return is_disallowed_ip(ip);
    }
    false
}

fn is_disallowed_ipv4(v4: std::net::Ipv4Addr) -> bool {
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_documentation()
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_disallowed_ipv4(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

/// Validates and normalizes a configurable Pages mirror base URL (trimming trailing slashes).
///
/// In production (`strict_https = true`), only public `https://` origins without credentials,
/// query strings, fragments, or non-standard ports are accepted.
pub fn normalize_mirror_base_url(raw: &str, strict_https: bool) -> Result<Url, DuskError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_mirror_url",
            "update mirror base URL cannot be empty",
            false,
        ));
    }
    let mut url = Url::parse(trimmed).map_err(|_| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_mirror_url",
            "update mirror base URL is malformed",
            false,
        )
    })?;

    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_mirror_url",
            "update mirror base URL must not contain credentials, query, or fragment",
            false,
        ));
    }

    if strict_https {
        if url.scheme() != "https" || url.port().is_some() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.update.invalid_mirror_url",
                "update mirror base URL must use standard HTTPS",
                false,
            ));
        }
        let Some(host) = url.host_str() else {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.update.invalid_mirror_url",
                "update mirror base URL is missing a host",
                false,
            ));
        };
        if is_disallowed_private_host(host) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.update.disallowed_host",
                format!("refusing to use private or local mirror host '{host}'"),
                false,
            ));
        }
    } else if url.scheme() != "https" && url.scheme() != "http" {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.update.invalid_mirror_url",
            "update mirror base URL must use HTTP or HTTPS",
            false,
        ));
    }

    let clean_path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&clean_path);
    Ok(url)
}

/// Returns `true` when `candidate` is hosted on the exact same origin as `mirror_base`
/// and points inside `<mirror_base_path>/files/`.
pub fn is_allowed_mirror_download_url(
    candidate: &Url,
    mirror_base: &Url,
    strict_https: bool,
) -> bool {
    if !candidate.username().is_empty() || candidate.password().is_some() {
        return false;
    }
    if strict_https && (candidate.scheme() != "https" || candidate.port().is_some()) {
        return false;
    }
    if candidate.scheme() != mirror_base.scheme() || candidate.port() != mirror_base.port() {
        return false;
    }
    let Some(c_host) = candidate.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    let Some(b_host) = mirror_base.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    if c_host != b_host {
        return false;
    }
    let base_prefix = mirror_base.path().trim_end_matches('/');
    let expected_prefix = format!("{base_prefix}/files/");
    candidate.path().starts_with(&expected_prefix)
}
