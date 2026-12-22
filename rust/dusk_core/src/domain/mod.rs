//! Pure domain models, HLC clock state machine, and RFC 8785 content hashing.
//!
//! All modules under `domain` are strictly pure and IO-free (no filesystem, SQLite,
//! network, or FFI side effects).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod character;
pub mod chat;
pub mod common;
pub mod hash;
pub mod hlc;
pub mod persona;
pub mod preset;
pub mod world_info;

pub use character::{
    Character, CharacterAsset, CharacterData, CharacterEntity, RegexPlacement, RegexScript,
};
pub use chat::{
    AuthorNote, ChatMessage, ChatMeta, ChatMetaData, ChatMetaEntity, GroupActivationStrategy,
    GroupChatMeta, GroupChatMetaData, GroupChatMetaEntity, GroupGenerationMode, GroupMember,
    MessageSwipe,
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
pub use persona::{Persona, PersonaData, PersonaEntity, PersonaInjectionPosition};
pub use preset::{
    Preset, PresetData, PresetEntity, PromptBlockKind, PromptOrderItem, SamplingParams,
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
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub content_hash: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub deleted_at: Option<DateTime<Utc>>,
}

impl EntityMeta {
    /// Creates initial revision-1 metadata for a newly created entity.
    pub fn new(
        id: impl Into<String>,
        hlc: impl Into<String>,
        now: DateTime<Utc>,
        content_hash: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: id.into(),
            rev: 1,
            hlc: hlc.into(),
            created_at: now,
            updated_at: now,
            content_hash: content_hash.into(),
            deleted: false,
            deleted_at: None,
        }
    }

    /// Advances revision counter, HLC, `updated_at`, and `content_hash` on mutation.
    pub fn bump_revision(
        &mut self,
        hlc: impl Into<String>,
        now: DateTime<Utc>,
        content_hash: impl Into<String>,
    ) {
        self.rev = self.rev.saturating_add(1);
        self.hlc = hlc.into();
        self.updated_at = now;
        self.content_hash = content_hash.into();
    }

    /// Marks the entity as soft-deleted and updates revision metadata.
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: DateTime<Utc>,
        content_hash: impl Into<String>,
    ) {
        self.deleted = true;
        self.deleted_at = Some(now);
        self.bump_revision(hlc, now, content_hash);
    }
}
