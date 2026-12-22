//! World Info (Lorebook) entity schema (`vault/world_info/<id>.json`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §3.3 and `docs/ST_COMPAT_SPEC.md` §3.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::common::DuskError;
use crate::domain::hash::compute_entity_content_hash;
use crate::domain::{EntityMeta, MessageRole, Timestamp};

/// Secondary key matching logic when `secondary_keys` is non-empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectiveLogic {
    #[default]
    AndAny,
    AndAll,
    NotAny,
    NotAll,
}

/// Prompt injection anchor for a triggered World Info entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldInfoPosition {
    #[default]
    BeforeChar,
    AfterChar,
    BeforeAn,
    AfterAn,
    AtDepth,
}

/// A single lorebook entry within a [`WorldInfo`] book.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldInfoEntry {
    pub uid: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub constant: bool,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub secondary_keys: Vec<String>,
    #[serde(default)]
    pub selective_logic: SelectiveLogic,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub match_whole_words: bool,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub position: WorldInfoPosition,
    #[serde(default = "default_entry_depth")]
    pub depth: u32,
    #[serde(default)]
    pub role: MessageRole,
    #[serde(default = "default_entry_order")]
    pub order: i32,
    #[serde(default = "default_entry_priority")]
    pub priority: i32,
    #[serde(default = "default_probability")]
    pub probability: u8,
    #[serde(default)]
    pub exclude_recursion: bool,
    #[serde(default)]
    pub prevent_recursion: bool,
    #[serde(default)]
    pub sticky: u32,
    #[serde(default)]
    pub cooldown: u32,
    #[serde(default)]
    pub delay: u32,
    /// Lossless storage for unrecognized community entry extensions.
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

fn default_true() -> bool {
    true
}

fn default_scan_depth() -> u32 {
    4
}

fn default_token_budget() -> u32 {
    2048
}

fn default_max_recursion_steps() -> u32 {
    3
}

fn default_entry_depth() -> u32 {
    4
}

fn default_entry_order() -> i32 {
    100
}

fn default_entry_priority() -> i32 {
    10
}

fn default_probability() -> u8 {
    100
}

impl Default for WorldInfoEntry {
    fn default() -> Self {
        Self {
            uid: String::new(),
            comment: String::new(),
            enabled: true,
            constant: false,
            keys: Vec::new(),
            secondary_keys: Vec::new(),
            selective_logic: SelectiveLogic::default(),
            use_regex: false,
            case_sensitive: false,
            match_whole_words: false,
            content: String::new(),
            position: WorldInfoPosition::default(),
            depth: default_entry_depth(),
            role: MessageRole::default(),
            order: default_entry_order(),
            priority: default_entry_priority(),
            probability: default_probability(),
            exclude_recursion: false,
            prevent_recursion: false,
            sticky: 0,
            cooldown: 0,
            delay: 0,
            extensions: Map::new(),
        }
    }
}

/// Canonical business payload of a World Info (Lorebook) entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldInfoData {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_scan_depth")]
    pub scan_depth: u32,
    #[serde(default = "default_token_budget")]
    pub token_budget: u32,
    #[serde(default)]
    pub recursive_scanning: bool,
    #[serde(default = "default_max_recursion_steps")]
    pub max_recursion_steps: u32,
    #[serde(default)]
    pub entries: Vec<WorldInfoEntry>,
    /// Lossless storage for unrecognized community lorebook extensions.
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

impl Default for WorldInfoData {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            scan_depth: default_scan_depth(),
            token_budget: default_token_budget(),
            recursive_scanning: false,
            max_recursion_steps: default_max_recursion_steps(),
            entries: Vec::new(),
            extensions: Map::new(),
        }
    }
}

/// Complete World Info entity persisted at `vault/world_info/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldInfo {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: WorldInfoData,
}

/// Alias matching storage-layer naming conventions.
pub type WorldInfoEntity = WorldInfo;

impl WorldInfo {
    /// Computes the RFC 8785 canonical `content_hash` for this World Info entity.
    pub fn compute_content_hash(&self) -> Result<String, DuskError> {
        compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            self.meta.deleted,
            &self.data,
        )
    }

    /// Recomputes and updates `self.meta.content_hash`, returning the new digest.
    pub fn refresh_content_hash(&mut self) -> Result<String, DuskError> {
        let hash = self.compute_content_hash()?;
        self.meta.content_hash = hash.clone();
        Ok(hash)
    }

    /// Atomically marks this World Info book as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
    pub fn mark_deleted(
        &mut self,
        hlc: impl Into<String>,
        now: Timestamp,
    ) -> Result<String, DuskError> {
        let hash = compute_entity_content_hash(
            self.meta.schema_version,
            &self.meta.id,
            true,
            &self.data,
        )?;
        self.meta.mark_deleted(hlc, now, hash.clone());
        Ok(hash)
    }
}
