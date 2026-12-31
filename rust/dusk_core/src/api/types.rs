//! Data transfer types exposed across the `flutter_rust_bridge` v2 boundary.
//!
//! All DTOs here are flat, FRB v2.11.1-native structs and simple C-like enums
//! (no `serde_json::Value`, no `jiff::Timestamp`, no data-carrying enums requiring `freezed`).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::domain::{
    AuthorNote, CharacterAsset, DuskError, GroupActivationStrategy, GroupGenerationMode,
    GroupMember, MessageRole, PersonaInjectionPosition, PromptBlockKind, PromptOrderItem,
    RegexPlacement, SamplingParams, SelectiveLogic, WorldInfoPosition,
};
use crate::llm::{
    HitokotoQuote, LlmProviderKind, ProviderModelInfo, ProviderVerifyMode, ProviderVerifyResult,
};
use crate::storage::{AuditLogEntry, AuditLogPage, AuditLogPolicy, AuditLogPruneResult};

// ============================================================================
// Core Lifecycle DTOs (v0.1 baseline — preserved verbatim for Flutter callers)
// ============================================================================

/// Configuration passed once from Flutter when initializing the Rust core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreInitConfig {
    pub vault_dir: String,
    pub local_dir: String,
    pub device_id: String,
    pub app_version: String,
}

/// Snapshot of the Rust core runtime status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreStatus {
    pub initialized: bool,
    pub core_version: String,
    pub device_id: String,
    pub active_jobs: u32,
}

/// Periodic heartbeat event emitted via `StreamSink` for FFI smoke verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreHeartbeat {
    pub job_id: String,
    pub seq: u64,
    pub timestamp_ms: i64,
}

// ============================================================================
// Shared Simple Enum DTOs
// ============================================================================

/// Role enum mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageRoleDto {
    System,
    User,
    Assistant,
}

impl From<MessageRole> for MessageRoleDto {
    fn from(value: MessageRole) -> Self {
        match value {
            MessageRole::System => Self::System,
            MessageRole::User => Self::User,
            MessageRole::Assistant => Self::Assistant,
        }
    }
}

impl From<MessageRoleDto> for MessageRole {
    fn from(value: MessageRoleDto) -> Self {
        match value {
            MessageRoleDto::System => Self::System,
            MessageRoleDto::User => Self::User,
            MessageRoleDto::Assistant => Self::Assistant,
        }
    }
}

/// Persona injection placement mode mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersonaInjectionPositionDto {
    InPrompt,
    AtDepth,
    TopOfPrompt,
    BottomOfPrompt,
}

impl From<PersonaInjectionPosition> for PersonaInjectionPositionDto {
    fn from(value: PersonaInjectionPosition) -> Self {
        match value {
            PersonaInjectionPosition::InPrompt => Self::InPrompt,
            PersonaInjectionPosition::AtDepth => Self::AtDepth,
            PersonaInjectionPosition::TopOfPrompt => Self::TopOfPrompt,
            PersonaInjectionPosition::BottomOfPrompt => Self::BottomOfPrompt,
        }
    }
}

impl From<PersonaInjectionPositionDto> for PersonaInjectionPosition {
    fn from(value: PersonaInjectionPositionDto) -> Self {
        match value {
            PersonaInjectionPositionDto::InPrompt => Self::InPrompt,
            PersonaInjectionPositionDto::AtDepth => Self::AtDepth,
            PersonaInjectionPositionDto::TopOfPrompt => Self::TopOfPrompt,
            PersonaInjectionPositionDto::BottomOfPrompt => Self::BottomOfPrompt,
        }
    }
}

/// World Info secondary key logic mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectiveLogicDto {
    AndAny,
    AndAll,
    NotAny,
    NotAll,
}

impl From<SelectiveLogic> for SelectiveLogicDto {
    fn from(value: SelectiveLogic) -> Self {
        match value {
            SelectiveLogic::AndAny => Self::AndAny,
            SelectiveLogic::AndAll => Self::AndAll,
            SelectiveLogic::NotAny => Self::NotAny,
            SelectiveLogic::NotAll => Self::NotAll,
        }
    }
}

impl From<SelectiveLogicDto> for SelectiveLogic {
    fn from(value: SelectiveLogicDto) -> Self {
        match value {
            SelectiveLogicDto::AndAny => Self::AndAny,
            SelectiveLogicDto::AndAll => Self::AndAll,
            SelectiveLogicDto::NotAny => Self::NotAny,
            SelectiveLogicDto::NotAll => Self::NotAll,
        }
    }
}

/// World Info insertion anchor mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldInfoPositionDto {
    BeforeChar,
    AfterChar,
    BeforeAn,
    AfterAn,
    AtDepth,
}

impl From<WorldInfoPosition> for WorldInfoPositionDto {
    fn from(value: WorldInfoPosition) -> Self {
        match value {
            WorldInfoPosition::BeforeChar => Self::BeforeChar,
            WorldInfoPosition::AfterChar => Self::AfterChar,
            WorldInfoPosition::BeforeAn => Self::BeforeAn,
            WorldInfoPosition::AfterAn => Self::AfterAn,
            WorldInfoPosition::AtDepth => Self::AtDepth,
        }
    }
}

impl From<WorldInfoPositionDto> for WorldInfoPosition {
    fn from(value: WorldInfoPositionDto) -> Self {
        match value {
            WorldInfoPositionDto::BeforeChar => Self::BeforeChar,
            WorldInfoPositionDto::AfterChar => Self::AfterChar,
            WorldInfoPositionDto::BeforeAn => Self::BeforeAn,
            WorldInfoPositionDto::AfterAn => Self::AfterAn,
            WorldInfoPositionDto::AtDepth => Self::AtDepth,
        }
    }
}

/// Preset prompt-order block kind mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptBlockKindDto {
    System,
    Marker,
    Custom,
}

impl From<PromptBlockKind> for PromptBlockKindDto {
    fn from(value: PromptBlockKind) -> Self {
        match value {
            PromptBlockKind::System => Self::System,
            PromptBlockKind::Marker => Self::Marker,
            PromptBlockKind::Custom => Self::Custom,
        }
    }
}

impl From<PromptBlockKindDto> for PromptBlockKind {
    fn from(value: PromptBlockKindDto) -> Self {
        match value {
            PromptBlockKindDto::System => Self::System,
            PromptBlockKindDto::Marker => Self::Marker,
            PromptBlockKindDto::Custom => Self::Custom,
        }
    }
}

/// LLM wire protocol family mirrored across the FFI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LlmProviderKindDto {
    OpenAiCompatible,
    Gemini,
    Claude,
}

impl From<LlmProviderKind> for LlmProviderKindDto {
    fn from(value: LlmProviderKind) -> Self {
        match value {
            LlmProviderKind::OpenAiCompatible => Self::OpenAiCompatible,
            LlmProviderKind::Gemini => Self::Gemini,
            LlmProviderKind::Claude => Self::Claude,
        }
    }
}

impl From<LlmProviderKindDto> for LlmProviderKind {
    fn from(value: LlmProviderKindDto) -> Self {
        match value {
            LlmProviderKindDto::OpenAiCompatible => Self::OpenAiCompatible,
            LlmProviderKindDto::Gemini => Self::Gemini,
            LlmProviderKindDto::Claude => Self::Claude,
        }
    }
}

// ============================================================================
// Entity DTOs (Characters, Personas, World Info, Presets, Index Rebuild)
// ============================================================================

/// Lightweight character card summary for Gallery lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSummaryDto {
    pub id: String,
    pub name: String,
    pub avatar_blob: Option<String>,
    pub tags: Vec<String>,
    pub updated_hlc: String,
}

/// Binary asset descriptor attached to a character card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterAssetDto {
    pub asset_type: String,
    pub name: String,
    pub blob_path: String,
    pub ext: String,
}

impl From<CharacterAsset> for CharacterAssetDto {
    fn from(value: CharacterAsset) -> Self {
        Self {
            asset_type: value.asset_type,
            name: value.name,
            blob_path: value.blob_path,
            ext: value.ext,
        }
    }
}

impl From<CharacterAssetDto> for CharacterAsset {
    fn from(value: CharacterAssetDto) -> Self {
        Self {
            asset_type: value.asset_type,
            name: value.name,
            blob_path: value.blob_path,
            ext: value.ext,
        }
    }
}

/// Full character detail DTO loaded directly from `vault/characters/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterDetailDto {
    pub id: String,
    pub rev: u64,
    pub updated_at: String,
    pub name: String,
    pub nickname: Option<String>,
    pub avatar_blob: Option<String>,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub first_mes: String,
    pub mes_example: String,
    pub system_prompt: String,
    pub post_history_instructions: String,
    pub alternate_greetings: Vec<String>,
    pub group_only_greetings: Vec<String>,
    pub creator: String,
    pub character_version: String,
    pub creator_notes: String,
    pub tags: Vec<String>,
    pub source_spec: String,
    pub bound_world_info_ids: Vec<String>,
    pub assets: Vec<CharacterAssetDto>,
    pub regex_scripts: Vec<RegexScriptDto>,
    /// Compact JSON object string preserving unrecognized community `extensions`.
    pub extensions_json: String,
}

/// Result returned after importing a PNG / JSON / `.charx` character card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCharacterResultDto {
    pub character: CharacterDetailDto,
    pub embedded_world_info_id: Option<String>,
    pub warnings: Vec<String>,
}

/// Result returned after exporting a character card to PNG bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPngResultDto {
    pub png_bytes: Vec<u8>,
    pub warnings: Vec<String>,
    pub wrote_v2_backfill: bool,
}

/// User Persona DTO persisted at `vault/personas/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonaDto {
    pub id: String,
    pub name: String,
    pub avatar_blob: Option<String>,
    pub description: String,
    pub injection_position: PersonaInjectionPositionDto,
    pub injection_depth: u32,
    pub is_default: bool,
    pub updated_at: String,
}

/// Lightweight World Info summary for list views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfoSummaryDto {
    pub id: String,
    pub name: String,
    pub entry_count: u32,
    pub updated_hlc: String,
}

/// Single World Info entry DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfoEntryDto {
    pub uid: String,
    pub comment: String,
    pub enabled: bool,
    pub constant: bool,
    pub keys: Vec<String>,
    pub secondary_keys: Vec<String>,
    pub selective_logic: SelectiveLogicDto,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub match_whole_words: bool,
    pub content: String,
    pub position: WorldInfoPositionDto,
    pub depth: u32,
    pub role: MessageRoleDto,
    pub order: i32,
    pub priority: i32,
    pub probability: u8,
    pub exclude_recursion: bool,
    pub prevent_recursion: bool,
    pub sticky: u32,
    pub cooldown: u32,
    pub delay: u32,
    pub extensions_json: String,
}

