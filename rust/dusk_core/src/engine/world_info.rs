//! World Info (Lorebook) trigger engine (v0.3).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §3 and `docs/plans/v0.3-execution-plan.md` TASK 4:
//! - Supports constant entries, primary keys (OR), secondary keys (`and_any` / `and_all` /
//!   `not_any` / `not_all`), `case_sensitive`, `match_whole_words` (ASCII word boundary +
//!   CJK substring matching), `scan_depth`, priority/order sorting, `token_budget` pruning,
//!   and insertion positions (`before_char` / `after_char` / `before_an` / `after_an` / `at_depth`).
//! - Supports dual-path safe regex keywords (`use_regex == true`) via [`crate::engine::regex_pipe`]
//!   with explicit `RegexUnsupported` / `RegexBudgetExceeded` diagnostics (never silently
//!   downgrading to literal matching).
//! - Supports probability gating (`probability` in `0..=100`, checked only during natural match
//!   evaluation; `constant` and active `Sticky` entries are never interrupted by probability).
//! - Supports pure-function temporal states (`delay` / `sticky` / `cooldown`) derived from
//!   `history_texts` prefix replay so branch switches and rollbacks stay deterministic with zero
//!   persisted mutable state.
//! - Supports multi-step recursive scanning (`book.recursive_scanning`, clamped to
//!   [`MAX_WORLD_INFO_RECURSION_STEPS`] = 10) honoring `prevent_recursion` / `exclude_recursion`
//!   and cycle-safe `activated_set` deduplication.

use std::collections::HashSet;

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::domain::world_info::{SelectiveLogic, WorldInfoData, WorldInfoEntry, WorldInfoPosition};
use crate::domain::MessageRole;
use crate::engine::regex_pipe::{compile_and_match_regex, RegexLimits};
use crate::engine::tokenizer::{estimate_tokens, is_cjk_char};
use crate::engine::EngineDiagnostic;

/// Hard upper bound enforced on `book.max_recursion_steps` (`docs/ST_COMPAT_SPEC.md` §3.2).
pub const MAX_WORLD_INFO_RECURSION_STEPS: u32 = 10;

/// Scan configuration controlling which extra context blocks participate in keyword matching
/// and optional overrides for scan depth, token budget, allowed insertion positions, and RNG seed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldInfoScanConfig {
    pub scan_depth_override: Option<u32>,
    /// When `Some(cap)`, enforces a single global token budget across all books.
    /// When `None`, each book independently enforces its own `book.token_budget`.
    pub token_budget_override: Option<u32>,
    /// Optional whitelist of insertion positions to evaluate (e.g., when a preset disables
    /// `world_info_before` or `world_info_after`). `None` evaluates all positions.
    pub allowed_positions: Option<Vec<WorldInfoPosition>>,
    pub include_character_description: bool,
    pub include_character_personality: bool,
    pub include_scenario: bool,
    pub include_persona: bool,
    pub include_author_note: bool,
    /// Optional deterministic seed controlling `entry.probability` rolls (`1..100`).
    pub rng_seed: Option<u64>,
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

/// Explains why an entry was activated during evaluation (surfaced in Prompt Inspector).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationReason {
    Constant,
    DirectMatch,
    RegexMatch,
    Recursive { step: u32 },
    Sticky { remaining_turns: u32 },
}

/// Reason an enabled entry was suppressed by the temporal state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporalSuppressionReason {
    Delay,
    Cooldown,
}

/// Entry suppressed on the current turn due to `delay` or `cooldown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppressedTemporalEntry {
    pub uid: String,
    /// Entry title taken from `WorldInfoEntry::comment`; empty when unset.
    pub name: String,
    pub reason: TemporalSuppressionReason,
    pub remaining_turns: u32,
}

/// A single World Info entry that triggered and passed the token budget gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivatedWorldInfoEntry {
    pub uid: String,
    /// Entry title taken from `WorldInfoEntry::comment`; empty when unset.
    pub name: String,
    pub content: String,
    pub position: WorldInfoPosition,
    pub depth: u32,
    pub role: MessageRole,
    pub order: i32,
    pub priority: i32,
    pub constant: bool,
    pub activation_reason: ActivationReason,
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
    /// Entries suppressed on the current turn due to `delay` or `cooldown`.
    pub suppressed_temporal: Vec<SuppressedTemporalEntry>,
    /// Total estimated tokens consumed by `activated` entries.
    pub used_tokens: u32,
    /// Effective token budget enforced during this evaluation.
    pub effective_token_budget: u32,
    /// Non-fatal diagnostics (e.g., `RegexUnsupported` / `RegexBudgetExceeded`).
    pub diagnostics: Vec<EngineDiagnostic>,
}

