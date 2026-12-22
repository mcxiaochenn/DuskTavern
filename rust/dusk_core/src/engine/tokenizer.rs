//! Lightweight, deterministic local token estimator (zero external vocabulary files).
//!
//! Uses fixed-point centi-token weights (`100` = `1` token) to keep mobile binary size minimal
//! while remaining slightly conservative across English/ASCII, CJK, and emoji text so prompt
//! budgets do not silently overflow provider context windows.

/// Per-message framing overhead (role header + delimiter tokens) used when budgeting chat turns.
pub const MESSAGE_OVERHEAD_TOKENS: u32 = 4;

const ASCII_ALNUM_OR_SPACE_CENTI: u64 = 25; // ~4 ASCII chars per token
const ASCII_PUNCT_CENTI: u64 = 50; // ~2 ASCII punctuation symbols per token
const CJK_CHAR_CENTI: u64 = 125; // ~1.25 tokens per CJK ideograph / kana / hangul / fullwidth
const OTHER_BMP_CENTI: u64 = 100; // ~1 token per other non-ASCII BMP char
const SUPPLEMENTARY_CENTI: u64 = 200; // ~2 tokens per supplementary-plane char (e.g. emoji)

/// Returns `true` if `c` is a CJK ideograph, Japanese kana, Korean Hangul,
/// CJK punctuation, or fullwidth CJK-related character.
pub fn is_cjk_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x1100..=0x11FF // Hangul Jamo
            | 0x2E80..=0x2EFF // CJK Radicals Supplement
            | 0x2F00..=0x2FDF // Kangxi Radicals
            | 0x3000..=0x303F // CJK Symbols and Punctuation
            | 0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3100..=0x312F // Bopomofo
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x3190..=0x31EF // Kanbun / Bopomofo Ext / CJK Strokes
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0x3200..=0x33FF // Enclosed CJK / CJK Compatibility
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA960..=0xA97F // Hangul Jamo Extended-A
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xD7B0..=0xD7FF // Hangul Jamo Extended-B
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFE30..=0xFE4F // CJK Compatibility Forms
            | 0xFF00..=0xFFEF // Halfwidth and Fullwidth Forms
            | 0x20000..=0x2CEAF // CJK Unified Ideographs Extensions B–E
            | 0x2CEB0..=0x2EBEF // CJK Unified Ideographs Extensions F
            | 0x30000..=0x323AF // CJK Unified Ideographs Extensions G–H
    )
}

/// Estimates the token count of `text` deterministically without external vocabularies.
///
/// - Empty strings return `0`.
/// - Any non-empty string returns at least `1`.
/// - Monotonic with respect to string concatenation.
pub fn estimate_tokens(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }

    let mut centi_tokens: u64 = 0;
    for ch in text.chars() {
        let weight = if ch.is_ascii() {
            if ch.is_ascii_alphanumeric() || ch.is_ascii_whitespace() {
                ASCII_ALNUM_OR_SPACE_CENTI
            } else {
                ASCII_PUNCT_CENTI
            }
        } else if is_cjk_char(ch) {
            CJK_CHAR_CENTI
        } else if (ch as u32) > 0xFFFF {
            SUPPLEMENTARY_CENTI
        } else {
            OTHER_BMP_CENTI
        };
        centi_tokens = centi_tokens.saturating_add(weight);
    }

    let rounded = centi_tokens.div_ceil(100);
    u32::try_from(rounded).unwrap_or(u32::MAX)
}

/// Estimates the total tokens of a chat/prompt message including [`MESSAGE_OVERHEAD_TOKENS`].
pub fn estimate_chat_message_tokens(content: &str) -> u32 {
    estimate_tokens(content).saturating_add(MESSAGE_OVERHEAD_TOKENS)
}

#[cfg(test)]
mod tests {
    use super::{
        estimate_chat_message_tokens, estimate_tokens, is_cjk_char, MESSAGE_OVERHEAD_TOKENS,
    };

    #[test]
    fn empty_string_is_zero_tokens() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_chat_message_tokens(""), MESSAGE_OVERHEAD_TOKENS);
    }

    #[test]
    fn ascii_and_cjk_estimates_are_reasonable_and_monotonic() {
        let en = "The quick brown fox jumps over the lazy dog.";
        let zh = "暮光酒馆是一款轻量优雅的角色扮演客户端。";
        let en_tokens = estimate_tokens(en);
        let zh_tokens = estimate_tokens(zh);
        assert!((8..=20).contains(&en_tokens), "en_tokens={en_tokens}");
        assert!((18..=32).contains(&zh_tokens), "zh_tokens={zh_tokens}");

        let combined = format!("{en} {zh}");
        assert!(estimate_tokens(&combined) >= en_tokens);
        assert!(estimate_tokens(&combined) >= zh_tokens);
    }

    #[test]
    fn cjk_classifier_identifies_scripts() {
        assert!(is_cjk_char('暮'));
        assert!(is_cjk_char('あ'));
        assert!(is_cjk_char('한'));
        assert!(is_cjk_char('。'));
        assert!(!is_cjk_char('A'));
        assert!(!is_cjk_char('1'));
        assert!(!is_cjk_char('😀'));
    }
}
