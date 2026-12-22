//! Comprehensive integration tests for Character Card V1/V2/V3 (PNG & JSON),
//! `.charx` ZIP container import (including path traversal & Zip Bomb defenses),
//! and standalone Lorebook JSON codecs.
//!
//! All PNG and ZIP fixtures are generated programmatically in memory (zero third-party
//! copyrighted assets).

use std::io::{Cursor, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use dusk_core::domain::{DuskErrorCode, MessageRole, SelectiveLogic, WorldInfoPosition};
use dusk_core::formats::png_chunk::{
    extract_card_json_from_png, list_png_text_chunk_keywords, CHUNK_KEYWORD_CCV3,
    CHUNK_KEYWORD_CHARA, PNG_SIGNATURE,
};
use dusk_core::formats::{
    export_character_to_png, export_character_to_v2_json, export_character_to_v3_json,
    export_lorebook_to_json, import_character_from_bytes, import_character_from_json_str,
    import_charx_bytes, import_charx_bytes_with_limits, import_lorebook_from_json_str,
    CharxImportLimits, ExportWarningCode, PngExportOptions, DUSK_CCV3_META_EXT_KEY,
};
use dusk_core::storage::StorageEngine;
use serde_json::{json, Value};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Programmatically creates a valid 2x2 RGBA PNG image.
fn make_sample_png(rgba: [u8; 4]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .unwrap_or_else(|e| panic!("write_header failed: {e}"));
        let mut pixels = Vec::with_capacity(16);
        for _ in 0..4 {
            pixels.extend_from_slice(&rgba);
        }
        writer
            .write_image_data(&pixels)
            .unwrap_or_else(|e| panic!("write_image_data failed: {e}"));
    }
    buf
}

fn crc32_ieee(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = 0xEDB8_8320u32 ^ (crc >> 1);
            } else {
                crc >>= 1;
            }
        }
    }
    crc ^ 0xFFFF_FFFFu32
}

fn build_raw_chunk(chunk_type: [u8; 4], data: &[u8]) -> Vec<u8> {
    let crc = crc32_ieee(&chunk_type, data);
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

/// Inserts an arbitrary raw chunk immediately before `IEND` (i.e. AFTER `IDAT`).
fn inject_chunk_before_iend(base_png: &[u8], raw_chunk: &[u8]) -> Vec<u8> {
    assert!(base_png.len() >= 20 && base_png.starts_with(&PNG_SIGNATURE));
    let iend_offset = base_png.len() - 12;
    assert_eq!(&base_png[iend_offset + 4..iend_offset + 8], b"IEND");
    let mut out = Vec::with_capacity(base_png.len() + raw_chunk.len());
    out.extend_from_slice(&base_png[..iend_offset]);
    out.extend_from_slice(raw_chunk);
    out.extend_from_slice(&base_png[iend_offset..]);
    out
}

fn make_text_chunk(keyword: &str, payload: &str) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(keyword.as_bytes());
    data.push(0);
    data.extend_from_slice(payload.as_bytes());
    build_raw_chunk(*b"tEXt", &data)
}

fn make_uncompressed_itxt_chunk(keyword: &str, payload: &str) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(keyword.as_bytes());
    data.push(0); // NUL after keyword
    data.push(0); // compression_flag = 0 (uncompressed)
    data.push(0); // compression_method = 0
    data.push(0); // empty language tag
    data.push(0); // empty translated keyword
    data.extend_from_slice(payload.as_bytes());
    build_raw_chunk(*b"iTXt", &data)
}

fn decode_png_pixels(png_bytes: &[u8]) -> Vec<u8> {
    let decoder = png::Decoder::new(Cursor::new(png_bytes));
    let mut reader = decoder
        .read_info()
        .unwrap_or_else(|e| panic!("read_info failed: {e}"));
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .unwrap_or_else(|e| panic!("next_frame failed: {e}"));
    buf[..info.buffer_size()].to_vec()
}

fn sample_v2_card_json() -> Value {
    json!({
        "spec": "chara_card_v2",
        "spec_version": "2.0",
        "data": {
            "name": "Seraphina",
            "description": "Keeper of the dusk lantern.",
            "personality": "Calm, observant, gently humorous",
            "scenario": "A quiet harbor tavern at twilight.",
            "first_mes": "Welcome to DuskTavern, {{user}}.",
            "mes_example": "<START>\n{{user}}: Good evening.\n{{char}}: The lantern is lit.",
            "creator_notes": "Community test card",
            "system_prompt": "Stay in character.",
            "post_history_instructions": "Keep responses vivid.",
            "alternate_greetings": ["Care for warm tea?", "The tide is coming in."],
            "tags": ["tavern", "fantasy", "暮光"],
            "creator": "ChenDusk",
            "character_version": "1.2",
            "character_book": {
                "name": "Harbor Lore",
                "description": "Background lore for the harbor.",
                "scan_depth": 6,
                "token_budget": 1024,
                "recursive_scanning": false,
                "extensions": { "book_vendor": { "v": 1 } },
                "entries": [
                    {
                        "id": 7,
                        "keys": ["lantern", "灯塔"],
                        "secondary_keys": ["harbor"],
                        "comment": "Lantern Legend",
                        "name": "Lantern Legend",
                        "content": "The dusk lantern burns with teal flame.",
                        "constant": false,
                        "selective": true,
                        "insertion_order": 50,
                        "enabled": true,
                        "position": "after_char",
                        "case_sensitive": true,
                        "priority": 25,
                        "extensions": { "entry_flag": true }
                    }
                ]
            },
            "extensions": {
                "talkativeness": "0.65",
                "fav": true,
                "nested_plugin": {
                    "nums": [1, 2.5, -3],
                    "nullable": null,
                    "cjk": "暮光酒馆测试"
                }
            }
        }
    })
}

