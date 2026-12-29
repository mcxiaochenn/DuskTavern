//! FFI APIs for cross-platform system font scanning and user font import (`local/fonts/`).

use serde::{Deserialize, Serialize};

use crate::api::lifecycle::global_state;
use crate::domain::{DuskError, DuskErrorCode};
use crate::storage::fonts::{
    delete_user_font as storage_delete_user_font, get_font_bytes as storage_get_font_bytes,
    import_font as storage_import_font, list_system_fonts as storage_list_system_fonts,
    list_user_fonts as storage_list_user_fonts, FontFaceInfo,
};

async fn run_blocking_fonts<T, F>(f: F) -> Result<T, DuskError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DuskError> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(|err| {
        DuskError::new(
            DuskErrorCode::InternalError,
            "error.fonts.task_join_failed",
            format!("fonts worker task failed: {err}"),
            false,
        )
    })?
}

/// Font face metadata exposed across FFI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontFaceDto {
    pub id: String,
    pub family: String,
    pub localized_family: Option<String>,
    pub style: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub is_user: bool,
    pub is_collection: bool,
}

impl From<FontFaceInfo> for FontFaceDto {
    fn from(v: FontFaceInfo) -> Self {
        Self {
            id: v.id,
            family: v.family,
            localized_family: v.localized_family,
            style: v.style,
            file_name: v.file_name,
            size_bytes: v.size_bytes,
            is_user: v.is_user,
            is_collection: v.is_collection,
        }
    }
}

pub async fn list_system_fonts() -> Result<Vec<FontFaceDto>, DuskError> {
    run_blocking_fonts(|| {
        Ok(storage_list_system_fonts()
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

pub async fn list_user_fonts() -> Result<Vec<FontFaceDto>, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_fonts(move || {
        Ok(storage_list_user_fonts(&local_root)?
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

pub async fn import_font(bytes: Vec<u8>, file_name: String) -> Result<FontFaceDto, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_fonts(move || storage_import_font(&local_root, &bytes, &file_name).map(Into::into))
        .await
}

pub async fn delete_user_font(id: String) -> Result<bool, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_fonts(move || storage_delete_user_font(&local_root, &id)).await
}

pub async fn get_font_bytes(id: String) -> Result<Vec<u8>, DuskError> {
    let runtime = global_state().runtime()?;
    let local_root = runtime.storage.local_root().to_path_buf();
    run_blocking_fonts(move || storage_get_font_bytes(&local_root, &id)).await
}
