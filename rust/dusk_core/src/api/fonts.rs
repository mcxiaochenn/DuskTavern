//! FFI APIs for cross-platform system font scanning and user font import (`local/fonts/`).

use serde::{Deserialize, Serialize};

use crate::api::lifecycle::global_state;
use crate::domain::DuskError;
use crate::storage::fonts::{
    delete_user_font as storage_delete_user_font, get_font_bytes as storage_get_font_bytes,
    import_font as storage_import_font, list_system_fonts as storage_list_system_fonts,
    list_user_fonts as storage_list_user_fonts, FontFaceInfo,
};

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
    Ok(storage_list_system_fonts()
        .into_iter()
        .map(Into::into)
        .collect())
}

pub async fn list_user_fonts() -> Result<Vec<FontFaceDto>, DuskError> {
    let runtime = global_state().runtime()?;
    Ok(storage_list_user_fonts(runtime.storage.local_root())?
        .into_iter()
        .map(Into::into)
        .collect())
}

pub async fn import_font(bytes: Vec<u8>, file_name: String) -> Result<FontFaceDto, DuskError> {
    let runtime = global_state().runtime()?;
    storage_import_font(runtime.storage.local_root(), &bytes, &file_name).map(Into::into)
}

pub async fn delete_user_font(id: String) -> Result<bool, DuskError> {
    let runtime = global_state().runtime()?;
    storage_delete_user_font(runtime.storage.local_root(), &id)
}

pub async fn get_font_bytes(id: String) -> Result<Vec<u8>, DuskError> {
    let runtime = global_state().runtime()?;
    storage_get_font_bytes(runtime.storage.local_root(), &id)
}
