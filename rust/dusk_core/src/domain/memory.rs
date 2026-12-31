//! Four-layer decoupled long-term memory domain models (`Backend -> Bank -> Mount`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1, §3.7, and §3.8:
//! - `MemoryBackendProfile` (`vault/memory_backends/<uuidv7>.json`): connection profile without
//!   secrets (API keys / tokens live strictly in OS secure storage).
//! - `MemoryBankMeta` (`vault/memory_banks/<uuidv7>/meta.json`): independent memory bucket.
//! - `MemoryCoreDoc` (`vault/memory_banks/<uuidv7>/core.json`): always-on core facts document.
//! - `MemoryEpisode` (`vault/memory_banks/<uuidv7>/episodes.jsonl`): append-only episodic memory
//!   lines with `UUIDv7 + HLC` for line-level multi-device sync merge.
//! - `MemoryMount`: character default mount or per-chat override mount, strictly enforcing the
//!   `1 R/W + N R/O` single-writer guardrail.

use std::collections::{BTreeMap, HashSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::domain::common::{DuskError, DuskErrorCode};
use crate::domain::hash::{compute_entity_content_hash, compute_jcs_sha256};
use crate::domain::{rfc3339_ms, EntityMeta, CURRENT_SCHEMA_VERSION};

/// Built-in zero-configuration local vault memory backend identifier.
pub const BUILTIN_LOCAL_VAULT_BACKEND_ID: &str = "builtin_local_vault";

/// Default remote recall timeout fuse in milliseconds (mobile guardrail).
pub const DEFAULT_MEMORY_TIMEOUT_MS: u64 = 1500;

/// Minimum allowed recall timeout in milliseconds.
pub const MIN_MEMORY_TIMEOUT_MS: u64 = 200;

/// Maximum allowed recall timeout in milliseconds.
pub const MAX_MEMORY_TIMEOUT_MS: u64 = 30_000;

/// Default token budget allocated to a memory bank during prompt assembly.
pub const DEFAULT_MEMORY_TOKEN_BUDGET: u32 = 1024;

/// Default lag window in turns before extracting finalized dialogue turns.
pub const DEFAULT_MEMORY_LAG_TURNS: u32 = 1;

/// Default automatic extraction cadence (every N turns; `0` = manual only).
pub const DEFAULT_MEMORY_AUTO_EXTRACT_TURNS: u32 = 3;

/// Default episode importance score (`1..=10`).
pub const DEFAULT_EPISODE_IMPORTANCE: u8 = 5;

fn default_true() -> bool {
    true
}

fn default_timeout_ms() -> u64 {
    DEFAULT_MEMORY_TIMEOUT_MS
}

fn default_backend_id() -> String {
    BUILTIN_LOCAL_VAULT_BACKEND_ID.to_owned()
}

fn default_token_budget() -> u32 {
    DEFAULT_MEMORY_TOKEN_BUDGET
}

fn default_lag_turns() -> u32 {
    DEFAULT_MEMORY_LAG_TURNS
}

fn default_auto_extract_turns() -> u32 {
    DEFAULT_MEMORY_AUTO_EXTRACT_TURNS
}

fn default_fact_category() -> String {
    "general".to_owned()
}

fn default_episode_importance() -> u8 {
    DEFAULT_EPISODE_IMPORTANCE
}

/// Supported memory backend driver types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryBackendKind {
    #[default]
    LocalVault,
    HttpCustom,
    Mem0,
    Zep,
}

impl MemoryBackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalVault => "local_vault",
            Self::HttpCustom => "http_custom",
            Self::Mem0 => "mem0",
            Self::Zep => "zep",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DuskError> {
        match raw {
            "local_vault" => Ok(Self::LocalVault),
            "http_custom" => Ok(Self::HttpCustom),
            "mem0" => Ok(Self::Mem0),
            "zep" => Ok(Self::Zep),
            other => Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_backend_kind",
                format!("unsupported memory backend kind '{other}'"),
                false,
            )),
        }
    }

    /// Returns the default extraction strategy for this backend kind.
    pub fn default_extraction_mode(self) -> ExtractionMode {
        match self {
            Self::LocalVault | Self::HttpCustom => ExtractionMode::ClientSide,
            Self::Mem0 | Self::Zep => ExtractionMode::ServerSide,
        }
    }
}

/// Determines whether memory extraction runs locally via an auxiliary LLM or on the remote server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionMode {
    /// Client invokes an auxiliary model to extract structured Core/Episode batches, then writes.
    #[default]
    ClientSide,
    /// Client pushes raw finalized turns to the remote server for server-side extraction/indexing.
    ServerSide,
}

