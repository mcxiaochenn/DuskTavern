//! Character entity schema (`vault/characters/<id>.json`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §3.1 and `docs/ST_COMPAT_SPEC.md` §2 & §5.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::common::DuskError;
use crate::domain::hash::compute_entity_content_hash;
use crate::domain::memory::MemoryMount;
use crate::domain::{EntityMeta, Timestamp};

/// Binary asset reference attached to a character card (e.g., icon, background, emotion sprite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterAsset {
    #[serde(rename = "type")]
    pub asset_type: String,
    pub name: String,
    pub blob_path: String,
    pub ext: String,
}

/// Execution placement scopes for scoped regex scripts (`docs/ST_COMPAT_SPEC.md` §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegexPlacement {
    UserInput,
    AiOutput,
    WorldInfo,
}

/// Scoped regex transformation rule bound to a character card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegexScript {
    pub id: String,
    #[serde(default)]
    pub script_name: String,
    #[serde(default)]
    pub find_regex: String,
    #[serde(default)]
    pub replace_string: String,
    #[serde(default)]
    pub placement: Vec<RegexPlacement>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub display_only: bool,
    #[serde(default)]
    pub prompt_only: bool,
    #[serde(default)]
    pub min_depth: Option<u32>,
    #[serde(default)]
    pub max_depth: Option<u32>,
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

/// Canonical business payload of a Character entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterData {
    pub name: String,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub avatar_blob: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub personality: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub first_mes: String,
    #[serde(default)]
    pub mes_example: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub post_history_instructions: String,
    #[serde(default)]
    pub alternate_greetings: Vec<String>,
    #[serde(default)]
    pub group_only_greetings: Vec<String>,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub character_version: String,
    #[serde(default)]
    pub creator_notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_source_spec")]
    pub source_spec: String,
    #[serde(default)]
    pub bound_world_info_ids: Vec<String>,
    /// Default long-term memory mounts inherited by new chats with this character (`1 R/W + N R/O`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_memory_mounts: Vec<MemoryMount>,
    #[serde(default)]
    pub assets: Vec<CharacterAsset>,
    #[serde(default)]
    pub regex_scripts: Vec<RegexScript>,
    /// Lossless storage for unrecognized V2/V3/CharX community extensions.
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

fn default_source_spec() -> String {
    "chara_card_v3".to_string()
}

impl Default for CharacterData {
    fn default() -> Self {
        Self {
            name: String::new(),
            nickname: None,
            avatar_blob: None,
            description: String::new(),
            personality: String::new(),
            scenario: String::new(),
            first_mes: String::new(),
            mes_example: String::new(),
            system_prompt: String::new(),
            post_history_instructions: String::new(),
            alternate_greetings: Vec::new(),
            group_only_greetings: Vec::new(),
            creator: String::new(),
            character_version: String::new(),
            creator_notes: String::new(),
            tags: Vec::new(),
            source_spec: default_source_spec(),
            bound_world_info_ids: Vec::new(),
            default_memory_mounts: Vec::new(),
            assets: Vec::new(),
            regex_scripts: Vec::new(),
            extensions: Map::new(),
        }
    }
}

/// Complete Character entity persisted at `vault/characters/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: CharacterData,
}

/// Alias matching storage-layer naming conventions.
pub type CharacterEntity = Character;

impl Character {
    /// Computes the RFC 8785 canonical `content_hash` for this character entity.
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

    /// Atomically marks this character as soft-deleted and updates revision metadata
    /// with the canonical tombstone `content_hash` (`deleted == true`).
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
