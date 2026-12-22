//! Content-addressed immutable binary blob store (`vault/blobs/<sha256[0..2]>/<sha256>.<ext>`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1:
//! - Deduplicates writes by SHA-256 digest and verifies existing blobs before skipping writes.
//! - Rejects any path traversal, absolute path, backslash, or non-canonical relative blob path.
//! - Verifies SHA-256 integrity on every read to surface silent disk corruption.

use std::fs;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::vault::{atomic_write_bytes, DIR_BLOBS};

const SHA256_HEX_LEN: usize = 64;
const BLOB_SHARD_LEN: usize = 2;
const MAX_EXT_LEN: usize = 16;

/// Normalizes and validates a file extension for blob storage (e.g. `".PNG"` -> `"png"`).
pub fn normalize_blob_ext(ext: &str) -> Result<String, DuskError> {
    let trimmed = ext.trim();
    let without_dot = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if without_dot.is_empty() || without_dot.len() > MAX_EXT_LEN {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_ext",
            format!("blob extension length must be 1..={MAX_EXT_LEN} characters"),
            false,
        ));
    }

    let normalized = without_dot.to_ascii_lowercase();
    if !normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_ext",
            format!("blob extension '{ext}' must contain only ASCII letters and digits"),
            false,
        ));
    }

    Ok(normalized)
}

fn is_lowercase_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Strictly validates a canonical relative blob path (`blobs/<xx>/<64-hex>.<ext>`).
///
/// Rejects path traversal (`..`), backslashes, NUL bytes, absolute/drive prefixes,
/// shard/hash mismatches, and malformed extensions.
/// Returns `(expected_sha256_hex, ext)` on success.
pub fn validate_blob_rel_path(rel_path: &str) -> Result<(String, String), DuskError> {
    if rel_path.is_empty() || rel_path.contains('\\') || rel_path.contains('\0') {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            "blob path must be a canonical forward-slash relative path under blobs/",
            false,
        ));
    }

    let path = Path::new(rel_path);
    if path.is_absolute() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            "blob path must not be absolute",
            false,
        ));
    }

    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.storage.invalid_blob_path",
                format!("blob path '{rel_path}' contains disallowed path components"),
                false,
            ));
        }
    }

    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() != 3 || parts[0] != DIR_BLOBS {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob path '{rel_path}' must match 'blobs/<xx>/<sha256>.<ext>'"),
            false,
        ));
    }

    let shard = parts[1];
    let file_name = parts[2];

    if shard.len() != BLOB_SHARD_LEN || !is_lowercase_hex(shard) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob shard '{shard}' must be 2 lowercase hex characters"),
            false,
        ));
    }

    let (hash_hex, ext) = file_name.split_once('.').ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob filename '{file_name}' must contain '<sha256>.<ext>'"),
            false,
        )
    })?;

    if hash_hex.len() != SHA256_HEX_LEN || !is_lowercase_hex(hash_hex) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob digest '{hash_hex}' must be 64 lowercase hex characters"),
            false,
        ));
    }

    if !hash_hex.starts_with(shard) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob shard '{shard}' does not match digest prefix"),
            false,
        ));
    }

    let normalized_ext = normalize_blob_ext(ext)?;
    if normalized_ext != ext {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.storage.invalid_blob_path",
            format!("blob extension '{ext}' must be normalized lowercase alphanumeric"),
            false,
        ));
    }

    Ok((hash_hex.to_string(), normalized_ext))
}

fn resolve_blob_fs_path(vault_root: &Path, hash_hex: &str, ext: &str) -> PathBuf {
    let shard = &hash_hex[..BLOB_SHARD_LEN];
    vault_root
        .join(DIR_BLOBS)
        .join(shard)
        .join(format!("{hash_hex}.{ext}"))
}

/// Stores `bytes` under `vault/blobs/<sha256[0..2]>/<sha256>.<ext>`, deduplicating if an
/// intact copy already exists, and returns the canonical relative path `"blobs/xx/xxx.ext"`.
pub fn put_blob(vault_root: &Path, bytes: &[u8], ext: &str) -> Result<String, DuskError> {
    let normalized_ext = normalize_blob_ext(ext)?;
    let digest = hex::encode(Sha256::digest(bytes));
    let shard = &digest[..BLOB_SHARD_LEN];
    let rel_path = format!("{DIR_BLOBS}/{shard}/{digest}.{normalized_ext}");
    let target = resolve_blob_fs_path(vault_root, &digest, &normalized_ext);

    if target.is_file() {
        if let Ok(existing) = fs::read(&target) {
            let existing_digest = hex::encode(Sha256::digest(&existing));
            if existing_digest == digest {
                return Ok(rel_path);
            }
        }
    }

    atomic_write_bytes(&target, bytes, &rel_path)?;
    Ok(rel_path)
}

/// Reads and SHA-256 verifies a blob addressed by canonical relative path `"blobs/xx/xxx.ext"`.
pub fn get_blob(vault_root: &Path, rel_path: &str) -> Result<Vec<u8>, DuskError> {
    let (expected_hash, ext) = validate_blob_rel_path(rel_path)?;
    let target = resolve_blob_fs_path(vault_root, &expected_hash, &ext);

    let data = match fs::read(&target) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(DuskError::new(
                DuskErrorCode::NotFound,
                "error.storage.blob_not_found",
                format!("blob '{rel_path}' not found"),
                false,
            ));
        }
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.blob_read_failed",
                format!("failed to read blob '{rel_path}': {err}"),
                false,
            ));
        }
    };

    let actual_hash = hex::encode(Sha256::digest(&data));
    if actual_hash != expected_hash {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.storage.blob_hash_mismatch",
            format!(
                "blob '{rel_path}' integrity check failed: expected {expected_hash}, got {actual_hash}"
            ),
            false,
        ));
    }

    Ok(data)
}

/// Checks whether a canonical blob exists on disk.
pub fn blob_exists(vault_root: &Path, rel_path: &str) -> Result<bool, DuskError> {
    let (expected_hash, ext) = validate_blob_rel_path(rel_path)?;
    let target = resolve_blob_fs_path(vault_root, &expected_hash, &ext);
    Ok(target.is_file())
}
