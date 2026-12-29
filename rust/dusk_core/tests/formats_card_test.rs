//! Comprehensive integration tests for Character Card V1/V2/V3 (PNG & JSON),
//! `.charx` ZIP container import (including path traversal & Zip Bomb defenses),
//! and standalone Lorebook JSON codecs.
//!
//! All PNG and ZIP fixtures are generated programmatically in memory (zero third-party
//! copyrighted assets).

use std::io::{Cursor, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use dusk_core::domain::{
    CharacterAsset, CharacterData, DuskErrorCode, MessageRole, SelectiveLogic, WorldInfoData,
    WorldInfoEntry, WorldInfoPosition,
};
use dusk_core::formats::png_chunk::{
    extract_card_json_from_png, list_png_text_chunk_keywords, CHUNK_KEYWORD_CCV3,
    CHUNK_KEYWORD_CHARA, PNG_SIGNATURE,
};
use dusk_core::formats::{
    export_character_to_charx, export_character_to_png, export_character_to_v2_json,
    export_character_to_v3_json, export_lorebook_to_json, import_character_from_bytes,
    import_character_from_json_str, import_charx_bytes, import_charx_bytes_with_limits,
    import_lorebook_from_json_str, CharxImportLimits, ExportWarningCode, PngExportOptions,
    DUSK_CCV3_META_EXT_KEY,
};
use dusk_core::storage::StorageEngine;
use flate2::write::ZlibEncoder;
use flate2::Compression;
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

fn make_itxt_chunk_raw(
    keyword: &str,
    compression_flag: u8,
    compression_method: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(keyword.as_bytes());
    data.push(0); // NUL after keyword
    data.push(compression_flag);
    data.push(compression_method);
    data.push(0); // empty language tag
    data.push(0); // empty translated keyword
    data.extend_from_slice(payload);
    build_raw_chunk(*b"iTXt", &data)
}

fn make_uncompressed_itxt_chunk(keyword: &str, payload: &str) -> Vec<u8> {
    make_itxt_chunk_raw(keyword, 0, 0, payload.as_bytes())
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
    let character_book = json!({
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
    });
    let extensions = json!({
        "talkativeness": "0.65",
        "fav": true,
        "nested_plugin": {
            "nums": [1, 2.5, -3],
            "nullable": null,
            "cjk": "暮光酒馆测试"
        }
    });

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
            "character_book": character_book,
            "extensions": extensions
        }
    })
}

fn sample_v3_card_json() -> Value {
    let inline_png = make_sample_png([10, 200, 180, 255]);
    let inline_data_uri = format!("data:image/png;base64,{}", STANDARD.encode(&inline_png));
    let assets = json!([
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
    ]);
    let character_book = json!({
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
                "content": "@@depth 2\n@@@role system\nThe great brass telescope reveals hidden nebulae.",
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
    });
    let extensions = json!({
        "custom_ns": {
            "deep": { "flag": true, "label": "星海" }
        }
    });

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
            "creation_date": 1_735_000_000.0,
            "modification_date": 1_735_086_400,
            "assets": assets,
            "character_book": character_book,
            "extensions": extensions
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

    // 1. Corrupt Base64 in `ccv3` tEXt must NOT fall back to valid `chara`.
    let corrupt_dual = inject_chunk_before_iend(
        &with_chara,
        &make_text_chunk(CHUNK_KEYWORD_CCV3, "!!!NOT-VALID-BASE64!!!"),
    );
    let err = match import_character_from_bytes("corrupt_dual.png", &corrupt_dual) {
        Ok(_) => panic!("expected error when ccv3 chunk is corrupted"),
        Err(err) => err,
    };
    assert_eq!(err.code, DuskErrorCode::FormatCorrupted);

    // 2. Malformed `ccv3` iTXt (invalid compression_flag = 2) alongside valid `chara` MUST fail,
    // never silently falling back to stale `chara`.
    let malformed_itxt_ccv3 = inject_chunk_before_iend(
        &with_chara,
        &make_itxt_chunk_raw(CHUNK_KEYWORD_CCV3, 2, 0, b"bad"),
    );
    let err_itxt = match import_character_from_bytes("malformed_itxt.png", &malformed_itxt_ccv3) {
        Ok(_) => panic!("expected error when ccv3 iTXt is malformed"),
        Err(err) => err,
    };
    assert_eq!(err_itxt.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err_itxt.message_key, "error.formats.png_malformed_itxt");

    // 3. Invalid UTF-8 inside uncompressed `ccv3` iTXt alongside valid `chara` MUST also fail.
    let bad_utf8_itxt = inject_chunk_before_iend(
        &with_chara,
        &make_itxt_chunk_raw(CHUNK_KEYWORD_CCV3, 0, 0, &[0xFF, 0xFE, 0xFD]),
    );
    let err_utf8 = match import_character_from_bytes("bad_utf8_itxt.png", &bad_utf8_itxt) {
        Ok(_) => panic!("expected error when ccv3 iTXt has invalid UTF-8"),
        Err(err) => err,
    };
    assert_eq!(err_utf8.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err_utf8.message_key, "error.formats.png_malformed_itxt");
}

