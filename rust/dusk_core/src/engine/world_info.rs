//! World Info (Lorebook) basic trigger engine (v0.1).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §3.1 & §3.3 and `docs/plans/v0.1-mvp-plan.md` Task V1-4:
//! - Supports constant entries, primary keys (OR), secondary keys (`and_any` / `and_all` /
//!   `not_any` / `not_all`), `case_sensitive`, `match_whole_words` (ASCII word boundary +
//!   CJK substring matching), `scan_depth`, priority/order sorting, `token_budget` pruning,
//!   and insertion positions (`before_char` / `after_char` / `before_an` / `after_an` / `at_depth`).
//! - Regex keys (`use_regex == true`), recursive scanning, and temporal states
//!   (`sticky` / `cooldown` / `delay`) are deferred to v0.2. When an enabled non-constant entry
//!   requests `use_regex == true`, it is NOT silently downgraded to literal matching; instead it
//!   is skipped and reported as an explicit [`EngineDiagnostic`] with
//!   [`DuskErrorCode::RegexUnsupported`].

use crate::domain::common::DuskErrorCode;
use crate::domain::world_info::{SelectiveLogic, WorldInfoData, WorldInfoEntry, WorldInfoPosition};
use crate::domain::MessageRole;
use crate::engine::tokenizer::estimate_tokens;
use crate::engine::EngineDiagnostic;

/// Scan configuration controlling which extra context blocks participate in keyword matching
/// and optional overrides for scan depth / token budget.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldInfoScanConfig {
    pub scan_depth_override: Option<u32>,
    pub token_budget_override: Option<u32>,
    pub include_character_description: bool,
    pub include_character_personality: bool,
    pub include_scenario: bool,
    pub include_persona: bool,
    pub include_author_note: bool,
}

/// Pure input bundle for World Info evaluation.
#[derive(Debug, Clone)]
pub struct WorldInfoScanInput<'a> {
    pub books: &'a [WorldInfoData],
    /// Ordered oldest-to-newest message contents from the active conversation branch.
    pub history_texts: &'a [&'a str],
    pub character_description: &'a str,
    pub character_personality: &'a str,
    pub scenario: &'a str,
    pub persona: &'a str,
    pub author_note: &'a str,
    pub config: WorldInfoScanConfig,
}

/// A single World Info entry that triggered and passed the token budget gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivatedWorldInfoEntry {
    pub uid: String,
    pub content: String,
    pub position: WorldInfoPosition,
    pub depth: u32,
    pub role: MessageRole,
    pub order: i32,
    pub priority: i32,
    pub constant: bool,
    pub estimated_tokens: u32,
    pub book_index: usize,
    pub entry_index: usize,
}

/// Complete deterministic outcome of a World Info evaluation pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldInfoEvaluation {
    /// Activated entries sorted deterministically by `(order ASC, book_index ASC, entry_index ASC)`.
    pub activated: Vec<ActivatedWorldInfoEntry>,
    /// Entry UIDs skipped because adding them would exceed `token_budget`.
    pub skipped_budget_uids: Vec<String>,
    /// Total estimated tokens consumed by `activated` entries.
    pub used_tokens: u32,
    /// Effective token budget enforced during this evaluation.
    pub effective_token_budget: u32,
    /// Non-fatal diagnostics (e.g., `RegexUnsupported` for v0.1 regex-key entries).
    pub diagnostics: Vec<EngineDiagnostic>,
}

struct MatchedCandidate<'a> {
    uid: String,
    entry: &'a WorldInfoEntry,
    book_index: usize,
    entry_index: usize,
}

/// Evaluates World Info books against raw entry content (no macro expansion).
pub fn evaluate_world_info(input: &WorldInfoScanInput<'_>) -> WorldInfoEvaluation {
    evaluate_world_info_with_expander(input, |content| content.to_owned())
}

