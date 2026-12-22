//! RFC 8785 (JCS) canonical serialization and `content_hash` calculation.
//!
//! Strictly implements `docs/DATA_AND_SYNC_SPEC.md` §2.3:
//! - Canonicalization follows RFC 8785 (UTF-16 code unit key order, compact UTF-8, ES6 numbers).
//! - Original valid UTF-8 code points are preserved without implicit NFC/NFD normalization.
//! - Output format is `sha256:<64-lowercase-hex>`.

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::domain::common::{DuskError, DuskErrorCode};

/// Prefix for all canonical content hashes in DuskTavern.
pub const CONTENT_HASH_PREFIX: &str = "sha256:";

#[derive(Serialize)]
struct CanonicalEntityPayload<'a, T: Serialize> {
    schema_version: u32,
    id: &'a str,
    deleted: bool,
    data: &'a T,
}

/// Serializes any [`Serialize`] value into RFC 8785 (JCS) canonical UTF-8 bytes.
///
/// Preserves raw UTF-8 strings without applying Unicode NFC/NFD normalization.
pub fn canonicalize_jcs_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, DuskError> {
    serde_jcs::to_vec(value).map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.hash.jcs_serialize_failed",
            format!("failed to serialize canonical JCS payload: {err}"),
            false,
        )
    })
}

/// Computes `sha256:<64-lowercase-hex>` over the RFC 8785 canonical UTF-8 encoding of `value`.
pub fn compute_jcs_sha256<T: Serialize>(value: &T) -> Result<String, DuskError> {
    let bytes = canonicalize_jcs_bytes(value)?;
    Ok(hash_canonical_bytes(&bytes))
}

/// Computes `sha256:<64-lowercase-hex>` directly over already-canonicalized UTF-8 bytes.
pub fn hash_canonical_bytes(canonical_utf8: &[u8]) -> String {
    let digest = Sha256::digest(canonical_utf8);
    format!("{CONTENT_HASH_PREFIX}{}", hex::encode(digest))
}

/// Computes the canonical `content_hash` for any standard entity payload:
/// `{ "schema_version", "id", "deleted", "data": canonical_data }`.
///
/// Callers must pass a `canonical_data` view that already excludes volatile header fields
/// (`rev`, `hlc`, `updated_at`, `content_hash`), local view preferences
/// (`active_leaf_msg_id`, `active_swipe`), and derived summaries
/// (`message_count`, `last_message_preview`).
pub fn compute_entity_content_hash<T: Serialize>(
    schema_version: u32,
    id: &str,
    deleted: bool,
    canonical_data: &T,
) -> Result<String, DuskError> {
    let payload = CanonicalEntityPayload {
        schema_version,
        id,
        deleted,
        data: canonical_data,
    };
    compute_jcs_sha256(&payload)
}
