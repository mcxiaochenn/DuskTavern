//! E2EE envelope pass-through (`envelope_version: 0`) and v0.4 ciphertext protection gate.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §6:
//! - v0.3 operates solely on plaintext sync (`envelope_version: 0`).
//! - Any vault reporting `encryption.enabled == true`, `envelope_version > 0`, or payloads
//!   prefixed with the `DSKE1` magic header are rejected immediately with
//!   [`DuskErrorCode::FormatUnsupported`] so v0.4 encrypted vaults can never be corrupted.

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::storage::vault::VaultMeta;

/// Binary magic header reserved for v0.4 encrypted sync envelopes (`DATA_AND_SYNC_SPEC.md` §6).
pub const ENVELOPE_MAGIC_V1: &[u8] = b"DSKE1";

fn unsupported_e2ee_error(detail: impl Into<String>) -> DuskError {
    DuskError::new(
        DuskErrorCode::FormatUnsupported,
        "error.sync.e2ee_not_supported_yet",
        detail,
        false,
    )
}

/// Blocks sync reads/writes when a vault declares client-side E2EE enabled or a future envelope
/// version (> 0).
pub fn ensure_plaintext_vault_compatible(vault_meta: &VaultMeta) -> Result<(), DuskError> {
    if vault_meta.encryption.enabled || vault_meta.encryption.envelope_version > 0 {
        return Err(unsupported_e2ee_error(format!(
            "vault '{}' uses E2EE (enabled={}, envelope_version={}); E2EE sync is scheduled for v0.4",
            vault_meta.vault_id,
            vault_meta.encryption.enabled,
            vault_meta.encryption.envelope_version
        )));
    }
    Ok(())
}

/// Encodes a sync payload using the requested envelope version.
/// Only `envelope_version == 0` (plaintext pass-through) is allowed in v0.3.
pub fn encode_payload(envelope_version: u32, plain: &[u8]) -> Result<Vec<u8>, DuskError> {
    if envelope_version != 0 {
        return Err(unsupported_e2ee_error(format!(
            "unsupported sync envelope_version={envelope_version}; only plaintext version 0 is supported in v0.3"
        )));
    }
    Ok(plain.to_vec())
}

/// Decodes a remote sync payload, rejecting any `DSKE1`-prefixed ciphertext or future
/// `envelope_version > 0`.
pub fn decode_payload(envelope_version: u32, raw: &[u8]) -> Result<Vec<u8>, DuskError> {
    if raw.starts_with(ENVELOPE_MAGIC_V1) {
        return Err(unsupported_e2ee_error(
            "detected encrypted DSKE1 envelope payload; E2EE sync is scheduled for v0.4",
        ));
    }
    if envelope_version != 0 {
        return Err(unsupported_e2ee_error(format!(
            "unsupported sync envelope_version={envelope_version}; only plaintext version 0 is supported in v0.3"
        )));
    }
    Ok(raw.to_vec())
}