fn sample_v3_card_json() -> Value {
    let inline_png = make_sample_png([10, 200, 180, 255]);
    let inline_data_uri = format!("data:image/png;base64,{}", STANDARD.encode(&inline_png));
    json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "Lyra",
            "nickname": "Moonweaver",
            "description": "Astronomer of the teal sea.",
            "personality": "Curious and sharp-witted",
            "scenario": "Observatory above the cliffs.",
            "first_mes": "The stars aligned earlier than expected, {{user}}.",
            "mes_example": "<START>\n{{char}}: Look through the lens.",
            "creator_notes": "V3 full fixture",
            "creator_notes_multilingual": {
                "en": "V3 full fixture",
                "zh": "V3 完整测试卡"
            },
            "system_prompt": "Write in rich prose.",
            "post_history_instructions": "Maintain consistent atmosphere.",
            "alternate_greetings": ["Another clear night."],
            "group_only_greetings": ["Everyone, gather around the telescope!"],
            "tags": ["v3", "astronomy"],
            "creator": "DuskTeam",
            "character_version": "3.0.1",
            "source": ["https://example.invalid/cards/lyra"],
            "creation_date": 1_735_000_000,
            "modification_date": 1_735_086_400,
            "assets": [
                {
                    "type": "icon",
                    "uri": "ccdefault:",
                    "name": "main",
                    "ext": "png"
                },
                {
                    "type": "emotion",
                    "uri": inline_data_uri,
                    "name": "smile",
                    "ext": "png"
                },
                {
                    "type": "background",
                    "uri": "https://example.invalid/bg.webp",
                    "name": "observatory",
                    "ext": "webp"
                }
            ],
            "character_book": {
                "name": "Star Charts",
                "description": "Celestial notes",
                "scan_depth": 5,
                "token_budget": 1500,
                "recursive_scanning": true,
                "extensions": { "v3_book_ext": "keep_me" },
                "entries": [
                    {
                        "id": 1,
                        "keys": ["star", "constellation"],
                        "secondary_keys": [],
                        "comment": "Telescope Rule",
                        "name": "Telescope Rule",
                        "content": "@@depth 2\n@@role system\nThe great brass telescope reveals hidden nebulae.",
                        "constant": false,
                        "selective": false,
                        "insertion_order": 100,
                        "enabled": true,
                        "position": "before_char",
                        "case_sensitive": false,
                        "use_regex": true,
                        "priority": 10,
                        "extensions": { "decorator_hint": 42 }
                    }
                ]
            },
            "extensions": {
                "custom_ns": {
                    "deep": { "flag": true, "label": "星海" }
                }
            }
        }
    })
}

fn build_zip_bytes(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        for &(name, data, unix_mode) in entries {
            let mut opts =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            if let Some(mode) = unix_mode {
                opts = opts.unix_permissions(mode);
            }
            writer
                .start_file(name, opts)
                .unwrap_or_else(|e| panic!("start_file '{name}' failed: {e}"));
            writer
                .write_all(data)
                .unwrap_or_else(|e| panic!("write_all '{name}' failed: {e}"));
        }
        writer
            .finish()
            .unwrap_or_else(|e| panic!("zip finish failed: {e}"));
    }
    cursor.into_inner()
}

