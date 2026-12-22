//! Clean-room PNG `tEXt` / `iTXt` chunk reader and lossless chunk-level writer.
//!
//! Aligned with RFC 2083 (PNG Specification) and `docs/ST_COMPAT_SPEC.md` §2.1:
//! - Scans all chunks from `IHDR` to `IEND` (handles metadata placed either before or after `IDAT`).
//! - Enforces `ccv3` > `chara` precedence (`tEXt` preferred, `iTXt` fallback, including compressed `iTXt`).
//! - On export, validates the source PNG, strips all pre-existing `ccv3`/`chara` text chunks to
//!   avoid stacking duplicate chunks, and preserves original image pixels and ancillary metadata
//!   byte-for-byte without re-encoding `IDAT`.

use std::io::Cursor;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;

use crate::domain::{DuskError, DuskErrorCode};
use crate::formats::{MAX_JSON_INPUT_BYTES, MAX_PNG_INPUT_BYTES};

/// Standard 8-byte PNG file signature (RFC 2083 §3.1).
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// PNG `tEXt`/`iTXt` keyword for Character Card V3 payloads.
pub const CHUNK_KEYWORD_CCV3: &str = "ccv3";

/// PNG `tEXt`/`iTXt` keyword for Character Card V2 (and legacy V1) payloads.
pub const CHUNK_KEYWORD_CHARA: &str = "chara";

/// Maximum uncompressed pixel buffer allowed when falling back to `png::Decoder` for compressed `iTXt`.
const MAX_COMPRESSED_ITXT_DECODE_BYTES: usize = 64 * 1024 * 1024;

/// Maximum PNG chunk data length permitted by RFC 2083 (`2^31 - 1`).
const MAX_PNG_CHUNK_LEN: usize = i32::MAX as usize;

/// Result of extracting a character card JSON payload from PNG chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedPngCardPayload {
    /// Canonical lowercase keyword matched (`"ccv3"` or `"chara"`).
    pub chunk_keyword: String,
    /// Decoded UTF-8 JSON payload.
    pub decoded_json: String,
    /// Whether the payload came from an `iTXt` fallback chunk instead of `tEXt`.
    pub from_itxt: bool,
}

#[derive(Debug, Clone)]
enum TextCandidate {
    Plain(String),
    CompressedItxt { exact_keyword: String },
}

#[derive(Debug, Default)]
struct KeywordSlots {
    text_exact: Option<String>,
    text_icase: Option<String>,
    itxt_exact: Option<TextCandidate>,
    itxt_icase: Option<TextCandidate>,
}

impl KeywordSlots {
    fn pick(&self) -> Option<(TextCandidate, bool)> {
        if let Some(val) = &self.text_exact {
            return Some((TextCandidate::Plain(val.clone()), false));
        }
        if let Some(val) = &self.text_icase {
            return Some((TextCandidate::Plain(val.clone()), false));
        }
        if let Some(cand) = &self.itxt_exact {
            return Some((cand.clone(), true));
        }
        if let Some(cand) = &self.itxt_icase {
            return Some((cand.clone(), true));
        }
        None
    }
}

/// Compile-time IEEE 802.3 CRC-32 lookup table for PNG chunk integrity verification & generation.
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut n = 0usize;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320u32 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

fn compute_png_crc(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in chunk_type.iter().chain(data.iter()) {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFFu32
}

struct RawPngChunk<'a> {
    chunk_type: [u8; 4],
    data: &'a [u8],
    raw_slice: &'a [u8],
}