impl ExtractionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClientSide => "client_side",
            Self::ServerSide => "server_side",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DuskError> {
        match raw {
            "client_side" => Ok(Self::ClientSide),
            "server_side" => Ok(Self::ServerSide),
            other => Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_extraction_mode",
                format!("unsupported extraction mode '{other}'"),
                false,
            )),
        }
    }
}

/// Access mode for mounting a [`MemoryBankMeta`] onto a character or chat session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMountAccess {
    /// Primary writable bank (at most one enabled per session).
    ReadWrite,
    /// Read-only recall bank (multiple allowed per session).
    #[default]
    ReadOnly,
}

/// A mount binding between a character/session and a memory bank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMount {
    pub bank_id: String,
    #[serde(default)]
    pub access: MemoryMountAccess,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

const MAX_MOUNT_BANK_ID_LEN: usize = 128;

const WINDOWS_RESERVED_BANK_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn validate_safe_bank_id(id: &str) -> Result<(), DuskError> {
    if id.is_empty() || id.len() > MAX_MOUNT_BANK_ID_LEN {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.invalid_mount_bank_id",
            format!("memory mount bank_id length must be within 1..={MAX_MOUNT_BANK_ID_LEN}"),
            false,
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.invalid_mount_bank_id",
            format!("memory mount bank_id '{id}' contains disallowed path characters"),
            false,
        ));
    }
    let upper = id.to_ascii_uppercase();
    if WINDOWS_RESERVED_BANK_NAMES.contains(&upper.as_str()) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.memory.invalid_mount_bank_id",
            format!("memory mount bank_id '{id}' is a reserved filename"),
            false,
        ));
    }
    Ok(())
}

/// Enforces the `1 R/W + N R/O` guardrail and rejects empty, unsafe, or duplicate `bank_id` entries.
pub fn validate_memory_mounts(mounts: &[MemoryMount]) -> Result<(), DuskError> {
    let mut seen_banks = HashSet::with_capacity(mounts.len());
    let mut active_rw_count = 0usize;

    for mount in mounts {
        validate_safe_bank_id(&mount.bank_id)?;
        if !seen_banks.insert(mount.bank_id.as_str()) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.duplicate_mount",
                format!("memory bank '{}' is mounted more than once", mount.bank_id),
                false,
            ));
        }
        if mount.enabled && mount.access == MemoryMountAccess::ReadWrite {
            active_rw_count += 1;
            if active_rw_count > 1 {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.multiple_read_write_mounts",
                    "at most one enabled read_write memory bank may be mounted at a time",
                    false,
                ));
            }
        }
    }

    Ok(())
}

/// Resolves the active mount list for a chat session: session override wins when `Some`,
/// otherwise falls back to the character's default mounts.
pub fn resolve_effective_mounts<'a>(
    session_override: Option<&'a [MemoryMount]>,
    character_defaults: &'a [MemoryMount],
) -> &'a [MemoryMount] {
    session_override.unwrap_or(character_defaults)
}

/// Rejects sensitive HTTP header names or malformed keys so credentials can never leak into `vault/`.
pub fn validate_non_secret_headers(headers: &BTreeMap<String, String>) -> Result<(), DuskError> {
    for (key, value) in headers {
        if key.is_empty()
            || key.chars().any(|c| c.is_control() || c.is_whitespace())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_header",
                "memory backend header name must be a non-empty valid HTTP header token",
                false,
            ));
        }
        if value.chars().any(char::is_control) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_header",
                format!("memory backend header '{key}' value contains control characters"),
                false,
            ));
        }
        let lower = key.to_ascii_lowercase();
        let compact: String = lower
            .chars()
            .filter(|c| *c != '-' && *c != '_' && *c != '.')
            .collect();
        if matches!(
            compact.as_str(),
            "authorization"
                | "proxyauthorization"
                | "xapikey"
                | "apikey"
                | "xauthtoken"
                | "cookie"
                | "setcookie"
        ) || compact.contains("apikey")
            || compact.contains("token")
            || compact.contains("secret")
            || compact.contains("password")
            || compact.contains("passwd")
            || compact.contains("auth")
            || compact.contains("credential")
            || compact.contains("cookie")
        {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.secret_header_disallowed",
                format!(
                    "header '{key}' must not be stored in synced vault config; use secure credential storage"
                ),
                false,
            ));
        }
    }
    Ok(())
}

/// Non-sensitive connection configuration for a memory backend (`vault/memory_backends/<id>.json`).
///
/// API keys and bearer tokens MUST NOT be stored here; they live exclusively in OS secure storage
/// and are injected transiently over FFI at runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBackendProfileData {
    pub name: String,
    #[serde(default)]
    pub kind: MemoryBackendKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_headers: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for MemoryBackendProfileData {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: MemoryBackendKind::LocalVault,
            base_url: None,
            timeout_ms: DEFAULT_MEMORY_TIMEOUT_MS,
            extra_headers: BTreeMap::new(),
            enabled: true,
        }
    }
}