/// Evaluates World Info books, expanding each matched candidate's content via `expand_content`
/// before calculating its token cost against the token budget.
pub fn evaluate_world_info_with_expander<F>(
    input: &WorldInfoScanInput<'_>,
    mut expand_content: F,
) -> WorldInfoEvaluation
where
    F: FnMut(&str) -> String,
{
    let effective_token_budget = input.config.token_budget_override.unwrap_or_else(|| {
        input
            .books
            .iter()
            .map(|b| b.token_budget)
            .max()
            .unwrap_or(0)
    });

    let mut diagnostics = Vec::new();
    let mut matched: Vec<MatchedCandidate<'_>> = Vec::new();

    for (book_index, book) in input.books.iter().enumerate() {
        let effective_depth = input.config.scan_depth_override.unwrap_or(book.scan_depth);
        let haystack = build_scan_haystack(input, effective_depth);
        let haystack_lower = haystack.to_lowercase();

        for (entry_index, entry) in book.entries.iter().enumerate() {
            if !entry.enabled {
                continue;
            }

            let uid = resolve_entry_uid(entry, book_index, entry_index);

            if entry.constant {
                matched.push(MatchedCandidate {
                    uid,
                    entry,
                    book_index,
                    entry_index,
                });
                continue;
            }

            if entry.use_regex {
                diagnostics.push(EngineDiagnostic::new(
                    DuskErrorCode::RegexUnsupported,
                    uid,
                    "World Info regex keys (use_regex=true) are scheduled for v0.2 and skipped in v0.1 without literal downgrade",
                ));
                continue;
            }

            if entry_matches(entry, &haystack, &haystack_lower) {
                matched.push(MatchedCandidate {
                    uid,
                    entry,
                    book_index,
                    entry_index,
                });
            }
        }
    }

    // Budget selection priority:
    // 1. Constant entries first
    // 2. Higher `priority` first
    // 3. Lower `order` first as deterministic tie-breaker
    // 4. Original `(book_index, entry_index)` order
    matched.sort_by(|a, b| {
        b.entry
            .constant
            .cmp(&a.entry.constant)
            .then_with(|| b.entry.priority.cmp(&a.entry.priority))
            .then_with(|| a.entry.order.cmp(&b.entry.order))
            .then_with(|| a.book_index.cmp(&b.book_index))
            .then_with(|| a.entry_index.cmp(&b.entry_index))
    });

    let mut activated = Vec::new();
    let mut skipped_budget_uids = Vec::new();
    let mut used_tokens: u32 = 0;

    for cand in matched {
        let expanded_content = expand_content(&cand.entry.content);
        if expanded_content.trim().is_empty() {
            continue;
        }
        let tokens = estimate_tokens(&expanded_content);
        let next_total = used_tokens.saturating_add(tokens);
        if next_total <= effective_token_budget {
            used_tokens = next_total;
            activated.push(ActivatedWorldInfoEntry {
                uid: cand.uid,
                content: expanded_content,
                position: cand.entry.position,
                depth: cand.entry.depth,
                role: cand.entry.role,
                order: cand.entry.order,
                priority: cand.entry.priority,
                constant: cand.entry.constant,
                estimated_tokens: tokens,
                book_index: cand.book_index,
                entry_index: cand.entry_index,
            });
        } else {
            skipped_budget_uids.push(cand.uid);
        }
    }

    // Final insertion order: ascending `order`, breaking ties stably by original declaration order.
    activated.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| a.book_index.cmp(&b.book_index))
            .then_with(|| a.entry_index.cmp(&b.entry_index))
    });

    WorldInfoEvaluation {
        activated,
        skipped_budget_uids,
        used_tokens,
        effective_token_budget,
        diagnostics,
    }
}

fn resolve_entry_uid(entry: &WorldInfoEntry, book_index: usize, entry_index: usize) -> String {
    if entry.uid.trim().is_empty() {
        format!("book{book_index}:entry{entry_index}")
    } else {
        entry.uid.clone()
    }
}