fn parse_raw_png_chunks(png_bytes: &[u8]) -> Result<Vec<RawPngChunk<'_>>, DuskError> {
    if png_bytes.len() > MAX_PNG_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_too_large",
            format!(
                "PNG input exceeds maximum size of {} bytes",
                MAX_PNG_INPUT_BYTES
            ),
            false,
        ));
    }

    if png_bytes.len() < PNG_SIGNATURE.len() || png_bytes[..8] != PNG_SIGNATURE {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_invalid_signature",
            "input bytes do not start with a valid PNG signature",
            false,
        ));
    }

    let mut chunks = Vec::new();
    let mut pos = PNG_SIGNATURE.len();
    let mut saw_iend = false;

    while pos < png_bytes.len() {
        let header_end = pos.checked_add(8).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_truncated",
                "PNG chunk header overflow",
                false,
            )
        })?;
        if header_end > png_bytes.len() {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_truncated",
                "truncated PNG chunk header",
                false,
            ));
        }

        let len = u32::from_be_bytes([
            png_bytes[pos],
            png_bytes[pos + 1],
            png_bytes[pos + 2],
            png_bytes[pos + 3],
        ]) as usize;
        if len > MAX_PNG_CHUNK_LEN {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_chunk_length_invalid",
                format!("PNG chunk length {len} exceeds specification limit"),
                false,
            ));
        }

        let chunk_type = [
            png_bytes[pos + 4],
            png_bytes[pos + 5],
            png_bytes[pos + 6],
            png_bytes[pos + 7],
        ];

        let data_end = header_end.checked_add(len).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_truncated",
                "PNG chunk data length overflow",
                false,
            )
        })?;
        let chunk_end = data_end.checked_add(4).ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_truncated",
                "PNG chunk CRC length overflow",
                false,
            )
        })?;
        if chunk_end > png_bytes.len() {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_truncated",
                "truncated PNG chunk data or CRC",
                false,
            ));
        }

        let data = &png_bytes[header_end..data_end];
        let expected_crc = u32::from_be_bytes([
            png_bytes[data_end],
            png_bytes[data_end + 1],
            png_bytes[data_end + 2],
            png_bytes[data_end + 3],
        ]);
        let actual_crc = compute_png_crc(&chunk_type, data);
        if actual_crc != expected_crc {
            let type_name = String::from_utf8_lossy(&chunk_type);
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_crc_mismatch",
                format!(
                    "PNG chunk '{type_name}' CRC mismatch (expected 0x{expected_crc:08x}, got 0x{actual_crc:08x})"
                ),
                false,
            ));
        }

        if chunks.is_empty() && (&chunk_type != b"IHDR" || data.len() != 13) {
            return Err(DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_missing_ihdr",
                "PNG stream must begin with a valid 13-byte IHDR chunk",
                false,
            ));
        }

        chunks.push(RawPngChunk {
            chunk_type,
            data,
            raw_slice: &png_bytes[pos..chunk_end],
        });
        pos = chunk_end;

        if &chunk_type == b"IEND" {
            if !data.is_empty() {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.png_invalid_iend",
                    "PNG IEND chunk must be empty",
                    false,
                ));
            }
            saw_iend = true;
            break;
        }
    }

    if chunks.is_empty() || !saw_iend {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_missing_iend",
            "PNG stream is missing terminating IEND chunk",
            false,
        ));
    }

    Ok(chunks)
}

fn latin1_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn parse_text_chunk(data: &[u8]) -> Option<(String, String)> {
    let nul_pos = data.iter().position(|&b| b == 0)?;
    if nul_pos == 0 || nul_pos > 79 {
        return None;
    }
    let keyword = latin1_to_string(&data[..nul_pos]);
    let text = latin1_to_string(&data[nul_pos + 1..]);
    Some((keyword, text))
}

enum ParsedItxt {
    Uncompressed { keyword: String, text: String },
    Compressed { keyword: String },
    Malformed,
}

fn parse_itxt_chunk(data: &[u8]) -> ParsedItxt {
    let Some(nul_pos) = data.iter().position(|&b| b == 0) else {
        return ParsedItxt::Malformed;
    };
    if nul_pos == 0 || nul_pos > 79 {
        return ParsedItxt::Malformed;
    }
    let keyword = latin1_to_string(&data[..nul_pos]);
    let rest = &data[nul_pos + 1..];
    if rest.len() < 2 {
        return ParsedItxt::Malformed;
    }
    let compression_flag = rest[0];
    let compression_method = rest[1];
    let after_flags = &rest[2..];

    let Some(lang_nul) = after_flags.iter().position(|&b| b == 0) else {
        return ParsedItxt::Malformed;
    };
    let after_lang = &after_flags[lang_nul + 1..];
    let Some(trans_nul) = after_lang.iter().position(|&b| b == 0) else {
        return ParsedItxt::Malformed;
    };
    let text_bytes = &after_lang[trans_nul + 1..];

    match (compression_flag, compression_method) {
        (0, 0) => match std::str::from_utf8(text_bytes) {
            Ok(text) => ParsedItxt::Uncompressed {
                keyword,
                text: text.to_string(),
            },
            Err(_) => ParsedItxt::Malformed,
        },
        (1, 0) => ParsedItxt::Compressed { keyword },
        _ => ParsedItxt::Malformed,
    }
}