/// Replaces every exact occurrence of `needle` with same-length `replacement` in raw ZIP bytes.
/// Since filenames are not covered by file-data CRC32, this reliably crafts hostile ZIP paths
/// (such as `../evil.txt`) for security tests without relying on `ZipWriter` permitting `..`.
fn patch_same_len_bytes(buf: &mut [u8], needle: &[u8], replacement: &[u8]) -> usize {
    assert_eq!(needle.len(), replacement.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i + needle.len() <= buf.len() {
        if &buf[i..i + needle.len()] == needle {
            buf[i..i + needle.len()].copy_from_slice(replacement);
            count += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    count
}

#[test]
fn import_v2_single_chunk_png_extracts_character_book_avatar_and_extensions() {
    let base_png = make_sample_png([0, 170, 150, 255]);
    let v2_json_str = serde_json::to_string(&sample_v2_card_json())
        .unwrap_or_else(|e| panic!("serialize v2 failed: {e}"));
    let chunk = make_text_chunk(
        CHUNK_KEYWORD_CHARA,
        &STANDARD.encode(v2_json_str.as_bytes()),
    );
    let png_bytes = inject_chunk_before_iend(&base_png, &chunk);

    let bundle = import_character_from_bytes("seraphina.png", &png_bytes)
        .unwrap_or_else(|e| panic!("import v2 png failed: {e}"));

    assert_eq!(bundle.character.name, "Seraphina");
    assert_eq!(bundle.character.source_spec, "chara_card_v2");
    assert_eq!(bundle.character.tags, vec!["tavern", "fantasy", "暮光"]);
    assert_eq!(
        bundle.character.extensions.get("talkativeness"),
        Some(&json!("0.65"))
    );
    assert_eq!(
        bundle.character.extensions["nested_plugin"]["cjk"],
        json!("暮光酒馆测试")
    );
    assert!(bundle.character.avatar_blob.is_some());
    assert_eq!(bundle.raw_blobs.len(), 1);
    assert_eq!(bundle.raw_blobs[0].bytes, png_bytes);
    assert_eq!(
        bundle.character.avatar_blob.as_deref(),
        Some(bundle.raw_blobs[0].blob_path.as_str())
    );

    let wi = bundle
        .embedded_world_info
        .unwrap_or_else(|| panic!("expected embedded world info"));
    assert_eq!(wi.name, "Harbor Lore");
    assert_eq!(wi.scan_depth, 6);
    assert_eq!(wi.token_budget, 1024);
    assert_eq!(wi.entries.len(), 1);
    assert_eq!(wi.entries[0].uid, "7");
    assert_eq!(wi.entries[0].position, WorldInfoPosition::AfterChar);
    assert_eq!(wi.entries[0].order, 50);
    assert_eq!(wi.entries[0].priority, 25);
    assert!(wi.entries[0].case_sensitive);
    assert_eq!(wi.entries[0].extensions["entry_flag"], json!(true));
}

#[test]
fn import_png_enforces_ccv3_over_chara_precedence_and_rejects_corrupt_ccv3() {
    let base_png = make_sample_png([20, 40, 60, 255]);
    let v2_str = serde_json::to_string(&sample_v2_card_json())
        .unwrap_or_else(|e| panic!("serialize v2 failed: {e}"));
    let v3_str = serde_json::to_string(&sample_v3_card_json())
        .unwrap_or_else(|e| panic!("serialize v3 failed: {e}"));

    // Place `chara` BEFORE `ccv3` (both after IDAT) to verify `ccv3` still wins regardless of order.
    let with_chara = inject_chunk_before_iend(
        &base_png,
        &make_text_chunk(CHUNK_KEYWORD_CHARA, &STANDARD.encode(v2_str.as_bytes())),
    );
    let dual_png = inject_chunk_before_iend(
        &with_chara,
        &make_text_chunk(CHUNK_KEYWORD_CCV3, &STANDARD.encode(v3_str.as_bytes())),
    );

    let extracted =
        extract_card_json_from_png(&dual_png).unwrap_or_else(|e| panic!("extract failed: {e}"));
    assert_eq!(extracted.chunk_keyword, CHUNK_KEYWORD_CCV3);
    assert!(!extracted.from_itxt);

    let bundle = import_character_from_bytes("dual.png", &dual_png)
        .unwrap_or_else(|e| panic!("import dual png failed: {e}"));
    assert_eq!(bundle.character.name, "Lyra");
    assert_eq!(bundle.character.nickname.as_deref(), Some("Moonweaver"));
    assert_eq!(bundle.character.source_spec, "chara_card_v3");
    assert_eq!(
        bundle.character.group_only_greetings,
        vec!["Everyone, gather around the telescope!"]
    );
    // Primary PNG avatar + inline data: URI smile emotion asset.
    assert_eq!(bundle.raw_blobs.len(), 2);
    // External https:// background must produce a security warning and NOT perform network IO.
    assert!(bundle
        .warnings
        .iter()
        .any(|w| w.contains("https://example.invalid/bg.webp")));

    // If `ccv3` exists but is corrupt, do NOT silently fall back to `chara`.
    let corrupt_dual = inject_chunk_before_iend(
        &with_chara,
        &make_text_chunk(CHUNK_KEYWORD_CCV3, "!!!NOT-VALID-BASE64!!!"),
    );
    let err = match import_character_from_bytes("corrupt_dual.png", &corrupt_dual) {
        Ok(_) => panic!("expected error when ccv3 chunk is corrupted"),
        Err(err) => err,
    };
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);
}

#[test]
fn import_png_supports_uncompressed_and_compressed_itxt_fallback() {
    let base_png = make_sample_png([12, 34, 56, 255]);
    let v2_str = serde_json::to_string(&sample_v2_card_json())
        .unwrap_or_else(|e| panic!("serialize v2 failed: {e}"));
    let b64 = STANDARD.encode(v2_str.as_bytes());

    // 1. Uncompressed iTXt after IDAT.
    let uncompressed_png =
        inject_chunk_before_iend(&base_png, &make_uncompressed_itxt_chunk("chara", &b64));
    let extracted = extract_card_json_from_png(&uncompressed_png)
        .unwrap_or_else(|e| panic!("extract uncompressed iTXt failed: {e}"));
    assert!(extracted.from_itxt);
    assert_eq!(extracted.chunk_keyword, "chara");
    let bundle = import_character_from_bytes("itxt.png", &uncompressed_png)
        .unwrap_or_else(|e| panic!("import uncompressed iTXt failed: {e}"));
    assert_eq!(bundle.character.name, "Seraphina");

    // 2. Compressed iTXt placed AFTER IDAT via `png::Writer::write_itxt_chunk`.
    let mut compressed_png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut compressed_png, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .unwrap_or_else(|e| panic!("write_header failed: {e}"));
        writer
            .write_image_data(&[255u8; 16])
            .unwrap_or_else(|e| panic!("write_image_data failed: {e}"));
        let mut chunk = png::text_metadata::ITXtChunk::new("ccv3".to_string(), b64);
        chunk
            .compress_text()
            .unwrap_or_else(|e| panic!("compress_text failed: {e}"));
        writer
            .write_itxt_chunk(&chunk)
            .unwrap_or_else(|e| panic!("write_itxt_chunk failed: {e}"));
        writer
            .finish()
            .unwrap_or_else(|e| panic!("writer.finish failed: {e}"));
    }
    let extracted_itxt = extract_card_json_from_png(&compressed_png)
        .unwrap_or_else(|e| panic!("extract compressed iTXt failed: {e}"));
    assert!(extracted_itxt.from_itxt);
    assert_eq!(extracted_itxt.chunk_keyword, "ccv3");
    let compressed_bundle = import_character_from_bytes("compressed_itxt.png", &compressed_png)
        .unwrap_or_else(|e| panic!("import compressed iTXt failed: {e}"));
    assert_eq!(compressed_bundle.character.name, "Seraphina");
}

#[test]
fn dual_chunk_png_export_writes_valid_v3_and_strict_v2_backfill_with_warnings() {
    let base_png = make_sample_png([9, 130, 120, 255]);
    // Preserve an unrelated custom PNG tEXt chunk to verify non-card metadata survives export.
    let base_with_author =
        inject_chunk_before_iend(&base_png, &make_text_chunk("Author", "DuskArtist"));
    let orig_pixels = decode_png_pixels(&base_with_author);

    let v3_str = serde_json::to_string(&sample_v3_card_json())
        .unwrap_or_else(|e| panic!("serialize v3 failed: {e}"));
    let imported = import_character_from_json_str(&v3_str)
        .unwrap_or_else(|e| panic!("import v3 json failed: {e}"));

    let exported = export_character_to_png(
        &imported.character,
        imported.embedded_world_info.as_ref(),
        &base_with_author,
        PngExportOptions {
            write_v2_backfill_chunk: true,
        },
    )
    .unwrap_or_else(|e| panic!("export dual png failed: {e}"));

    assert!(exported.wrote_v2_backfill);
    assert_eq!(decode_png_pixels(&exported.png_bytes), orig_pixels);

    let keywords = list_png_text_chunk_keywords(&exported.png_bytes)
        .unwrap_or_else(|e| panic!("list chunks failed: {e}"));
    assert_eq!(
        keywords.iter().filter(|(_, kw)| kw == "ccv3").count(),
        1,
        "expected exactly one ccv3 chunk"
    );
    assert_eq!(
        keywords.iter().filter(|(_, kw)| kw == "chara").count(),
        1,
        "expected exactly one chara chunk"
    );
    assert!(
        keywords.iter().any(|(_, kw)| kw == "Author"),
        "unrelated tEXt chunk must be preserved"
    );

    // Check every expected V3 -> V2 downgrade warning was emitted.
    let codes: Vec<ExportWarningCode> = exported
        .structured_warnings
        .iter()
        .map(|w| w.code)
        .collect();
    assert!(codes.contains(&ExportWarningCode::V3NicknameDropped));
    assert!(codes.contains(&ExportWarningCode::V3GroupOnlyGreetingsDropped));
    assert!(codes.contains(&ExportWarningCode::V3AssetsDropped));
    assert!(codes.contains(&ExportWarningCode::V3TimestampsDropped));
    assert!(codes.contains(&ExportWarningCode::V3MultilingualNotesDropped));
    assert!(codes.contains(&ExportWarningCode::V3SourceDropped));
    assert!(codes.contains(&ExportWarningCode::V3WorldInfoDecoratorsDropped));
    assert!(codes.contains(&ExportWarningCode::V3WorldInfoUseRegexDropped));
    assert_eq!(exported.warnings.len(), exported.structured_warnings.len());

    // Re-importing exported PNG reads `ccv3` losslessly.
    let reimported = import_character_from_bytes("lyra_export.png", &exported.png_bytes)
        .unwrap_or_else(|e| panic!("reimport exported png failed: {e}"));
    assert_eq!(reimported.character.name, "Lyra");
    assert_eq!(reimported.character.nickname.as_deref(), Some("Moonweaver"));
    assert_eq!(
        reimported.character.group_only_greetings,
        vec!["Everyone, gather around the telescope!"]
    );
    assert_eq!(
        reimported.character.extensions["custom_ns"]["deep"]["label"],
        json!("星海")
    );

    // Inspect raw V3 JSON: internal staging key MUST NOT leak into `data.extensions`.
    let raw_v3_json =
        export_character_to_v3_json(&imported.character, imported.embedded_world_info.as_ref())
            .unwrap_or_else(|e| panic!("export v3 json failed: {e}"));
    let v3_val: Value =
        serde_json::from_str(&raw_v3_json).unwrap_or_else(|e| panic!("parse v3 json failed: {e}"));
    assert_eq!(v3_val["spec"], json!("chara_card_v3"));
    assert_eq!(v3_val["spec_version"], json!("3.0"));
    assert_eq!(v3_val["data"]["creation_date"], json!(1_735_000_000));
    assert_eq!(v3_val["data"]["modification_date"], json!(1_735_086_400));
    assert_eq!(
        v3_val["data"]["creator_notes_multilingual"]["zh"],
        json!("V3 完整测试卡")
    );
    assert!(v3_val["data"]["extensions"]
        .get(DUSK_CCV3_META_EXT_KEY)
        .is_none());

    // Inspect raw V2 backfill JSON: strictly V2-compliant, zero V3-only keys.
    let (raw_v2_json, _) =
        export_character_to_v2_json(&imported.character, imported.embedded_world_info.as_ref())
            .unwrap_or_else(|e| panic!("export v2 json failed: {e}"));
    let v2_val: Value =
        serde_json::from_str(&raw_v2_json).unwrap_or_else(|e| panic!("parse v2 json failed: {e}"));
    assert_eq!(v2_val["spec"], json!("chara_card_v2"));
    assert_eq!(v2_val["spec_version"], json!("2.0"));
    let v2_data = v2_val["data"]
        .as_object()
        .unwrap_or_else(|| panic!("v2 data must be object"));
    assert!(!v2_data.contains_key("nickname"));
    assert!(!v2_data.contains_key("group_only_greetings"));
    assert!(!v2_data.contains_key("assets"));
    assert!(!v2_data.contains_key("creation_date"));
    assert!(!v2_data.contains_key("modification_date"));
    assert!(!v2_data.contains_key("creator_notes_multilingual"));
    assert!(!v2_data.contains_key("source"));
    assert!(v2_val["data"]["extensions"]
        .get(DUSK_CCV3_META_EXT_KEY)
        .is_none());
    assert_eq!(
        v2_val["data"]["extensions"]["custom_ns"]["deep"]["label"],
        json!("星海")
    );
    assert!(v2_val["data"]["character_book"]["entries"][0]
        .get("use_regex")
        .is_none());

    // Re-exporting an already exported PNG multiple times must NEVER stack duplicate chunks.
    let exported_twice = export_character_to_png(
        &reimported.character,
        reimported.embedded_world_info.as_ref(),
        &exported.png_bytes,
        PngExportOptions::default(),
    )
    .unwrap_or_else(|e| panic!("second export failed: {e}"));
    let kw2 = list_png_text_chunk_keywords(&exported_twice.png_bytes)
        .unwrap_or_else(|e| panic!("list chunks 2 failed: {e}"));
    assert_eq!(kw2.iter().filter(|(_, kw)| kw == "ccv3").count(), 1);
    assert_eq!(kw2.iter().filter(|(_, kw)| kw == "chara").count(), 1);
}

#[test]
fn png_export_omits_chara_when_backfill_disabled_or_name_empty() {
    let base_png = make_sample_png([100, 100, 100, 255]);
    let v3_str = serde_json::to_string(&sample_v3_card_json())
        .unwrap_or_else(|e| panic!("serialize v3 failed: {e}"));
    let mut imported =
        import_character_from_json_str(&v3_str).unwrap_or_else(|e| panic!("import v3 failed: {e}"));

    // 1. Backfill explicitly disabled -> only `ccv3` written, no warnings.
    let v3_only = export_character_to_png(
        &imported.character,
        imported.embedded_world_info.as_ref(),
        &base_png,
        PngExportOptions {
            write_v2_backfill_chunk: false,
        },
    )
    .unwrap_or_else(|e| panic!("export v3-only failed: {e}"));
    assert!(!v3_only.wrote_v2_backfill);
    assert!(v3_only.warnings.is_empty());
    let kws = list_png_text_chunk_keywords(&v3_only.png_bytes)
        .unwrap_or_else(|e| panic!("list chunks failed: {e}"));
    assert_eq!(kws, vec![("tEXt".to_string(), "ccv3".to_string())]);

    // 2. Empty name with backfill enabled -> omits `chara` with `V2BackfillOmitted` warning.
    imported.character.name = "   ".to_string();
    let omitted = export_character_to_png(
        &imported.character,
        None,
        &base_png,
        PngExportOptions {
            write_v2_backfill_chunk: true,
        },
    )
    .unwrap_or_else(|e| panic!("export empty-name failed: {e}"));
    assert!(!omitted.wrote_v2_backfill);
    assert_eq!(omitted.structured_warnings.len(), 1);
    assert_eq!(
        omitted.structured_warnings[0].code,
        ExportWarningCode::V2BackfillOmitted
    );
}

#[test]
fn round_trip_edit_preserves_unknown_extensions_losslessly() {
    let base_png = make_sample_png([50, 180, 170, 255]);
    let orig_v2 = sample_v2_card_json();
    let orig_extensions = orig_v2["data"]["extensions"].clone();

    let mut bundle = import_character_from_bytes(
        "card.json",
        serde_json::to_string(&orig_v2)
            .unwrap_or_else(|e| panic!("serialize failed: {e}"))
            .as_bytes(),
    )
    .unwrap_or_else(|e| panic!("import json failed: {e}"));

    // User edits description, then re-exports to PNG and re-imports.
    bundle.character.description = "Edited description after round-trip.".to_string();
    let exported = export_character_to_png(
        &bundle.character,
        bundle.embedded_world_info.as_ref(),
        &base_png,
        PngExportOptions::default(),
    )
    .unwrap_or_else(|e| panic!("export png failed: {e}"));
    // Pure V2 card without V3-only fields should emit zero downgrade warnings!
    assert!(
        exported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        exported.warnings
    );

    let reimported = import_character_from_bytes("edited.png", &exported.png_bytes)
        .unwrap_or_else(|e| panic!("reimport failed: {e}"));
    assert_eq!(
        reimported.character.description,
        "Edited description after round-trip."
    );
    assert_eq!(
        Value::Object(reimported.character.extensions),
        orig_extensions
    );
}

#[test]
fn v1_flat_json_promotion_and_unsupported_spec_rejection() {
    let v1 = json!({
        "name": "Old Tavern Bard",
        "description": "Plays a wooden lute.",
        "personality": "Cheerful",
        "scenario": "A rainy night.",
        "first_mes": "Care for a ballad?",
        "mes_example": "<START>"
    });
    let bundle = import_character_from_bytes(
        "bard.json",
        serde_json::to_string(&v1)
            .unwrap_or_else(|e| panic!("serialize v1 failed: {e}"))
            .as_bytes(),
    )
    .unwrap_or_else(|e| panic!("import v1 failed: {e}"));
    assert_eq!(bundle.character.name, "Old Tavern Bard");
    assert_eq!(bundle.character.source_spec, "chara_card_v1");
    assert_eq!(bundle.character.first_mes, "Care for a ballad?");

    let future_v4 = json!({
        "spec": "chara_card_v4",
        "spec_version": "4.0",
        "data": { "name": "Future" }
    });
    let err = match import_character_from_json_str(
        &serde_json::to_string(&future_v4).unwrap_or_else(|e| panic!("serialize v4 failed: {e}")),
    ) {
        Ok(_) => panic!("expected FormatUnsupported for chara_card_v4"),
        Err(err) => err,
    };
    assert_eq!(err.code, DuskErrorCode::FormatUnsupported);
}

#[test]
fn import_charx_extracts_card_and_assets_matching_storage_blobs() {
    let main_icon = make_sample_png([1, 180, 160, 255]);
    let happy_sprite = make_sample_png([250, 220, 40, 255]);

    let card_json = json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "Aurelia",
            "nickname": "Auri",
            "description": "Archivist of the twilight library.",
            "first_mes": "Which volume do you seek?",
            "group_only_greetings": ["Quiet in the library, everyone."],
            "tags": ["charx", "library"],
            "assets": [
                {
                    "type": "icon",
                    "uri": "embeded://assets/icon/images/main.png",
                    "name": "main",
                    "ext": "png"
                },
                {
                    "type": "emotion",
                    "uri": "embedded://assets/emotion/images/happy.png",
                    "name": "happy",
                    "ext": "png"
                },
                {
                    "type": "emotion",
                    "uri": "embeded://assets/emotion/images/happy.png",
                    "name": "happy_alias",
                    "ext": "png"
                }
            ],
            "extensions": {
                "charx_meta": { "author_id": 99 }
            }
        }
    });
    let card_bytes = serde_json::to_vec(&card_json)
        .unwrap_or_else(|e| panic!("serialize charx card.json failed: {e}"));

    let zip_bytes = build_zip_bytes(&[
        ("card.json", &card_bytes, None),
        ("assets/icon/images/main.png", &main_icon, None),
        ("assets/emotion/images/happy.png", &happy_sprite, None),
    ]);

    let bundle = import_character_from_bytes("aurelia.charx", &zip_bytes)
        .unwrap_or_else(|e| panic!("import .charx failed: {e}"));

    assert_eq!(bundle.character.name, "Aurelia");
    assert_eq!(bundle.character.nickname.as_deref(), Some("Auri"));
    assert_eq!(bundle.character.assets.len(), 3);
    // Two unique binary payloads (happy_alias deduplicates the blob bytes).
    assert_eq!(bundle.raw_blobs.len(), 2);
    assert!(bundle.character.avatar_blob.is_some());
    assert_eq!(
        bundle.character.extensions["charx_meta"]["author_id"],
        json!(99)
    );

    // Verify every extracted blob_path matches `StorageEngine::put_blob` deterministically.
    let tmp = TempDir::new().unwrap_or_else(|e| panic!("tempdir failed: {e}"));
    let engine = StorageEngine::open(tmp.path().join("vault"), tmp.path().join("local"))
        .unwrap_or_else(|e| panic!("storage open failed: {e}"));
    for blob in &bundle.raw_blobs {
        let stored_path = engine
            .put_blob(&blob.bytes, &blob.ext)
            .unwrap_or_else(|e| panic!("put_blob failed: {e}"));
        assert_eq!(stored_path, blob.blob_path);
        let read_back = engine
            .get_blob(&stored_path)
            .unwrap_or_else(|e| panic!("get_blob failed: {e}"));
        assert_eq!(read_back, blob.bytes);
    }
    let avatar_path = bundle
        .character
        .avatar_blob
        .as_deref()
        .unwrap_or_else(|| panic!("expected avatar_blob"));
    assert_eq!(
        engine
            .get_blob(avatar_path)
            .unwrap_or_else(|e| panic!("get avatar blob failed: {e}")),
        main_icon
    );
}

