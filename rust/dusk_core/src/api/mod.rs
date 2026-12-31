//! FFI-facing API modules exposed via `flutter_rust_bridge` v2.

pub mod backup;
pub mod chat;
pub mod entities;
pub mod fonts;
pub mod lifecycle;
pub mod logs;
pub mod memory;
pub mod providers;
pub mod storage;
pub mod sync;
pub mod types;
pub mod update;
pub mod usage;

pub use backup::{
    create_backup, delete_local_backups, export_chat, get_auto_backup_policy, inspect_backup,
    list_local_backups, restore_backup, run_auto_backup_if_due, set_auto_backup_policy,
    stream_create_backup,
};
pub use chat::{
    append_group_user_message, create_chat, create_group_chat, delete_chat, delete_group_chat,
    delete_message_soft, edit_message_content, get_chat_generation_override, get_chat_tree,
    get_group_chat, list_chats, list_group_chats, preview_chat_prompt, set_active_branch,
    set_active_swipe, set_chat_generation_override, set_message_hidden, stream_continue_message,
    stream_group_chat_turn, stream_impersonate, stream_regenerate_swipe, stream_send_message,
    stream_summarize_chat, update_author_note, update_chat_summary, update_group_chat_meta,
};
pub use entities::{
    apply_display_regex_batch, delete_character, delete_persona, delete_preset, delete_world_info,
    export_character_charx, export_character_png, export_external_preset_json, get_blob_bytes,
    get_character, get_world_info, import_character_bytes, import_external_preset_json,
    list_characters, list_personas, list_presets, list_world_infos, put_blob_bytes,
    rebuild_local_index, test_regex_script, upsert_character, upsert_persona, upsert_preset,
    upsert_world_info,
};
pub use fonts::{
    delete_user_font, get_font_bytes, import_font, list_system_fonts, list_user_fonts, FontFaceDto,
};
pub use lifecycle::{cancel_job, get_core_status, heartbeat_stream, init_core};
pub use logs::{
    append_client_audit_log, clear_audit_logs, export_audit_logs_jsonl, get_audit_log_policy,
    list_audit_logs, prune_audit_logs, update_audit_log_policy,
};
pub use memory::{
    delete_memory_backend, delete_memory_bank, export_memory_bank_jsonl, extract_chat_memory,
    flush_memory_outbox, get_character_memory_mounts, get_chat_memory_mounts, get_memory_bank,
    get_memory_outbox_status, list_memory_backends, list_memory_banks, list_memory_entries,
    mutate_memory_entry, set_character_memory_mounts, set_chat_memory_mounts,
    sync_memory_backend_secrets, test_memory_backend, upsert_memory_backend, upsert_memory_bank,
};
pub use providers::{
    fetch_github_avatar, fetch_hitokoto_quote, list_provider_models, verify_provider_connection,
};
pub use storage::{clear_storage_cache, gc_orphan_blobs, get_storage_report, vacuum_local_index};
pub use sync::{
    get_conflict_detail, list_conflicts, list_sync_devices, probe_sync_backend, resolve_conflict,
    revoke_sync_device, start_sync,
};
pub use types::*;
pub use update::{check_for_update, download_update_asset, stream_download_update};
pub use usage::{
    clear_usage_records, delete_model_pricing_rule, export_usage_csv, get_chat_usage,
    get_usage_budget, list_model_catalog, match_model_profile_api, query_usage_summary,
    set_builtin_model_rule_enabled, set_usage_budget, upsert_model_pricing_rule,
    validate_model_regex_api,
};