#[test]
fn import_png_supports_itxt_and_blocks_compressed_itxt_decompression_bomb() {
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

    // 2. Valid compressed iTXt placed AFTER IDAT via `png::Writer::write_text_chunk`.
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
        chunk.compressed = true;
        writer
            .write_text_chunk(&chunk)
            .unwrap_or_else(|e| panic!("write_text_chunk failed: {e}"));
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

    // 3. Compressed iTXt decompression bomb: 50 MiB of 'A' compresses to ~50 KiB in zlib,
    // must be stopped immediately at MAX_ITXT_DECOMPRESSED_BYTES (48 MiB) without OOM.
    let mut zlib_enc = ZlibEncoder::new(Vec::new(), Compression::best());
    let zero_block = [b'A'; 64 * 1024];
    for _ in 0..(50 * 16) {
        zlib_enc
            .write_all(&zero_block)
            .unwrap_or_else(|e| panic!("zlib write failed: {e}"));
    }
    let compressed_bomb = zlib_enc
        .finish()
        .unwrap_or_else(|e| panic!("zlib finish failed: {e}"));
    assert!(
        compressed_bomb.len() < 256 * 1024,
        "bomb should stay compact when compressed"
    );
    let bomb_png = inject_chunk_before_iend(
        &base_png,
        &make_itxt_chunk_raw(CHUNK_KEYWORD_CCV3, 1, 0, &compressed_bomb),
    );
    let err_bomb = match extract_card_json_from_png(&bomb_png) {
        Ok(_) => panic!("expected compressed iTXt bomb to be rejected"),
        Err(err) => err,
    };
    assert_eq!(err_bomb.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_bomb.message_key,
        "error.formats.png_itxt_size_limit_exceeded"
    );
}

