//! FFI-facing API modules exposed via `flutter_rust_bridge` v2.

pub mod chat;
pub mod entities;
pub mod lifecycle;
pub mod logs;
pub mod providers;
pub mod types;

pub use chat::{
    create_chat, delete_chat, delete_message_soft, edit_message_content, get_chat_tree, list_chats,
    set_active_branch, set_active_swipe, stream_regenerate_swipe, stream_send_message,
    update_author_note,
};
pub use entities::{
    delete_character, delete_persona, delete_preset, delete_world_info, export_character_png,
    get_blob_bytes, get_character, get_world_info, import_character_bytes, list_characters,
    list_personas, list_presets, list_world_infos, put_blob_bytes, rebuild_local_index,
    upsert_character, upsert_persona, upsert_preset, upsert_world_info,
};
pub use lifecycle::{cancel_job, get_core_status, heartbeat_stream, init_core};
pub use logs::{
    append_client_audit_log, clear_audit_logs, export_audit_logs_jsonl, get_audit_log_policy,
    list_audit_logs, prune_audit_logs, update_audit_log_policy,
};
pub use providers::{fetch_hitokoto_quote, list_provider_models, verify_provider_connection};
pub use types::{
    AuditLogEntryDto, AuditLogPageDto, AuditLogPolicyDto, AuditLogPruneResultDto, AuthorNoteDto,
    CharacterAssetDto, CharacterDetailDto, CharacterSummaryDto, ChatMessageDto, ChatMetaDto,
    ChatStreamEventDto, ChatStreamEventKindDto, ChatSummaryDto, ChatTreeDto,
    ClientAuditLogInputDto, CoreHeartbeat, CoreInitConfig, CoreStatus, ExportPngResultDto,
    HitokotoQuoteDto, ImportCharacterResultDto, ListModelsResultDto, LlmProviderKindDto,
    MessageRoleDto, MessageSwipeDto, PersonaDto, PersonaInjectionPositionDto, PresetDto,
    PromptBlockKindDto, PromptOrderItemDto, ProviderModelDto, ProviderProbeRequestDto,
    ProviderVerifyModeDto, ProviderVerifyResultDto, RebuildStatsDto, RegenerateRequestDto,
    SamplingParamsDto, SelectiveLogicDto, SendMessageRequestDto, WorldInfoDto, WorldInfoEntryDto,
    WorldInfoPositionDto, WorldInfoSummaryDto,
};
