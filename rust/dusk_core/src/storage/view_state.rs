//! Local non-synced view preferences persisted at `local/view_state.json`.
//!
//! Aligned with `docs/DATA_AND_SYNC_SPEC.md` §1 & §3.5:
//! `active_leaf_msg_id` and `active_swipe` are local reading preferences stored
//! exclusively under `local/` so switching branches or swipes never pollutes
//! `vault/` or triggers cross-device sync conflicts.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::domain::{DuskError, DuskErrorCode, ReasoningEffort, ReasoningMode};
use crate::storage::vault::{atomic_write_json, validate_safe_id};

/// Current schema version for `local/view_state.json`.
pub const VIEW_STATE_SCHEMA_VERSION: u32 = 1;

/// File name inside `local/`.
pub const VIEW_STATE_FILE_NAME: &str = "view_state.json";

fn default_view_state_schema_version() -> u32 {
    VIEW_STATE_SCHEMA_VERSION
}

/// Optional per-chat generation override persisted locally under `local/view_state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatGenerationOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_mode: Option<ReasoningMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// Per-chat local view state overrides (`active_leaf_msg_id`, `active_swipes`, and generation overrides).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatViewState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_leaf_msg_id: Option<String>,
    /// Maps `msg_id -> active_swipe` index.
    #[serde(default)]
    pub active_swipes: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_override: Option<ChatGenerationOverride>,
}

/// Complete local view state persisted at `local/view_state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewState {
    #[serde(default = "default_view_state_schema_version")]
    pub schema_version: u32,
    /// Maps `chat_id` (or `group_chat_id`) -> local reading preference.
    #[serde(default)]
    pub chats: BTreeMap<String, ChatViewState>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            schema_version: VIEW_STATE_SCHEMA_VERSION,
            chats: BTreeMap::new(),
        }
    }
}

impl ViewState {
    /// Returns the local view state for `chat_id`, if any.
    pub fn chat(&self, chat_id: &str) -> Option<&ChatViewState> {
        self.chats.get(chat_id)
    }

    /// Sets or clears `active_leaf_msg_id` for `chat_id`.
    ///
    /// Automatically prunes an empty per-chat entry when `leaf_msg_id` is `None`
    /// and no `active_swipes` overrides remain.
    pub fn set_active_leaf(
        &mut self,
        chat_id: &str,
        leaf_msg_id: Option<String>,
    ) -> Result<(), DuskError> {
        validate_safe_id(chat_id, "chat_id")?;
        if let Some(ref leaf) = leaf_msg_id {
            validate_safe_id(leaf, "active_leaf_msg_id")?;
        }

        match leaf_msg_id {
            Some(leaf) => {
                let entry = self.chats.entry(chat_id.to_string()).or_default();
                entry.active_leaf_msg_id = Some(leaf);
            }
            None => {
                if let Some(entry) = self.chats.get_mut(chat_id) {
                    entry.active_leaf_msg_id = None;
                    if entry.active_swipes.is_empty() && entry.generation_override.is_none() {
                        self.chats.remove(chat_id);
                    }
                }
            }
        }
        Ok(())
    }

    /// Sets or clears the local reasoning generation override for `chat_id`.
    pub fn set_generation_override(
        &mut self,
        chat_id: &str,
        override_val: Option<ChatGenerationOverride>,
    ) -> Result<(), DuskError> {
        validate_safe_id(chat_id, "chat_id")?;
        let cleaned =
            override_val.filter(|o| o.reasoning_mode.is_some() || o.reasoning_effort.is_some());
        match cleaned {
            Some(val) => {
                let entry = self.chats.entry(chat_id.to_string()).or_default();
                entry.generation_override = Some(val);
            }
            None => {
                if let Some(entry) = self.chats.get_mut(chat_id) {
                    entry.generation_override = None;
                    if entry.active_leaf_msg_id.is_none() && entry.active_swipes.is_empty() {
                        self.chats.remove(chat_id);
                    }
                }
            }
        }
        Ok(())
    }

    /// Sets `active_swipe` for a specific message inside `chat_id`.
    pub fn set_active_swipe(
        &mut self,
        chat_id: &str,
        msg_id: &str,
        swipe_index: u32,
    ) -> Result<(), DuskError> {
        validate_safe_id(chat_id, "chat_id")?;
        validate_safe_id(msg_id, "msg_id")?;
        let entry = self.chats.entry(chat_id.to_string()).or_default();
        entry.active_swipes.insert(msg_id.to_string(), swipe_index);
        Ok(())
    }
}

/// Returns the path to `local/view_state.json`.
pub fn view_state_path(local_root: &Path) -> PathBuf {
    local_root.join(VIEW_STATE_FILE_NAME)
}

/// Loads `local/view_state.json`, returning an empty [`ViewState`] if the file does not yet exist.
pub fn load_view_state(local_root: &Path) -> Result<ViewState, DuskError> {
    let path = view_state_path(local_root);
    let raw = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(ViewState::default()),
        Err(err) => {
            return Err(DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.view_state_read_failed",
                format!("failed to read local/view_state.json: {err}"),
                false,
            ));
        }
    };

    serde_json::from_slice(&raw).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.storage.view_state_corrupted",
            format!("failed to parse local/view_state.json: {err}"),
            false,
        )
    })
}

/// Atomically persists `local/view_state.json`.
pub fn save_view_state(local_root: &Path, state: &ViewState) -> Result<(), DuskError> {
    let path = view_state_path(local_root);
    atomic_write_json(&path, state, "local/view_state.json")
}
