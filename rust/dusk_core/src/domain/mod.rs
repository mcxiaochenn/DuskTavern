//! Pure domain models, HLC clock state machine, and RFC 8785 content hashing.
//!
//! All modules under `domain` are strictly pure and IO-free (no filesystem, SQLite,
//! network, or FFI side effects).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod character;
pub mod chat;
pub mod common;
pub mod hash;
pub mod hlc;
pub mod memory;
pub mod persona;
pub mod preset;
pub mod world_info;

pub use character::{
    Character, CharacterAsset, CharacterData, CharacterEntity, RegexPlacement, RegexScript,
};
pub use chat::{
    AuthorNote, ChatMessage, ChatMeta, ChatMetaData, ChatMetaEntity, ChatSummary,
    GroupActivationStrategy, GroupChatMeta, GroupChatMetaData, GroupChatMetaEntity,
    GroupGenerationMode, GroupMember, MessageSwipe,
};
pub use common::{DuskError, DuskErrorCode};
pub use hash::{
    canonicalize_jcs_bytes, compute_entity_content_hash, compute_jcs_sha256, hash_canonical_bytes,
    CONTENT_HASH_PREFIX,
};
pub use hlc::{
    compare_hlc_with_tie_breaker, derive_device_short, Hlc, HlcClock, DEVICE_SHORT_LEN,
    MAX_CLOCK_DRIFT_MS, MAX_HLC_COUNTER, MAX_WALL_MS, MIN_WALL_MS,
};
pub use jiff::Timestamp;
pub use memory::{
    resolve_effective_mounts, validate_memory_mounts, validate_non_secret_headers, CoreFact,
    ExtractionMode, MemoryBackendKind, MemoryBackendProfile, MemoryBackendProfileData,
    MemoryBackendProfileEntity, MemoryBankMeta, MemoryBankMetaData, MemoryBankMetaEntity,
    MemoryCoreDoc, MemoryCoreDocData, MemoryCoreDocEntity, MemoryEpisode, MemoryMount,
    MemoryMountAccess, BUILTIN_LOCAL_VAULT_BACKEND_ID, DEFAULT_EPISODE_IMPORTANCE,
    DEFAULT_MEMORY_AUTO_EXTRACT_TURNS, DEFAULT_MEMORY_LAG_TURNS, DEFAULT_MEMORY_TIMEOUT_MS,
    DEFAULT_MEMORY_TOKEN_BUDGET, MAX_MEMORY_TIMEOUT_MS, MIN_MEMORY_TIMEOUT_MS,
};
pub use persona::{Persona, PersonaData, PersonaEntity, PersonaInjectionPosition};
pub use preset::{
    ContextParams, Preset, PresetData, PresetEntity, PromptBlockKind, PromptOrderItem,
    ReasoningDialect, ReasoningEffort, ReasoningMode, ReasoningParams, SamplingParams,
};
pub use world_info::{
    SelectiveLogic, WorldInfo, WorldInfoData, WorldInfoEntity, WorldInfoEntry, WorldInfoPosition,
};

/// Current entity schema version aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.1.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Generates a time-ordered UUIDv7 string identifier for new domain entities.
pub fn new_uuid_v7() -> String {
    Uuid::now_v7().to_string()
}

/// Canonical fixed 3-digit millisecond UTC RFC 3339 timestamp serde helpers.
///
/// Aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.1 & §2.3:
/// - Always serializes as `YYYY-MM-DDTHH:MM:SS.sssZ` (matching JS `Date.prototype.toISOString()`).
/// - Deserializes any valid RFC 3339 timestamp string and truncates sub-millisecond digits
///   so cross-platform clocks produce identical canonical `content_hash` values.
pub mod rfc3339_ms {
    use jiff::fmt::temporal::DateTimePrinter;
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer};

    const MILLIS_PRINTER: DateTimePrinter = DateTimePrinter::new().precision(Some(3));

    /// Truncates a [`Timestamp`] to whole millisecond precision (towards zero / floor ms).
    pub fn truncate_to_millis(ts: Timestamp) -> Timestamp {
        Timestamp::from_millisecond(ts.as_millisecond()).unwrap_or(ts)
    }

    /// Formats a [`Timestamp`] into canonical fixed 3-digit millisecond UTC RFC 3339 form.
    pub fn format_rfc3339_ms(ts: Timestamp) -> String {
        let normalized = truncate_to_millis(ts);
        MILLIS_PRINTER.timestamp_to_string(&normalized)
    }

    pub fn serialize<S>(ts: &Timestamp, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&format_rfc3339_ms(*ts))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Timestamp, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Timestamp::deserialize(deserializer)?;
        Ok(truncate_to_millis(raw))
    }

    /// Serde helper for `Option<Timestamp>` using fixed 3-digit millisecond UTC RFC 3339.
    pub mod option {
        use jiff::Timestamp;
        use serde::{Deserialize, Deserializer, Serializer};

        use super::{format_rfc3339_ms, truncate_to_millis};

        pub fn serialize<S>(ts: &Option<Timestamp>, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            match ts {
                Some(value) => serializer.serialize_some(&format_rfc3339_ms(*value)),
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Timestamp>, D::Error>
        where
            D: Deserializer<'de>,
        {
            let raw = Option::<Timestamp>::deserialize(deserializer)?;
            Ok(raw.map(truncate_to_millis))
        }
    }
}

/// Shared role enum for chat messages, world info injections, author notes, and prompt blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    #[default]
    System,
    User,
    Assistant,
}

/// Common metadata header embedded at the top level of every synced entity file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMeta {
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
    #[serde(default, with = "rfc3339_ms::option")]
    pub deleted_at: Option<Timestamp>,
}

impl EntityMeta {
    /// Creates initial revision-1 metadata for a newly created entity.
    pub fn new(
        id: impl Into<String>,
        hlc: impl Into<String>,
        now: Timestamp,
        content_hash: impl Into<String>,
    ) -> Self {
        let now_ms = rfc3339_ms::truncate_to_millis(now);
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: id.into(),
            rev: 1,
            hlc: hlc.into(),
            created_at: now_ms,
            updated_at: now_ms,
            content_hash: content_hash.into(),
            deleted: false,
            deleted_at: None,
        }
    }

    /// Advances revision counter, HLC, `updated_at`, and `content_hash` on mutation.
    pub fn bump_revision(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
        content_hash: impl Into<String>,
    ) {
        let now_ms = rfc3339_ms::truncate_to_millis(now);
        self.rev = self.rev.saturating_add(1);
        self.hlc = hlc.into();
        self.updated_at = now_ms;
        self.content_hash = content_hash.into();
    }

    /// Marks the entity metadata as soft-deleted and updates revision metadata.
    ///
    /// # Caller Contract
    /// `content_hash` **must** be computed with `deleted == true` (because `deleted` participates
    /// in the canonical payload). Prefer calling the entity-level `mark_deleted(hlc, now)` helper
    /// (e.g. [`Character::mark_deleted`]) which sets `deleted = true` and recomputes the digest
    /// atomically.
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
        content_hash: impl Into<String>,
    ) {
        let now_ms = rfc3339_ms::truncate_to_millis(now);
        self.deleted = true;
        self.deleted_at = Some(now_ms);
        self.bump_revision(hlc, now_ms, content_hash);
    }
}