struct MatchedCandidate<'a> {
    uid: String,
    entry: &'a WorldInfoEntry,
    expanded_content: String,
    activation_reason: ActivationReason,
    book_index: usize,
    entry_index: usize,
}

enum TemporalTurnStatus {
    Ready,
    Sticky { remaining_turns: u32 },
    Cooldown { remaining_turns: u32 },
}

/// Evaluates World Info books against raw entry content (no macro expansion).
pub fn evaluate_world_info(input: &WorldInfoScanInput<'_>) -> WorldInfoEvaluation {
    evaluate_world_info_with_expander(input, |content| content.to_owned())
}

/// Evaluates World Info books, expanding each matched candidate's content via `expand_content`
/// once per activation (shared across recursive scanning and final emission so random/roll macros
/// stay consistent) before enforcing token budgets.
///
/// Budget model:
/// - If `config.token_budget_override` is `Some(global_cap)`, all books compete globally under
///   `global_cap` ordered by `(constant DESC, priority DESC, order ASC, book_index ASC, entry_index ASC)`.
/// - If `config.token_budget_override` is `None`, each book independently enforces its own
///   `book.token_budget` so one book with a larger budget cannot bypass another book's cap.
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
            .fold(0u32, |acc, book| acc.saturating_add(book.token_budget))
    });

    let mut rng = match input.config.rng_seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_entropy(),
    };
    let regex_limits = RegexLimits::default();
    let current_turns = input.history_texts.len();

    let mut diagnostics = Vec::new();
    let mut suppressed_temporal: Vec<SuppressedTemporalEntry> = Vec::new();
    let mut matched: Vec<MatchedCandidate<'_>> = Vec::new();
    let mut activated_set: HashSet<(usize, usize)> = HashSet::new();
    let mut suppressed_set: HashSet<(usize, usize)> = HashSet::new();
    let mut prev_round_indices: Vec<usize> = Vec::new();
    let mut max_effective_recursion_steps: u32 = 0;

    let position_allowed = |pos: WorldInfoPosition| {
        input
            .config
            .allowed_positions
            .as_ref()
            .is_none_or(|allowed| allowed.contains(&pos))
    };

    // Round 0: Delay gate, Constant, Sticky/Cooldown temporal replay, and direct/regex matches.
    for (book_index, book) in input.books.iter().enumerate() {
        if book.recursive_scanning && book.max_recursion_steps > 0 {
            let eff = book.max_recursion_steps.min(MAX_WORLD_INFO_RECURSION_STEPS);
            if eff > max_effective_recursion_steps {
                max_effective_recursion_steps = eff;
            }
        }

        let effective_depth = input.config.scan_depth_override.unwrap_or(book.scan_depth);
        let needs_haystack = book
            .entries
            .iter()
            .any(|entry| entry.enabled && !entry.constant && position_allowed(entry.position));

        let (haystack, haystack_lower) = if needs_haystack {
            let raw = build_scan_haystack(input, effective_depth);
            let lower = raw.to_lowercase();
            (raw, lower)
        } else {
            (String::new(), String::new())
        };

        for (entry_index, entry) in book.entries.iter().enumerate() {
            if !entry.enabled || !position_allowed(entry.position) {
                continue;
            }

            let uid = resolve_entry_uid(entry, book_index, entry_index);

            // Delay gate: requires at least `entry.delay` turns in active branch history.
            if entry.delay > 0 && current_turns < entry.delay as usize {
                let remaining = entry.delay.saturating_sub(current_turns as u32);
                suppressed_temporal.push(SuppressedTemporalEntry {
                    uid,
                    name: entry.comment.clone(),
                    reason: TemporalSuppressionReason::Delay,
                    remaining_turns: remaining,
                });
                suppressed_set.insert((book_index, entry_index));
                continue;
            }

            // Constant entries bypass keyword matching and probability checks.
            if entry.constant {
                let expanded_content = expand_content(&entry.content);
                let cand_idx = matched.len();
                matched.push(MatchedCandidate {
                    uid,
                    entry,
                    expanded_content,
                    activation_reason: ActivationReason::Constant,
                    book_index,
                    entry_index,
                });
                activated_set.insert((book_index, entry_index));
                prev_round_indices.push(cand_idx);
                continue;
            }

            // Deterministic prefix replay for entries using `sticky` or `cooldown`.
            if entry.sticky > 0 || entry.cooldown > 0 {
                match evaluate_temporal_status(
                    entry,
                    input.history_texts,
                    effective_depth,
                    regex_limits,
                    &uid,
                ) {
                    TemporalTurnStatus::Sticky { remaining_turns } => {
                        let expanded_content = expand_content(&entry.content);
                        let cand_idx = matched.len();
                        matched.push(MatchedCandidate {
                            uid,
                            entry,
                            expanded_content,
                            activation_reason: ActivationReason::Sticky { remaining_turns },
                            book_index,
                            entry_index,
                        });
                        activated_set.insert((book_index, entry_index));
                        prev_round_indices.push(cand_idx);
                        continue;
                    }
                    TemporalTurnStatus::Cooldown { remaining_turns } => {
                        suppressed_temporal.push(SuppressedTemporalEntry {
                            uid,
                            name: entry.comment.clone(),
                            reason: TemporalSuppressionReason::Cooldown,
                            remaining_turns,
                        });
                        suppressed_set.insert((book_index, entry_index));
                        continue;
                    }
                    TemporalTurnStatus::Ready => {}
                }
            }

            if entry_matches_with_diagnostics(
                entry,
                &haystack,
                &haystack_lower,
                regex_limits,
                &uid,
                Some(&mut diagnostics),
            ) && passes_probability(entry, &mut rng)
            {
                let activation_reason = if entry.use_regex {
                    ActivationReason::RegexMatch
                } else {
                    ActivationReason::DirectMatch
                };
                let expanded_content = expand_content(&entry.content);
                let cand_idx = matched.len();
                matched.push(MatchedCandidate {
                    uid,
                    entry,
                    expanded_content,
                    activation_reason,
                    book_index,
                    entry_index,
                });
                activated_set.insert((book_index, entry_index));
                prev_round_indices.push(cand_idx);
            }
        }
    }

    // Rounds 1..=max_effective_recursion_steps: cycle-safe multi-step recursive scanning.
    for step in 1..=max_effective_recursion_steps {
        let mut rec_parts: Vec<&str> = Vec::new();
        for &cand_idx in &prev_round_indices {
            let cand = &matched[cand_idx];
            if !cand.entry.prevent_recursion && !cand.expanded_content.trim().is_empty() {
                rec_parts.push(cand.expanded_content.as_str());
            }
        }
        if rec_parts.is_empty() {
            break;
        }
        let rec_haystack = rec_parts.join("\n");
        let rec_haystack_lower = rec_haystack.to_lowercase();

        let mut next_round_indices: Vec<usize> = Vec::new();

        for (book_index, book) in input.books.iter().enumerate() {
            if !book.recursive_scanning {
                continue;
            }
            let book_cap = book.max_recursion_steps.min(MAX_WORLD_INFO_RECURSION_STEPS);
            if step > book_cap {
                continue;
            }

            for (entry_index, entry) in book.entries.iter().enumerate() {
                if !entry.enabled
                    || entry.constant
                    || entry.exclude_recursion
                    || !position_allowed(entry.position)
                {
                    continue;
                }
                if activated_set.contains(&(book_index, entry_index))
                    || suppressed_set.contains(&(book_index, entry_index))
                {
                    continue;
                }

                let uid = resolve_entry_uid(entry, book_index, entry_index);
                if entry_matches_with_diagnostics(
                    entry,
                    &rec_haystack,
                    &rec_haystack_lower,
                    regex_limits,
                    &uid,
                    Some(&mut diagnostics),
                ) && passes_probability(entry, &mut rng)
                {
                    let expanded_content = expand_content(&entry.content);
                    let cand_idx = matched.len();
                    matched.push(MatchedCandidate {
                        uid,
                        entry,
                        expanded_content,
                        activation_reason: ActivationReason::Recursive { step },
                        book_index,
                        entry_index,
                    });
                    activated_set.insert((book_index, entry_index));
                    next_round_indices.push(cand_idx);
                }
            }
        }

        if next_round_indices.is_empty() {
            break;
        }
        prev_round_indices = next_round_indices;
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
    let mut book_used_tokens: Vec<u32> = vec![0; input.books.len()];

    for cand in matched {
        if cand.expanded_content.trim().is_empty() {
            continue;
        }
        let tokens = estimate_tokens(&cand.expanded_content);

        let fits_budget = if let Some(global_cap) = input.config.token_budget_override {
            used_tokens.saturating_add(tokens) <= global_cap
        } else {
            let book_cap = input
                .books
                .get(cand.book_index)
                .map_or(0, |b| b.token_budget);
            let book_used = book_used_tokens.get(cand.book_index).copied().unwrap_or(0);
            book_used.saturating_add(tokens) <= book_cap
        };

        if fits_budget {
            used_tokens = used_tokens.saturating_add(tokens);
            if let Some(slot) = book_used_tokens.get_mut(cand.book_index) {
                *slot = slot.saturating_add(tokens);
            }
            activated.push(ActivatedWorldInfoEntry {
                uid: cand.uid,
                name: cand.entry.comment.clone(),
                content: cand.expanded_content,
                position: cand.entry.position,
                depth: cand.entry.depth,
                role: cand.entry.role,
                order: cand.entry.order,
                priority: cand.entry.priority,
                constant: cand.entry.constant,
                activation_reason: cand.activation_reason,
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
        suppressed_temporal,
        used_tokens,
        effective_token_budget,
        diagnostics,
    }
}

/// Evaluates `sticky` / `cooldown` state on the current turn (`history_texts.len()`) by
/// deterministically replaying natural matches over strictly earlier history prefixes `1..N`.
///
/// Interval semantics after a natural hit at turn `t0`:
/// - `t in (t0, t0 + sticky]`: `Sticky { remaining_turns }` (forced active, no keyword/prob gate).
/// - `t in (t0 + sticky, t0 + sticky + cooldown]`: `Cooldown { remaining_turns }` (suppressed).
/// - `t > t0 + sticky + cooldown`: recovered (`Ready` for natural matching).
fn evaluate_temporal_status(
    entry: &WorldInfoEntry,
    history_texts: &[&str],
    scan_depth: u32,
    regex_limits: RegexLimits,
    uid: &str,
) -> TemporalTurnStatus {
    let current_turn = history_texts.len();
    if current_turn == 0 || entry.probability == 0 {
        return TemporalTurnStatus::Ready;
    }

    let sticky = entry.sticky as usize;
    let cooldown = entry.cooldown as usize;
    let delay = entry.delay as usize;
    let active_cycle = sticky.saturating_add(cooldown);
    let depth = usize::try_from(scan_depth).unwrap_or(usize::MAX);

    let mut last_triggered_at: Option<usize> = None;

    for t in 1..current_turn {
        if delay > 0 && t < delay {
            continue;
        }
        if let Some(t0) = last_triggered_at {
            if t.saturating_sub(t0) <= active_cycle {
                continue;
            }
        }
        if depth == 0 {
            continue;
        }
        let start = t.saturating_sub(depth);
        let turn_haystack = history_texts[start..t]
            .iter()
            .copied()
            .filter(|s| !s.is_empty())
            .collect::<Vec<&str>>()
            .join("\n");
        if turn_haystack.is_empty() {
            continue;
        }
        let turn_lower = turn_haystack.to_lowercase();
        if entry_matches_with_diagnostics(
            entry,
            &turn_haystack,
            &turn_lower,
            regex_limits,
            uid,
            None,
        ) {
            last_triggered_at = Some(t);
        }
    }

    let Some(t0) = last_triggered_at else {
        return TemporalTurnStatus::Ready;
    };
    let elapsed = current_turn.saturating_sub(t0);
    if sticky > 0 && elapsed >= 1 && elapsed <= sticky {
        let remaining = entry
            .sticky
            .saturating_add(1)
            .saturating_sub(elapsed as u32);
        TemporalTurnStatus::Sticky {
            remaining_turns: remaining,
        }
    } else if cooldown > 0 && elapsed > sticky && elapsed <= active_cycle {
        let total_window = entry.sticky.saturating_add(entry.cooldown);
        let remaining = total_window
            .saturating_add(1)
            .saturating_sub(elapsed as u32);
        TemporalTurnStatus::Cooldown {
            remaining_turns: remaining,
        }
    } else {
        TemporalTurnStatus::Ready
    }
}

/// Checks `entry.probability` during natural match evaluation (`0` never, `>= 100` always).
fn passes_probability(entry: &WorldInfoEntry, rng: &mut StdRng) -> bool {
    if entry.probability == 0 {
        return false;
    }
    if entry.probability >= 100 {
        return true;
    }
    rng.gen_range(0u8..100u8) < entry.probability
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

fn entry_matches_with_diagnostics(
    entry: &WorldInfoEntry,
    haystack: &str,
    haystack_lower: &str,
    regex_limits: RegexLimits,
    uid: &str,
    mut diagnostics: Option<&mut Vec<EngineDiagnostic>>,
) -> bool {
    let primary_keys: Vec<&str> = entry
        .keys
        .iter()
        .map(String::as_str)
        .filter(|k| !k.trim().is_empty())
        .collect();
    if primary_keys.is_empty() {
        return false;
    }

    let mut primary_hit = false;
    for key in primary_keys {
        if matches_entry_key(
            haystack,
            haystack_lower,
            key,
            entry,
            regex_limits,
            uid,
            diagnostics.as_deref_mut(),
        ) {
            primary_hit = true;
            break;
        }
    }
    if !primary_hit {
        return false;
    }

    // Honor imported CCv2/CCv3 entries that explicitly set `"selective": false` even when
    // `secondary_keys` is non-empty.
    if matches!(
        entry
            .extensions
            .get(crate::formats::lorebook::DUSK_LORE_SELECTIVE_EXT_KEY),
        Some(serde_json::Value::Bool(false))
    ) {
        return true;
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

    match entry.selective_logic {
        SelectiveLogic::AndAny => {
            for key in secondary_keys {
                if matches_entry_key(
                    haystack,
                    haystack_lower,
                    key,
                    entry,
                    regex_limits,
                    uid,
                    diagnostics.as_deref_mut(),
                ) {
                    return true;
                }
            }
            false
        }
        SelectiveLogic::AndAll => {
            for key in secondary_keys {
                if !matches_entry_key(
                    haystack,
                    haystack_lower,
                    key,
                    entry,
                    regex_limits,
                    uid,
                    diagnostics.as_deref_mut(),
                ) {
                    return false;
                }
            }
            true
        }
        SelectiveLogic::NotAny => {
            for key in secondary_keys {
                if matches_entry_key(
                    haystack,
                    haystack_lower,
                    key,
                    entry,
                    regex_limits,
                    uid,
                    diagnostics.as_deref_mut(),
                ) {
                    return false;
                }
            }
            true
        }
        SelectiveLogic::NotAll => {
            for key in secondary_keys {
                if !matches_entry_key(
                    haystack,
                    haystack_lower,
                    key,
                    entry,
                    regex_limits,
                    uid,
                    diagnostics.as_deref_mut(),
                ) {
                    return true;
                }
            }
            false
        }
    }
}

fn matches_entry_key(
    haystack: &str,
    haystack_lower: &str,
    raw_key: &str,
    entry: &WorldInfoEntry,
    regex_limits: RegexLimits,
    uid: &str,
    diagnostics: Option<&mut Vec<EngineDiagnostic>>,
) -> bool {
    if entry.use_regex {
        match compile_and_match_regex(raw_key, entry.case_sensitive, haystack, regex_limits) {
            Ok(matched) => matched,
            Err(mut diag) => {
                if let Some(list) = diagnostics {
                    diag.source_id = uid.to_owned();
                    list.push(diag);
                }
                false
            }
        }
    } else {
        matches_keyword(
            haystack,
            haystack_lower,
            raw_key,
            entry.case_sensitive,
            entry.match_whole_words,
        )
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

    let check_left = needle.chars().next().is_some_and(is_non_cjk_word_char);
    let check_right = needle.chars().last().is_some_and(is_non_cjk_word_char);

    // Pure CJK or non-word-bounded keywords use exact substring matching.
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
                .is_none_or(|c| !is_non_cjk_word_char(c));
        let right_ok = !check_right
            || haystack[end..]
                .chars()
                .next()
                .is_none_or(|c| !is_non_cjk_word_char(c));

        if left_ok && right_ok {
            return true;
        }

        // Advance by one UTF-8 character so overlapping occurrences are never skipped.
        let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
        search_from = start + step;
    }

    false
}

/// Returns `true` for ASCII / non-CJK alphanumeric word characters and `_`.
/// CJK characters return `false` so CJK-adjacent non-CJK keywords (e.g. `魔法mana光辉`)
/// still match cleanly while accented Latin words (e.g. `café`) respect word boundaries.
fn is_non_cjk_word_char(c: char) -> bool {
    c == '_' || (c.is_alphanumeric() && !is_cjk_char(c))
}
