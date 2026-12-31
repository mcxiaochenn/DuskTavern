//! Pure, IO-free group chat turn scheduling engine (v0.3).
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §7 and `docs/DATA_AND_SYNC_SPEC.md` §3.6:
//! - Filters disabled (`!enabled`) and muted (`muted`, unless manually called) members.
//! - Honors `allow_self_response == false` without deadlocking when only one member is eligible.
//! - Supports `Natural` (earliest mention match with English word boundaries / CJK substrings,
//!   tie-broken by `order ASC, character_id ASC`; weighted `talkativeness` fallback with uniform
//!   fallback when all weights are `0.0`), `List` (deterministic round-robin), and `Manual`.

use std::collections::{BTreeMap, HashSet};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::domain::chat::{ChatMessage, GroupActivationStrategy, GroupMember};
use crate::domain::MessageRole;
use crate::engine::tokenizer::is_cjk_char;

/// Input bundle for pure group chat speaker selection.
#[derive(Debug, Clone)]
pub struct GroupScheduleInput<'a> {
    pub members: &'a [GroupMember],
    /// Maps `character_id` -> `(name, nickname)`.
    pub character_names: &'a BTreeMap<String, (String, Option<String>)>,
    pub strategy: GroupActivationStrategy,
    pub allow_self_response: bool,
    /// Ordered oldest-to-newest messages along the active conversation branch.
    pub recent_messages: &'a [ChatMessage],
    /// Optional explicit speaker ID (manual call wakes muted members and bypasses self-repeat guard).
    pub manual_character_id: Option<&'a str>,
    /// Optional deterministic RNG seed for `Natural` weighted/uniform fallback draws.
    pub rng_seed: Option<u64>,
}

/// Reason explaining why a member was selected by [`schedule_next_speaker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupScheduleReason {
    Manual,
    MentionMatch,
    TalkativenessWeighted,
    UniformFallback,
    ListRoundRobin,
    OnlyEligibleFallback,
}

/// Outcome of a single group chat scheduling decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupScheduleOutcome {
    Selected {
        character_id: String,
        reason: GroupScheduleReason,
    },
    AwaitManualSelection,
    NoEligibleMember,
}