fn extract_text_keyword(chunk_type: &[u8; 4], data: &[u8]) -> Option<String> {
    if chunk_type != b"tEXt" && chunk_type != b"iTXt" && chunk_type != b"zTXt" {
        return None;
    }
    let nul_pos = data.iter().position(|&b| b == 0)?;
    if nul_pos == 0 || nul_pos > 79 {
        return None;
    }
    Some(latin1_to_string(&data[..nul_pos]))
}

fn read_compressed_itxt_via_decoder(
    png_bytes: &[u8],
    exact_keyword: &str,
) -> Result<String, DuskError> {
    let limits = png::Limits {
        bytes: MAX_COMPRESSED_ITXT_DECODE_BYTES,
    };
    let decoder = png::Decoder::new_with_limits(Cursor::new(png_bytes), limits);
    let mut reader = decoder.read_info().map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_decode_failed",
            format!("failed to decode PNG metadata: {err}"),
            false,
        )
    })?;

    if let Some(found) = find_itxt_in_info(reader.info(), exact_keyword)? {
        return Ok(found);
    }

    let output_size = reader.output_buffer_size();
    if output_size > MAX_COMPRESSED_ITXT_DECODE_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_too_large",
            "PNG decoded frame exceeds safe buffer limit while reading compressed iTXt",
            false,
        ));
    }

    let mut frame_buf = vec![0u8; output_size];
    let _ = reader.next_frame(&mut frame_buf).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_decode_failed",
            format!("failed to decode PNG image frames for trailing iTXt: {err}"),
            false,
        )
    })?;
    let _ = reader.finish();

    find_itxt_in_info(reader.info(), exact_keyword)?.ok_or_else(|| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_itxt_decode_failed",
            format!("compressed iTXt chunk '{exact_keyword}' could not be extracted"),
            false,
        )
    })
}

fn find_itxt_in_info(
    info: &png::Info<'_>,
    exact_keyword: &str,
) -> Result<Option<String>, DuskError> {
    for chunk in &info.utf8_text {
        if chunk.keyword == exact_keyword {
            let text = chunk.get_text().map_err(|err| {
                DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.formats.png_itxt_decompress_failed",
                    format!("failed to decompress iTXt chunk '{exact_keyword}': {err}"),
                    false,
                )
            })?;
            return Ok(Some(text));
        }
    }
    Ok(None)
}

fn decode_card_base64_payload(chunk_keyword: &str, raw_b64: &str) -> Result<String, DuskError> {
    let cleaned: String = raw_b64
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_empty_card_chunk",
            format!("PNG '{chunk_keyword}' chunk payload is empty"),
            false,
        ));
    }

    // Quick upper-bound check before allocating decoded bytes (3 bytes per 4 base64 chars).
    let estimated_bytes = (cleaned.len() / 4).saturating_mul(3).saturating_add(3);
    if estimated_bytes > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!(
                "decoded PNG '{chunk_keyword}' payload exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"
            ),
            false,
        ));
    }

    let decoded_bytes = STANDARD
        .decode(cleaned.as_bytes())
        .or_else(|_| STANDARD_NO_PAD.decode(cleaned.trim_end_matches('=').as_bytes()))
        .map_err(|err| {
            DuskError::new(
                DuskErrorCode::FormatCorrupted,
                "error.formats.png_invalid_base64",
                format!("failed to Base64-decode PNG '{chunk_keyword}' chunk: {err}"),
                false,
            )
        })?;

    if decoded_bytes.len() > MAX_JSON_INPUT_BYTES {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.json_too_large",
            format!(
                "decoded PNG '{chunk_keyword}' payload exceeds maximum size of {MAX_JSON_INPUT_BYTES} bytes"
            ),
            false,
        ));
    }

    let stripped = decoded_bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(&decoded_bytes);
    String::from_utf8(stripped.to_vec()).map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_invalid_utf8",
            format!("decoded PNG '{chunk_keyword}' chunk is not valid UTF-8: {err}"),
            false,
        )
    })
}

