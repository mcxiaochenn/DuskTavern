//! Reserved third-party CDN mirror contract (specification only; disabled in v0.2.0).
//!
//! See `docs/UPDATE_SPEC.md` for the zero-trust download mirror model: manifests and SHA-256
//! digests must always come from the origin (GitHub) or a verified signature; mirrors only
//! accelerate binary payload delivery.

use serde::{Deserialize, Serialize};

use crate::domain::{DuskError, DuskErrorCode};

/// Update source descriptor (`github` origin or reserved `mirror` template).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateSource {
    #[default]
    Github,
    Mirror {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        api_base: Option<String>,
        download_url_template: String,
    },
}

/// Resolves a mirror download URL (reserved — always returns `Unsupported` in v0.2.0).
pub fn resolve_mirror_download_url(
    _source: &UpdateSource,
    _owner: &str,
    _repo: &str,
    _tag: &str,
    _asset: &str,
    _origin_url: &str,
) -> Result<String, DuskError> {
    Err(DuskError::new(
        DuskErrorCode::FormatUnsupported,
        "error.update.mirror_not_implemented",
        "third-party CDN mirror acceleration is reserved for a future release",
        false,
    ))
}