impl MemoryBackendProfileData {
    /// Validates non-secret backend invariants before persistence.
    pub fn validate(&self) -> Result<(), DuskError> {
        if self.name.trim().is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_backend_name",
                "memory backend name must not be empty",
                false,
            ));
        }
        if !(MIN_MEMORY_TIMEOUT_MS..=MAX_MEMORY_TIMEOUT_MS).contains(&self.timeout_ms) {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_timeout",
                format!(
                    "memory backend timeout_ms must be within {MIN_MEMORY_TIMEOUT_MS}..={MAX_MEMORY_TIMEOUT_MS}"
                ),
                false,
            ));
        }
        if self.kind != MemoryBackendKind::LocalVault {
            let url = self
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.memory.missing_base_url",
                        "remote memory backend requires a non-empty base_url",
                        false,
                    )
                })?;
            let rest = url
                .strip_prefix("http://")
                .or_else(|| url.strip_prefix("https://"))
                .ok_or_else(|| {
                    DuskError::new(
                        DuskErrorCode::InvalidInput,
                        "error.memory.invalid_base_url",
                        "remote memory backend base_url must start with http:// or https://",
                        false,
                    )
                })?;
            if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.invalid_base_url",
                    "remote memory backend base_url must not contain whitespace or control characters",
                    false,
                ));
            }
            if rest.contains('?') || rest.contains('#') {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.secret_url_disallowed",
                    "remote memory backend base_url must not contain query parameters or fragments",
                    false,
                ));
            }
            let authority = rest.split('/').next().unwrap_or("");
            if authority.is_empty() || authority.contains('@') {
                return Err(DuskError::new(
                    DuskErrorCode::InvalidInput,
                    "error.memory.secret_url_disallowed",
                    "remote memory backend base_url must contain a valid host without embedded credentials",
                    false,
                ));
            }
        }
        validate_non_secret_headers(&self.extra_headers)?;
        Ok(())
    }
}

/// Complete memory backend entity persisted at `vault/memory_backends/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBackendProfile {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: MemoryBackendProfileData,
}

/// Alias matching storage-layer naming conventions.
pub type MemoryBackendProfileEntity = MemoryBackendProfile;

impl MemoryBackendProfile {
    /// Returns the built-in zero-config local vault backend profile (read-only virtual default).
    pub fn builtin_local_vault() -> Self {
        let epoch = Timestamp::from_millisecond(0).unwrap_or_else(|_| Timestamp::now());
        let data = MemoryBackendProfileData {
            name: "内置本地记忆库".to_owned(),
            kind: MemoryBackendKind::LocalVault,
            base_url: None,
            timeout_ms: DEFAULT_MEMORY_TIMEOUT_MS,
            extra_headers: BTreeMap::new(),
            enabled: true,
        };
        let hash = compute_entity_content_hash(
            CURRENT_SCHEMA_VERSION,
            BUILTIN_LOCAL_VAULT_BACKEND_ID,
            false,
            &data,
        )
        .unwrap_or_default();
        Self {
            meta: EntityMeta::new(
                BUILTIN_LOCAL_VAULT_BACKEND_ID,
                "0000000000000-0000-00000000",
                epoch,
                hash,
            ),
            data,
        }
    }

    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            self.meta.deleted,
            &self.data,
        )
    }

    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash =
            compute_entity_content_hash(self.meta.schema_version, &self.meta.id, true, &self.data)?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}

/// Business metadata for a memory bank (`vault/memory_banks/<id>/meta.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBankMetaData {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_backend_id")]
    pub backend_id: String,
    #[serde(default)]
    pub namespace: String,
    #[serde(default)]
    pub extraction_mode: ExtractionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_provider_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_model_id: Option<String>,
    #[serde(default = "default_token_budget")]
    pub token_budget: u32,
    #[serde(default = "default_lag_turns")]
    pub lag_turns: u32,
    /// `0` means manual extraction only; otherwise extracts every N finalized turns.
    #[serde(default = "default_auto_extract_turns")]
    pub auto_extract_every_n_turns: u32,
}

impl Default for MemoryBankMetaData {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            backend_id: default_backend_id(),
            namespace: String::new(),
            extraction_mode: ExtractionMode::ClientSide,
            aux_provider_profile_id: None,
            aux_model_id: None,
            token_budget: DEFAULT_MEMORY_TOKEN_BUDGET,
            lag_turns: DEFAULT_MEMORY_LAG_TURNS,
            auto_extract_every_n_turns: DEFAULT_MEMORY_AUTO_EXTRACT_TURNS,
        }
    }
}