/// Extracts and Base64-decodes the character card JSON embedded in a PNG.
///
/// Precedence strictly follows `docs/ST_COMPAT_SPEC.md` §2.1:
/// 1. `ccv3` (`tEXt` preferred over `iTXt`)
/// 2. `chara` (`tEXt` preferred over `iTXt`)
///
/// If a `ccv3` chunk exists but is malformed, an error is returned rather than silently falling
/// back to an older `chara` chunk.
pub fn extract_card_json_from_png(png_bytes: &[u8]) -> Result<ExtractedPngCardPayload, DuskError> {
    let chunks = parse_raw_png_chunks(png_bytes)?;

    let mut ccv3_slots = KeywordSlots::default();
    let mut chara_slots = KeywordSlots::default();

    for chunk in &chunks {
        match &chunk.chunk_type {
            b"tEXt" => {
                if let Some((keyword, text)) = parse_text_chunk(chunk.data) {
                    if keyword == CHUNK_KEYWORD_CCV3 {
                        ccv3_slots.text_exact.get_or_insert(text);
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CCV3) {
                        ccv3_slots.text_icase.get_or_insert(text);
                    } else if keyword == CHUNK_KEYWORD_CHARA {
                        chara_slots.text_exact.get_or_insert(text);
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CHARA) {
                        chara_slots.text_icase.get_or_insert(text);
                    }
                }
            }
            b"iTXt" => match parse_itxt_chunk(chunk.data) {
                ParsedItxt::Uncompressed { keyword, text } => {
                    if keyword == CHUNK_KEYWORD_CCV3 {
                        ccv3_slots
                            .itxt_exact
                            .get_or_insert(TextCandidate::Plain(text));
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CCV3) {
                        ccv3_slots
                            .itxt_icase
                            .get_or_insert(TextCandidate::Plain(text));
                    } else if keyword == CHUNK_KEYWORD_CHARA {
                        chara_slots
                            .itxt_exact
                            .get_or_insert(TextCandidate::Plain(text));
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CHARA) {
                        chara_slots
                            .itxt_icase
                            .get_or_insert(TextCandidate::Plain(text));
                    }
                }
                ParsedItxt::Compressed { keyword } => {
                    let cand = TextCandidate::CompressedItxt {
                        exact_keyword: keyword.clone(),
                    };
                    if keyword == CHUNK_KEYWORD_CCV3 {
                        ccv3_slots.itxt_exact.get_or_insert(cand);
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CCV3) {
                        ccv3_slots.itxt_icase.get_or_insert(cand);
                    } else if keyword == CHUNK_KEYWORD_CHARA {
                        chara_slots.itxt_exact.get_or_insert(cand);
                    } else if keyword.eq_ignore_ascii_case(CHUNK_KEYWORD_CHARA) {
                        chara_slots.itxt_icase.get_or_insert(cand);
                    }
                }
                ParsedItxt::Malformed => {}
            },
            _ => {}
        }
    }

    let (canonical_keyword, candidate, from_itxt) = if let Some((cand, itxt)) = ccv3_slots.pick() {
        (CHUNK_KEYWORD_CCV3, cand, itxt)
    } else if let Some((cand, itxt)) = chara_slots.pick() {
        (CHUNK_KEYWORD_CHARA, cand, itxt)
    } else {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_missing_card_chunk",
            "PNG image does not contain a 'ccv3' or 'chara' metadata chunk",
            false,
        ));
    };

    let raw_b64 = match candidate {
        TextCandidate::Plain(text) => text,
        TextCandidate::CompressedItxt { exact_keyword } => {
            read_compressed_itxt_via_decoder(png_bytes, &exact_keyword)?
        }
    };

    let decoded_json = decode_card_base64_payload(canonical_keyword, &raw_b64)?;

    Ok(ExtractedPngCardPayload {
        chunk_keyword: canonical_keyword.to_string(),
        decoded_json,
        from_itxt,
    })
}

fn validate_png_text_keyword(keyword: &str) -> Result<(), DuskError> {
    let bytes = keyword.as_bytes();
    if bytes.is_empty() || bytes.len() > 79 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.png_invalid_keyword",
            format!("PNG tEXt keyword '{keyword}' must be 1..=79 bytes"),
            false,
        ));
    }
    if bytes[0] == b' ' || bytes[bytes.len() - 1] == b' ' || keyword.contains("  ") {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.png_invalid_keyword",
            format!("PNG tEXt keyword '{keyword}' has invalid whitespace"),
            false,
        ));
    }
    if !bytes.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.png_invalid_keyword",
            format!("PNG tEXt keyword '{keyword}' must be printable ASCII"),
            false,
        ));
    }
    Ok(())
}

