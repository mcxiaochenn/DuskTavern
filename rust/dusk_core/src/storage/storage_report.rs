//! Local storage usage breakdown, cache clearing, index vacuuming, and safe orphan blob GC.
//!
//! Safety invariant: never deletes tombstones (`deleted == true`) and treats every blob path
//! referenced by ANY entity file (including tombstones and `vault/conflicts/`) as live.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::domain::{ChatMeta, DuskError, DuskErrorCode, GroupChatMeta};
use crate::storage::blobs::validate_blob_rel_path;
use crate::storage::index_db::primary_group_member_id;
use crate::storage::vault::{DIR_BLOBS, DIR_CONFLICTS};
use crate::storage::StorageEngine;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCategoryItem {
    pub key: String,
    pub label: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub clearable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LargestChatItem {
    pub chat_id: String,
    pub title: String,
    pub character_id: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageReport {
    pub total_bytes: u64,
    pub categories: Vec<StorageCategoryItem>,
    pub largest_chats: Vec<LargestChatItem>,
    pub orphan_blob_count: u64,
    pub orphan_blob_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheKind {
    Thumbnails,
    Updates,
    Avatars,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GcReport {
    pub dry_run: bool,
    pub orphan_count: u64,
    pub freed_bytes: u64,
}

fn dir_stats(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if meta.is_file() {
        return (meta.len(), 1);
    }
    if !meta.is_dir() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0u64;
    if let Ok(rd) = fs::read_dir(path) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_file() {
                let len = fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0);
                bytes = bytes.saturating_add(len);
                count = count.saturating_add(1);
            } else if ft.is_dir() {
                let (b, c) = dir_stats(&p);
                bytes = bytes.saturating_add(b);
                count = count.saturating_add(c);
            }
        }
    }
    (bytes, count)
}

fn scan_blob_refs_in_dir(dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            scan_blob_refs_in_dir(&p, out);
        } else if ft.is_file() {
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let needle = "blobs/";
            let mut cursor = 0usize;
            while let Some(pos) = text[cursor..].find(needle) {
                let start = cursor + pos;
                let rest = &text[start..];
                let end = rest
                    .find(|c: char| {
                        matches!(
                            c,
                            '"' | '\'' | ' ' | '\n' | '\r' | '\t' | ',' | '}' | ']' | ')'
                        )
                    })
                    .unwrap_or(rest.len());
                let candidate = &rest[..end];
                if validate_blob_rel_path(candidate).is_ok() {
                    out.insert(candidate.to_owned());
                }
                cursor = start + needle.len();
            }
        }
    }
}

fn index_db_total_stats(local_root: &Path) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut count = 0u64;
    for name in ["index.db", "index.db-wal", "index.db-shm"] {
        let (b, c) = dir_stats(&local_root.join(name));
        bytes = bytes.saturating_add(b);
        count = count.saturating_add(c);
    }
    (bytes, count)
}

fn find_orphan_blobs(vault_root: &Path) -> Vec<(String, std::path::PathBuf, u64)> {
    let mut refs = BTreeSet::new();
    for subdir in [
        "characters",
        "personas",
        "world_info",
        "presets",
        "memory_backends",
        "memory_banks",
        "chats",
        "group_chats",
        DIR_CONFLICTS,
    ] {
        scan_blob_refs_in_dir(&vault_root.join(subdir), &mut refs);
    }

    let mut orphans = Vec::new();
    let blobs_root = vault_root.join(DIR_BLOBS);
    if let Ok(shards) = fs::read_dir(&blobs_root) {
        for shard_entry in shards.flatten() {
            let shard_path = shard_entry.path();
            if !shard_path.is_dir() {
                continue;
            }
            let shard_name = shard_entry.file_name().to_string_lossy().into_owned();
            if let Ok(files) = fs::read_dir(&shard_path) {
                for f in files.flatten() {
                    let fp = f.path();
                    if !fp.is_file() {
                        continue;
                    }
                    let fname = f.file_name().to_string_lossy().into_owned();
                    let rel = format!("{DIR_BLOBS}/{shard_name}/{fname}");
                    if !refs.contains(&rel) {
                        let size = fs::metadata(&fp).map(|m| m.len()).unwrap_or(0);
                        orphans.push((rel, fp, size));
                    }
                }
            }
        }
    }
    orphans
}

