//! Model Preset & Prompt Order entity schema (`vault/presets/<id>.json`).
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §3.4.
//! Note: `provider_profile_ref` only references a local credential profile ID; API keys
//! are never stored in presets or any `vault/` file.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::domain::character::RegexScript;
use crate::domain::common::DuskError;
use crate::domain::hash::compute_entity_content_hash;
use crate::domain::{EntityMeta, MessageRole, Timestamp};

/// Kind of prompt block within `PresetData.prompt_order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptBlockKind {
    System,
    #[default]
    Marker,
    Custom,
}

/// Single ordered entry in a preset's prompt assembly template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptOrderItem {
    pub id: String,
    pub kind: PromptBlockKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<MessageRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

impl PromptOrderItem {
    /// Creates an enabled marker placeholder block (e.g. `chat_history`, `char_description`).
    pub fn marker(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: PromptBlockKind::Marker,
            enabled: true,
            role: None,
            content: None,
        }
    }

    /// Creates an enabled system or custom content block.
    pub fn block(
        id: impl Into<String>,
        kind: PromptBlockKind,
        role: MessageRole,
        content: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            enabled: true,
            role: Some(role),
            content: Some(content.into()),
        }
    }
}

/// Sampling hyperparameters forwarded (and adapter-filtered) to LLM providers.
///
/// Field-level `#[serde(default)]` is intentional: omitting the entire `"sampling"` key in a
/// [`PresetData`] JSON uses [`SamplingParams::default`] (opinionated narrative defaults), whereas
/// providing an explicit `"sampling": {}` object leaves unspecified parameters as `None` so callers
/// can defer to the upstream provider's defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SamplingParams {
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
    #[serde(default)]
    pub top_k: Option<u32>,
    #[serde(default)]
    pub min_p: Option<f64>,
    #[serde(default)]
    pub frequency_penalty: Option<f64>,
    #[serde(default)]
    pub presence_penalty: Option<f64>,
    #[serde(default)]
    pub repetition_penalty: Option<f64>,
    #[serde(default)]
    pub stop_sequences: Vec<String>,
}

impl Default for SamplingParams {
    fn default() -> Self {
        Self {
            temperature: Some(0.85),
            top_p: Some(0.95),
            top_k: None,
            min_p: None,
            frequency_penalty: Some(0.0),
            presence_penalty: Some(0.0),
            repetition_penalty: None,
            stop_sequences: Vec::new(),
        }
    }
}

/// Reasoning activation mode configured on a preset or chat-level override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningMode {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

/// Provider-agnostic reasoning effort level mapped onto provider dialects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Minimal,
    Low,
    #[default]
    Medium,
    High,
    Max,
}

/// Provider-specific wire dialect used when forwarding reasoning controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningDialect {
    #[default]
    Auto,
    OpenAiEffort,
    OpenRouter,
    QwenEnableThinking,
    GlmThinking,
    #[serde(rename = "deepseek", alias = "deep_seek")]
    DeepSeek,
    None,
}

/// Optional reasoning/thinking configuration stored on [`PresetData`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningParams {
    #[serde(default)]
    pub mode: ReasoningMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u32>,
    #[serde(default)]
    pub dialect: ReasoningDialect,
    #[serde(default = "default_true")]
    pub show_reasoning: bool,
}

impl Default for ReasoningParams {
    fn default() -> Self {
        Self {
            mode: ReasoningMode::Auto,
            effort: None,
            budget_tokens: None,
            dialect: ReasoningDialect::Auto,
            show_reasoning: true,
        }
    }
}

/// Optional context assembly preferences stored on [`PresetData`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_history_messages: Option<u32>,
    #[serde(default)]
    pub include_reasoning_in_history: bool,
    #[serde(default = "default_true")]
    pub auto_context_from_catalog: bool,
}

impl Default for ContextParams {
    fn default() -> Self {
        Self {
            max_history_messages: None,
            include_reasoning_in_history: false,
            auto_context_from_catalog: true,
        }
    }
}

/// Canonical business payload of a Preset entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetData {
    pub name: String,
    #[serde(default)]
    pub provider_profile_ref: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default = "default_max_context_tokens")]
    pub max_context_tokens: u32,
    #[serde(default = "default_max_response_tokens")]
    pub max_response_tokens: u32,
    #[serde(default)]
    pub sampling: SamplingParams,
    #[serde(default = "PresetData::default_prompt_order")]
    pub prompt_order: Vec<PromptOrderItem>,
    /// Optional reasoning/thinking configuration. Omitted when `None` to keep legacy hashes stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningParams>,
    /// Optional context assembly preferences. Omitted when `None` to keep legacy hashes stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextParams>,
    /// Optional preset-level global regex scripts. Omitted when empty to preserve legacy content_hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regex_scripts: Vec<RegexScript>,
    /// Lossless storage for unrecognized community preset extensions.
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

fn default_true() -> bool {
    true
}

fn default_max_context_tokens() -> u32 {
    32_768
}

fn default_max_response_tokens() -> u32 {
    1_024
}

impl PresetData {
    /// Returns the canonical 10-block default prompt order from `DATA_AND_SYNC_SPEC.md` §3.4.
    pub fn default_prompt_order() -> Vec<PromptOrderItem> {
        vec![
            PromptOrderItem::block(
                "main_system",
                PromptBlockKind::System,
                MessageRole::System,
                "",
            ),
            PromptOrderItem::marker("world_info_before"),
            PromptOrderItem::marker("persona"),
            PromptOrderItem::marker("char_description"),
            PromptOrderItem::marker("char_personality"),
            PromptOrderItem::marker("scenario"),
            PromptOrderItem::marker("world_info_after"),
            PromptOrderItem::marker("dialogue_examples"),
            PromptOrderItem::marker("chat_history"),
            PromptOrderItem::marker("post_history"),
        ]
    }
}

impl Default for PresetData {
    fn default() -> Self {
        Self {
            name: String::new(),
            provider_profile_ref: String::new(),
            model_id: String::new(),
            max_context_tokens: default_max_context_tokens(),
            max_response_tokens: default_max_response_tokens(),
            sampling: SamplingParams::default(),
            prompt_order: Self::default_prompt_order(),
            reasoning: None,
            context: None,
            regex_scripts: Vec::new(),
            extensions: Map::new(),
        }
    }
}

/// Complete Preset entity persisted at `vault/presets/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    #[serde(flatten)]
    pub meta: EntityMeta,
    pub data: PresetData,
}

/// Alias matching storage-layer naming conventions.
pub type PresetEntity = Preset;

impl Preset {
    /// Computes the RFC 8785 canonical `content_hash` for this preset entity.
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

    /// Atomically marks this preset as soft-deleted and updates revision metadata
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