/// Full World Info (Lorebook) DTO persisted at `vault/world_info/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfoDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub scan_depth: u32,
    pub token_budget: u32,
    pub recursive_scanning: bool,
    pub max_recursion_steps: u32,
    pub entries: Vec<WorldInfoEntryDto>,
    pub extensions_json: String,
    pub updated_at: String,
}

/// Single prompt-order block inside a [`PresetDto`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptOrderItemDto {
    pub id: String,
    pub kind: PromptBlockKindDto,
    pub enabled: bool,
    pub role: Option<MessageRoleDto>,
    pub content: Option<String>,
}

impl From<PromptOrderItem> for PromptOrderItemDto {
    fn from(value: PromptOrderItem) -> Self {
        Self {
            id: value.id,
            kind: value.kind.into(),
            enabled: value.enabled,
            role: value.role.map(Into::into),
            content: value.content,
        }
    }
}

impl From<PromptOrderItemDto> for PromptOrderItem {
    fn from(value: PromptOrderItemDto) -> Self {
        Self {
            id: value.id,
            kind: value.kind.into(),
            enabled: value.enabled,
            role: value.role.map(Into::into),
            content: value.content,
        }
    }
}

/// Sampling hyperparameters DTO inside a [`PresetDto`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SamplingParamsDto {
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub top_k: Option<u32>,
    pub min_p: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub repetition_penalty: Option<f64>,
    pub stop_sequences: Vec<String>,
}

impl From<SamplingParams> for SamplingParamsDto {
    fn from(value: SamplingParams) -> Self {
        Self {
            temperature: value.temperature,
            top_p: value.top_p,
            top_k: value.top_k,
            min_p: value.min_p,
            frequency_penalty: value.frequency_penalty,
            presence_penalty: value.presence_penalty,
            repetition_penalty: value.repetition_penalty,
            stop_sequences: value.stop_sequences,
        }
    }
}

impl From<SamplingParamsDto> for SamplingParams {
    fn from(value: SamplingParamsDto) -> Self {
        Self {
            temperature: value.temperature,
            top_p: value.top_p,
            top_k: value.top_k,
            min_p: value.min_p,
            frequency_penalty: value.frequency_penalty,
            presence_penalty: value.presence_penalty,
            repetition_penalty: value.repetition_penalty,
            stop_sequences: value.stop_sequences,
        }
    }
}

/// Model & Prompt Preset DTO persisted at `vault/presets/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetDto {
    pub id: String,
    pub name: String,
    pub provider_profile_ref: String,
    pub model_id: String,
    pub max_context_tokens: u32,
    pub max_response_tokens: u32,
    pub sampling: SamplingParamsDto,
    pub prompt_order: Vec<PromptOrderItemDto>,
    pub reasoning: Option<ReasoningParamsDto>,
    pub context: Option<ContextParamsDto>,
    pub regex_scripts: Vec<RegexScriptDto>,
    pub extensions_json: String,
    pub updated_at: String,
}

/// Summary statistics returned by `rebuild_local_index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuildStatsDto {
    pub characters: u32,
    pub personas: u32,
    pub world_infos: u32,
    pub presets: u32,
    pub chats: u32,
    pub group_chats: u32,
    pub messages_indexed: u32,
    pub conflicts: u32,
    pub rebuilt_at: String,
}

// ============================================================================
// Chat & Streaming DTOs
// ============================================================================

/// Per-chat Author's Note configuration DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorNoteDto {
    pub content: String,
    pub depth: u32,
    pub role: MessageRoleDto,
    pub enabled: bool,
}

impl From<AuthorNote> for AuthorNoteDto {
    fn from(value: AuthorNote) -> Self {
        Self {
            content: value.content,
            depth: value.depth,
            role: value.role.into(),
            enabled: value.enabled,
        }
    }
}

impl From<AuthorNoteDto> for AuthorNote {
    fn from(value: AuthorNoteDto) -> Self {
        Self {
            content: value.content,
            depth: value.depth,
            role: value.role.into(),
            enabled: value.enabled,
        }
    }
}

/// Per-chat rolling story summary (short-term memory) configuration DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStorySummaryDto {
    pub enabled: bool,
    pub content: String,
    pub covered_until_msg_id: Option<String>,
    pub inject_depth: u32,
    pub auto_every_n_turns: u32,
    pub aux_provider_profile_id: Option<String>,
    pub aux_model_id: Option<String>,
}

impl Default for ChatStorySummaryDto {
    fn default() -> Self {
        Self::from(crate::domain::ChatSummary::default())
    }
}

impl From<crate::domain::ChatSummary> for ChatStorySummaryDto {
    fn from(value: crate::domain::ChatSummary) -> Self {
        Self {
            enabled: value.enabled,
            content: value.content,
            covered_until_msg_id: value.covered_until_msg_id,
            inject_depth: value.inject_depth,
            auto_every_n_turns: value.auto_every_n_turns,
            aux_provider_profile_id: value.aux_provider_profile_id,
            aux_model_id: value.aux_model_id,
        }
    }
}

impl From<ChatStorySummaryDto> for crate::domain::ChatSummary {
    fn from(value: ChatStorySummaryDto) -> Self {
        Self {
            enabled: value.enabled,
            content: value.content,
            covered_until_msg_id: value.covered_until_msg_id,
            inject_depth: value.inject_depth,
            auto_every_n_turns: value.auto_every_n_turns,
            aux_provider_profile_id: value.aux_provider_profile_id,
            aux_model_id: value.aux_model_id,
        }
    }
}

/// Request payload for `stream_summarize_chat` (incremental or full rolling story summary).
#[derive(Clone, PartialEq, Eq)]
pub struct SummarizeChatRequestDto {
    pub chat_id: String,
    pub is_group: bool,
    /// When `true` and `covered_until_msg_id` lies on the active branch, only summarizes newer turns
    /// into the existing summary; when `false`, regenerates from all visible turns on the branch.
    pub incremental: bool,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
}

impl fmt::Debug for SummarizeChatRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SummarizeChatRequestDto")
            .field("chat_id", &self.chat_id)
            .field("is_group", &self.is_group)
            .field("incremental", &self.incremental)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .finish()
    }
}

/// Lightweight chat summary for the chat list screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSummaryDto {
    pub id: String,
    pub title: String,
    pub character_id: String,
    pub message_count: u64,
    pub last_message_preview: String,
    pub updated_hlc: String,
}

/// Single-character chat metadata DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMetaDto {
    pub id: String,
    pub title: String,
    pub character_id: String,
    pub persona_id: Option<String>,
    pub preset_id: Option<String>,
    pub extra_world_info_ids: Vec<String>,
    pub active_leaf_msg_id: Option<String>,
    pub author_note: AuthorNoteDto,
    pub summary: ChatStorySummaryDto,
    pub message_count: u64,
    pub last_message_preview: String,
    pub updated_at: String,
}

/// Single swipe candidate belonging to a [`ChatMessageDto`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSwipeDto {
    pub swipe_id: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub model: Option<String>,
    pub token_count: Option<u32>,
    pub created_at: String,
    pub conflict_origin: Option<String>,
}

/// Single message node in a chat tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub rev: u64,
    pub created_at: String,
    pub updated_at: String,
    pub role: MessageRoleDto,
    pub speaker_id: Option<String>,
    pub speaker_name: String,
    pub active_swipe: u32,
    pub swipes: Vec<MessageSwipeDto>,
    pub is_hidden: bool,
}

/// Complete chat metadata, non-deleted message nodes, and resolved linear active branch path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTreeDto {
    pub meta: ChatMetaDto,
    pub messages: Vec<ChatMessageDto>,
    pub active_leaf_msg_id: Option<String>,
    pub active_path_ids: Vec<String>,
}

/// Request payload for `stream_send_message`.
///
/// `api_key` is injected transiently from platform secure storage and immediately wrapped
/// in `SecretApiKey` (`ZeroizeOnDrop`) inside Rust; it is redacted in `Debug`, never
/// serialized via Serde, and never written to `vault/`, `local/`, or logs.
#[derive(Clone, PartialEq, Eq)]
pub struct SendMessageRequestDto {
    pub chat_id: String,
    pub user_content: String,
    pub parent_msg_id: Option<String>,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

impl fmt::Debug for SendMessageRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SendMessageRequestDto")
            .field("chat_id", &self.chat_id)
            .field("user_content_len", &self.user_content.len())
            .field("parent_msg_id", &self.parent_msg_id)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .field("reasoning_override", &self.reasoning_override)
            .finish()
    }
}

/// Request payload for `stream_regenerate_swipe`.
#[derive(Clone, PartialEq, Eq)]
pub struct RegenerateRequestDto {
    pub chat_id: String,
    pub target_msg_id: Option<String>,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

impl fmt::Debug for RegenerateRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegenerateRequestDto")
            .field("chat_id", &self.chat_id)
            .field("target_msg_id", &self.target_msg_id)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .field("reasoning_override", &self.reasoning_override)
            .finish()
    }
}

/// Request payload for `stream_continue_message` (supports both single and group chats).
#[derive(Clone, PartialEq, Eq)]
pub struct ContinueMessageRequestDto {
    pub chat_id: String,
    pub is_group: bool,
    pub target_msg_id: Option<String>,
    /// Optional explicit swipe index to continue from (falls back to persisted view state).
    pub base_swipe_index: Option<u32>,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

impl fmt::Debug for ContinueMessageRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContinueMessageRequestDto")
            .field("chat_id", &self.chat_id)
            .field("is_group", &self.is_group)
            .field("target_msg_id", &self.target_msg_id)
            .field("base_swipe_index", &self.base_swipe_index)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .field("reasoning_override", &self.reasoning_override)
            .finish()
    }
}

/// Request payload for `stream_impersonate` (drafts the next user message without persisting).
#[derive(Clone, PartialEq, Eq)]
pub struct ImpersonateRequestDto {
    pub chat_id: String,
    pub is_group: bool,
    pub draft_hint: Option<String>,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

impl fmt::Debug for ImpersonateRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImpersonateRequestDto")
            .field("chat_id", &self.chat_id)
            .field("is_group", &self.is_group)
            .field("draft_hint_len", &self.draft_hint.as_ref().map(String::len))
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .field("reasoning_override", &self.reasoning_override)
            .finish()
    }
}

/// Discriminator for flat [`ChatStreamEventDto`] frames emitted over FRB `StreamSink`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatStreamEventKindDto {
    Started,
    ReasoningDelta,
    ContentDelta,
    Usage,
    Done,
    Error,
}

