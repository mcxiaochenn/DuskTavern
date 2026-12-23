//! FFI-facing API modules exposed via `flutter_rust_bridge` v2.

pub mod chat;
pub mod entities;
pub mod lifecycle;
pub mod types;

pub use chat::{
    create_chat, delete_chat, delete_message_soft, edit_message_content, get_chat_tree, list_chats,
    set_active_branch, set_active_swipe, stream_regenerate_swipe, stream_send_message,
    update_author_note,
};
pub use entities::{
    delete_character, delete_persona, delete_preset, delete_world_info, export_character_png,
    get_blob_bytes, get_character, get_world_info, import_character_bytes, list_characters,
    list_personas, list_presets, list_world_infos, rebuild_local_index, upsert_character,
    upsert_persona, upsert_preset, upsert_world_info,
};
pub use lifecycle::{cancel_job, get_core_status, heartbeat_stream, init_core};
pub use types::{
    AuthorNoteDto, CharacterAssetDto, CharacterDetailDto, CharacterSummaryDto, ChatMessageDto,
    ChatMetaDto, ChatStreamEventDto, ChatStreamEventKindDto, ChatSummaryDto, ChatTreeDto,
    CoreHeartbeat, CoreInitConfig, CoreStatus, ExportPngResultDto, ImportCharacterResultDto,
    LlmProviderKindDto, MessageRoleDto, MessageSwipeDto, PersonaDto, PersonaInjectionPositionDto,
    PresetDto, PromptBlockKindDto, PromptOrderItemDto, RebuildStatsDto, RegenerateRequestDto,
    SamplingParamsDto, SelectiveLogicDto, SendMessageRequestDto, WorldInfoDto, WorldInfoEntryDto,
    WorldInfoPositionDto, WorldInfoSummaryDto,
};