impl MemoryBankMetaData {
    pub fn validate(&self) -> Result<(), DuskError> {
        if self.name.trim().is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_bank_name",
                "memory bank name must not be empty",
                false,
            ));
        }
        if self.backend_id.trim().is_empty() {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_backend_id",
                "memory bank backend_id must not be empty",
                false,
            ));
        }
        if self.token_budget == 0 || self.token_budget > 65_536 {
            return Err(DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.memory.invalid_token_budget",
                "memory bank token_budget must be within 1..=65536",
                false,
            ));
        }
        Ok(())
    }
}

/// Complete memory bank metadata entity persisted at `vault/memory_banks/<id>/meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBankMeta {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: MemoryBankMetaData,
}

/// Alias matching storage-layer naming conventions.
pub type MemoryBankMetaEntity = MemoryBankMeta;

impl MemoryBankMeta {
    /// Returns the effective namespace passed to remote backends (falls back to bank ID).
    pub fn effective_namespace(&self) -> &str {
        let trimmed = self.data.namespace.trim();
        if trimmed.is_empty() {
            self.meta.id.as_str()
        } else {
            trimmed
        }
    }

    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            self.meta.deleted,
            &self.data,
        )
    }

    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash =
            compute_entity_content_hash(self.meta.schema_version, &self.meta.id, true, &self.data)?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}

/// A single always-on core impression / fact stored inside `core.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreFact {
    pub id: String,
    pub key: String,
    pub content: String,
    #[serde(default = "default_fact_category")]
    pub category: String,
    #[serde(with = "rfc3339_ms")]
    pub updated_at: Timestamp,
    #[serde(default)]
    pub deleted: bool,
}

/// Payload of `vault/memory_banks/<id>/core.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemoryCoreDocData {
    #[serde(default)]
    pub facts: Vec<CoreFact>,
}

/// Complete core memory document persisted at `vault/memory_banks/<bank_id>/core.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCoreDoc {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: MemoryCoreDocData,
}

/// Alias matching storage-layer naming conventions.
pub type MemoryCoreDocEntity = MemoryCoreDoc;

impl MemoryCoreDoc {
    /// Creates an empty initial core memory document bound to `bank_id`.
    pub fn new_empty(
        bank_id: impl Into<String>,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<Self, DuskError> {
        let id = bank_id.into();
        let data = MemoryCoreDocData::default();
        let hash = compute_entity_content_hash(CURRENT_SCHEMA_VERSION, &id, false, &data)?;
        Ok(Self {
            meta: EntityMeta::new(id, hlc, now, hash),
            data,
        })
    }

    /// Returns all non-deleted core facts.
    pub fn active_facts(&self) -> Vec<&CoreFact> {
        self.data.facts.iter().filter(|f| !f.deleted).collect()
    }

    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            self.meta.deleted,
            &self.data,
        )
    }

    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash =
            compute_entity_content_hash(self.meta.schema_version, &self.meta.id, true, &self.data)?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}

/// One append-only episodic memory record persisted per line in `vault/memory_banks/<id>/episodes.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEpisode {
    pub schema_version: u32,
    pub id: String,
    pub rev: u64,
    pub hlc: String,
    #[serde(with = "rfc3339_ms")]
    pub created_at: Timestamp,
    #[serde(with = "rfc3339_ms")]
    pub updated_at: Timestamp,
    pub content_hash: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "rfc3339_ms::option"
    )]
    pub deleted_at: Option<Timestamp>,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Importance rating in `1..=10` (integer for deterministic JCS canonical hashing).
    #[serde(default = "default_episode_importance")]
    pub importance: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_msg_id: Option<String>,
}

#[derive(Serialize)]
struct CanonicalMemoryEpisode<'a> {
    schema_version: u32,
    id: &'a str,
    deleted: bool,
    content: &'a str,
    tags: &'a [String],
    importance: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_chat_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_msg_id: Option<&'a str>,
}

impl MemoryEpisode {
    fn compute_hash_for_deleted(&self, deleted: bool) -> Result<String, DuskError> {
        let canonical = CanonicalMemoryEpisode {
            schema_version: self.schema_version,
            id: &self.id,
            deleted,
            content: &self.content,
            tags: &self.tags,
            importance: self.importance,
            source_chat_id: self.source_chat_id.as_deref(),
            source_msg_id: self.source_msg_id.as_deref(),
        };
        compute_jcs_sha256(&canonical)
    }

    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        self.compute_hash_for_deleted(self.deleted)
    }

    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.content_hash = hash.clone();
        Ok(hash)
    }

    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let now_ms = rfc3339_ms::truncate_to_millis(now);
        let hash = self.compute_hash_for_deleted(true)?;
        self.deleted = true;
        self.deleted_at = Some(now_ms);
        self.rev = self.rev.saturating_add(1);
        self.hlc = hlc.into();
        self.updated_at = now_ms;
        self.content_hash = hash.clone();
        Ok(hash)
    }
}