/// Computes categorized storage usage, largest 20 chats, and orphan blob statistics.
pub fn get_storage_report(storage: &StorageEngine) -> Result<StorageReport, DuskError> {
    let _vault_read = storage.read_vault()?;
    let vault = storage.vault_root();
    let local = storage.local_root();

    let (chats_bytes, chats_count) = dir_stats(&vault.join("chats"));
    let (group_chats_bytes, group_chats_count) = dir_stats(&vault.join("group_chats"));
    let (memory_backends_bytes, memory_backends_count) = dir_stats(&vault.join("memory_backends"));
    let (memory_banks_bytes, memory_banks_count) = dir_stats(&vault.join("memory_banks"));
    let (index_bytes, index_count) = index_db_total_stats(local);

    let defs = [
        ("characters", "角色卡", vault.join("characters"), false),
        ("world_info", "世界书", vault.join("world_info"), false),
        ("presets", "模型预设", vault.join("presets"), false),
        ("personas", "用户人设", vault.join("personas"), false),
        ("blobs", "图片与资源", vault.join(DIR_BLOBS), false),
        ("conflicts", "冲突副本", vault.join(DIR_CONFLICTS), false),
        ("thumbnails", "缩略图缓存", local.join("thumbnails"), true),
        ("logs", "变更日志", local.join("logs"), false),
        ("usage", "用量统计", local.join("usage"), false),
        ("backups", "本地备份", local.join("backups"), false),
        ("fonts", "导入字体", local.join("fonts"), false),
        ("updates", "更新包缓存", local.join("updates"), true),
        (
            "avatars",
            "头像缓存",
            local.join("cache").join("avatars"),
            true,
        ),
    ];

    let mut total_bytes = chats_bytes
        .saturating_add(group_chats_bytes)
        .saturating_add(memory_backends_bytes)
        .saturating_add(memory_banks_bytes)
        .saturating_add(index_bytes);
    let mut categories = Vec::with_capacity(defs.len() + 3);
    for (idx, (key, label, path, clearable)) in defs.into_iter().enumerate() {
        let (size_bytes, file_count) = dir_stats(&path);
        total_bytes = total_bytes.saturating_add(size_bytes);
        categories.push(StorageCategoryItem {
            key: key.to_owned(),
            label: label.to_owned(),
            size_bytes,
            file_count,
            clearable,
        });
        if idx == 0 {
            categories.push(StorageCategoryItem {
                key: "chats".to_owned(),
                label: "对话记录".to_owned(),
                size_bytes: chats_bytes.saturating_add(group_chats_bytes),
                file_count: chats_count.saturating_add(group_chats_count),
                clearable: false,
            });
        } else if idx == 3 {
            categories.push(StorageCategoryItem {
                key: "memory".to_owned(),
                label: "长期记忆".to_owned(),
                size_bytes: memory_backends_bytes.saturating_add(memory_banks_bytes),
                file_count: memory_backends_count.saturating_add(memory_banks_count),
                clearable: false,
            });
        } else if idx == 5 {
            categories.push(StorageCategoryItem {
                key: "index_db".to_owned(),
                label: "本地索引".to_owned(),
                size_bytes: index_bytes,
                file_count: index_count,
                clearable: false,
            });
        }
    }

    let mut largest_chats = Vec::new();
    let chats_root = vault.join("chats");
    if let Ok(rd) = fs::read_dir(&chats_root) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let chat_id = entry.file_name().to_string_lossy().into_owned();
            if chat_id.starts_with('.') {
                continue;
            }
            let p = entry.path();
            let (size_bytes, _) = dir_stats(&p);
            let meta = fs::read_to_string(p.join("meta.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<ChatMeta>(&s).ok());
            largest_chats.push(LargestChatItem {
                title: meta
                    .as_ref()
                    .map(|m| m.data.title.clone())
                    .unwrap_or_else(|| chat_id.clone()),
                character_id: meta
                    .as_ref()
                    .map(|m| m.data.character_id.clone())
                    .unwrap_or_default(),
                chat_id,
                size_bytes,
            });
        }
    }
    let group_chats_root = vault.join("group_chats");
    if let Ok(rd) = fs::read_dir(&group_chats_root) {
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let group_id = entry.file_name().to_string_lossy().into_owned();
            if group_id.starts_with('.') {
                continue;
            }
            let p = entry.path();
            let (size_bytes, _) = dir_stats(&p);
            let meta = fs::read_to_string(p.join("meta.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<GroupChatMeta>(&s).ok());
            let primary_char_id = meta
                .as_ref()
                .and_then(|m| primary_group_member_id(&m.data.members).map(str::to_owned))
                .unwrap_or_default();
            largest_chats.push(LargestChatItem {
                title: meta
                    .as_ref()
                    .map(|m| m.data.title.clone())
                    .unwrap_or_else(|| group_id.clone()),
                character_id: primary_char_id,
                chat_id: group_id,
                size_bytes,
            });
        }
    }
    largest_chats.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    largest_chats.truncate(20);

    let orphans = find_orphan_blobs(vault);
    let orphan_blob_count = orphans.len() as u64;
    let orphan_blob_bytes = orphans.iter().map(|(_, _, s)| *s).sum();

    Ok(StorageReport {
        total_bytes,
        categories,
        largest_chats,
        orphan_blob_count,
        orphan_blob_bytes,
    })
}

/// Clears a non-authoritative local cache directory.
pub fn clear_cache(local_root: &Path, kind: CacheKind) -> Result<u64, DuskError> {
    let dir = match kind {
        CacheKind::Thumbnails => local_root.join("thumbnails"),
        CacheKind::Updates => local_root.join("updates"),
        CacheKind::Avatars => local_root.join("cache").join("avatars"),
    };
    let (bytes, _) = dir_stats(&dir);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|err| {
            DuskError::new(
                DuskErrorCode::IoFailure,
                "error.storage.cache_clear_failed",
                format!("failed to clear cache directory: {err}"),
                false,
            )
        })?;
    }
    Ok(bytes)
}