fn encode_text_chunk(keyword: &str, payload_utf8: &str) -> Result<Vec<u8>, DuskError> {
    validate_png_text_keyword(keyword)?;
    let encoded_b64 = STANDARD.encode(payload_utf8.as_bytes());
    let data_len = keyword
        .len()
        .checked_add(1)
        .and_then(|v| v.checked_add(encoded_b64.len()))
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::InvalidInput,
                "error.formats.png_chunk_length_invalid",
                "PNG tEXt chunk length overflow",
                false,
            )
        })?;

    if data_len > MAX_PNG_CHUNK_LEN {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.formats.png_chunk_length_invalid",
            format!("PNG tEXt chunk length {data_len} exceeds specification limit"),
            false,
        ));
    }

    let mut data = Vec::with_capacity(data_len);
    data.extend_from_slice(keyword.as_bytes());
    data.push(0);
    data.extend_from_slice(encoded_b64.as_bytes());

    let chunk_type = *b"tEXt";
    let crc = compute_png_crc(&chunk_type, &data);

    let mut out = Vec::with_capacity(data_len + 12);
    out.extend_from_slice(&(data_len as u32).to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(&data);
    out.extend_from_slice(&crc.to_be_bytes());
    Ok(out)
}

/// Lists all `(chunk_type, keyword)` pairs present in a PNG's text chunks (`tEXt`/`iTXt`/`zTXt`).
/// Useful for diagnostics and testing against duplicate chunk stacking.
pub fn list_png_text_chunk_keywords(png_bytes: &[u8]) -> Result<Vec<(String, String)>, DuskError> {
    let chunks = parse_raw_png_chunks(png_bytes)?;
    let mut result = Vec::new();
    for chunk in &chunks {
        if let Some(keyword) = extract_text_keyword(&chunk.chunk_type, chunk.data) {
            result.push((
                String::from_utf8_lossy(&chunk.chunk_type).into_owned(),
                keyword,
            ));
        }
    }
    Ok(result)
}

/// Rewrites `avatar_png` by stripping all existing `ccv3`/`chara` text chunks and inserting
/// the provided `(keyword, json_payload)` entries as Base64-encoded `tEXt` chunks immediately
/// before the first `IDAT` chunk (or `IEND` if no `IDAT` exists), preserving all pixel and
/// non-card metadata chunks losslessly.
pub fn write_card_chunks_to_png(
    avatar_png: &[u8],
    chunks_to_write: &[(&str, &str)],
) -> Result<Vec<u8>, DuskError> {
    // 1. Structural & CRC validation of every chunk in the input PNG.
    let parsed_chunks = parse_raw_png_chunks(avatar_png)?;

    // 2. Semantic IHDR validation via `png` crate (without decoding pixel buffers).
    let decoder = png::Decoder::new_with_limits(
        Cursor::new(avatar_png),
        png::Limits {
            bytes: MAX_COMPRESSED_ITXT_DECODE_BYTES,
        },
    );
    let reader = decoder.read_info().map_err(|err| {
        DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_invalid_header",
            format!("source avatar PNG failed header validation: {err}"),
            false,
        )
    })?;
    if reader.info().width == 0 || reader.info().height == 0 {
        return Err(DuskError::new(
            DuskErrorCode::FormatCorrupted,
            "error.formats.png_invalid_dimensions",
            "source avatar PNG must have non-zero width and height",
            false,
        ));
    }

    // 3. Pre-encode all replacement card tEXt chunks.
    let mut encoded_new_chunks = Vec::with_capacity(chunks_to_write.len());
    let mut added_bytes = 0usize;
    for &(keyword, payload) in chunks_to_write {
        let encoded = encode_text_chunk(keyword, payload)?;
        added_bytes = added_bytes.saturating_add(encoded.len());
        encoded_new_chunks.push(encoded);
    }

    // 4. Rebuild PNG stream: strip existing card chunks, insert new chunks before first IDAT/IEND.
    let mut out = Vec::with_capacity(avatar_png.len().saturating_add(added_bytes));
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut inserted = false;
    for chunk in &parsed_chunks {
        if let Some(existing_kw) = extract_text_keyword(&chunk.chunk_type, chunk.data) {
            if existing_kw.eq_ignore_ascii_case(CHUNK_KEYWORD_CCV3)
                || existing_kw.eq_ignore_ascii_case(CHUNK_KEYWORD_CHARA)
            {
                continue;
            }
        }

        if !inserted && (&chunk.chunk_type == b"IDAT" || &chunk.chunk_type == b"IEND") {
            for new_chunk in &encoded_new_chunks {
                out.extend_from_slice(new_chunk);
            }
            inserted = true;
        }

        out.extend_from_slice(chunk.raw_slice);
    }

    Ok(out)
}