#[test]
fn charx_rejects_path_traversal_backslashes_symlinks_and_evil_uris() {
    let minimal_card = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": { "name": "SafeCard" }
    }))
    .unwrap_or_else(|e| panic!("serialize minimal card failed: {e}"));

    // 1. Hostile ZIP entry with `../evil.txt` (patched in both local & central directory headers).
    let mut traversal_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("aa/evil.txt", b"pwned", None),
    ]);
    let patched = patch_same_len_bytes(&mut traversal_zip, b"aa/evil.txt", b"../evil.txt");
    assert_eq!(patched, 2, "expected both local and central header patched");
    let err = match import_charx_bytes(&traversal_zip) {
        Ok(_) => panic!("expected path traversal rejection"),
        Err(err) => err,
    };
    assert_eq!(err.code, DuskErrorCode::InvalidInput);
    assert_eq!(err.message_key, "error.formats.charx_path_traversal");

    // 2. Hostile ZIP entry with backslash separator.
    let mut backslash_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("assets/icon/a.png", b"png", None),
    ]);
    let patched_bs = patch_same_len_bytes(
        &mut backslash_zip,
        b"assets/icon/a.png",
        b"assets\\icon\\a.png",
    );
    assert_eq!(patched_bs, 2);
    let err_bs = match import_charx_bytes(&backslash_zip) {
        Ok(_) => panic!("expected backslash rejection"),
        Err(err) => err,
    };
    assert_eq!(err_bs.code, DuskErrorCode::InvalidInput);

    // 3. Symlink entry inside ZIP.
    let symlink_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("assets/link.png", b"/etc/passwd", Some(0o120_777)),
    ]);
    let err_sym = match import_charx_bytes(&symlink_zip) {
        Ok(_) => panic!("expected symlink rejection"),
        Err(err) => err,
    };
    assert_eq!(err_sym.code, DuskErrorCode::InvalidInput);
    assert_eq!(err_sym.message_key, "error.formats.charx_symlink_forbidden");

    // 4. Hostile `embeded://../secret.png` and `embeded:///etc/passwd` inside `card.json`.
    for bad_uri in ["embeded://../secret.png", "embeded:///etc/passwd"] {
        let bad_card = serde_json::to_vec(&json!({
            "spec": "chara_card_v3",
            "spec_version": "3.0",
            "data": {
                "name": "EvilUri",
                "assets": [{
                    "type": "icon",
                    "uri": bad_uri,
                    "name": "main",
                    "ext": "png"
                }]
            }
        }))
        .unwrap_or_else(|e| panic!("serialize bad card failed: {e}"));
        let zip_bytes = build_zip_bytes(&[("card.json", &bad_card, None)]);
        let err_uri = match import_charx_bytes(&zip_bytes) {
            Ok(_) => panic!("expected URI path traversal rejection for {bad_uri}"),
            Err(err) => err,
        };
        assert_eq!(err_uri.code, DuskErrorCode::InvalidInput);
        assert_eq!(err_uri.message_key, "error.formats.charx_path_traversal");
    }
}