#[test]
fn png_rejects_corrupt_crc_truncation_missing_iend_and_zero_dimension_ihdr() {
    let base_png = make_sample_png([1, 2, 3, 255]);
    let v2_str = serde_json::to_string(&sample_v2_card_json())
        .unwrap_or_else(|e| panic!("serialize v2 failed: {e}"));
    let valid_png = inject_chunk_before_iend(
        &base_png,
        &make_text_chunk(CHUNK_KEYWORD_CHARA, &STANDARD.encode(v2_str.as_bytes())),
    );

    // 1. Flip a byte inside chunk CRC.
    let mut bad_crc = valid_png.clone();
    let last_idx = bad_crc.len() - 1;
    bad_crc[last_idx] ^= 0xFF;
    let err_crc = match extract_card_json_from_png(&bad_crc) {
        Ok(_) => panic!("expected CRC mismatch rejection"),
        Err(err) => err,
    };
    assert_eq!(err_crc.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err_crc.message_key, "error.formats.png_crc_mismatch");

    // 2. Truncate before IEND.
    let truncated = &valid_png[..valid_png.len() - 12];
    let err_iend = match extract_card_json_from_png(truncated) {
        Ok(_) => panic!("expected missing IEND rejection"),
        Err(err) => err,
    };
    assert_eq!(err_iend.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err_iend.message_key, "error.formats.png_missing_iend");

    // 3. Zero-width IHDR rejected by export validator.
    let mut bad_ihdr = Vec::new();
    bad_ihdr.extend_from_slice(&PNG_SIGNATURE);
    let ihdr_data = [0u8, 0, 0, 0, 0, 0, 0, 1, 8, 6, 0, 0, 0];
    bad_ihdr.extend_from_slice(&build_raw_chunk(*b"IHDR", &ihdr_data));
    bad_ihdr.extend_from_slice(&build_raw_chunk(*b"IEND", &[]));
    let err_ihdr = match export_character_to_png(
        &CharacterData {
            name: "Test".to_string(),
            ..CharacterData::default()
        },
        None,
        &bad_ihdr,
        PngExportOptions::default(),
    ) {
        Ok(_) => panic!("expected zero-dimension IHDR rejection"),
        Err(err) => err,
    };
    assert_eq!(err_ihdr.code, DuskErrorCode::FormatCorrupted);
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

    // Check every expected V3 -> V2 downgrade warning & PNG single-file asset omission warning.
    let codes: Vec<ExportWarningCode> = exported
        .structured_warnings
        .iter()
        .map(|w| w.code)
        .collect();
    assert!(codes.contains(&ExportWarningCode::V3LocalAssetsOmittedInPng));
    assert!(codes.contains(&ExportWarningCode::V3NicknameDropped));
    assert!(codes.contains(&ExportWarningCode::V3GroupOnlyGreetingsDropped));
    assert!(codes.contains(&ExportWarningCode::V3AssetsDropped));
    assert!(codes.contains(&ExportWarningCode::V3TimestampsDropped));
    assert!(codes.contains(&ExportWarningCode::V3MultilingualNotesDropped));
    assert!(codes.contains(&ExportWarningCode::V3SourceDropped));
    assert!(codes.contains(&ExportWarningCode::V3WorldInfoDecoratorsDropped));
    assert!(codes.contains(&ExportWarningCode::V3WorldInfoUseRegexDropped));
    assert_eq!(exported.warnings.len(), exported.structured_warnings.len());
    // Verify fallback decorator `@@@role` prefix was preserved in warning text.
    assert!(exported
        .warnings
        .iter()
        .any(|w| w.contains("@@depth") && w.contains("@@@role")));

    // Re-importing exported PNG reads `ccv3` losslessly without dangling `embeded://` warnings.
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
    assert!(
        !reimported.warnings.iter().any(|w| w.contains("embeded://")),
        "single-file PNG export must not emit dangling embeded:// URIs: {:?}",
        reimported.warnings
    );

    // Inspect raw V3 JSON: internal staging key MUST NOT leak into `data.extensions`,
    // and float timestamp `1735000000.0` was preserved losslessly as integer.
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
fn v3_json_export_sanitizes_asset_uri_segments_against_path_injection() {
    let character = CharacterData {
        name: "SanitizeTest".to_string(),
        assets: vec![CharacterAsset {
            asset_type: "../../evil".to_string(),
            name: "../secret\\name".to_string(),
            blob_path: "blobs/00/deadbeef.png".to_string(),
            ext: "png".to_string(),
        }],
        ..CharacterData::default()
    };

    let v3_json = export_character_to_v3_json(&character, None)
        .unwrap_or_else(|e| panic!("export v3 json failed: {e}"));
    let val: Value =
        serde_json::from_str(&v3_json).unwrap_or_else(|e| panic!("parse v3 json failed: {e}"));
    let uri = val["data"]["assets"][0]["uri"]
        .as_str()
        .unwrap_or_else(|| panic!("expected asset uri string"));
    assert!(uri.starts_with("embeded://assets/"));
    assert!(!uri.contains(".."));
    assert!(!uri.contains('\\'));
}

#[test]
fn png_export_omits_chara_when_backfill_disabled_or_name_empty() {
    let base_png = make_sample_png([100, 100, 100, 255]);
    let v3_str = serde_json::to_string(&sample_v3_card_json())
        .unwrap_or_else(|e| panic!("serialize v3 failed: {e}"));
    let mut imported =
        import_character_from_json_str(&v3_str).unwrap_or_else(|e| panic!("import v3 failed: {e}"));
    // Remove extra local asset so we isolate V2 backfill behavior.
    imported.character.assets.clear();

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
fn round_trip_edit_preserves_unknown_extensions_and_escapes_colliding_internal_keys() {
    let base_png = make_sample_png([50, 180, 170, 255]);
    let mut orig_v2 = sample_v2_card_json();
    // Inject a hostile external key colliding with DuskTavern's internal staging key.
    orig_v2["data"]["extensions"][DUSK_CCV3_META_EXT_KEY] = json!({
        "creation_date": 9999,
        "source": ["https://spoofed.invalid"]
    });
    let orig_extensions = orig_v2["data"]["extensions"].clone();

    let json_with_bom = format!(
        "\u{FEFF}{}",
        serde_json::to_string(&orig_v2).unwrap_or_else(|e| panic!("serialize failed: {e}"))
    );
    let mut bundle = import_character_from_json_str(&json_with_bom)
        .unwrap_or_else(|e| panic!("import json with BOM failed: {e}"));

    // User edits description, then re-exports to PNG and re-imports.
    bundle.character.description = "Edited description after round-trip.".to_string();
    let exported = export_character_to_png(
        &bundle.character,
        bundle.embedded_world_info.as_ref(),
        &base_png,
        PngExportOptions::default(),
    )
    .unwrap_or_else(|e| panic!("export png failed: {e}"));

    // Untrusted colliding key MUST NOT trigger false V3 timestamp/source downgrade warnings!
    assert!(
        exported.warnings.is_empty(),
        "unexpected warnings from spoofed internal extension key: {:?}",
        exported.warnings
    );

    // Raw V3 export must NOT promote spoofed creation_date/source to top-level V3 fields,
    // AND must preserve the original colliding key verbatim inside `data.extensions`.
    let raw_v3 =
        export_character_to_v3_json(&bundle.character, bundle.embedded_world_info.as_ref())
            .unwrap_or_else(|e| panic!("export v3 json failed: {e}"));
    let v3_val: Value =
        serde_json::from_str(&raw_v3).unwrap_or_else(|e| panic!("parse v3 json failed: {e}"));
    assert!(v3_val["data"].get("creation_date").is_none());
    assert!(v3_val["data"].get("source").is_none());
    assert_eq!(v3_val["data"]["extensions"], orig_extensions);

    let reimported = import_character_from_bytes("edited.png", &exported.png_bytes)
        .unwrap_or_else(|e| panic!("reimport failed: {e}"));
    assert_eq!(
        reimported.character.description,
        "Edited description after round-trip."
    );
    let reexported_v3 = export_character_to_v3_json(
        &reimported.character,
        reimported.embedded_world_info.as_ref(),
    )
    .unwrap_or_else(|e| panic!("re-export v3 failed: {e}"));
    let reexported_val: Value = serde_json::from_str(&reexported_v3)
        .unwrap_or_else(|e| panic!("parse re-exported v3 failed: {e}"));
    assert_eq!(reexported_val["data"]["extensions"], orig_extensions);
}

#[test]
fn embedded_character_book_round_trips_all_extended_fields_with_strict_v2_schema() {
    let base_png = make_sample_png([80, 160, 140, 255]);
    let character = CharacterData {
        name: "LoreMaster".to_string(),
        ..CharacterData::default()
    };
    let book = WorldInfoData {
        name: "Deep Lore".to_string(),
        description: "Extended fields test".to_string(),
        scan_depth: 9,
        token_budget: 4096,
        recursive_scanning: true,
        max_recursion_steps: 7,
        entries: vec![WorldInfoEntry {
            uid: "custom-uid-alpha".to_string(),
            comment: "Depth Injection".to_string(),
            enabled: true,
            constant: false,
            keys: vec!["relic".to_string()],
            secondary_keys: vec!["temple".to_string()],
            selective_logic: SelectiveLogic::AndAll,
            use_regex: false,
            case_sensitive: true,
            match_whole_words: true,
            content: "Hidden temple lore.".to_string(),
            position: WorldInfoPosition::AtDepth,
            depth: 2,
            role: MessageRole::Assistant,
            order: 77,
            priority: 33,
            probability: 65,
            exclude_recursion: true,
            prevent_recursion: true,
            sticky: 4,
            cooldown: 3,
            delay: 2,
            extensions: serde_json::Map::new(),
        }],
        extensions: serde_json::Map::new(),
    };

    // Strict V2 projection must NOT emit invalid top-level `position: "at_depth"` or string `id`.
    let (v2_json, _) = export_character_to_v2_json(&character, Some(&book))
        .unwrap_or_else(|e| panic!("export v2 failed: {e}"));
    let v2_val: Value =
        serde_json::from_str(&v2_json).unwrap_or_else(|e| panic!("parse v2 failed: {e}"));
    let v2_entry = &v2_val["data"]["character_book"]["entries"][0];
    assert!(
        v2_entry.get("position").is_none(),
        "V2 top-level position must omit non-V2 'at_depth'"
    );
    assert!(
        v2_entry["id"].is_number(),
        "V2 top-level id must be numeric"
    );

    // Full PNG export -> reimport must preserve EVERY extended WorldInfo field losslessly.
    let exported = export_character_to_png(
        &character,
        Some(&book),
        &base_png,
        PngExportOptions::default(),
    )
    .unwrap_or_else(|e| panic!("export png failed: {e}"));
    let reimported = import_character_from_bytes("loremaster.png", &exported.png_bytes)
        .unwrap_or_else(|e| panic!("reimport png failed: {e}"));
    let re_book = reimported
        .embedded_world_info
        .unwrap_or_else(|| panic!("expected embedded world info"));
    assert_eq!(re_book, book);
}

#[test]
fn v1_flat_json_promotion_and_unsupported_spec_and_oversized_data_uri_rejection() {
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

    // Oversized inline `data:` URI asset inside `.charx` must be rejected by remaining total budget.
    // `card.json` (~133 KiB) fits within `max_single_file_bytes`, leaving ~47 KiB remaining budget
    // so decoding the 100 KiB inline `data:` URI triggers `error.formats.asset_size_limit_exceeded`.
    let big_inline = vec![0u8; 100 * 1024];
    let big_data_card = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "HugeDataUri",
            "assets": [{
                "type": "icon",
                "uri": format!("data:image/png;base64,{}", STANDARD.encode(&big_inline)),
                "name": "main",
                "ext": "png"
            }]
        }
    }))
    .unwrap_or_else(|e| panic!("serialize big data uri card failed: {e}"));
    let zip_bytes = build_zip_bytes(&[("card.json", &big_data_card, None)]);
    let limits = CharxImportLimits {
        max_archive_bytes: 1024 * 1024,
        max_single_file_bytes: 200 * 1024,
        max_total_bytes: 180 * 1024,
        max_card_json_bytes: 200 * 1024,
        max_entries: 16,
    };
    let err_data_uri = match import_charx_bytes_with_limits(&zip_bytes, limits) {
        Ok(_) => panic!("expected oversized inline data: URI rejection"),
        Err(err) => err,
    };
    assert_eq!(err_data_uri.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_data_uri.message_key,
        "error.formats.asset_size_limit_exceeded"
    );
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
fn charx_rejects_traversal_drive_prefix_abs_nul_duplicates_symlinks_and_limits() {
    let minimal_card = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": { "name": "SafeCard" }
    }))
    .unwrap_or_else(|e| panic!("serialize minimal card failed: {e}"));

    // 1. Hostile ZIP entry paths patched into both local and central directory headers.
    let hostile_paths: &[(&[u8], &[u8])] = &[
        (b"aa/evil.txt", b"../evil.txt"),
        (b"assets/icon/a.png", b"assets\\icon\\a.png"),
        (b"xx/evil.txt", b"C:/evil.txt"),
        (b"xx/evil.txt", b"/etc/passwd"),
        (b"assets/a_b.png", b"assets/a\0b.png"),
    ];
    for &(placeholder, hostile) in hostile_paths {
        let placeholder_str =
            std::str::from_utf8(placeholder).unwrap_or_else(|e| panic!("utf8 failed: {e}"));
        let mut zip_bytes = build_zip_bytes(&[
            ("card.json", &minimal_card, None),
            (placeholder_str, b"pwned", None),
        ]);
        let patched = patch_same_len_bytes(&mut zip_bytes, placeholder, hostile);
        assert_eq!(patched, 2, "expected both local and central header patched");
        let err = match import_charx_bytes(&zip_bytes) {
            Ok(_) => panic!("expected hostile path rejection for {hostile:?}"),
            Err(err) => err,
        };
        assert_eq!(err.code, DuskErrorCode::InvalidInput);
        assert_eq!(err.message_key, "error.formats.charx_path_traversal");
    }

    // 2. Duplicate canonical entry paths inside ZIP (e.g. `assets/dup1.png` vs `assets//dup1.png`).
    let dup_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("assets/dup1.png", b"one", None),
        ("assets//dup1.png", b"two", None),
    ]);
    let err_dup = match import_charx_bytes(&dup_zip) {
        Ok(_) => panic!("expected duplicate entry rejection"),
        Err(err) => err,
    };
    assert_eq!(err_dup.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(err_dup.message_key, "error.formats.charx_duplicate_entry");

    // 3. Symlink entry inside ZIP (created via `ZipWriter::add_symlink`).
    let symlink_zip = {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer
                .start_file("card.json", opts)
                .unwrap_or_else(|e| panic!("start_file card.json failed: {e}"));
            writer
                .write_all(&minimal_card)
                .unwrap_or_else(|e| panic!("write_all card.json failed: {e}"));
            writer
                .add_symlink("assets/link.png", "/etc/passwd", opts)
                .unwrap_or_else(|e| panic!("add_symlink failed: {e}"));
            writer
                .finish()
                .unwrap_or_else(|e| panic!("zip finish failed: {e}"));
        }
        cursor.into_inner()
    };
    let err_sym = match import_charx_bytes(&symlink_zip) {
        Ok(_) => panic!("expected symlink rejection"),
        Err(err) => err,
    };
    assert_eq!(err_sym.code, DuskErrorCode::InvalidInput);
    assert_eq!(err_sym.message_key, "error.formats.charx_symlink_forbidden");

    // 4. Exceeding `max_entries` and `max_archive_bytes`.
    let multi_zip = build_zip_bytes(&[
        ("card.json", &minimal_card, None),
        ("assets/1.bin", b"1", None),
        ("assets/2.bin", b"2", None),
    ]);
    let err_entries = match import_charx_bytes_with_limits(
        &multi_zip,
        CharxImportLimits {
            max_entries: 2,
            ..CharxImportLimits::default()
        },
    ) {
        Ok(_) => panic!("expected max_entries rejection"),
        Err(err) => err,
    };
    assert_eq!(err_entries.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_entries.message_key,
        "error.formats.charx_too_many_entries"
    );

    let err_archive_size = match import_charx_bytes_with_limits(
        &multi_zip,
        CharxImportLimits {
            max_archive_bytes: 16,
            ..CharxImportLimits::default()
        },
    ) {
        Ok(_) => panic!("expected max_archive_bytes rejection"),
        Err(err) => err,
    };
    assert_eq!(err_archive_size.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_archive_size.message_key,
        "error.formats.charx_archive_too_large"
    );

    // 5. Hostile `embeded://../secret.png` and `embeded:///etc/passwd` inside `card.json`.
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
        max_archive_bytes: 1024 * 1024,
        max_single_file_bytes: 64 * 1024,
        max_total_bytes: 128 * 1024,
        max_card_json_bytes: 64 * 1024,
        max_entries: 64,
    };
    let err_spoofed = match import_charx_bytes_with_limits(&spoofed_zip, tight_limits) {
        Ok(_) => panic!("expected spoofed-header Zip Bomb to be blocked"),
        Err(err) => err,
    };
    assert_eq!(err_spoofed.code, DuskErrorCode::FormatCorrupted);
    assert!(
        err_spoofed.message_key == "error.formats.charx_size_limit_exceeded"
            || err_spoofed.message_key == "error.formats.charx_decompress_failed",
        "unexpected error key for spoofed-header Zip Bomb: {}",
        err_spoofed.message_key
    );

    // 2b. Cumulative total limit exceeded across multiple declared assets (exercises `read_entry_bounded`).
    let card_multi_assets = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "MultiAssetBomb",
            "assets": [
                {
                    "type": "icon",
                    "uri": "embeded://assets/a1.bin",
                    "name": "main",
                    "ext": "bin"
                },
                {
                    "type": "emotion",
                    "uri": "embeded://assets/a2.bin",
                    "name": "e2",
                    "ext": "bin"
                },
                {
                    "type": "emotion",
                    "uri": "embeded://assets/a3.bin",
                    "name": "e3",
                    "ext": "bin"
                }
            ]
        }
    }))
    .unwrap_or_else(|e| panic!("serialize multi asset card failed: {e}"));
    let chunk_50_kib = vec![b'A'; 50 * 1024];
    let declared_overflow_zip = build_zip_bytes(&[
        ("card.json", &card_multi_assets, None),
        ("assets/a1.bin", &chunk_50_kib, None),
        ("assets/a2.bin", &chunk_50_kib, None),
        ("assets/a3.bin", &chunk_50_kib, None),
    ]);
    let err_declared_total =
        match import_charx_bytes_with_limits(&declared_overflow_zip, tight_limits) {
            Ok(_) => panic!("expected cumulative total-size bomb in declared assets to be blocked"),
            Err(err) => err,
        };
    assert_eq!(err_declared_total.code, DuskErrorCode::FormatCorrupted);
    assert_eq!(
        err_declared_total.message_key,
        "error.formats.charx_size_limit_exceeded"
    );

    // 3. Cumulative total limit exceeded across multiple smaller unreferenced files.
    let minimal_card = serde_json::to_vec(&json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": { "name": "UnrefBomb" }
    }))
    .unwrap_or_else(|e| panic!("serialize minimal card failed: {e}"));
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

