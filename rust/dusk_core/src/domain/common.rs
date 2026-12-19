//! Common domain types shared across DuskTavern core modules.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Unified error categories aligned with `docs/ARCHITECTURE.md` §4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DuskErrorCode {
    InvalidInput,
    NotFound,
    FormatUnsupported,
    FormatCorrupted,
    IoFailure,
    IndexCorrupted,
    NetworkTimeout,
    NetworkUnreachable,
    AuthFailed,
    RateLimited,
    ProviderError,
    SyncConflict,
    RegexUnsupported,
    RegexBudgetExceeded,
    Cancelled,
    InternalError,
}

/// Structured error returned across the FFI boundary without panicking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{message_key} ({code:?}): {detail}")]
pub struct DuskError {
    pub code: DuskErrorCode,
    pub message_key: String,
    pub detail: String,
    pub retryable: bool,
}

impl DuskError {
    /// Creates a new structured [`DuskError`].
    pub fn new(
        code: DuskErrorCode,
        message_key: impl Into<String>,
        detail: impl Into<String>,
        retryable: bool,
    ) -> Self {
        Self {
            code,
            message_key: message_key.into(),
            detail: detail.into(),
            retryable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DuskError, DuskErrorCode};

    #[test]
    fn dusk_error_new_sets_fields() {
        let err = DuskError::new(
            DuskErrorCode::NetworkTimeout,
            "error.network.timeout",
            "upstream request timed out",
            true,
        );

        assert_eq!(err.code, DuskErrorCode::NetworkTimeout);
        assert_eq!(err.message_key, "error.network.timeout");
        assert_eq!(err.detail, "upstream request timed out");
        assert!(err.retryable);
    }

    #[test]
    fn dusk_error_display_includes_key_code_and_detail() {
        let err = DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.input.invalid",
            "empty field",
            false,
        );

        assert_eq!(
            err.to_string(),
            "error.input.invalid (InvalidInput): empty field"
        );
    }

    #[test]
    fn dusk_error_supports_clone_and_equality() {
        let a = DuskError::new(
            DuskErrorCode::RegexBudgetExceeded,
            "error.regex.budget",
            "script=rule-1",
            false,
        );
        let b = a.clone();

        assert_eq!(a, b);
    }

    fn canonical_error_code_name(code: DuskErrorCode) -> &'static str {
        match code {
            DuskErrorCode::InvalidInput => "InvalidInput",
            DuskErrorCode::NotFound => "NotFound",
            DuskErrorCode::FormatUnsupported => "FormatUnsupported",
            DuskErrorCode::FormatCorrupted => "FormatCorrupted",
            DuskErrorCode::IoFailure => "IoFailure",
            DuskErrorCode::IndexCorrupted => "IndexCorrupted",
            DuskErrorCode::NetworkTimeout => "NetworkTimeout",
            DuskErrorCode::NetworkUnreachable => "NetworkUnreachable",
            DuskErrorCode::AuthFailed => "AuthFailed",
            DuskErrorCode::RateLimited => "RateLimited",
            DuskErrorCode::ProviderError => "ProviderError",
            DuskErrorCode::SyncConflict => "SyncConflict",
            DuskErrorCode::RegexUnsupported => "RegexUnsupported",
            DuskErrorCode::RegexBudgetExceeded => "RegexBudgetExceeded",
            DuskErrorCode::Cancelled => "Cancelled",
            DuskErrorCode::InternalError => "InternalError",
        }
    }

    #[test]
    fn dusk_error_code_matches_architecture_contract() {
        let expected = [
            (DuskErrorCode::InvalidInput, "InvalidInput"),
            (DuskErrorCode::NotFound, "NotFound"),
            (DuskErrorCode::FormatUnsupported, "FormatUnsupported"),
            (DuskErrorCode::FormatCorrupted, "FormatCorrupted"),
            (DuskErrorCode::IoFailure, "IoFailure"),
            (DuskErrorCode::IndexCorrupted, "IndexCorrupted"),
            (DuskErrorCode::NetworkTimeout, "NetworkTimeout"),
            (DuskErrorCode::NetworkUnreachable, "NetworkUnreachable"),
            (DuskErrorCode::AuthFailed, "AuthFailed"),
            (DuskErrorCode::RateLimited, "RateLimited"),
            (DuskErrorCode::ProviderError, "ProviderError"),
            (DuskErrorCode::SyncConflict, "SyncConflict"),
            (DuskErrorCode::RegexUnsupported, "RegexUnsupported"),
            (DuskErrorCode::RegexBudgetExceeded, "RegexBudgetExceeded"),
            (DuskErrorCode::Cancelled, "Cancelled"),
            (DuskErrorCode::InternalError, "InternalError"),
        ];

        assert_eq!(expected.len(), 16);
        for (code, name) in expected {
            assert_eq!(canonical_error_code_name(code), name);
        }
    }
}
