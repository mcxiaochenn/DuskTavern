//! FFI-facing API modules exposed via `flutter_rust_bridge` v2.

pub mod backup;
pub mod chat;
pub mod entities;
pub mod fonts;
pub mod lifecycle;
pub mod logs;
pub mod providers;
pub mod storage;
pub mod types;
pub mod update;
pub mod usage;

pub use backup::{
    create_backup, delete_local_backups, export_chat, get_auto_backup_policy, inspect_backup,
    list_local_backups, restore_backup, run_auto_backup_if_due, set_auto_backup_policy,
    stream_create_backup,
};
pub use chat::{
    create_chat, delete_chat, delete_message_soft, edit_message_content,
    get_chat_generation_override, get_chat_tree, list_chats, set_active_branch, set_active_swipe,
    set_chat_generation_override, stream_regenerate_swipe, stream_send_message, update_author_note,
};
pub use entities::{
    delete_character, delete_persona, delete_preset, delete_world_info, export_character_png,
    get_blob_bytes, get_character, get_world_info, import_character_bytes, list_characters,
    list_personas, list_presets, list_world_infos, put_blob_bytes, rebuild_local_index,
    upsert_character, upsert_persona, upsert_preset, upsert_world_info,
};
pub use fonts::{
    delete_user_font, get_font_bytes, import_font, list_system_fonts, list_user_fonts, FontFaceDto,
};
pub use lifecycle::{cancel_job, get_core_status, heartbeat_stream, init_core};
pub use logs::{
    append_client_audit_log, clear_audit_logs, export_audit_logs_jsonl, get_audit_log_policy,
    list_audit_logs, prune_audit_logs, update_audit_log_policy,
};
pub use providers::{
    fetch_github_avatar, fetch_hitokoto_quote, list_provider_models, verify_provider_connection,
};
pub use storage::{clear_storage_cache, gc_orphan_blobs, get_storage_report, vacuum_local_index};
pub use types::*;
pub use update::{check_for_update, download_update_asset, stream_download_update};
pub use usage::{
    clear_usage_records, delete_model_pricing_rule, export_usage_csv, get_chat_usage,
    get_usage_budget, list_model_catalog, match_model_profile_api, query_usage_summary,
    set_builtin_model_rule_enabled, set_usage_budget, upsert_model_pricing_rule,
    validate_model_regex_api,
};