fn build_scan_haystack(input: &WorldInfoScanInput<'_>, scan_depth: u32) -> String {
    let mut parts: Vec<&str> = Vec::new();

    let depth = usize::try_from(scan_depth).unwrap_or(usize::MAX);
    if depth > 0 && !input.history_texts.is_empty() {
        let start = input.history_texts.len().saturating_sub(depth);
        for msg in &input.history_texts[start..] {
            if !msg.is_empty() {
                parts.push(msg);
            }
        }
    }

    if input.config.include_character_description && !input.character_description.is_empty() {
        parts.push(input.character_description);
    }
    if input.config.include_character_personality && !input.character_personality.is_empty() {
        parts.push(input.character_personality);
    }
    if input.config.include_scenario && !input.scenario.is_empty() {
        parts.push(input.scenario);
    }
    if input.config.include_persona && !input.persona.is_empty() {
        parts.push(input.persona);
    }
    if input.config.include_author_note && !input.author_note.is_empty() {
        parts.push(input.author_note);
    }

    parts.join("\n")
}

fn entry_matches(entry: &WorldInfoEntry, haystack: &str, haystack_lower: &str) -> bool {
    let primary_keys: Vec<&str> = entry
        .keys
        .iter()
        .map(String::as_str)
        .filter(|k| !k.trim().is_empty())
        .collect();
    if primary_keys.is_empty() {
        return false;
    }

    let primary_hit = primary_keys.iter().any(|key| {
        matches_keyword(
            haystack,
            haystack_lower,
            key,
            entry.case_sensitive,
            entry.match_whole_words,
        )
    });
    if !primary_hit {
        return false;
    }

    let secondary_keys: Vec<&str> = entry
        .secondary_keys
        .iter()
        .map(String::as_str)
        .filter(|k| !k.trim().is_empty())
        .collect();
    if secondary_keys.is_empty() {
        return true;
    }

    let mut matcher = |key: &&str| {
        matches_keyword(
            haystack,
            haystack_lower,
            key,
            entry.case_sensitive,
            entry.match_whole_words,
        )
    };

    match entry.selective_logic {
        SelectiveLogic::AndAny => secondary_keys.iter().any(&mut matcher),
        SelectiveLogic::AndAll => secondary_keys.iter().all(&mut matcher),
        SelectiveLogic::NotAny => !secondary_keys.iter().any(&mut matcher),
        SelectiveLogic::NotAll => !secondary_keys.iter().all(&mut matcher),
    }
}

fn matches_keyword(
    haystack: &str,
    haystack_lower: &str,
    raw_key: &str,
    case_sensitive: bool,
    match_whole_words: bool,
) -> bool {
    let key = raw_key.trim();
    if key.is_empty() {
        return false;
    }

    if case_sensitive {
        matches_prepared(haystack, key, match_whole_words)
    } else {
        let key_lower = key.to_lowercase();
        matches_prepared(haystack_lower, &key_lower, match_whole_words)
    }
}

fn matches_prepared(haystack: &str, needle: &str, match_whole_words: bool) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    if !match_whole_words {
        return haystack.contains(needle);
    }

    let check_left = needle.chars().next().is_some_and(is_ascii_word_char);
    let check_right = needle.chars().last().is_some_and(is_ascii_word_char);

    // Pure CJK or non-ASCII-word-bounded keywords use exact substring matching.
    if !check_left && !check_right {
        return haystack.contains(needle);
    }

    let mut search_from = 0usize;
    while search_from < haystack.len() {
        let Some(rel_idx) = haystack[search_from..].find(needle) else {
            return false;
        };
        let start = search_from + rel_idx;
        let end = start + needle.len();

        let left_ok = !check_left
            || haystack[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !is_ascii_word_char(c));
        let right_ok = !check_right
            || haystack[end..]
                .chars()
                .next()
                .is_none_or(|c| !is_ascii_word_char(c));

        if left_ok && right_ok {
            return true;
        }

        // Advance by one UTF-8 character so overlapping occurrences are never skipped.
        let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
        search_from = start + step;
    }

    false
}

fn is_ascii_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
