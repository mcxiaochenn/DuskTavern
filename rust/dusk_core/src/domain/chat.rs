//! Single-character Chat, Message Tree/Swipe, and reserved GroupChat schemas.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §2.3, §3.5, and §3.6.
//!
//! Critical hash boundaries:
//! - `ChatMeta` and `GroupChatMeta` explicitly strip local view preferences
//!   (`active_leaf_msg_id`) and derived summary fields (`message_count`, `last_message_preview`)
//!   before computing `content_hash`.
//! - `ChatMessage` explicitly strips volatile headers (`rev`, `hlc`, `created_at`, `updated_at`,
//!   `content_hash`, `deleted_at`) and local view preference (`active_swipe`) before computing
//!   `content_hash`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::common::DuskError;
use crate::domain::hash::{compute_entity_content_hash, compute_jcs_sha256};
use crate::domain::memory::MemoryMount;
use crate::domain::{rfc3339_ms, EntityMeta, MessageRole};

/// Per-chat Author's Note configuration injected at a specified depth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorNote {
    #[serde(default)]
    pub content: String,
    #[serde(default = "default_author_note_depth")]
    pub depth: u32,
    #[serde(default)]
    pub role: MessageRole,
    #[serde(default)]
    pub enabled: bool,
}

fn default_author_note_depth() -> u32 {
    4
}

fn default_true() -> bool {
    true
}

fn default_talkativeness() -> f64 {
    0.5
}

impl Default for AuthorNote {
    fn default() -> Self {
        Self {
            content: String::new(),
            depth: default_author_note_depth(),
            role: MessageRole::System,
            enabled: false,
        }
    }
}

/// Per-chat rolling story summary (short-term memory) injected at a configured depth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSummary {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered_until_msg_id: Option<String>,
    #[serde(default = "default_author_note_depth")]
    pub inject_depth: u32,
    /// `0` means manual-only; otherwise triggers background incremental summarization every N turns.
    #[serde(default)]
    pub auto_every_n_turns: u32,
    /// Optional auxiliary LLM provider profile ID (stored in client secure storage) to avoid
    /// spending main model budget on summaries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_provider_profile_id: Option<String>,
    /// Optional model ID override when using an auxiliary provider profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux_model_id: Option<String>,
}

impl Default for ChatSummary {
    fn default() -> Self {
        Self {
            enabled: false,
            content: String::new(),
            covered_until_msg_id: None,
            inject_depth: default_author_note_depth(),
            auto_every_n_turns: 0,
            aux_provider_profile_id: None,
            aux_model_id: None,
        }
    }
}

impl ChatSummary {
    /// Returns `true` when this summary is untouched default (disabled and empty), allowing
    /// backward-compatible omission from canonical `content_hash` and serialized JSON.
    pub fn is_default_empty(&self) -> bool {
        !self.enabled
            && self.content.is_empty()
            && self.covered_until_msg_id.is_none()
            && self.inject_depth == default_author_note_depth()
            && self.auto_every_n_turns == 0
            && self.aux_provider_profile_id.is_none()
            && self.aux_model_id.is_none()
    }
}

/// Business payload of a single-character chat (`vault/chats/<chat_id>/meta.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatMetaData {
    #[serde(default)]
    pub title: String,
    pub character_id: String,
    #[serde(default)]
    pub persona_id: Option<String>,
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub extra_world_info_ids: Vec<String>,
    /// Optional per-chat override for mounted long-term memory banks (`None` inherits character defaults).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mounts_override: Option<Vec<MemoryMount>>,
    /// Local view preference — excluded from `content_hash`.
    #[serde(default)]
    pub active_leaf_msg_id: Option<String>,
    #[serde(default)]
    pub author_note: AuthorNote,
    #[serde(default, skip_serializing_if = "ChatSummary::is_default_empty")]
    pub summary: ChatSummary,
    /// Derived summary field — excluded from `content_hash`.
    #[serde(default)]
    pub message_count: u64,
    /// Derived summary field — excluded from `content_hash`.
    #[serde(default)]
    pub last_message_preview: String,
}

/// Canonical projection of [`ChatMetaData`] excluding view preferences and derived summaries.
#[derive(Serialize)]
struct CanonicalChatMetaData<'a> {
    title: &'a str,
    character_id: &'a str,
    persona_id: &'a Option<String>,
    preset_id: &'a Option<String>,
    extra_world_info_ids: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    memory_mounts_override: Option<&'a [MemoryMount]>,
    author_note: &'a AuthorNote,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<&'a ChatSummary>,
}