/// Incremental chat generation event streamed from Rust to Flutter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStreamEventDto {
    pub kind: ChatStreamEventKindDto,
    pub job_id: String,
    pub chat_id: String,
    pub user_msg_id: Option<String>,
    pub assistant_msg_id: Option<String>,
    pub swipe_index: Option<u32>,
    pub delta: Option<String>,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub cached_prompt_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub estimated_prompt_tokens: Option<u32>,
    pub activated_world_info_uids: Vec<String>,
    pub trimmed_history_count: Option<u32>,
    pub budget_alert_level: Option<String>,
    pub speaker_id: Option<String>,
    pub speaker_name: Option<String>,
    /// Gentle non-blocking memory recall warnings (e.g. remote timeout / offline cache fallback).
    pub memory_warnings: Option<Vec<String>>,
    pub error: Option<DuskError>,
}

impl ChatStreamEventDto {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn started(
        job_id: String,
        chat_id: String,
        user_msg_id: Option<String>,
        assistant_msg_id: String,
        swipe_index: u32,
        estimated_prompt_tokens: u32,
        activated_world_info_uids: Vec<String>,
        trimmed_history_count: u32,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::Started,
            job_id,
            chat_id,
            user_msg_id,
            assistant_msg_id: Some(assistant_msg_id),
            swipe_index: Some(swipe_index),
            delta: None,
            prompt_tokens: None,
            completion_tokens: None,
            cached_prompt_tokens: None,
            reasoning_tokens: None,
            estimated_prompt_tokens: Some(estimated_prompt_tokens),
            activated_world_info_uids,
            trimmed_history_count: Some(trimmed_history_count),
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: None,
        }
    }

    pub(crate) fn with_speaker(
        mut self,
        speaker_id: Option<String>,
        speaker_name: Option<String>,
    ) -> Self {
        self.speaker_id = speaker_id;
        self.speaker_name = speaker_name;
        self
    }

    pub(crate) fn with_memory_warnings(mut self, warnings: Vec<String>) -> Self {
        if !warnings.is_empty() {
            self.memory_warnings = Some(warnings);
        }
        self
    }

    pub(crate) fn reasoning_delta(
        job_id: String,
        chat_id: String,
        assistant_msg_id: String,
        swipe_index: u32,
        delta: String,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::ReasoningDelta,
            job_id,
            chat_id,
            user_msg_id: None,
            assistant_msg_id: Some(assistant_msg_id),
            swipe_index: Some(swipe_index),
            delta: Some(delta),
            prompt_tokens: None,
            completion_tokens: None,
            cached_prompt_tokens: None,
            reasoning_tokens: None,
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: None,
        }
    }

    pub(crate) fn content_delta(
        job_id: String,
        chat_id: String,
        assistant_msg_id: String,
        swipe_index: u32,
        delta: String,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::ContentDelta,
            job_id,
            chat_id,
            user_msg_id: None,
            assistant_msg_id: Some(assistant_msg_id),
            swipe_index: Some(swipe_index),
            delta: Some(delta),
            prompt_tokens: None,
            completion_tokens: None,
            cached_prompt_tokens: None,
            reasoning_tokens: None,
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn usage(
        job_id: String,
        chat_id: String,
        assistant_msg_id: String,
        swipe_index: u32,
        prompt_tokens: u32,
        completion_tokens: u32,
        cached_prompt_tokens: Option<u32>,
        reasoning_tokens: Option<u32>,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::Usage,
            job_id,
            chat_id,
            user_msg_id: None,
            assistant_msg_id: Some(assistant_msg_id),
            swipe_index: Some(swipe_index),
            delta: None,
            prompt_tokens: Some(prompt_tokens),
            completion_tokens: Some(completion_tokens),
            cached_prompt_tokens,
            reasoning_tokens,
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: None,
        }
    }

    pub(crate) fn done(
        job_id: String,
        chat_id: String,
        user_msg_id: Option<String>,
        assistant_msg_id: String,
        swipe_index: u32,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::Done,
            job_id,
            chat_id,
            user_msg_id,
            assistant_msg_id: Some(assistant_msg_id),
            swipe_index: Some(swipe_index),
            delta: None,
            prompt_tokens: None,
            completion_tokens: None,
            cached_prompt_tokens: None,
            reasoning_tokens: None,
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: None,
        }
    }

    pub(crate) fn error(
        job_id: String,
        chat_id: String,
        assistant_msg_id: Option<String>,
        error: DuskError,
    ) -> Self {
        Self {
            kind: ChatStreamEventKindDto::Error,
            job_id,
            chat_id,
            user_msg_id: None,
            assistant_msg_id,
            swipe_index: None,
            delta: None,
            prompt_tokens: None,
            completion_tokens: None,
            cached_prompt_tokens: None,
            reasoning_tokens: None,
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            budget_alert_level: None,
            speaker_id: None,
            speaker_name: None,
            memory_warnings: None,
            error: Some(error),
        }
    }
}

// ============================================================================
// Provider Discovery, Verification & Hitokoto DTOs (v0.1.1)
// ============================================================================

/// Transient probe request for listing upstream models or verifying an API key.
///
/// `api_key` is redacted in `Debug`, never serialized via Serde, and wiped via `SecretApiKey`.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderProbeRequestDto {
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: Option<String>,
}

impl fmt::Debug for ProviderProbeRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderProbeRequestDto")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .finish()
    }
}

/// Discovered upstream model metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModelDto {
    pub id: String,
    pub display_name: Option<String>,
    pub owned_by: Option<String>,
}

impl From<ProviderModelInfo> for ProviderModelDto {
    fn from(value: ProviderModelInfo) -> Self {
        Self {
            id: value.id,
            display_name: value.display_name,
            owned_by: value.owned_by,
        }
    }
}

/// Result returned by `list_provider_models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListModelsResultDto {
    pub models: Vec<ProviderModelDto>,
    pub latency_ms: u32,
}

/// Strategy used by `verify_provider_connection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderVerifyModeDto {
    ChatCompletion,
    ModelsEndpoint,
}

impl From<ProviderVerifyMode> for ProviderVerifyModeDto {
    fn from(value: ProviderVerifyMode) -> Self {
        match value {
            ProviderVerifyMode::ChatCompletion => Self::ChatCompletion,
            ProviderVerifyMode::ModelsEndpoint => Self::ModelsEndpoint,
        }
    }
}

/// Result returned by `verify_provider_connection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderVerifyResultDto {
    pub ok: bool,
    pub latency_ms: u32,
    pub check_mode: ProviderVerifyModeDto,
    pub detected_model_count: Option<u32>,
    pub message: String,
}

impl From<ProviderVerifyResult> for ProviderVerifyResultDto {
    fn from(value: ProviderVerifyResult) -> Self {
        Self {
            ok: value.ok,
            latency_ms: value.latency_ms,
            check_mode: value.check_mode.into(),
            detected_model_count: value.detected_model_count,
            message: value.message,
        }
    }
}

/// Public quote fetched from Hitokoto (一言) for the About screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HitokotoQuoteDto {
    pub text: String,
    pub from: Option<String>,
    pub from_who: Option<String>,
}

impl From<HitokotoQuote> for HitokotoQuoteDto {
    fn from(value: HitokotoQuote) -> Self {
        Self {
            text: value.text,
            from: value.from,
            from_who: value.from_who,
        }
    }
}

// ============================================================================
// Sanitized Audit Log DTOs (v0.1.1, persisted under `local/logs/`)
// ============================================================================

/// Audit log switch and automatic pruning configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogPolicyDto {
    pub enabled: bool,
    pub retention_days: Option<u32>,
    pub max_entries: Option<u32>,
}

impl From<AuditLogPolicy> for AuditLogPolicyDto {
    fn from(value: AuditLogPolicy) -> Self {
        Self {
            enabled: value.enabled,
            retention_days: value.retention_days,
            max_entries: value.max_entries,
        }
    }
}

impl From<AuditLogPolicyDto> for AuditLogPolicy {
    fn from(value: AuditLogPolicyDto) -> Self {
        Self {
            schema_version: 1,
            enabled: value.enabled,
            retention_days: value.retention_days,
            max_entries: value.max_entries,
        }
    }
}

/// Single sanitized audit log entry displayed in the log viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogEntryDto {
    pub id: String,
    pub timestamp: String,
    pub timestamp_ms: i64,
    pub category: String,
    pub action: String,
    pub target_id: Option<String>,
    pub summary: String,
    pub changed_fields: Vec<String>,
    pub outcome: String,
    pub error_code: Option<String>,
}

impl From<AuditLogEntry> for AuditLogEntryDto {
    fn from(value: AuditLogEntry) -> Self {
        Self {
            id: value.id,
            timestamp: value.timestamp,
            timestamp_ms: value.timestamp_ms,
            category: value.category,
            action: value.action,
            target_id: value.target_id,
            summary: value.summary,
            changed_fields: value.changed_fields,
            outcome: value.outcome,
            error_code: value.error_code,
        }
    }
}

/// Paginated audit log list returned to Flutter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogPageDto {
    pub entries: Vec<AuditLogEntryDto>,
    pub total_count: u32,
}

impl From<AuditLogPage> for AuditLogPageDto {
    fn from(value: AuditLogPage) -> Self {
        Self {
            entries: value.entries.into_iter().map(Into::into).collect(),
            total_count: value.total_count,
        }
    }
}

/// Result returned after pruning expired or excess audit logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogPruneResultDto {
    pub removed_count: u32,
    pub remaining_count: u32,
}

impl From<AuditLogPruneResult> for AuditLogPruneResultDto {
    fn from(value: AuditLogPruneResult) -> Self {
        Self {
            removed_count: value.removed_count,
            remaining_count: value.remaining_count,
        }
    }
}

/// Client-side sanitized change log input passed from Flutter UI settings changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientAuditLogInputDto {
    pub category: String,
    pub action: String,
    pub target_id: Option<String>,
    pub summary: String,
    pub changed_fields: Vec<String>,
    pub outcome: String,
    pub error_code: Option<String>,
}