#[test]
fn charx_blocks_zip_bombs_including_spoofed_headers_and_unreferenced_entries() {
    let card_referencing_bomb = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "BombCard",
            "assets": [{
                "type": "icon",
                "uri": "embeded://assets/bomb.bin",
                "name": "main",
                "ext": "bin"
            }]
        }
    }))
    .unwrap_or_else(|e| panic!("serialize bomb card failed: {e}"));

    // 1. Default 32 MiB single-file limit: 33 MiB of zeros compresses to ~33 KiB via deflate.
    let bomb_33_mib = vec![0u8; 33 * 1024 * 1024];
    let default_limit_zip = build_zip_bytes(&[
        ("card.json", &card_referencing_bomb, None),
        ("assets/bomb.bin", &bomb_33_mib, None),
    ]);
    let err_default = match import_charx_bytes(&default_limit_zip) {
        Ok(_) => panic!("expected 33 MiB entry to be blocked by default 32 MiB limit"),
        Err(err) => err,
    };
    assert_eq!(err_default.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_default.message_key,
        "error.formats.charx_size_limit_exceeded"
    );

    // 2. Spoofed ZIP header `uncompressed_size` (claims 16 bytes, actually inflates to 256 KiB).
    // Verifies `Read::take(limit + 1)` catches the bomb even when ZIP metadata lies.
    let bomb_256_kib = vec![0u8; 256 * 1024];
    let mut spoofed_zip = build_zip_bytes(&[
        ("card.json", &card_referencing_bomb, None),
        ("assets/bomb.bin", &bomb_256_kib, None),
    ]);
    let real_size_le = (bomb_256_kib.len() as u32).to_le_bytes();
    let fake_size_le = 16u32.to_le_bytes();
    let patched_sizes = patch_same_len_bytes(&mut spoofed_zip, &real_size_le, &fake_size_le);
    assert!(
        patched_sizes >= 2,
        "expected both local and central header uncompressed_size to be spoofed"
    );
    let tight_limits = CharxImportLimits {
        max_single_file_bytes: 64 * 1024,
        max_total_bytes: 128 * 1024,
        max_card_json_bytes: 64 * 1024,
        max_entries: 64,
    };
    let err_spoofed = match import_charx_bytes_with_limits(&spoofed_zip, tight_limits) {
        Ok(_) => panic!("expected spoofed-header Zip Bomb to be blocked by Read::take"),
        Err(err) => err,
    };
    assert_eq!(err_spoofed.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_spoofed.message_key,
        "error.formats.charx_size_limit_exceeded"
    );

    // 3. Cumulative total limit exceeded across multiple smaller files (each under single-file cap).
    let minimal_card = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": { "name": "UnrefBomb" }
    }))
    .unwrap_or_else(|e| panic!("serialize minimal card failed: {e}"));
    let chunk_50_kib = vec![b'A'; 50 * 1024];
    let total_overflow_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("assets/part1.bin", &chunk_50_kib, None),
        ("assets/part2.bin", &chunk_50_kib, None),
        ("assets/part3.bin", &chunk_50_kib, None),
    ]);
    let err_total = match import_charx_bytes_with_limits(&total_overflow_zip, tight_limits) {
        Ok(_) => panic!("expected cumulative total-size bomb in unreferenced assets to be blocked"),
        Err(err) => err,
    };
    assert_eq!(err_total.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_total.message_key,
        "error.formats.charx_size_limit_exceeded"
    );
}