/// Single-character Chat metadata entity persisted at `vault/chats/<chat_id>/meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMeta {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: ChatMetaData,
}

/// Alias matching storage-layer naming conventions.
pub type ChatMetaEntity = ChatMeta;

impl ChatMeta {
    fn compute_hash_for_deleted(&self, deleted: bool) -> Result<String, DuskError> {
        let canonical_data = CanonicalChatMetaData {
            title: &self.data.title,
            character_id: &self.data.character_id,
            persona_id: &self.data.persona_id,
            preset_id: &self.data.preset_id,
            extra_world_info_ids: &self.data.extra_world_info_ids,
            memory_mounts_override: self.data.memory_mounts_override.as_deref(),
            author_note: &self.data.author_note,
            summary: (!self.data.summary.is_default_empty()).then_some(&self.data.summary),
        };
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            deleted,
            &canonical_data,
        )
    }

    /// Computes the RFC 8785 canonical `content_hash`, excluding `active_leaf_msg_id`,
    /// `message_count`, and `last_message_preview`.
    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        self.compute_hash_for_deleted(self.meta.deleted)
    }

    /// Recomputes and updates `self.meta.content_hash`, returning the new digest.
    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    /// Atomically marks this chat metadata as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash = self.compute_hash_for_deleted(true)?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}

/// One candidate reply (swipe) belonging to a [`ChatMessage`] node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSwipe {
    pub swipe_id: String,
    pub content: String,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub token_count: Option<u32>,
    #[serde(with = "rfc3339_ms")]
    pub created_at: Timestamp,
    /// Optional conflict origin tag populated during non-destructive sync merges (§5.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_origin: Option<String>,
}

/// One self-contained JSONL message node in `messages.jsonl` (shared by single and group chats).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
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
    pub role: MessageRole,
    #[serde(default)]
    pub speaker_id: Option<String>,
    #[serde(default)]
    pub speaker_name: String,
    /// Local view preference — excluded from `content_hash`.
    #[serde(default)]
    pub active_swipe: u32,
    #[serde(default)]
    pub swipes: Vec<MessageSwipe>,
    /// Lossless extra metadata bag (e.g., future v0.3 `vars` state snapshots).
    #[serde(default)]
    pub extra: Map<String, Value>,
}

/// Canonical projection of [`ChatMessage`] matching `DATA_AND_SYNC_SPEC.md` §2.3.
#[derive(Serialize)]
struct CanonicalChatMessage<'a> {
    schema_version: u32,
    id: &'a str,
    parent_id: &'a Option<String>,
    deleted: bool,
    role: MessageRole,
    speaker_id: &'a Option<String>,
    speaker_name: &'a str,
    swipes: &'a [MessageSwipe],
    extra: &'a Map<String, Value>,
}

/// Key inside [`ChatMessage::extra`] indicating the message is hidden from LLM prompts.
pub const EXTRA_KEY_HIDDEN: &str = "hidden";

impl ChatMessage {
    fn compute_hash_for_deleted(&self, deleted: bool) -> Result<String, DuskError> {
        let canonical = CanonicalChatMessage {
            schema_version: self.schema_version,
            id: &self.id,
            parent_id: &self.parent_id,
            deleted,
            role: self.role,
            speaker_id: &self.speaker_id,
            speaker_name: &self.speaker_name,
            swipes: &self.swipes,
            extra: &self.extra,
        };
        compute_jcs_sha256(&canonical)
    }

    /// Computes the RFC 8785 canonical `content_hash` for this message node, excluding
    /// volatile headers (`rev`, `hlc`, `created_at`, `updated_at`, `content_hash`,
    /// `deleted_at`) and local view preference (`active_swipe`).
    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        self.compute_hash_for_deleted(self.deleted)
    }

    /// Recomputes and updates `self.content_hash`, returning the new digest.
    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.content_hash = hash.clone();
        Ok(hash)
    }

    /// Atomically marks this message node as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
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

    /// Returns the currently active swipe, clamping out-of-range indices to the last swipe.
    pub fn active_swipe_ref(&self) -> Option<&MessageSwipe> {
        if self.swipes.is_empty() {
            return None;
        }
        let idx = usize::try_from(self.active_swipe)
            .unwrap_or(self.swipes.len().saturating_sub(1))
            .min(self.swipes.len().saturating_sub(1));
        self.swipes.get(idx)
    }

    /// Returns `true` when this message node is hidden from LLM context and World Info scanning.
    pub fn is_hidden(&self) -> bool {
        self.extra
            .get(EXTRA_KEY_HIDDEN)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Marks or unmarks this message node as hidden from LLM context.
    ///
    /// Removing the key when `hidden == false` keeps `extra` canonical so un-hiding restores
    /// the original `content_hash`.
    pub fn set_hidden(&mut self, hidden: bool) {
        if hidden {
            self.extra
                .insert(EXTRA_KEY_HIDDEN.to_owned(), Value::Bool(true));
        } else {
            self.extra.remove(EXTRA_KEY_HIDDEN);
        }
    }
}