/// Selects the next speaking member for a group chat deterministically given `input`.
pub fn schedule_next_speaker(input: &GroupScheduleInput<'_>) -> GroupScheduleOutcome {
    // 1. Explicit manual selection (allowed in all modes; wakes muted members, requires enabled).
    if let Some(manual_id) = input
        .manual_character_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let valid_member = input
            .members
            .iter()
            .any(|m| m.character_id == manual_id && m.enabled);
        return if valid_member {
            GroupScheduleOutcome::Selected {
                character_id: manual_id.to_owned(),
                reason: GroupScheduleReason::Manual,
            }
        } else if input.strategy == GroupActivationStrategy::Manual {
            GroupScheduleOutcome::AwaitManualSelection
        } else {
            GroupScheduleOutcome::NoEligibleMember
        };
    }

    if input.strategy == GroupActivationStrategy::Manual {
        return GroupScheduleOutcome::AwaitManualSelection;
    }

    // 2. Build deterministic ordered active pool (sort & dedup by character_id BEFORE
    //    filtering enabled && !muted so duplicate entries cannot resurrect a muted/disabled member).
    let mut ordered_all: Vec<&GroupMember> = input.members.iter().collect();
    ordered_all.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| a.character_id.cmp(&b.character_id))
    });
    let mut seen_ids: HashSet<&str> = HashSet::new();
    ordered_all.retain(|m| seen_ids.insert(m.character_id.as_str()));
    let ordered_active: Vec<&GroupMember> = ordered_all
        .into_iter()
        .filter(|m| m.enabled && !m.muted)
        .collect();

    if ordered_active.is_empty() {
        return GroupScheduleOutcome::NoEligibleMember;
    }

    // Last non-deleted, non-hidden, non-system message speaker (only counted if Assistant, so an
    // intervening User message — even if carrying a speaker_id — resets self-repeat guard).
    let last_non_system_speaker_id = input
        .recent_messages
        .iter()
        .rev()
        .find(|m| !m.deleted && !m.is_hidden() && m.role != MessageRole::System)
        .filter(|m| m.role == MessageRole::Assistant)
        .and_then(|m| m.speaker_id.as_deref());

    // 3. Apply `allow_self_response == false` anti-spam guard without deadlocking a 1-member pool.
    let mut pool: Vec<&GroupMember> = ordered_active.clone();
    let mut sole_self_fallback = false;
    if !input.allow_self_response {
        if let Some(last_id) = last_non_system_speaker_id {
            if pool.iter().any(|m| m.character_id == last_id) {
                if pool.len() > 1 {
                    pool.retain(|m| m.character_id != last_id);
                } else {
                    sole_self_fallback = true;
                }
            }
        }
    }

    if pool.is_empty() {
        return GroupScheduleOutcome::NoEligibleMember;
    }

    match input.strategy {
        GroupActivationStrategy::Manual => GroupScheduleOutcome::AwaitManualSelection,
        GroupActivationStrategy::List => {
            // Round-robin continues after the most recent non-deleted, non-hidden assistant speaker
            // (so intervening user messages do not reset rotation back to member 0).
            let last_assistant_speaker_id = input
                .recent_messages
                .iter()
                .rev()
                .find(|m| !m.deleted && !m.is_hidden() && m.role == MessageRole::Assistant)
                .and_then(|m| m.speaker_id.as_deref());

            let selected = if let Some(last_idx) = last_assistant_speaker_id
                .and_then(|id| ordered_active.iter().position(|m| m.character_id == id))
            {
                let total = ordered_active.len();
                (1..=total)
                    .map(|offset| ordered_active[(last_idx + offset) % total])
                    .find(|cand| pool.iter().any(|p| p.character_id == cand.character_id))
                    .unwrap_or(pool[0])
            } else {
                pool[0]
            };

            let reason = if sole_self_fallback {
                GroupScheduleReason::OnlyEligibleFallback
            } else {
                GroupScheduleReason::ListRoundRobin
            };
            GroupScheduleOutcome::Selected {
                character_id: selected.character_id.clone(),
                reason,
            }
        }
        GroupActivationStrategy::Natural => {
            // Check latest non-deleted, non-hidden message for earliest mention match.
            let latest_text = input
                .recent_messages
                .iter()
                .rev()
                .find(|m| !m.deleted && !m.is_hidden())
                .and_then(|m| m.active_swipe_ref())
                .map(|s| s.content.as_str())
                .unwrap_or("");

            if !latest_text.trim().is_empty() {
                let haystack_lower = latest_text.to_lowercase();
                let mut best_match: Option<(usize, u32, &str)> = None;

                for member in &pool {
                    let Some((name, nickname)) = input.character_names.get(&member.character_id)
                    else {
                        continue;
                    };
                    let mut earliest: Option<usize> = None;
                    for alias in std::iter::once(name.as_str()).chain(nickname.as_deref()) {
                        if let Some(pos) = find_earliest_mention_pos(&haystack_lower, alias) {
                            earliest = Some(earliest.map_or(pos, |cur| cur.min(pos)));
                        }
                    }
                    if let Some(pos) = earliest {
                        let cand_key = (pos, member.order, member.character_id.as_str());
                        if best_match.is_none_or(|cur| cand_key < cur) {
                            best_match = Some(cand_key);
                        }
                    }
                }

                if let Some((_, _, char_id)) = best_match {
                    return GroupScheduleOutcome::Selected {
                        character_id: char_id.to_owned(),
                        reason: GroupScheduleReason::MentionMatch,
                    };
                }
            }

            // Fallback: weighted random draw by clamped `talkativeness`, or uniform when all 0.0.
            let mut rng = match input.rng_seed {
                Some(seed) => StdRng::seed_from_u64(seed),
                None => StdRng::from_entropy(),
            };

            let weights: Vec<f64> = pool
                .iter()
                .map(|m| {
                    if m.talkativeness.is_finite() {
                        m.talkativeness.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect();
            let total_weight: f64 = weights.iter().sum();

            if total_weight <= 0.0 {
                let idx = rng.gen_range(0..pool.len());
                let reason = if sole_self_fallback {
                    GroupScheduleReason::OnlyEligibleFallback
                } else {
                    GroupScheduleReason::UniformFallback
                };
                return GroupScheduleOutcome::Selected {
                    character_id: pool[idx].character_id.clone(),
                    reason,
                };
            }

            let roll = rng.gen_range(0.0..total_weight);
            let mut acc = 0.0;
            let mut chosen: Option<&GroupMember> = None;
            let mut last_positive: Option<&GroupMember> = None;
            for (member, weight) in pool.iter().zip(weights.iter()) {
                if *weight <= 0.0 {
                    continue;
                }
                last_positive = Some(*member);
                acc += *weight;
                if roll < acc {
                    chosen = Some(*member);
                    break;
                }
            }
            let selected = chosen.or(last_positive).unwrap_or(pool[0]);
            let reason = if sole_self_fallback {
                GroupScheduleReason::OnlyEligibleFallback
            } else {
                GroupScheduleReason::TalkativenessWeighted
            };
            GroupScheduleOutcome::Selected {
                character_id: selected.character_id.clone(),
                reason,
            }
        }
    }
}

fn is_non_cjk_word_char(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !is_cjk_char(c)
}

fn find_earliest_mention_pos(haystack_lower: &str, raw_alias: &str) -> Option<usize> {
    let alias = raw_alias.trim();
    if alias.is_empty() {
        return None;
    }
    let needle = alias.to_lowercase();
    if needle.is_empty() || haystack_lower.len() < needle.len() {
        return None;
    }

    let check_left = needle.chars().next().is_some_and(is_non_cjk_word_char);
    let check_right = needle.chars().last().is_some_and(is_non_cjk_word_char);

    let mut search_from = 0usize;
    while let Some(rel) = haystack_lower[search_from..].find(&needle) {
        let start = search_from + rel;
        let end = start + needle.len();

        let left_ok = if check_left {
            !haystack_lower[..start]
                .chars()
                .next_back()
                .is_some_and(is_non_cjk_word_char)
        } else {
            true
        };
        let right_ok = if check_right {
            !haystack_lower[end..]
                .chars()
                .next()
                .is_some_and(is_non_cjk_word_char)
        } else {
            true
        };

        if left_ok && right_ok {
            return Some(start);
        }

        let step = haystack_lower[start..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        search_from = start + step;
    }
    None
}