// ============================================================================
// v0.2.0 Reasoning, Context, Model Catalog & Usage DTOs
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReasoningModeDto {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

impl From<crate::domain::ReasoningMode> for ReasoningModeDto {
    fn from(v: crate::domain::ReasoningMode) -> Self {
        match v {
            crate::domain::ReasoningMode::Auto => Self::Auto,
            crate::domain::ReasoningMode::Enabled => Self::Enabled,
            crate::domain::ReasoningMode::Disabled => Self::Disabled,
        }
    }
}

impl From<ReasoningModeDto> for crate::domain::ReasoningMode {
    fn from(v: ReasoningModeDto) -> Self {
        match v {
            ReasoningModeDto::Auto => Self::Auto,
            ReasoningModeDto::Enabled => Self::Enabled,
            ReasoningModeDto::Disabled => Self::Disabled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReasoningEffortDto {
    Minimal,
    Low,
    #[default]
    Medium,
    High,
    Max,
}

impl From<crate::domain::ReasoningEffort> for ReasoningEffortDto {
    fn from(v: crate::domain::ReasoningEffort) -> Self {
        match v {
            crate::domain::ReasoningEffort::Minimal => Self::Minimal,
            crate::domain::ReasoningEffort::Low => Self::Low,
            crate::domain::ReasoningEffort::Medium => Self::Medium,
            crate::domain::ReasoningEffort::High => Self::High,
            crate::domain::ReasoningEffort::Max => Self::Max,
        }
    }
}

impl From<ReasoningEffortDto> for crate::domain::ReasoningEffort {
    fn from(v: ReasoningEffortDto) -> Self {
        match v {
            ReasoningEffortDto::Minimal => Self::Minimal,
            ReasoningEffortDto::Low => Self::Low,
            ReasoningEffortDto::Medium => Self::Medium,
            ReasoningEffortDto::High => Self::High,
            ReasoningEffortDto::Max => Self::Max,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReasoningDialectDto {
    #[default]
    Auto,
    OpenAiEffort,
    OpenRouter,
    QwenEnableThinking,
    GlmThinking,
    DeepSeek,
    None,
}

impl From<crate::domain::ReasoningDialect> for ReasoningDialectDto {
    fn from(v: crate::domain::ReasoningDialect) -> Self {
        match v {
            crate::domain::ReasoningDialect::Auto => Self::Auto,
            crate::domain::ReasoningDialect::OpenAiEffort => Self::OpenAiEffort,
            crate::domain::ReasoningDialect::OpenRouter => Self::OpenRouter,
            crate::domain::ReasoningDialect::QwenEnableThinking => Self::QwenEnableThinking,
            crate::domain::ReasoningDialect::GlmThinking => Self::GlmThinking,
            crate::domain::ReasoningDialect::DeepSeek => Self::DeepSeek,
            crate::domain::ReasoningDialect::None => Self::None,
        }
    }
}

impl From<ReasoningDialectDto> for crate::domain::ReasoningDialect {
    fn from(v: ReasoningDialectDto) -> Self {
        match v {
            ReasoningDialectDto::Auto => Self::Auto,
            ReasoningDialectDto::OpenAiEffort => Self::OpenAiEffort,
            ReasoningDialectDto::OpenRouter => Self::OpenRouter,
            ReasoningDialectDto::QwenEnableThinking => Self::QwenEnableThinking,
            ReasoningDialectDto::GlmThinking => Self::GlmThinking,
            ReasoningDialectDto::DeepSeek => Self::DeepSeek,
            ReasoningDialectDto::None => Self::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningParamsDto {
    pub mode: ReasoningModeDto,
    pub effort: Option<ReasoningEffortDto>,
    pub budget_tokens: Option<u32>,
    pub dialect: ReasoningDialectDto,
    pub show_reasoning: bool,
}

impl From<crate::domain::ReasoningParams> for ReasoningParamsDto {
    fn from(v: crate::domain::ReasoningParams) -> Self {
        Self {
            mode: v.mode.into(),
            effort: v.effort.map(Into::into),
            budget_tokens: v.budget_tokens,
            dialect: v.dialect.into(),
            show_reasoning: v.show_reasoning,
        }
    }
}

impl From<ReasoningParamsDto> for crate::domain::ReasoningParams {
    fn from(v: ReasoningParamsDto) -> Self {
        Self {
            mode: v.mode.into(),
            effort: v.effort.map(Into::into),
            budget_tokens: v.budget_tokens,
            dialect: v.dialect.into(),
            show_reasoning: v.show_reasoning,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextParamsDto {
    pub max_history_messages: Option<u32>,
    pub include_reasoning_in_history: bool,
    pub auto_context_from_catalog: bool,
}

impl From<crate::domain::ContextParams> for ContextParamsDto {
    fn from(v: crate::domain::ContextParams) -> Self {
        Self {
            max_history_messages: v.max_history_messages,
            include_reasoning_in_history: v.include_reasoning_in_history,
            auto_context_from_catalog: v.auto_context_from_catalog,
        }
    }
}

impl From<ContextParamsDto> for crate::domain::ContextParams {
    fn from(v: ContextParamsDto) -> Self {
        Self {
            max_history_messages: v.max_history_messages,
            include_reasoning_in_history: v.include_reasoning_in_history,
            auto_context_from_catalog: v.auto_context_from_catalog,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReasoningOverrideDto {
    pub mode: Option<ReasoningModeDto>,
    pub effort: Option<ReasoningEffortDto>,
    pub budget_tokens: Option<u32>,
}

impl From<ReasoningOverrideDto> for crate::llm::ReasoningOverride {
    fn from(v: ReasoningOverrideDto) -> Self {
        Self {
            mode: v.mode.map(Into::into),
            effort: v.effort.map(Into::into),
            budget_tokens: v.budget_tokens,
        }
    }
}

impl From<crate::storage::ChatGenerationOverride> for ReasoningOverrideDto {
    fn from(v: crate::storage::ChatGenerationOverride) -> Self {
        Self {
            mode: v.reasoning_mode.map(Into::into),
            effort: v.reasoning_effort.map(Into::into),
            budget_tokens: None,
        }
    }
}

impl From<ReasoningOverrideDto> for crate::storage::ChatGenerationOverride {
    fn from(v: ReasoningOverrideDto) -> Self {
        Self {
            reasoning_mode: v.mode.map(Into::into),
            reasoning_effort: v.effort.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelReasoningSpecDto {
    pub supported: bool,
    pub dialect: ReasoningDialectDto,
    pub toggleable: bool,
}

impl From<crate::engine::model_catalog::ModelReasoningSpec> for ModelReasoningSpecDto {
    fn from(v: crate::engine::model_catalog::ModelReasoningSpec) -> Self {
        Self {
            supported: v.supported,
            dialect: v.dialect.into(),
            toggleable: v.toggleable,
        }
    }
}

impl From<ModelReasoningSpecDto> for crate::engine::model_catalog::ModelReasoningSpec {
    fn from(v: ModelReasoningSpecDto) -> Self {
        Self {
            supported: v.supported,
            dialect: v.dialect.into(),
            toggleable: v.toggleable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPricingSpecDto {
    pub currency: String,
    pub input_per_mtok: f64,
    pub cached_input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub effective_date: String,
    pub source_url: String,
}

impl From<crate::engine::model_catalog::ModelPricingSpec> for ModelPricingSpecDto {
    fn from(v: crate::engine::model_catalog::ModelPricingSpec) -> Self {
        Self {
            currency: v.currency,
            input_per_mtok: v.input_per_mtok,
            cached_input_per_mtok: v.cached_input_per_mtok,
            output_per_mtok: v.output_per_mtok,
            effective_date: v.effective_date,
            source_url: v.source_url,
        }
    }
}

impl From<ModelPricingSpecDto> for crate::engine::model_catalog::ModelPricingSpec {
    fn from(v: ModelPricingSpecDto) -> Self {
        Self {
            currency: v.currency,
            input_per_mtok: v.input_per_mtok,
            cached_input_per_mtok: v.cached_input_per_mtok,
            output_per_mtok: v.output_per_mtok,
            effective_date: v.effective_date,
            source_url: v.source_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCatalogEntryDto {
    pub id: String,
    pub vendor: String,
    pub display_name: String,
    pub model_regex: String,
    pub host_hint: Option<String>,
    pub priority: i32,
    pub context_window: u32,
    pub max_output: u32,
    pub reasoning: ModelReasoningSpecDto,
    pub pricing: Option<ModelPricingSpecDto>,
    pub enabled: bool,
    pub is_builtin: bool,
}

impl From<crate::engine::model_catalog::ModelCatalogEntry> for ModelCatalogEntryDto {
    fn from(v: crate::engine::model_catalog::ModelCatalogEntry) -> Self {
        Self {
            id: v.id,
            vendor: v.vendor,
            display_name: v.display_name,
            model_regex: v.model_regex,
            host_hint: v.host_hint,
            priority: v.priority,
            context_window: v.context_window,
            max_output: v.max_output,
            reasoning: v.reasoning.into(),
            pricing: v.pricing.map(Into::into),
            enabled: v.enabled,
            is_builtin: v.is_builtin,
        }
    }
}

impl From<ModelCatalogEntryDto> for crate::engine::model_catalog::ModelCatalogEntry {
    fn from(v: ModelCatalogEntryDto) -> Self {
        Self {
            id: v.id,
            vendor: v.vendor,
            display_name: v.display_name,
            model_regex: v.model_regex,
            host_hint: v.host_hint,
            priority: v.priority,
            context_window: v.context_window,
            max_output: v.max_output,
            reasoning: v.reasoning.into(),
            pricing: v.pricing.map(Into::into),
            enabled: v.enabled,
            is_builtin: v.is_builtin,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsageGroupByDto {
    Day,
    Model,
    Provider,
    Character,
    Chat,
}

impl From<UsageGroupByDto> for crate::storage::usage_ledger::UsageGroupBy {
    fn from(v: UsageGroupByDto) -> Self {
        match v {
            UsageGroupByDto::Day => Self::Day,
            UsageGroupByDto::Model => Self::Model,
            UsageGroupByDto::Provider => Self::Provider,
            UsageGroupByDto::Character => Self::Character,
            UsageGroupByDto::Chat => Self::Chat,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrencyCostDto {
    pub currency: String,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageTotalsDto {
    pub request_count: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_prompt_tokens: u64,
    pub reasoning_tokens: u64,
    pub estimated_count: u64,
    pub costs: Vec<CurrencyCostDto>,
}

impl From<crate::storage::usage_ledger::UsageTotals> for UsageTotalsDto {
    fn from(v: crate::storage::usage_ledger::UsageTotals) -> Self {
        Self {
            request_count: v.request_count,
            prompt_tokens: v.prompt_tokens,
            completion_tokens: v.completion_tokens,
            cached_prompt_tokens: v.cached_prompt_tokens,
            reasoning_tokens: v.reasoning_tokens,
            estimated_count: v.estimated_count,
            costs: v
                .cost_by_currency
                .into_iter()
                .map(|(currency, amount)| CurrencyCostDto { currency, amount })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBucketDto {
    pub key: String,
    pub label: String,
    pub totals: UsageTotalsDto,
}

impl From<crate::storage::usage_ledger::UsageBucket> for UsageBucketDto {
    fn from(v: crate::storage::usage_ledger::UsageBucket) -> Self {
        Self {
            key: v.key,
            label: v.label,
            totals: v.totals.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBudgetConfigDto {
    pub enabled: bool,
    pub currency: String,
    pub monthly_limit: f64,
}

impl From<crate::storage::usage_ledger::UsageBudgetConfig> for UsageBudgetConfigDto {
    fn from(v: crate::storage::usage_ledger::UsageBudgetConfig) -> Self {
        Self {
            enabled: v.enabled,
            currency: v.currency,
            monthly_limit: v.monthly_limit,
        }
    }
}

impl From<UsageBudgetConfigDto> for crate::storage::usage_ledger::UsageBudgetConfig {
    fn from(v: UsageBudgetConfigDto) -> Self {
        Self {
            enabled: v.enabled,
            currency: v.currency,
            monthly_limit: v.monthly_limit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageBudgetStatusDto {
    pub enabled: bool,
    pub currency: String,
    pub monthly_limit: f64,
    pub spent: f64,
    pub ratio: f64,
    pub alert_level: String,
}

impl From<crate::storage::usage_ledger::UsageBudgetStatus> for UsageBudgetStatusDto {
    fn from(v: crate::storage::usage_ledger::UsageBudgetStatus) -> Self {
        Self {
            enabled: v.enabled,
            currency: v.currency,
            monthly_limit: v.monthly_limit,
            spent: v.spent,
            ratio: v.ratio,
            alert_level: v.alert_level,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSummaryReportDto {
    pub totals: UsageTotalsDto,
    pub buckets: Vec<UsageBucketDto>,
    pub budget: UsageBudgetStatusDto,
}

impl From<crate::storage::usage_ledger::UsageSummaryReport> for UsageSummaryReportDto {
    fn from(v: crate::storage::usage_ledger::UsageSummaryReport) -> Self {
        Self {
            totals: v.totals.into(),
            buckets: v.buckets.into_iter().map(Into::into).collect(),
            budget: v.budget.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageEntryDto {
    pub id: String,
    pub ts: String,
    pub chat_id: String,
    pub character_id: String,
    pub kind: String,
    pub provider: String,
    pub base_host: String,
    pub model_id: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub cached_prompt_tokens: u32,
    pub reasoning_tokens: u32,
    pub estimated: bool,
    pub outcome: String,
    pub latency_ms: u64,
}

impl From<crate::storage::usage_ledger::UsageEntry> for UsageEntryDto {
    fn from(v: crate::storage::usage_ledger::UsageEntry) -> Self {
        Self {
            id: v.id,
            ts: v.ts,
            chat_id: v.chat_id,
            character_id: v.character_id,
            kind: v.kind,
            provider: v.provider,
            base_host: v.base_host,
            model_id: v.model_id,
            prompt_tokens: v.prompt_tokens,
            completion_tokens: v.completion_tokens,
            cached_prompt_tokens: v.cached_prompt_tokens,
            reasoning_tokens: v.reasoning_tokens,
            estimated: v.estimated,
            outcome: v.outcome,
            latency_ms: v.latency_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatUsageReportDto {
    pub chat_id: String,
    pub totals: UsageTotalsDto,
    pub recent_entries: Vec<UsageEntryDto>,
}

impl From<crate::storage::usage_ledger::ChatUsageReport> for ChatUsageReportDto {
    fn from(v: crate::storage::usage_ledger::ChatUsageReport) -> Self {
        Self {
            chat_id: v.chat_id,
            totals: v.totals.into(),
            recent_entries: v.recent_entries.into_iter().map(Into::into).collect(),
        }
    }
}

// ============================================================================
// v0.2.0 Backup, Storage & Update DTOs
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupScopeDto {
    pub characters: bool,
    pub personas: bool,
    pub world_info: bool,
    pub presets: bool,
    pub chats: bool,
    pub blobs: bool,
    pub usage: bool,
    pub settings: bool,
    pub provider_profiles: bool,
}

impl From<crate::storage::backup::BackupScope> for BackupScopeDto {
    fn from(v: crate::storage::backup::BackupScope) -> Self {
        Self {
            characters: v.characters,
            personas: v.personas,
            world_info: v.world_info,
            presets: v.presets,
            chats: v.chats,
            blobs: v.blobs,
            usage: v.usage,
            settings: v.settings,
            provider_profiles: v.provider_profiles,
        }
    }
}

impl From<BackupScopeDto> for crate::storage::backup::BackupScope {
    fn from(v: BackupScopeDto) -> Self {
        Self {
            characters: v.characters,
            personas: v.personas,
            world_info: v.world_info,
            presets: v.presets,
            chats: v.chats,
            blobs: v.blobs,
            usage: v.usage,
            settings: v.settings,
            provider_profiles: v.provider_profiles,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCountsDto {
    pub characters: u32,
    pub personas: u32,
    pub world_info: u32,
    pub presets: u32,
    pub chats: u32,
    pub blobs: u32,
    pub usage_files: u32,
}

impl From<crate::storage::backup::BackupCounts> for BackupCountsDto {
    fn from(v: crate::storage::backup::BackupCounts) -> Self {
        Self {
            characters: v.characters,
            personas: v.personas,
            world_info: v.world_info,
            presets: v.presets,
            chats: v.chats,
            blobs: v.blobs,
            usage_files: v.usage_files,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifestDto {
    pub format: String,
    pub format_version: u32,
    pub app_version: String,
    pub build: String,
    pub created_at: String,
    pub scope: BackupScopeDto,
    pub counts: BackupCountsDto,
    pub entry_count: u32,
}

impl From<crate::storage::backup::BackupManifest> for BackupManifestDto {
    fn from(v: crate::storage::backup::BackupManifest) -> Self {
        Self {
            format: v.format,
            format_version: v.format_version,
            app_version: v.app_version,
            build: v.build,
            created_at: v.created_at,
            scope: v.scope.into(),
            counts: v.counts.into(),
            entry_count: v.entries.len() as u32,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupOptionsDto {
    pub scope: BackupScopeDto,
    pub character_ids: Option<Vec<String>>,
    pub app_settings_json: Option<String>,
    pub provider_profiles_json: Option<String>,
    pub dest_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCreateResultDto {
    pub path: String,
    pub size_bytes: u64,
    pub counts: BackupCountsDto,
    pub created_at: String,
}

impl From<crate::storage::backup::BackupCreateResult> for BackupCreateResultDto {
    fn from(v: crate::storage::backup::BackupCreateResult) -> Self {
        Self {
            path: v.path,
            size_bytes: v.size_bytes,
            counts: v.counts.into(),
            created_at: v.created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupProgressDto {
    pub stage: String,
    pub processed: u32,
    pub total: u32,
    pub done: bool,
    pub result_path: Option<String>,
    pub error: Option<DuskError>,
}

impl From<crate::storage::backup::BackupProgress> for BackupProgressDto {
    fn from(v: crate::storage::backup::BackupProgress) -> Self {
        Self {
            stage: v.stage,
            processed: v.processed,
            total: v.total,
            done: v.done,
            result_path: v.result_path,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreModeDto {
    Merge,
    Replace,
}

impl From<RestoreModeDto> for crate::storage::backup::RestoreMode {
    fn from(v: RestoreModeDto) -> Self {
        match v {
            RestoreModeDto::Merge => Self::Merge,
            RestoreModeDto::Replace => Self::Replace,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReportDto {
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    pub conflicts: u32,
    pub pre_restore_snapshot_path: Option<String>,
    pub app_settings_json: Option<String>,
    pub provider_profiles_json: Option<String>,
}

impl From<crate::storage::backup::RestoreReport> for RestoreReportDto {
    fn from(v: crate::storage::backup::RestoreReport) -> Self {
        Self {
            added: v.added,
            updated: v.updated,
            skipped: v.skipped,
            conflicts: v.conflicts,
            pre_restore_snapshot_path: v.pre_restore_snapshot_path,
            app_settings_json: v.app_settings_json,
            provider_profiles_json: v.provider_profiles_json,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoBackupPolicyDto {
    pub enabled: bool,
    pub interval: String,
    pub keep: u32,
    pub last_run_at: Option<String>,
}

impl From<crate::storage::backup::AutoBackupPolicy> for AutoBackupPolicyDto {
    fn from(v: crate::storage::backup::AutoBackupPolicy) -> Self {
        Self {
            enabled: v.enabled,
            interval: v.interval,
            keep: v.keep,
            last_run_at: v.last_run_at,
        }
    }
}

impl From<AutoBackupPolicyDto> for crate::storage::backup::AutoBackupPolicy {
    fn from(v: AutoBackupPolicyDto) -> Self {
        Self {
            enabled: v.enabled,
            interval: v.interval,
            keep: v.keep,
            last_run_at: v.last_run_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBackupItemDto {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub is_auto: bool,
}

impl From<crate::storage::backup::LocalBackupItem> for LocalBackupItemDto {
    fn from(v: crate::storage::backup::LocalBackupItem) -> Self {
        Self {
            path: v.path,
            name: v.name,
            size_bytes: v.size_bytes,
            created_at: v.created_at,
            is_auto: v.is_auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatExportFormatDto {
    Markdown,
    Jsonl,
}

impl From<ChatExportFormatDto> for crate::storage::backup::ChatExportFormat {
    fn from(v: ChatExportFormatDto) -> Self {
        match v {
            ChatExportFormatDto::Markdown => Self::Markdown,
            ChatExportFormatDto::Jsonl => Self::Jsonl,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCategoryItemDto {
    pub key: String,
    pub label: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub clearable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LargestChatItemDto {
    pub chat_id: String,
    pub title: String,
    pub character_id: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageReportDto {
    pub total_bytes: u64,
    pub categories: Vec<StorageCategoryItemDto>,
    pub largest_chats: Vec<LargestChatItemDto>,
    pub orphan_blob_count: u64,
    pub orphan_blob_bytes: u64,
}

impl From<crate::storage::storage_report::StorageReport> for StorageReportDto {
    fn from(v: crate::storage::storage_report::StorageReport) -> Self {
        Self {
            total_bytes: v.total_bytes,
            categories: v
                .categories
                .into_iter()
                .map(|c| StorageCategoryItemDto {
                    key: c.key,
                    label: c.label,
                    size_bytes: c.size_bytes,
                    file_count: c.file_count,
                    clearable: c.clearable,
                })
                .collect(),
            largest_chats: v
                .largest_chats
                .into_iter()
                .map(|c| LargestChatItemDto {
                    chat_id: c.chat_id,
                    title: c.title,
                    character_id: c.character_id,
                    size_bytes: c.size_bytes,
                })
                .collect(),
            orphan_blob_count: v.orphan_blob_count,
            orphan_blob_bytes: v.orphan_blob_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheKindDto {
    Thumbnails,
    Updates,
    Avatars,
}

impl From<CacheKindDto> for crate::storage::storage_report::CacheKind {
    fn from(v: CacheKindDto) -> Self {
        match v {
            CacheKindDto::Thumbnails => Self::Thumbnails,
            CacheKindDto::Updates => Self::Updates,
            CacheKindDto::Avatars => Self::Avatars,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcReportDto {
    pub dry_run: bool,
    pub orphan_count: u64,
    pub freed_bytes: u64,
}

impl From<crate::storage::storage_report::GcReport> for GcReportDto {
    fn from(v: crate::storage::storage_report::GcReport) -> Self {
        Self {
            dry_run: v.dry_run,
            orphan_count: v.orphan_count,
            freed_bytes: v.freed_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateChannelDto {
    Stable,
    Dev,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateSourceKindDto {
    Github,
    EdgeOne,
}

impl From<crate::update::UpdateChannel> for UpdateChannelDto {
    fn from(v: crate::update::UpdateChannel) -> Self {
        match v {
            crate::update::UpdateChannel::Stable => Self::Stable,
            crate::update::UpdateChannel::Dev => Self::Dev,
        }
    }
}

impl From<UpdateChannelDto> for crate::update::UpdateChannel {
    fn from(v: UpdateChannelDto) -> Self {
        match v {
            UpdateChannelDto::Stable => Self::Stable,
            UpdateChannelDto::Dev => Self::Dev,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAssetPartDto {
    pub index: u32,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub download_url: String,
}

impl From<crate::update::UpdateAssetPart> for UpdateAssetPartDto {
    fn from(v: crate::update::UpdateAssetPart) -> Self {
        Self {
            index: v.index,
            name: v.name,
            size: v.size,
            sha256: v.sha256,
            download_url: v.download_url,
        }
    }
}

impl From<UpdateAssetPartDto> for crate::update::UpdateAssetPart {
    fn from(v: UpdateAssetPartDto) -> Self {
        Self {
            index: v.index,
            name: v.name,
            size: v.size,
            sha256: v.sha256,
            download_url: v.download_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAssetDto {
    pub platform: String,
    pub arch: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub download_url: String,
    pub parts: Vec<UpdateAssetPartDto>,
}

impl From<crate::update::UpdateAsset> for UpdateAssetDto {
    fn from(v: crate::update::UpdateAsset) -> Self {
        Self {
            platform: v.platform,
            arch: v.arch,
            name: v.name,
            size: v.size,
            sha256: v.sha256,
            download_url: v.download_url,
            parts: v.parts.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<UpdateAssetDto> for crate::update::UpdateAsset {
    fn from(v: UpdateAssetDto) -> Self {
        Self {
            platform: v.platform,
            arch: v.arch,
            name: v.name,
            size: v.size,
            sha256: v.sha256,
            download_url: v.download_url,
            parts: v.parts.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifestDto {
    pub schema: u32,
    pub channel: UpdateChannelDto,
    pub version: String,
    pub build: u64,
    pub git_sha: String,
    pub tag: String,
    pub published_at: String,
    pub notes: String,
    pub html_url: String,
    pub assets: Vec<UpdateAssetDto>,
}

impl From<crate::update::UpdateManifest> for UpdateManifestDto {
    fn from(v: crate::update::UpdateManifest) -> Self {
        Self {
            schema: v.schema,
            channel: v.channel.into(),
            version: v.version,
            build: v.build,
            git_sha: v.git_sha,
            tag: v.tag,
            published_at: v.published_at,
            notes: v.notes,
            html_url: v.html_url,
            assets: v.assets.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckRequestDto {
    pub channel: UpdateChannelDto,
    pub local_version: String,
    pub local_build: u64,
    pub platform: String,
    pub arch: String,
    pub source_kind: UpdateSourceKindDto,
    pub mirror_base_url: Option<String>,
    pub github_repo: Option<String>,
}

impl From<UpdateCheckRequestDto> for crate::update::UpdateCheckRequest {
    fn from(v: UpdateCheckRequestDto) -> Self {
        let source = match v.source_kind {
            UpdateSourceKindDto::Github => crate::update::UpdateSource::Github,
            UpdateSourceKindDto::EdgeOne => crate::update::UpdateSource::PagesMirror {
                base_url: v.mirror_base_url.unwrap_or_default(),
            },
        };
        Self {
            channel: v.channel.into(),
            local_version: v.local_version,
            local_build: v.local_build,
            platform: v.platform,
            arch: v.arch,
            source,
            github_repo: v.github_repo,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResultDto {
    pub has_update: bool,
    pub channel: UpdateChannelDto,
    pub reason: String,
    pub latest: Option<UpdateManifestDto>,
    pub selected_asset: Option<UpdateAssetDto>,
}

impl From<crate::update::UpdateCheckResult> for UpdateCheckResultDto {
    fn from(v: crate::update::UpdateCheckResult) -> Self {
        Self {
            has_update: v.has_update,
            channel: v.channel.into(),
            reason: v.reason,
            latest: v.latest.map(Into::into),
            selected_asset: v.selected_asset.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDownloadProgressDto {
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub done: bool,
    pub file_path: Option<String>,
    pub error: Option<DuskError>,
}

impl From<crate::update::UpdateDownloadProgress> for UpdateDownloadProgressDto {
    fn from(v: crate::update::UpdateDownloadProgress) -> Self {
        Self {
            received_bytes: v.received_bytes,
            total_bytes: v.total_bytes,
            done: v.done,
            file_path: v.file_path,
            error: None,
        }
    }
}

// ============================================================================
// v0.3.0 Regex, Deep Compatibility, Group Chat, Prompt Inspector & Sync DTOs
// ============================================================================

/// Execution placement scope for regex scripts mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegexPlacementDto {
    UserInput,
    AiOutput,
    WorldInfo,
}

impl From<RegexPlacement> for RegexPlacementDto {
    fn from(v: RegexPlacement) -> Self {
        match v {
            RegexPlacement::UserInput => Self::UserInput,
            RegexPlacement::AiOutput => Self::AiOutput,
            RegexPlacement::WorldInfo => Self::WorldInfo,
        }
    }
}

impl From<RegexPlacementDto> for RegexPlacement {
    fn from(v: RegexPlacementDto) -> Self {
        match v {
            RegexPlacementDto::UserInput => Self::UserInput,
            RegexPlacementDto::AiOutput => Self::AiOutput,
            RegexPlacementDto::WorldInfo => Self::WorldInfo,
        }
    }
}

/// Scoped regex script DTO attached to characters or presets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegexScriptDto {
    pub id: String,
    pub script_name: String,
    pub find_regex: String,
    pub replace_string: String,
    pub placement: Vec<RegexPlacementDto>,
    pub disabled: bool,
    pub display_only: bool,
    pub prompt_only: bool,
    pub min_depth: Option<u32>,
    pub max_depth: Option<u32>,
    pub extensions_json: String,
}

/// Structured non-fatal engine diagnostic mirrored across FFI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineDiagnosticDto {
    pub code: String,
    pub source_id: String,
    pub detail: String,
}

impl From<crate::engine::EngineDiagnostic> for EngineDiagnosticDto {
    fn from(v: crate::engine::EngineDiagnostic) -> Self {
        Self {
            code: format!("{:?}", v.code),
            source_id: v.source_id,
            detail: v.detail,
        }
    }
}

/// Result returned by `export_character_charx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportCharxResultDto {
    pub charx_bytes: Vec<u8>,
    pub warnings: Vec<String>,
    pub asset_count: u32,
}

/// Result returned by `import_external_preset_json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportPresetResultDto {
    pub preset: PresetDto,
    pub warnings: Vec<String>,
    pub scrubbed_secret_keys: Vec<String>,
}

/// Result returned by `test_regex_script` sandbox testing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegexTestResultDto {
    pub output_text: String,
    pub matched: bool,
    pub elapsed_us: u64,
    pub diagnostics: Vec<EngineDiagnosticDto>,
}

/// Single text entry passed to `apply_display_regex_batch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayRegexItemDto {
    pub id: String,
    pub text: String,
    pub placement: RegexPlacementDto,
    pub depth: u32,
}

/// Batch request for UI-only display regex projection (never persists to `vault/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayRegexBatchRequestDto {
    pub preset_id: Option<String>,
    pub character_id: Option<String>,
    pub items: Vec<DisplayRegexItemDto>,
}

/// Transformed item returned by `apply_display_regex_batch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayRegexOutputItemDto {
    pub id: String,
    pub text: String,
}

/// Batch response returned by `apply_display_regex_batch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayRegexBatchResultDto {
    pub items: Vec<DisplayRegexOutputItemDto>,
    pub diagnostics: Vec<EngineDiagnosticDto>,
}

/// Group chat turn scheduling mode mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroupActivationStrategyDto {
    #[default]
    Natural,
    List,
    Manual,
}

impl From<GroupActivationStrategy> for GroupActivationStrategyDto {
    fn from(v: GroupActivationStrategy) -> Self {
        match v {
            GroupActivationStrategy::Natural => Self::Natural,
            GroupActivationStrategy::List => Self::List,
            GroupActivationStrategy::Manual => Self::Manual,
        }
    }
}

impl From<GroupActivationStrategyDto> for GroupActivationStrategy {
    fn from(v: GroupActivationStrategyDto) -> Self {
        match v {
            GroupActivationStrategyDto::Natural => Self::Natural,
            GroupActivationStrategyDto::List => Self::List,
            GroupActivationStrategyDto::Manual => Self::Manual,
        }
    }
}

/// Group chat context assembly strategy mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroupGenerationModeDto {
    #[default]
    Swap,
    Join,
}

impl From<GroupGenerationMode> for GroupGenerationModeDto {
    fn from(v: GroupGenerationMode) -> Self {
        match v {
            GroupGenerationMode::Swap => Self::Swap,
            GroupGenerationMode::Join => Self::Join,
        }
    }
}

impl From<GroupGenerationModeDto> for GroupGenerationMode {
    fn from(v: GroupGenerationModeDto) -> Self {
        match v {
            GroupGenerationModeDto::Swap => Self::Swap,
            GroupGenerationModeDto::Join => Self::Join,
        }
    }
}

/// Single member entry inside a group chat DTO.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupMemberDto {
    pub character_id: String,
    pub enabled: bool,
    pub muted: bool,
    pub talkativeness: f64,
    pub order: u32,
}

impl From<GroupMember> for GroupMemberDto {
    fn from(v: GroupMember) -> Self {
        Self {
            character_id: v.character_id,
            enabled: v.enabled,
            muted: v.muted,
            talkativeness: v.talkativeness,
            order: v.order,
        }
    }
}

impl From<GroupMemberDto> for GroupMember {
    fn from(v: GroupMemberDto) -> Self {
        Self {
            character_id: v.character_id,
            enabled: v.enabled,
            muted: v.muted,
            talkativeness: if v.talkativeness.is_finite() {
                v.talkativeness.clamp(0.0, 1.0)
            } else {
                0.0
            },
            order: v.order,
        }
    }
}

/// Lightweight group chat summary for list views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupChatSummaryDto {
    pub id: String,
    pub title: String,
    pub member_character_ids: Vec<String>,
    pub primary_char_id: Option<String>,
    pub message_count: u64,
    pub last_message_preview: String,
    pub updated_hlc: String,
}

/// Full group chat metadata DTO.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupChatMetaDto {
    pub id: String,
    pub title: String,
    pub persona_id: Option<String>,
    pub preset_id: Option<String>,
    pub extra_world_info_ids: Vec<String>,
    pub members: Vec<GroupMemberDto>,
    pub activation_strategy: GroupActivationStrategyDto,
    pub allow_self_response: bool,
    pub generation_mode: GroupGenerationModeDto,
    pub active_leaf_msg_id: Option<String>,
    pub author_note: AuthorNoteDto,
    pub summary: ChatStorySummaryDto,
    pub message_count: u64,
    pub last_message_preview: String,
    pub updated_at: String,
}

/// Full group chat metadata, non-deleted message nodes, and resolved active branch path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupChatTreeDto {
    pub meta: GroupChatMetaDto,
    pub messages: Vec<ChatMessageDto>,
    pub active_leaf_msg_id: Option<String>,
    pub active_path_ids: Vec<String>,
}

/// Request payload for `create_group_chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateGroupChatRequestDto {
    pub title: String,
    pub member_character_ids: Vec<String>,
    pub persona_id: Option<String>,
    pub preset_id: Option<String>,
    pub extra_world_info_ids: Vec<String>,
    pub activation_strategy: GroupActivationStrategyDto,
    pub allow_self_response: bool,
    pub generation_mode: GroupGenerationModeDto,
}

/// Request payload for `update_group_chat_meta`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateGroupChatMetaRequestDto {
    pub group_id: String,
    pub title: String,
    pub persona_id: Option<String>,
    pub preset_id: Option<String>,
    pub extra_world_info_ids: Vec<String>,
    pub members: Vec<GroupMemberDto>,
    pub activation_strategy: GroupActivationStrategyDto,
    pub allow_self_response: bool,
    pub generation_mode: GroupGenerationModeDto,
    pub author_note: AuthorNoteDto,
}

/// Request payload for `stream_group_chat_turn`.
///
/// `api_key` is redacted in `Debug`, never serialized via Serde, and wiped via `SecretApiKey`.
#[derive(Clone, PartialEq, Eq)]
pub struct GroupGenerateRequestDto {
    pub group_id: String,
    pub manual_character_id: Option<String>,
    pub provider: LlmProviderKindDto,
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
    pub utc_offset_seconds: Option<i32>,
    pub provider_profile_id: Option<String>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

impl fmt::Debug for GroupGenerateRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupGenerateRequestDto")
            .field("group_id", &self.group_id)
            .field("manual_character_id", &self.manual_character_id)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .field("utc_offset_seconds", &self.utc_offset_seconds)
            .field("provider_profile_id", &self.provider_profile_id)
            .field("reasoning_override", &self.reasoning_override)
            .finish()
    }
}

/// Request payload for side-effect-free `preview_chat_prompt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptPreviewRequestDto {
    pub chat_id: String,
    pub is_group: bool,
    pub pending_user_input: Option<String>,
    pub speaker_character_id: Option<String>,
    pub utc_offset_seconds: Option<i32>,
    pub reasoning_override: Option<ReasoningOverrideDto>,
}

/// Single assembled prompt message returned by the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssembledMessageDto {
    pub role: MessageRoleDto,
    pub source_tag: String,
    pub content: String,
    pub estimated_tokens: u32,
}

/// Categorized prompt token budget breakdown returned by the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTokenBreakdownDto {
    pub system: u32,
    pub character: u32,
    pub persona: u32,
    pub world_info: u32,
    pub author_note: u32,
    pub history: u32,
    pub reserved_response: u32,
    pub max_context: u32,
    pub total_prompt: u32,
    pub trimmed_history_count: u32,
}

/// Activated World Info entry summary returned by the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivatedWorldInfoDto {
    pub uid: String,
    /// Entry title shown to the user; empty when the entry has no comment.
    pub name: String,
    pub activation_reason: String,
    pub remaining_turns: Option<u32>,
    pub step: Option<u32>,
    pub estimated_tokens: u32,
}

/// Temporally suppressed World Info entry returned by the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuppressedTemporalDto {
    pub uid: String,
    /// Entry title shown to the user; empty when the entry has no comment.
    pub name: String,
    pub reason: String,
    pub remaining_turns: u32,
}

/// Complete side-effect-free prompt inspection payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptInspectionDto {
    pub assembled_messages: Vec<AssembledMessageDto>,
    pub token_breakdown: PromptTokenBreakdownDto,
    pub world_info_activated: Vec<ActivatedWorldInfoDto>,
    pub world_info_skipped_budget: Vec<String>,
    pub world_info_suppressed_temporal: Vec<SuppressedTemporalDto>,
    pub diagnostics: Vec<EngineDiagnosticDto>,
    pub resolved_speaker_id: Option<String>,
    pub resolved_speaker_name: Option<String>,
    pub memory_core_count: Option<u32>,
    pub memory_recalled_count: Option<u32>,
    pub memory_warnings: Option<Vec<String>>,
}

/// Remote sync protocol selector mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncProtocolDto {
    WebDav,
    S3,
}

/// WebDAV HTTP auth scheme mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WebDavAuthSchemeDto {
    #[default]
    Basic,
    Bearer,
}

/// Sync backend concurrency mode mirrored across FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncConcurrencyModeDto {
    NativeCas,
    ImmutableManifestLog,
    SingleWriterReadOnly,
}

impl From<crate::sync::SyncConcurrencyMode> for SyncConcurrencyModeDto {
    fn from(v: crate::sync::SyncConcurrencyMode) -> Self {
        match v {
            crate::sync::SyncConcurrencyMode::NativeCas => Self::NativeCas,
            crate::sync::SyncConcurrencyMode::ImmutableManifestLog => Self::ImmutableManifestLog,
            crate::sync::SyncConcurrencyMode::SingleWriterReadOnly => Self::SingleWriterReadOnly,
        }
    }
}

impl From<SyncConcurrencyModeDto> for crate::sync::SyncConcurrencyMode {
    fn from(v: SyncConcurrencyModeDto) -> Self {
        match v {
            SyncConcurrencyModeDto::NativeCas => Self::NativeCas,
            SyncConcurrencyModeDto::ImmutableManifestLog => Self::ImmutableManifestLog,
            SyncConcurrencyModeDto::SingleWriterReadOnly => Self::SingleWriterReadOnly,
        }
    }
}

/// Non-secret remote sync endpoint configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncEndpointDto {
    pub protocol: SyncProtocolDto,
    pub endpoint: String,
    pub root_prefix: String,
    pub username_or_access_key_id: String,
    pub auth_scheme: WebDavAuthSchemeDto,
    pub max_concurrency: Option<u32>,
    pub region: Option<String>,
    pub bucket: Option<String>,
    pub path_style: bool,
    pub timeout_secs: Option<u64>,
}

/// Live CAS capability probe result mirrored across FFI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendCapabilityDto {
    pub supports_strong_etag: bool,
    pub supports_if_none_match: bool,
    pub supports_if_match: bool,
    pub recommended_mode: SyncConcurrencyModeDto,
    pub detail: String,
}

impl From<crate::sync::BackendCapabilityReport> for BackendCapabilityDto {
    fn from(v: crate::sync::BackendCapabilityReport) -> Self {
        Self {
            supports_strong_etag: v.supports_strong_etag,
            supports_if_none_match: v.supports_if_none_match,
            supports_if_match: v.supports_if_match,
            recommended_mode: v.recommended_mode.into(),
            detail: v.detail,
        }
    }
}

/// Request payload for `start_sync`.
///
/// `secret` is redacted in `Debug`, never serialized via Serde, and wiped via `Zeroizing`.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncRunRequestDto {
    pub endpoint: SyncEndpointDto,
    pub secret: String,
    pub device_name: String,
    pub concurrency_mode: Option<SyncConcurrencyModeDto>,
    pub max_cas_retries: Option<u32>,
}

impl fmt::Debug for SyncRunRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncRunRequestDto")
            .field("endpoint", &self.endpoint)
            .field("secret", &"[REDACTED]")
            .field("device_name", &self.device_name)
            .field("concurrency_mode", &self.concurrency_mode)
            .field("max_cas_retries", &self.max_cas_retries)
            .finish()
    }
}

/// Discriminator for flat [`SyncProgressEventDto`] frames streamed over FRB `StreamSink`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncProgressKindDto {
    Scanning,
    Pulling,
    Pushing,
    ConflictDetected,
    Reindexing,
    Finished,
    Cancelled,
    Error,
}

/// Summary statistics emitted when a sync run completes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRunSummaryDto {
    pub pulled_blobs: u32,
    pub pushed_blobs: u32,
    pub skipped_blobs: u32,
    pub pulled_entities: u32,
    pub pushed_entities: u32,
    pub merged_chats: u32,
    pub conflicts_created: u32,
    pub cas_retries: u32,
    pub gc_deleted: u32,
    pub full_reconcile_triggered: bool,
    pub read_only_mode: bool,
    pub remote_gc_epoch: u64,
    pub vault_id: String,
    pub changed_paths: Vec<String>,
}

impl From<crate::sync::SyncRunSummary> for SyncRunSummaryDto {
    fn from(v: crate::sync::SyncRunSummary) -> Self {
        Self {
            pulled_blobs: v.pulled_blobs,
            pushed_blobs: v.pushed_blobs,
            skipped_blobs: v.skipped_blobs,
            pulled_entities: v.pulled_entities,
            pushed_entities: v.pushed_entities,
            merged_chats: v.merged_chats,
            conflicts_created: v.conflicts_created,
            cas_retries: v.cas_retries,
            gc_deleted: v.gc_deleted,
            full_reconcile_triggered: v.full_reconcile_triggered,
            read_only_mode: v.read_only_mode,
            remote_gc_epoch: v.remote_gc_epoch,
            vault_id: v.vault_id,
            changed_paths: v.changed_paths,
        }
    }
}

/// Live progress event emitted by `start_sync`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncProgressEventDto {
    pub kind: SyncProgressKindDto,
    pub job_id: String,
    pub done: u32,
    pub total: u32,
    pub path: Option<String>,
    pub conflict_file: Option<String>,
    pub summary: Option<SyncRunSummaryDto>,
    pub error: Option<DuskError>,
}

/// Known synced device record surfaced in sync settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDeviceDto {
    pub device_id: String,
    pub device_name: String,
    pub gc_epoch: u64,
    pub last_seen_at: String,
    pub revoked: bool,
    pub is_local: bool,
}

/// Summary row for an archived conflict file in `vault/conflicts/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictSummaryDto {
    pub file_name: String,
    pub entity_type: String,
    pub entity_id: String,
    pub rel_path: String,
    pub detected_at: String,
}

/// Side-by-side detail payload for resolving a conflict in the Conflict Center.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictDetailDto {
    pub file_name: String,
    pub entity_type: String,
    pub entity_id: String,
    pub current_json: String,
    pub incoming_json: String,
    pub current_name: Option<String>,
    pub incoming_name: Option<String>,
    pub current_updated_at: Option<String>,
    pub incoming_updated_at: Option<String>,
    pub incoming_device_short: Option<String>,
    pub detected_at: String,
}

/// Resolution choice executed by `resolve_conflict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictResolutionDto {
    KeepCurrent,
    AcceptIncoming,
    DuplicateAsNew,
}

// ============================================================================
// v0.3.2 Four-Layer Long-Term Memory DTOs (Backend -> Bank -> Mount)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryBackendKindDto {
    LocalVault,
    HttpCustom,
    Mem0,
    Zep,
}

impl From<crate::domain::MemoryBackendKind> for MemoryBackendKindDto {
    fn from(v: crate::domain::MemoryBackendKind) -> Self {
        match v {
            crate::domain::MemoryBackendKind::LocalVault => Self::LocalVault,
            crate::domain::MemoryBackendKind::HttpCustom => Self::HttpCustom,
            crate::domain::MemoryBackendKind::Mem0 => Self::Mem0,
            crate::domain::MemoryBackendKind::Zep => Self::Zep,
        }
    }
}

impl From<MemoryBackendKindDto> for crate::domain::MemoryBackendKind {
    fn from(v: MemoryBackendKindDto) -> Self {
        match v {
            MemoryBackendKindDto::LocalVault => Self::LocalVault,
            MemoryBackendKindDto::HttpCustom => Self::HttpCustom,
            MemoryBackendKindDto::Mem0 => Self::Mem0,
            MemoryBackendKindDto::Zep => Self::Zep,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtractionModeDto {
    ClientSide,
    ServerSide,
}

impl From<crate::domain::ExtractionMode> for ExtractionModeDto {
    fn from(v: crate::domain::ExtractionMode) -> Self {
        match v {
            crate::domain::ExtractionMode::ClientSide => Self::ClientSide,
            crate::domain::ExtractionMode::ServerSide => Self::ServerSide,
        }
    }
}

impl From<ExtractionModeDto> for crate::domain::ExtractionMode {
    fn from(v: ExtractionModeDto) -> Self {
        match v {
            ExtractionModeDto::ClientSide => Self::ClientSide,
            ExtractionModeDto::ServerSide => Self::ServerSide,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryMountAccessDto {
    ReadWrite,
    ReadOnly,
}

impl From<crate::domain::MemoryMountAccess> for MemoryMountAccessDto {
    fn from(v: crate::domain::MemoryMountAccess) -> Self {
        match v {
            crate::domain::MemoryMountAccess::ReadWrite => Self::ReadWrite,
            crate::domain::MemoryMountAccess::ReadOnly => Self::ReadOnly,
        }
    }
}

impl From<MemoryMountAccessDto> for crate::domain::MemoryMountAccess {
    fn from(v: MemoryMountAccessDto) -> Self {
        match v {
            MemoryMountAccessDto::ReadWrite => Self::ReadWrite,
            MemoryMountAccessDto::ReadOnly => Self::ReadOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryEntryKindDto {
    Core,
    Episode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBackendCapabilitiesDto {
    pub extraction_mode: ExtractionModeDto,
    pub supports_core_memory: bool,
    pub supports_manual_edit: bool,
    pub supports_batch_sync: bool,
}

impl From<crate::memory::BackendCapabilities> for MemoryBackendCapabilitiesDto {
    fn from(v: crate::memory::BackendCapabilities) -> Self {
        Self {
            extraction_mode: v.extraction_mode.into(),
            supports_core_memory: v.supports_core_memory,
            supports_manual_edit: v.supports_manual_edit,
            supports_batch_sync: v.supports_batch_sync,
        }
    }
}

/// Non-secret key/value header pair passed over FFI for remote memory backends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryHeaderPairDto {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBackendProfileDto {
    pub id: String,
    pub name: String,
    pub kind: MemoryBackendKindDto,
    pub base_url: Option<String>,
    pub timeout_ms: u64,
    pub extra_headers: Vec<MemoryHeaderPairDto>,
    pub enabled: bool,
    pub is_builtin: bool,
    pub capabilities: MemoryBackendCapabilitiesDto,
    pub pending_outbox_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveMemoryBackendRequestDto {
    pub id: Option<String>,
    pub name: String,
    pub kind: MemoryBackendKindDto,
    pub base_url: Option<String>,
    pub timeout_ms: Option<u64>,
    pub extra_headers: Vec<MemoryHeaderPairDto>,
    pub enabled: bool,
}

/// Transient runtime secret injected from OS secure storage into Rust memory session.
///
/// Redacted in `Debug` and NEVER persisted to `vault/`.
#[derive(Clone, PartialEq, Eq)]
pub struct MemoryBackendSecretDto {
    pub backend_id: String,
    pub api_key: String,
}

impl fmt::Debug for MemoryBackendSecretDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryBackendSecretDto")
            .field("backend_id", &self.backend_id)
            .field("api_key", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBackendHealthDto {
    pub healthy: bool,
    pub latency_ms: u64,
    pub message: String,
    pub server_version: Option<String>,
    pub outbox_flushed: u32,
    pub outbox_failed: u32,
    pub outbox_remaining: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBankSummaryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub backend_id: String,
    pub backend_name: String,
    pub backend_kind: MemoryBackendKindDto,
    pub namespace: String,
    pub extraction_mode: ExtractionModeDto,
    pub core_count: u64,
    pub episode_count: u64,
    pub token_budget: u32,
    pub updated_hlc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryBankDetailDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub backend_id: String,
    pub namespace: String,
    pub extraction_mode: ExtractionModeDto,
    pub aux_provider_profile_id: Option<String>,
    pub aux_model_id: Option<String>,
    pub token_budget: u32,
    pub lag_turns: u32,
    pub auto_extract_every_n_turns: u32,
    pub capabilities: MemoryBackendCapabilitiesDto,
    pub core_count: u64,
    pub episode_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveMemoryBankRequestDto {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub backend_id: String,
    pub namespace: String,
    pub extraction_mode: ExtractionModeDto,
    pub aux_provider_profile_id: Option<String>,
    pub aux_model_id: Option<String>,
    pub token_budget: u32,
    pub lag_turns: u32,
    pub auto_extract_every_n_turns: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryMountDto {
    pub bank_id: String,
    pub access: MemoryMountAccessDto,
    pub enabled: bool,
}

impl From<crate::domain::MemoryMount> for MemoryMountDto {
    fn from(v: crate::domain::MemoryMount) -> Self {
        Self {
            bank_id: v.bank_id,
            access: v.access.into(),
            enabled: v.enabled,
        }
    }
}

impl From<MemoryMountDto> for crate::domain::MemoryMount {
    fn from(v: MemoryMountDto) -> Self {
        Self {
            bank_id: v.bank_id,
            access: v.access.into(),
            enabled: v.enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMemoryMountsDto {
    pub is_overridden: bool,
    pub effective_mounts: Vec<MemoryMountDto>,
    pub character_default_mounts: Vec<MemoryMountDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreFactDto {
    pub id: String,
    pub key: String,
    pub content: String,
    pub category: String,
    pub updated_at: String,
}

impl From<crate::domain::CoreFact> for CoreFactDto {
    fn from(v: crate::domain::CoreFact) -> Self {
        Self {
            id: v.id,
            key: v.key,
            content: v.content,
            category: v.category,
            updated_at: crate::domain::rfc3339_ms::format_rfc3339_ms(v.updated_at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEpisodeDto {
    pub id: String,
    pub content: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub source_chat_id: Option<String>,
    pub source_msg_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<crate::domain::MemoryEpisode> for MemoryEpisodeDto {
    fn from(v: crate::domain::MemoryEpisode) -> Self {
        Self {
            id: v.id,
            content: v.content,
            tags: v.tags,
            importance: v.importance,
            source_chat_id: v.source_chat_id,
            source_msg_id: v.source_msg_id,
            created_at: crate::domain::rfc3339_ms::format_rfc3339_ms(v.created_at),
            updated_at: crate::domain::rfc3339_ms::format_rfc3339_ms(v.updated_at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListMemoryEntriesRequestDto {
    pub bank_id: String,
    pub kind: Option<MemoryEntryKindDto>,
    pub query: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntryPageDto {
    pub core_facts: Vec<CoreFactDto>,
    pub episodes: Vec<MemoryEpisodeDto>,
    pub total_core: u32,
    pub total_episodes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MutateMemoryEntryKindDto {
    UpsertCore,
    DeleteCore,
    UpsertEpisode,
    DeleteEpisode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutateMemoryEntryRequestDto {
    pub bank_id: String,
    pub kind: MutateMemoryEntryKindDto,
    pub entry_id: Option<String>,
    pub key: Option<String>,
    pub content: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub importance: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOutboxStatusDto {
    pub pending_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOutboxFlushReportDto {
    pub flushed: u32,
    pub failed: u32,
    pub remaining: u32,
}

/// Request to trigger lag-window or manual long-term memory extraction for a chat session.
#[derive(Clone, PartialEq, Eq)]
pub struct ExtractChatMemoryRequestDto {
    pub chat_id: String,
    pub is_group: bool,
    pub force_ignore_lag: bool,
    pub provider: Option<LlmProviderKindDto>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_id: Option<String>,
}

impl fmt::Debug for ExtractChatMemoryRequestDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractChatMemoryRequestDto")
            .field("chat_id", &self.chat_id)
            .field("is_group", &self.is_group)
            .field("force_ignore_lag", &self.force_ignore_lag)
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &"[REDACTED]")
            .field("model_id", &self.model_id)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryExtractionResultDto {
    pub bank_id: String,
    pub extracted_messages: u32,
    pub core_upserted: u32,
    pub core_deleted: u32,
    pub episodes_added: u32,
    pub messages_ingested: u32,
    pub queued_to_outbox: bool,
    pub skipped_reason: Option<String>,
}