#[test]
fn charx_round_trip_preserves_multi_assets_world_info_and_extensions() {
    use std::collections::HashMap;
    use std::io::Read as _;
    use zip::ZipArchive;

    let icon_bytes = make_sample_png([12, 180, 165, 255]);
    let bg_bytes = make_sample_png([30, 50, 80, 255]);
    let emotion_bytes = make_sample_png([245, 200, 50, 255]);

    let initial_card = json!({
        "spec": "chara_card_v3",
        "spec_version": "3.0",
        "data": {
            "name": "Celeste",
            "nickname": "Starlight",
            "description": "Original description",
            "personality": "Warm and inquisitive",
            "scenario": "Rooftop observatory",
            "first_mes": "Welcome!",
            "group_only_greetings": ["Gather round!"],
            "tags": ["charx", "roundtrip"],
            "creator": "DuskTeam",
            "character_version": "3.1.0",
            "assets": [
                { "type": "icon", "uri": "embeded://assets/icon/main.png", "name": "main", "ext": "png" },
                { "type": "background", "uri": "embeded://assets/background/observatory.png", "name": "observatory", "ext": "png" },
                { "type": "emotion", "uri": "embeded://assets/emotion/joy.png", "name": "joy", "ext": "png" }
            ],
            "character_book": {
                "name": "Celestial Codex",
                "description": "Embedded lorebook",
                "scan_depth": 6,
                "token_budget": 1200,
                "recursive_scanning": true,
                "extensions": { "book_custom": { "tier": 2 } },
                "entries": [
                    {
                        "id": 11,
                        "keys": ["comet"],
                        "content": "A silver comet crosses every winter.",
                        "enabled": true,
                        "constant": false,
                        "insertion_order": 40,
                        "position": "before_char",
                        "extensions": { "entry_custom": "keep" }
                    }
                ]
            },
            "extensions": {
                "community_plugin": { "enabled": true, "nested": [1, "暮光", null] }
            }
        }
    });
    let initial_card_bytes = serde_json::to_vec(&initial_card).expect("serialize initial card");
    let initial_zip = build_zip_bytes(&[
        ("card.json", &initial_card_bytes, None),
        ("assets/icon/main.png", &icon_bytes, None),
        ("assets/background/observatory.png", &bg_bytes, None),
        ("assets/emotion/joy.png", &emotion_bytes, None),
    ]);

    let mut imported = import_charx_bytes(&initial_zip).expect("initial charx import");
    let mut blob_store: HashMap<String, Vec<u8>> = imported
        .raw_blobs
        .iter()
        .map(|b| (b.blob_path.clone(), b.bytes.clone()))
        .collect();

    // Edit description and re-export.
    imported.character.description = "Edited description after import".to_string();
    let exported = export_character_to_charx(
        &imported.character,
        imported.embedded_world_info.as_ref(),
        |path| {
            blob_store.get(path).cloned().ok_or_else(|| {
                dusk_core::domain::DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.storage.blob_not_found",
                    format!("missing blob {path}"),
                    false,
                )
            })
        },
    )
    .expect("export charx");

    assert_eq!(exported.asset_count, 3);
    assert!(exported.warnings.is_empty());

    // Inspect raw ZIP entries and verify exact `embeded://assets/...` URI parity.
    let mut archive = ZipArchive::new(Cursor::new(&exported.bytes)).expect("open exported zip");
    let mut card_str = String::new();
    archive
        .by_name("card.json")
        .expect("card.json entry")
        .read_to_string(&mut card_str)
        .expect("read card.json");
    let exported_card: Value = serde_json::from_str(&card_str).expect("parse exported card.json");
    assert_eq!(exported_card["spec"], json!("chara_card_v3"));
    assert_eq!(exported_card["spec_version"], json!("3.0"));
    assert_eq!(
        exported_card["data"]["description"],
        json!("Edited description after import")
    );
    let assets_arr = exported_card["data"]["assets"]
        .as_array()
        .expect("assets array");
    assert_eq!(assets_arr.len(), 3);
    for asset_entry in assets_arr {
        let uri = asset_entry["uri"].as_str().expect("uri string");
        let zip_path = uri
            .strip_prefix("embeded://")
            .expect("uri must use embeded:// scheme");
        assert!(
            archive.by_name(zip_path).is_ok(),
            "ZIP must contain exact entry matching URI: {zip_path}"
        );
    }

    // Re-import exported `.charx` and assert lossless round-trip.
    let reimported = import_charx_bytes(&exported.bytes).expect("reimport exported charx");
    assert_eq!(
        reimported.character.description,
        "Edited description after import"
    );
    assert_eq!(reimported.character.nickname.as_deref(), Some("Starlight"));
    assert_eq!(
        reimported.character.group_only_greetings,
        vec!["Gather round!"]
    );
    assert_eq!(
        reimported.character.extensions,
        imported.character.extensions
    );
    assert_eq!(reimported.embedded_world_info, imported.embedded_world_info);
    assert_eq!(reimported.character.assets, imported.character.assets);

    let reimported_blobs: HashMap<String, Vec<u8>> = reimported
        .raw_blobs
        .into_iter()
        .map(|b| (b.blob_path, b.bytes))
        .collect();
    for (path, orig_bytes) in &blob_store {
        assert_eq!(reimported_blobs.get(path), Some(orig_bytes));
    }

    // Re-exporting identical data must stay byte-identical (deterministic ZIP metadata).
    blob_store.extend(reimported_blobs);
    let exported_again = export_character_to_charx(
        &reimported.character,
        reimported.embedded_world_info.as_ref(),
        |path| {
            blob_store.get(path).cloned().ok_or_else(|| {
                dusk_core::domain::DuskError::new(
                    DuskErrorCode::NotFound,
                    "error.storage.blob_not_found",
                    path,
                    false,
                )
            })
        },
    )
    .expect("second export charx");
    assert_eq!(exported_again.bytes, exported.bytes);
}

