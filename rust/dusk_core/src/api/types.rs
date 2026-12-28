//! Data transfer types exposed across the `flutter_rust_bridge` v2 boundary.
//!
//! All DTOs here are flat, FRB v2.11.1-native structs and simple C-like enums
//! (no `serde_json::Value`, no `jiff::Timestamp`, no data-carrying enums requiring `freezed`).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::domain::{
    AuthorNote, CharacterAsset, DuskError, MessageRole, PersonaInjectionPosition, PromptBlockKind,
    PromptOrderItem, SamplingParams, SelectiveLogic, WorldInfoPosition,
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
    pub estimated_prompt_tokens: Option<u32>,
    pub activated_world_info_uids: Vec<String>,
    pub trimmed_history_count: Option<u32>,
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
            estimated_prompt_tokens: Some(estimated_prompt_tokens),
            activated_world_info_uids,
            trimmed_history_count: Some(trimmed_history_count),
            error: None,
        }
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
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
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
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
            error: None,
        }
    }

    pub(crate) fn usage(
        job_id: String,
        chat_id: String,
        assistant_msg_id: String,
        swipe_index: u32,
        prompt_tokens: u32,
        completion_tokens: u32,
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
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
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
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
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
            estimated_prompt_tokens: None,
            activated_world_info_uids: Vec::new(),
            trimmed_history_count: None,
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