/// Group chat member configuration (reserved schema for v0.2/v0.3 per §3.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupMember {
    pub character_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default = "default_talkativeness")]
    pub talkativeness: f64,
    #[serde(default)]
    pub order: u32,
}

/// Group chat turn scheduling mode (`DATA_AND_SYNC_SPEC.md` §3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupActivationStrategy {
    #[default]
    Natural,
    List,
    Manual,
}

/// Group chat character context assembly strategy (`DATA_AND_SYNC_SPEC.md` §3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupGenerationMode {
    #[default]
    Swap,
    Join,
}

/// Business payload of a reserved GroupChat entity (`vault/group_chats/<group_id>/meta.json`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GroupChatMetaData {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub persona_id: Option<String>,
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub extra_world_info_ids: Vec<String>,
    /// Optional per-group-chat override for mounted long-term memory banks (`1 R/W + N R/O`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mounts_override: Option<Vec<MemoryMount>>,
    #[serde(default)]
    pub members: Vec<GroupMember>,
    #[serde(default)]
    pub activation_strategy: GroupActivationStrategy,
    #[serde(default)]
    pub allow_self_response: bool,
    #[serde(default)]
    pub generation_mode: GroupGenerationMode,
    /// Local view preference — excluded from `content_hash`.
    #[serde(default)]
    pub active_leaf_msg_id: Option<String>,
    #[serde(default)]
    pub author_note: AuthorNote,
    #[serde(default, skip_serializing_if = "ChatSummary::is_default_empty")]
    pub summary: ChatSummary,
    /// Derived summary field — excluded from `content_hash`.
    #[serde(default)]
    pub message_count: u64,
    /// Derived summary field — excluded from `content_hash`.
    #[serde(default)]
    pub last_message_preview: String,
}

#[derive(Serialize)]
struct CanonicalGroupChatMetaData<'a> {
    title: &'a str,
    persona_id: &'a Option<String>,
    preset_id: &'a Option<String>,
    extra_world_info_ids: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    memory_mounts_override: Option<&'a [MemoryMount]>,
    members: &'a [GroupMember],
    activation_strategy: GroupActivationStrategy,
    allow_self_response: bool,
    generation_mode: GroupGenerationMode,
    author_note: &'a AuthorNote,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<&'a ChatSummary>,
}

/// Reserved GroupChat metadata entity persisted at `vault/group_chats/<group_id>/meta.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupChatMeta {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: GroupChatMetaData,
}

/// Alias matching storage-layer naming conventions.
pub type GroupChatMetaEntity = GroupChatMeta;

impl GroupChatMeta {
    fn compute_hash_for_deleted(&self, deleted: bool) -> Result<String, DuskError> {
        let canonical_data = CanonicalGroupChatMetaData {
            title: &self.data.title,
            persona_id: &self.data.persona_id,
            preset_id: &self.data.preset_id,
            extra_world_info_ids: &self.data.extra_world_info_ids,
            memory_mounts_override: self.data.memory_mounts_override.as_deref(),
            members: &self.data.members,
            activation_strategy: self.data.activation_strategy,
            allow_self_response: self.data.allow_self_response,
            generation_mode: self.data.generation_mode,
            author_note: &self.data.author_note,
            summary: (!self.data.summary.is_default_empty()).then_some(&self.data.summary),
        };
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            deleted,
            &canonical_data,
        )
    }

    /// Computes the RFC 8785 canonical `content_hash`, excluding `active_leaf_msg_id`,
    /// `message_count`, and `last_message_preview`.
    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        self.compute_hash_for_deleted(self.meta.deleted)
    }

    /// Recomputes and updates `self.meta.content_hash`, returning the new digest.
    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    /// Atomically marks this group chat metadata as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash = self.compute_hash_for_deleted(true)?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}