#[test]
fn charx_export_synthesizes_main_icon_from_avatar_blob_when_assets_empty() {
    use std::io::Read as _;
    use zip::ZipArchive;

    let avatar = make_sample_png([5, 195, 175, 255]);
    let avatar_path = "blobs/aa/sample_avatar.png";
    let character = CharacterData {
        name: "AvatarOnly".to_string(),
        avatar_blob: Some(avatar_path.to_string()),
        assets: Vec::new(),
        ..CharacterData::default()
    };

    let exported = export_character_to_charx(&character, None, |path| {
        if path == avatar_path {
            Ok(avatar.clone())
        } else {
            Err(dusk_core::domain::DuskError::new(
                DuskErrorCode::NotFound,
                "error.storage.blob_not_found",
                path,
                false,
            ))
        }
    })
    .expect("export avatar-only charx");

    assert_eq!(exported.asset_count, 1);
    let mut archive = ZipArchive::new(Cursor::new(&exported.bytes)).expect("open zip");
    let mut card_str = String::new();
    archive
        .by_name("card.json")
        .expect("card.json")
        .read_to_string(&mut card_str)
        .expect("read card.json");
    let val: Value = serde_json::from_str(&card_str).expect("parse card.json");
    assert_eq!(
        val["data"]["assets"][0]["uri"],
        json!("embeded://assets/icon/main.png")
    );
    let mut icon_out = Vec::new();
    archive
        .by_name("assets/icon/main.png")
        .expect("icon entry")
        .read_to_end(&mut icon_out)
        .expect("read icon");
    assert_eq!(icon_out, avatar);

    let reimported = import_charx_bytes(&exported.bytes).expect("reimport avatar-only charx");
    assert_eq!(reimported.character.name, "AvatarOnly");
    assert!(reimported.character.avatar_blob.is_some());
    assert_eq!(reimported.raw_blobs[0].bytes, avatar);
}