#[test]
fn standalone_lorebook_json_import_export_supports_map_and_array_round_trip() {
    let map_lorebook = json!({
        "name": "Twilight Codex",
        "description": "World rules",
        "scanDepth": 8,
        "tokenBudget": 2048,
        "recursiveScanning": true,
        "maxRecursionSteps": 5,
        "extensions": { "codex_v": 2 },
        "entries": {
            "10": {
                "uid": 10,
                "comment": "Second Entry",
                "disable": true,
                "constant": false,
                "key": ["moon"],
                "keysecondary": ["tide"],
                "selectiveLogic": 3,
                "content": "The moon pulls the silver tide.",
                "position": 4,
                "depth": 2,
                "role": 2,
                "order": 200,
                "priority": 15,
                "probability": 85,
                "caseSensitive": true,
                "matchWholeWords": true,
                "excludeRecursion": true,
                "preventRecursion": false,
                "sticky": 3,
                "cooldown": 2,
                "delay": 1,
                "extensions": { "custom_entry": "ten" }
            },
            "2": {
                "uid": 2,
                "name": "First Entry",
                "disable": false,
                "constant": true,
                "key": ["dusk"],
                "content": "Dusk falls softly.",
                "position": "before_char",
                "order": 50,
                "extensions": { "custom_entry": "two" }
            }
        }
    });

    let imported = import_lorebook_from_json_str(
        &serde_json::to_string(&map_lorebook)
            .unwrap_or_else(|e| panic!("serialize map lorebook failed: {e}")),
    )
    .unwrap_or_else(|e| panic!("import map lorebook failed: {e}"));

    assert_eq!(imported.name, "Twilight Codex");
    assert_eq!(imported.scan_depth, 8);
    assert_eq!(imported.token_budget, 2048);
    assert!(imported.recursive_scanning);
    assert_eq!(imported.max_recursion_steps, 5);
    assert_eq!(imported.entries.len(), 2);

    // Numeric key "2" must sort before "10".
    assert_eq!(imported.entries[0].uid, "2");
    assert!(imported.entries[0].enabled);
    assert!(imported.entries[0].constant);

    assert_eq!(imported.entries[1].uid, "10");
    assert!(!imported.entries[1].enabled);
    assert_eq!(imported.entries[1].selective_logic, SelectiveLogic::AndAll);
    assert_eq!(imported.entries[1].position, WorldInfoPosition::AtDepth);
    assert_eq!(imported.entries[1].depth, 2);
    assert_eq!(imported.entries[1].role, MessageRole::Assistant);
    assert_eq!(imported.entries[1].probability, 85);
    assert_eq!(imported.entries[1].sticky, 3);
    assert_eq!(imported.entries[1].cooldown, 2);
    assert_eq!(imported.entries[1].delay, 1);

    // Round-trip through standalone array-form export -> import.
    let exported_json = export_lorebook_to_json(&imported)
        .unwrap_or_else(|e| panic!("export lorebook failed: {e}"));
    let reimported = import_lorebook_from_json_str(&exported_json)
        .unwrap_or_else(|e| panic!("reimport lorebook failed: {e}"));
    assert_eq!(reimported, imported);
}