/// Runs `VACUUM` on the rebuildable `local/index.db` SQLite index.
pub fn vacuum_index(storage: &StorageEngine) -> Result<u64, DuskError> {
    let (before, _) = index_db_total_stats(storage.local_root());
    storage.vacuum_index_db()?;
    let (after, _) = index_db_total_stats(storage.local_root());
    Ok(before.saturating_sub(after))
}

/// Dry-runs or executes garbage collection of unreferenced blobs under `vault/blobs/`.
pub fn gc_orphan_blobs(storage: &StorageEngine, dry_run: bool) -> Result<GcReport, DuskError> {
    if dry_run {
        let _vault_read = storage.read_vault()?;
        let orphans = find_orphan_blobs(storage.vault_root());
        let orphan_count = orphans.len() as u64;
        let freed_bytes = orphans.iter().map(|(_, _, s)| *s).sum();
        return Ok(GcReport {
            dry_run: true,
            orphan_count,
            freed_bytes,
        });
    }

    let _vault_write = storage.write_vault()?;
    let orphans = find_orphan_blobs(storage.vault_root());
    let mut removed_count = 0u64;
    let mut freed_bytes = 0u64;
    for (_, path, size) in orphans {
        if fs::remove_file(&path).is_ok() {
            removed_count = removed_count.saturating_add(1);
            freed_bytes = freed_bytes.saturating_add(size);
        }
    }
    Ok(GcReport {
        dry_run: false,
        orphan_count: removed_count,
        freed_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Character, CharacterData, EntityMeta};
    use crate::storage::blobs::put_blob;
    use jiff::Timestamp;

    #[test]
    fn orphan_gc_protects_tombstones_and_conflicts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage =
            StorageEngine::open(dir.path().join("vault"), dir.path().join("local")).unwrap();

        let live_ref = put_blob(storage.vault_root(), b"live", "png").unwrap();
        let conflict_ref = put_blob(storage.vault_root(), b"conflict", "png").unwrap();
        let _orphan_ref = put_blob(storage.vault_root(), b"orphan", "png").unwrap();

        let mut ch = Character {
            meta: EntityMeta::new("c1", "1000-0000-dev", Timestamp::UNIX_EPOCH, "sha256:x"),
            data: CharacterData {
                name: "Test".to_owned(),
                avatar_blob: Some(live_ref),
                ..CharacterData::default()
            },
        };
        let _ = ch
            .mark_deleted("1001-0000-dev", Timestamp::UNIX_EPOCH)
            .unwrap();
        storage.save_character(&ch).unwrap();

        let conflict_path = storage
            .vault_root()
            .join(DIR_CONFLICTS)
            .join("character_c2.conflict.json");
        fs::write(
            conflict_path,
            format!("{{\"avatar_blob\":\"{conflict_ref}\"}}"),
        )
        .unwrap();

        let dry = gc_orphan_blobs(&storage, true).unwrap();
        assert_eq!(dry.orphan_count, 1);

        let real = gc_orphan_blobs(&storage, false).unwrap();
        assert_eq!(real.orphan_count, 1);

        let after = gc_orphan_blobs(&storage, true).unwrap();
        assert_eq!(after.orphan_count, 0);
    }
}