#[test]
fn charx_export_sanitizes_hostile_and_reserved_names_and_deduplicates_collisions() {
    use std::io::Read as _;
    use zip::ZipArchive;

    let img_a = make_sample_png([10, 20, 30, 255]);
    let img_b = make_sample_png([40, 50, 60, 255]);
    let img_c = make_sample_png([70, 80, 90, 255]);

    let character = CharacterData {
        name: "EdgeAssets".to_string(),
        assets: vec![
            CharacterAsset {
                asset_type: "../../evil".to_string(),
                name: "../bad\\name".to_string(),
                blob_path: "b1".to_string(),
                ext: "png".to_string(),
            },
            CharacterAsset {
                asset_type: "../../evil".to_string(),
                name: "../bad\\name".to_string(),
                blob_path: "b2".to_string(),
                ext: "png".to_string(),
            },
            CharacterAsset {
                asset_type: "CON".to_string(),
                name: "..".to_string(),
                blob_path: "b3".to_string(),
                ext: "png".to_string(),
            },
            CharacterAsset {
                asset_type: "emotion".to_string(),
                name: "Happy".to_string(),
                blob_path: "b1".to_string(),
                ext: "png".to_string(),
            },
            CharacterAsset {
                asset_type: "emotion".to_string(),
                name: "happy".to_string(),
                blob_path: "b1".to_string(),
                ext: "png".to_string(),
            },
        ],
        ..CharacterData::default()
    };

    let mut load_count = 0usize;
    let exported = export_character_to_charx(&character, None, |path| {
        load_count += 1;
        match path {
            "b1" => Ok(img_a.clone()),
            "b2" => Ok(img_b.clone()),
            "b3" => Ok(img_c.clone()),
            other => Err(dusk_core::domain::DuskError::new(
                DuskErrorCode::NotFound,
                "error.storage.blob_not_found",
                other,
                false,
            )),
        }
    })
    .expect("export sanitized charx");

    assert_eq!(exported.asset_count, 5);
    // `b1` is reused across 3 entries but must only be loaded once.
    assert_eq!(load_count, 3);

    let mut archive = ZipArchive::new(Cursor::new(&exported.bytes)).expect("open zip");
    let mut card_str = String::new();
    archive
        .by_name("card.json")
        .expect("card.json")
        .read_to_string(&mut card_str)
        .expect("read card.json");
    let val: Value = serde_json::from_str(&card_str).expect("parse card.json");
    let uris: Vec<&str> = val["data"]["assets"]
        .as_array()
        .expect("assets")
        .iter()
        .map(|v| v["uri"].as_str().expect("uri"))
        .collect();
    assert_eq!(
        uris,
        vec![
            "embeded://assets/evil/bad_name.png",
            "embeded://assets/evil/bad_name_2.png",
            "embeded://assets/CON_asset/asset.png",
            "embeded://assets/emotion/Happy.png",
            "embeded://assets/emotion/happy_2.png",
        ]
    );
    for uri in uris {
        assert!(!uri.contains(".."));
        assert!(!uri.contains('\\'));
    }

    // Must pass strict importer validation.
    let reimported = import_charx_bytes(&exported.bytes).expect("reimport sanitized charx");
    assert_eq!(reimported.character.assets.len(), 5);
    assert_eq!(reimported.raw_blobs.len(), 3);
}

#[test]
fn charx_export_returns_not_found_error_when_blob_missing() {
    let character = CharacterData {
        name: "MissingBlob".to_string(),
        assets: vec![CharacterAsset {
            asset_type: "icon".to_string(),
            name: "main".to_string(),
            blob_path: "blobs/ff/missing.png".to_string(),
            ext: "png".to_string(),
        }],
        ..CharacterData::default()
    };

    let err = export_character_to_charx(&character, None, |path| {
        Err(dusk_core::domain::DuskError::new(
            DuskErrorCode::NotFound,
            "error.storage.blob_not_found",
            format!("missing {path}"),
            false,
        ))
    })
    .expect_err("missing blob must return DuskError");
    assert_eq!(err.code, DuskErrorCode::NotFound);
}
