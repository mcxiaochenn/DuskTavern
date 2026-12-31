//! Ordered prompt assembly and context-window history trimming.
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §6.1, `docs/DATA_AND_SYNC_SPEC.md` §3.4,
//! and `docs/plans/v0.1-mvp-plan.md` Task V1-4.

use std::collections::BTreeMap;

use jiff::tz::Offset;
use jiff::Timestamp;
use rand::rngs::StdRng;
use rand::SeedableRng;

use crate::domain::character::{CharacterData, RegexPlacement};
use crate::domain::chat::{AuthorNote, ChatMessage, ChatSummary, GroupGenerationMode, GroupMember};
use crate::domain::common::{DuskError, DuskErrorCode};
use crate::domain::persona::{PersonaData, PersonaInjectionPosition};
use crate::domain::preset::{PresetData, PromptBlockKind};
use crate::domain::world_info::{WorldInfoData, WorldInfoPosition};
use crate::domain::MessageRole;
use crate::engine::macro_engine::{expand_macros_with_rng, MacroContext};
use crate::engine::regex_pipe::{
    apply_regex_scripts, collect_ordered_scripts, RegexExecutionTrack, RegexLimits,
};
use crate::engine::tokenizer::estimate_chat_message_tokens;
use crate::engine::world_info::{
    evaluate_world_info_with_expander, ActivatedWorldInfoEntry, SuppressedTemporalEntry,
    WorldInfoScanConfig, WorldInfoScanInput,
};
use crate::engine::EngineDiagnostic;

/// Unified message role for assembled LLM prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    System,
    User,
    Assistant,
}

impl From<MessageRole> for PromptRole {
    fn from(role: MessageRole) -> Self {
        match role {
            MessageRole::System => Self::System,
            MessageRole::User => Self::User,
            MessageRole::Assistant => Self::Assistant,
        }
    }
}

impl From<PromptRole> for MessageRole {
    fn from(role: PromptRole) -> Self {
        match role {
            PromptRole::System => Self::System,
            PromptRole::User => Self::User,
            PromptRole::Assistant => Self::Assistant,
        }
    }
}

/// Single assembled message ready to be sent to a provider adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledMessage {
    pub role: PromptRole,
    pub content: String,
    /// Origin identifier (e.g., `"main_system"`, `"world_info:entry-001"`, `"chat_history"`).
    pub source_tag: String,
}

/// Lightweight conversation history turn supplied to [`build_prompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptHistoryMessage {
    pub id: String,
    pub role: PromptRole,
    pub speaker_name: String,
    pub content: String,
}

impl PromptHistoryMessage {
    /// Creates a history turn with an empty ID and speaker name.
    pub fn new(role: PromptRole, content: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            role,
            speaker_name: String::new(),
            content: content.into(),
        }
    }

    /// Converts persisted domain [`ChatMessage`] nodes (oldest-to-newest along the active path)
    /// into [`PromptHistoryMessage`] entries, skipping soft-deleted nodes and resolving each
    /// node's active swipe.
    pub fn from_chat_messages(messages: &[ChatMessage]) -> Vec<Self> {
        Self::from_chat_messages_with_options(messages, false)
    }

    /// Variant of [`Self::from_chat_messages`] that optionally prepends stored reasoning text
    /// for assistant turns when `include_reasoning` is enabled.
    pub fn from_chat_messages_with_options(
        messages: &[ChatMessage],
        include_reasoning: bool,
    ) -> Vec<Self> {
        messages
            .iter()
            .filter(|msg| !msg.deleted && !msg.is_hidden())
            .filter_map(|msg| {
                let swipe = msg.active_swipe_ref()?;
                let content = if include_reasoning {
                    if let Some(reasoning) = swipe
                        .reasoning
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        format!("<think>\n{reasoning}\n</think>\n{}", swipe.content)
                    } else {
                        swipe.content.clone()
                    }
                } else {
                    swipe.content.clone()
                };
                Some(Self {
                    id: msg.id.clone(),
                    role: PromptRole::from(msg.role),
                    speaker_name: msg.speaker_name.clone(),
                    content,
                })
            })
            .collect()
    }
}

/// Core facts block injected from a single mounted long-term memory bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMemoryCoreBlock {
    pub bank_name: String,
    /// `(key, content)` pairs.
    pub facts: Vec<(String, String)>,
}

/// Recalled episodic memory item injected from a mounted long-term memory bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptMemoryEpisodeItem {
    pub bank_name: String,
    pub content: String,
}

/// Structured long-term memory context injected after character definitions and before chat history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptMemoryContext {
    pub core_blocks: Vec<PromptMemoryCoreBlock>,
    pub recalled_episodes: Vec<PromptMemoryEpisodeItem>,
}

impl PromptMemoryContext {
    /// Converts a [`crate::memory::MemoryRecallReport`] into a prompt injection context,
    /// returning `None` when both Core and Episodes are empty.
    pub fn from_recall_report(report: &crate::memory::MemoryRecallReport) -> Option<Self> {
        if report.is_empty() {
            return None;
        }
        let core_blocks: Vec<PromptMemoryCoreBlock> = report
            .core_blocks
            .iter()
            .filter(|b| !b.facts.is_empty())
            .map(|b| PromptMemoryCoreBlock {
                bank_name: b.bank_name.clone(),
                facts: b
                    .facts
                    .iter()
                    .map(|f| (f.key.clone(), f.content.clone()))
                    .collect(),
            })
            .collect();
        let mut recalled_episodes = Vec::new();
        for block in &report.episode_blocks {
            for item in &block.items {
                if !item.content.trim().is_empty() {
                    recalled_episodes.push(PromptMemoryEpisodeItem {
                        bank_name: block.bank_name.clone(),
                        content: item.content.clone(),
                    });
                }
            }
        }
        if core_blocks.is_empty() && recalled_episodes.is_empty() {
            None
        } else {
            Some(Self {
                core_blocks,
                recalled_episodes,
            })
        }
    }

    pub fn format_core_block(&self) -> Option<String> {
        if self.core_blocks.is_empty() {
            return None;
        }
        let mut lines = vec!["[长期核心印象]".to_owned()];
        for block in &self.core_blocks {
            if !block.bank_name.trim().is_empty() {
                lines.push(format!("### {}", block.bank_name.trim()));
            }
            for (k, v) in &block.facts {
                lines.push(format!("- {k}: {v}"));
            }
        }
        Some(lines.join("\n"))
    }

    pub fn format_recall_block(&self) -> Option<String> {
        if self.recalled_episodes.is_empty() {
            return None;
        }
        let mut lines = vec!["[相关记忆回忆]".to_owned()];
        for ep in &self.recalled_episodes {
            if ep.bank_name.trim().is_empty() {
                lines.push(format!("- {}", ep.content.trim()));
            } else {
                lines.push(format!("- ({}) {}", ep.bank_name.trim(), ep.content.trim()));
            }
        }
        Some(lines.join("\n"))
    }
}

/// Pure, IO-free input for [`build_prompt`].
#[derive(Debug, Clone)]
pub struct PromptAssemblyInput {
    pub preset: PresetData,
    pub character: CharacterData,
    pub persona: Option<PersonaData>,
    pub world_infos: Vec<WorldInfoData>,
    pub author_note: Option<AuthorNote>,
    /// Optional rolling story summary injected at its configured depth when anchored on the active branch.
    pub summary: Option<ChatSummary>,
    /// Optional long-term memory context (Core + Recalled Episodes) injected before chat history.
    pub memory_context: Option<PromptMemoryContext>,
    /// Optional full active-branch ancestor message IDs (including hidden nodes) for summary anchor validation.
    pub active_branch_msg_ids: Vec<String>,
    /// Active branch conversation turns ordered oldest-to-newest.
    pub history: Vec<PromptHistoryMessage>,
    pub world_info_config: WorldInfoScanConfig,
    /// Reference UTC timestamp used for `{{time}}`, `{{date}}`, and `{{weekday}}`.
    pub now: Timestamp,
    /// Local timezone offset in seconds (e.g., `+28800` for UTC+08:00).
    pub utc_offset_seconds: i32,
    /// Optional deterministic RNG seed for `{{random::...}}` and `{{roll:...}}`.
    pub rng_seed: Option<u64>,
}

impl Default for PromptAssemblyInput {
    fn default() -> Self {
        Self {
            preset: PresetData::default(),
            character: CharacterData::default(),
            persona: None,
            world_infos: Vec::new(),
            author_note: None,
            summary: None,
            memory_context: None,
            active_branch_msg_ids: Vec::new(),
            history: Vec::new(),
            world_info_config: WorldInfoScanConfig::default(),
            now: Timestamp::UNIX_EPOCH,
            utc_offset_seconds: 0,
            rng_seed: None,
        }
    }
}

/// Output produced by [`build_prompt`], including assembly diagnostics and budget metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptAssemblyOutput {
    pub messages: Vec<AssembledMessage>,
    pub estimated_prompt_tokens: u32,
    pub activated_world_info_uids: Vec<String>,
    pub activated_world_info: Vec<ActivatedWorldInfoEntry>,
    pub skipped_budget_uids: Vec<String>,
    pub suppressed_temporal: Vec<SuppressedTemporalEntry>,
    pub trimmed_history_count: usize,
    pub diagnostics: Vec<EngineDiagnostic>,
}

/// Depth-anchored injection placed inside `chat_history` relative to the newest turn.
struct DepthInjection {
    depth: u32,
    category_rank: u8,
    order: i32,
    seq: usize,
    message: AssembledMessage,
}

/// Pure, IO-free input for [`build_group_swap_prompt`].
#[derive(Debug, Clone)]
pub struct GroupSwapPromptInput {
    pub preset: PresetData,
    pub group_title: String,
    pub generation_mode: GroupGenerationMode,
    pub members: Vec<GroupMember>,
    /// All group member character payloads keyed by `character_id`.
    pub member_characters: BTreeMap<String, CharacterData>,
    /// Active speaker's `character_id` (must exist in `member_characters`).
    pub active_character_id: String,
    pub persona: Option<PersonaData>,
    /// Combined world info books (active character's bound books + group `extra_world_info_ids`).
    pub world_infos: Vec<WorldInfoData>,
    pub author_note: Option<AuthorNote>,
    pub summary: Option<ChatSummary>,
    pub memory_context: Option<PromptMemoryContext>,
    /// Active branch conversation turns ordered oldest-to-newest.
    pub history: Vec<ChatMessage>,
    pub world_info_config: WorldInfoScanConfig,
    /// Reference UTC timestamp used for `{{time}}`, `{{date}}`, and `{{weekday}}`.
    pub now: Timestamp,
    /// Local timezone offset in seconds (e.g., `+28800` for UTC+08:00).
    pub utc_offset_seconds: i32,
    /// Optional deterministic RNG seed for `{{random::...}}` and `{{roll:...}}`.
    pub rng_seed: Option<u64>,
    /// Optionally prepend stored reasoning text for active speaker assistant turns.
    pub include_reasoning: bool,
}

/// Assembles a single-perspective (`Swap`) group chat prompt anchored to `active_character_id`.
///
/// - Sets `{{char}}` and character-scoped settings/regex to the active member.
/// - Injects a concise roster system block summarizing the other enabled group members.
/// - Maps only the active member's own assistant turns to `PromptRole::Assistant`; every other
///   member's assistant turn is mapped to `PromptRole::User` prefixed with `[<speaker_name>]: `.
/// - Gracefully falls back from `GroupGenerationMode::Join` to `Swap` with a non-fatal
///   `FormatUnsupported` diagnostic in v0.3.
pub fn build_group_swap_prompt(
    input: &GroupSwapPromptInput,
) -> Result<PromptAssemblyOutput, DuskError> {
    let active_character = input
        .member_characters
        .get(&input.active_character_id)
        .ok_or_else(|| {
            DuskError::new(
                DuskErrorCode::NotFound,
                "error.engine.group_member_not_found",
                format!(
                    "active group speaker '{}' not found in member_characters",
                    input.active_character_id
                ),
                false,
            )
        })?;

    let mut extra_diagnostics = Vec::new();
    if input.generation_mode == GroupGenerationMode::Join {
        extra_diagnostics.push(EngineDiagnostic::new(
            DuskErrorCode::FormatUnsupported,
            "group_generation_mode",
            "join mode falls back to swap in v0.3",
        ));
    }

    let roster_block = build_group_roster_block(
        &input.group_title,
        &input.active_character_id,
        active_character,
        &input.members,
        &input.member_characters,
    );

    let mapped_history = map_group_history_for_swap(
        &input.history,
        &input.active_character_id,
        &input.member_characters,
        input.include_reasoning,
    );

    let active_branch_msg_ids: Vec<String> = input
        .history
        .iter()
        .filter(|m| !m.deleted)
        .map(|m| m.id.clone())
        .collect();

    let single_input = PromptAssemblyInput {
        preset: input.preset.clone(),
        character: active_character.clone(),
        persona: input.persona.clone(),
        world_infos: input.world_infos.clone(),
        author_note: input.author_note.clone(),
        summary: input.summary.clone(),
        memory_context: input.memory_context.clone(),
        active_branch_msg_ids,
        history: mapped_history,
        world_info_config: input.world_info_config.clone(),
        now: input.now,
        utc_offset_seconds: input.utc_offset_seconds,
        rng_seed: input.rng_seed,
    };

    build_prompt_internal(&single_input, roster_block.as_deref(), extra_diagnostics)
}

const ROSTER_SUMMARY_MAX_CHARS: usize = 240;

fn build_group_roster_block(
    group_title: &str,
    active_character_id: &str,
    active_character: &CharacterData,
    members: &[GroupMember],
    member_characters: &BTreeMap<String, CharacterData>,
) -> Option<String> {
    let mut others: Vec<&GroupMember> = members
        .iter()
        .filter(|m| m.enabled && m.character_id != active_character_id)
        .collect();
    others.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| a.character_id.cmp(&b.character_id))
    });
    let mut seen = std::collections::HashSet::new();
    others.retain(|m| seen.insert(m.character_id.as_str()));

    let mut lines = Vec::new();
    for member in others {
        let Some(ch) = member_characters.get(&member.character_id) else {
            continue;
        };
        let display_name = match ch.nickname.as_deref().map(str::trim) {
            Some(nick) if !nick.is_empty() && nick != ch.name.trim() => {
                format!("{}（昵称：{}）", ch.name.trim(), nick)
            }
            _ => ch.name.trim().to_owned(),
        };
        let summary_source = first_non_empty_paragraph(&ch.description)
            .or_else(|| first_non_empty_paragraph(&ch.personality))
            .unwrap_or("");
        if summary_source.is_empty() {
            lines.push(format!("- {display_name}"));
        } else {
            let truncated = truncate_summary(summary_source, ROSTER_SUMMARY_MAX_CHARS);
            lines.push(format!("- {display_name}：{truncated}"));
        }
    }

    if lines.is_empty() {
        return None;
    }

    let trimmed_title = group_title.trim();
    let header = if trimmed_title.is_empty() {
        format!(
            "[在场群成员名册]\n你当前扮演的角色是：{}。\n其余在场角色：",
            active_character.name.trim()
        )
    } else {
        format!(
            "[在场群成员名册]\n当前群聊：{trimmed_title}。你当前扮演的角色是：{}。\n其余在场角色：",
            active_character.name.trim()
        )
    };
    Some(format!("{header}\n{}", lines.join("\n")))
}

fn first_non_empty_paragraph(text: &str) -> Option<&str> {
    text.split("\n\n")
        .flat_map(|block| block.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
}

fn truncate_summary(text: &str, max_chars: usize) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn map_group_history_for_swap(
    history: &[ChatMessage],
    active_character_id: &str,
    member_characters: &BTreeMap<String, CharacterData>,
    include_reasoning: bool,
) -> Vec<PromptHistoryMessage> {
    history
        .iter()
        .filter(|msg| !msg.deleted && !msg.is_hidden())
        .filter_map(|msg| {
            let swipe = msg.active_swipe_ref()?;
            let is_active_assistant = msg.role == MessageRole::Assistant
                && msg.speaker_id.as_deref() == Some(active_character_id);
            let raw_content = if include_reasoning && is_active_assistant {
                if let Some(reasoning) = swipe
                    .reasoning
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    format!("<think>\n{reasoning}\n</think>\n{}", swipe.content)
                } else {
                    swipe.content.clone()
                }
            } else {
                swipe.content.clone()
            };

            let (role, content) = if msg.role == MessageRole::System {
                (PromptRole::System, raw_content)
            } else if is_active_assistant {
                (PromptRole::Assistant, raw_content)
            } else if msg.role == MessageRole::User {
                (PromptRole::User, raw_content)
            } else {
                let speaker_label = if !msg.speaker_name.trim().is_empty() {
                    msg.speaker_name.trim()
                } else if let Some(ch) = msg
                    .speaker_id
                    .as_deref()
                    .and_then(|id| member_characters.get(id))
                    .filter(|ch| !ch.name.trim().is_empty())
                {
                    ch.name.trim()
                } else {
                    "成员"
                };
                (
                    PromptRole::User,
                    format!("[{speaker_label}]: {raw_content}"),
                )
            };

            Some(PromptHistoryMessage {
                id: msg.id.clone(),
                role,
                speaker_name: msg.speaker_name.clone(),
                content,
            })
        })
        .collect()
}

/// Assembles an ordered LLM prompt from preset blocks, character/persona fields,
/// triggered World Info entries, Author's Note, and budget-trimmed conversation history.
///
/// Chat history turns are passed through verbatim (no macro expansion) to prevent user-typed
/// text such as `{{description}}` from expanding privileged template fields.
pub fn build_prompt(input: &PromptAssemblyInput) -> Result<PromptAssemblyOutput, DuskError> {
    build_prompt_internal(input, None, Vec::new())
}

fn build_prompt_internal(
    input: &PromptAssemblyInput,
    extra_char_roster_block: Option<&str>,
    extra_diagnostics: Vec<EngineDiagnostic>,
) -> Result<PromptAssemblyOutput, DuskError> {
    if input.preset.max_context_tokens == 0 {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.engine.invalid_context_budget",
            "max_context_tokens must be greater than 0",
            false,
        ));
    }
    if input.preset.max_response_tokens >= input.preset.max_context_tokens {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.engine.invalid_context_budget",
            format!(
                "max_response_tokens ({}) must be strictly less than max_context_tokens ({})",
                input.preset.max_response_tokens, input.preset.max_context_tokens
            ),
            false,
        ));
    }
    if Offset::from_seconds(input.utc_offset_seconds).is_err() {
        return Err(DuskError::new(
            DuskErrorCode::InvalidInput,
            "error.engine.invalid_utc_offset",
            format!(
                "utc_offset_seconds ({}) is outside valid timezone offset range",
                input.utc_offset_seconds
            ),
            false,
        ));
    }

    let available_prompt_budget = input
        .preset
        .max_context_tokens
        .saturating_sub(input.preset.max_response_tokens);

    let mut rng = match input.rng_seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_entropy(),
    };

    let last_message = input
        .history
        .last()
        .map(|m| m.content.as_str())
        .unwrap_or("");
    let last_user_message = input
        .history
        .iter()
        .rev()
        .find(|m| m.role == PromptRole::User)
        .map(|m| m.content.as_str())
        .unwrap_or("");
    let last_char_message = input
        .history
        .iter()
        .rev()
        .find(|m| m.role == PromptRole::Assistant)
        .map(|m| m.content.as_str())
        .unwrap_or("");

    let user_name = input
        .persona
        .as_ref()
        .map(|p| p.name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("User");
    let persona_raw = input
        .persona
        .as_ref()
        .map(|p| p.description.as_str())
        .unwrap_or("");

    let macro_ctx = MacroContext {
        char_name: &input.character.name,
        user_name,
        persona: persona_raw,
        description: &input.character.description,
        personality: &input.character.personality,
        scenario: &input.character.scenario,
        last_message,
        last_user_message,
        last_char_message,
        now: input.now,
        utc_offset_seconds: input.utc_offset_seconds,
        rng_seed: input.rng_seed,
    };

    // 1. Expand static character, persona, and author's note fields first (never chat_history)
    //    so optional World Info extra-source scans operate on expanded text (stripping `{{// ...}}`
    //    comments and resolving `{{char}}` / `{{user}}`) without double-expanding history.
    let expanded_char_system =
        expand_non_empty(&input.character.system_prompt, &macro_ctx, &mut rng);
    let expanded_description = expand_non_empty(&input.character.description, &macro_ctx, &mut rng);
    let expanded_personality = expand_non_empty(&input.character.personality, &macro_ctx, &mut rng);
    let expanded_scenario = expand_non_empty(&input.character.scenario, &macro_ctx, &mut rng);
    let expanded_examples = expand_non_empty(&input.character.mes_example, &macro_ctx, &mut rng);
    let expanded_post_history = expand_non_empty(
        &input.character.post_history_instructions,
        &macro_ctx,
        &mut rng,
    );
    let expanded_persona = expand_non_empty(persona_raw, &macro_ctx, &mut rng);

    let persona_pos = input
        .persona
        .as_ref()
        .map(|p| p.injection_position)
        .unwrap_or(PersonaInjectionPosition::InPrompt);
    let persona_depth = input
        .persona
        .as_ref()
        .map(|p| p.injection_depth)
        .unwrap_or(0);

    let expanded_author_note = input
        .author_note
        .as_ref()
        .filter(|an| an.enabled)
        .and_then(|an| {
            expand_non_empty(&an.content, &macro_ctx, &mut rng)
                .map(|content| (an.depth, PromptRole::from(an.role), content))
        });

    let default_an_depth = input.author_note.as_ref().map(|an| an.depth).unwrap_or(4);

    let has_wi_before_marker = input.preset.prompt_order.iter().any(|item| {
        item.enabled && item.kind == PromptBlockKind::Marker && item.id == "world_info_before"
    });
    let has_wi_after_marker = input.preset.prompt_order.iter().any(|item| {
        item.enabled && item.kind == PromptBlockKind::Marker && item.id == "world_info_after"
    });
    let has_explicit_an_marker = input.preset.prompt_order.iter().any(|item| {
        item.enabled && item.kind == PromptBlockKind::Marker && item.id == "author_note"
    });
    let has_explicit_char_sys_marker = input.preset.prompt_order.iter().any(|item| {
        item.enabled && item.kind == PromptBlockKind::Marker && item.id == "char_system_prompt"
    });
    let has_chat_history_marker = input.preset.prompt_order.iter().any(|item| {
        item.enabled && item.kind == PromptBlockKind::Marker && item.id == "chat_history"
    });

    // 2. Evaluate World Info against full verbatim history + expanded static fields.
    //    Only positions that have an enabled emission slot compete for the World Info token budget.
    let history_texts: Vec<&str> = input.history.iter().map(|m| m.content.as_str()).collect();
    let mut wi_config = input.world_info_config.clone();
    let mut enabled_positions = vec![
        WorldInfoPosition::BeforeAn,
        WorldInfoPosition::AfterAn,
        WorldInfoPosition::AtDepth,
    ];
    if has_wi_before_marker {
        enabled_positions.push(WorldInfoPosition::BeforeChar);
    }
    if has_wi_after_marker {
        enabled_positions.push(WorldInfoPosition::AfterChar);
    }
    wi_config.allowed_positions = Some(match wi_config.allowed_positions {
        Some(caller_allowed) => caller_allowed
            .into_iter()
            .filter(|pos| enabled_positions.contains(pos))
            .collect(),
        None => enabled_positions,
    });

    if wi_config.rng_seed.is_none() {
        wi_config.rng_seed = input.rng_seed;
    }

    let author_note_scanned = expanded_author_note
        .as_ref()
        .map_or("", |(_, _, content)| content.as_str());

    let wi_scan_input = WorldInfoScanInput {
        books: &input.world_infos,
        history_texts: &history_texts,
        character_description: expanded_description.as_deref().unwrap_or(""),
        character_personality: expanded_personality.as_deref().unwrap_or(""),
        scenario: expanded_scenario.as_deref().unwrap_or(""),
        persona: expanded_persona.as_deref().unwrap_or(""),
        author_note: author_note_scanned,
        config: wi_config,
    };

    let ordered_scripts =
        collect_ordered_scripts(&input.preset.regex_scripts, &input.character.regex_scripts);
    let regex_limits = RegexLimits::default();
    let mut wi_regex_diagnostics: Vec<EngineDiagnostic> = Vec::new();
    let wi_eval = evaluate_world_info_with_expander(&wi_scan_input, |raw| {
        let expanded = expand_macros_with_rng(raw, &macro_ctx, &mut rng);
        if ordered_scripts.is_empty() {
            return expanded;
        }
        let res = apply_regex_scripts(
            &expanded,
            &ordered_scripts,
            RegexPlacement::WorldInfo,
            None,
            RegexExecutionTrack::Prompt,
            regex_limits,
        );
        wi_regex_diagnostics.extend(res.diagnostics);
        res.text
    });

    // Partition activated World Info entries by insertion position while preserving `order` ASC.
    let mut wi_before_char: Vec<&ActivatedWorldInfoEntry> = Vec::new();
    let mut wi_after_char: Vec<&ActivatedWorldInfoEntry> = Vec::new();
    let mut wi_before_an: Vec<&ActivatedWorldInfoEntry> = Vec::new();
    let mut wi_after_an: Vec<&ActivatedWorldInfoEntry> = Vec::new();
    let mut wi_at_depth: Vec<&ActivatedWorldInfoEntry> = Vec::new();

    for entry in &wi_eval.activated {
        match entry.position {
            WorldInfoPosition::BeforeChar => wi_before_char.push(entry),
            WorldInfoPosition::AfterChar => wi_after_char.push(entry),
            WorldInfoPosition::BeforeAn => wi_before_an.push(entry),
            WorldInfoPosition::AfterAn => wi_after_an.push(entry),
            WorldInfoPosition::AtDepth => wi_at_depth.push(entry),
        }
    }

    // 3. Build depth-anchored injections (`AtDepth` World Info, Author's Note + BeforeAn/AfterAn
    //    unless placed at an explicit `"author_note"` marker, and `PersonaInjectionPosition::AtDepth`).
    let mut depth_injections: Vec<DepthInjection> = Vec::new();
    let mut next_seq: usize = 0;

    if persona_pos == PersonaInjectionPosition::AtDepth {
        if let Some(content) = &expanded_persona {
            depth_injections.push(DepthInjection {
                depth: persona_depth,
                category_rank: 0,
                order: 0,
                seq: next_seq,
                message: AssembledMessage {
                    role: PromptRole::System,
                    content: content.clone(),
                    source_tag: "persona".to_owned(),
                },
            });
            next_seq += 1;
        }
    }

    if !has_explicit_an_marker {
        let an_depth = expanded_author_note
            .as_ref()
            .map(|(d, _, _)| *d)
            .unwrap_or(default_an_depth);

        for wi in &wi_before_an {
            depth_injections.push(DepthInjection {
                depth: an_depth,
                category_rank: 1,
                order: wi.order,
                seq: next_seq,
                message: world_info_to_message(wi),
            });
            next_seq += 1;
        }

        if let Some((depth, role, content)) = &expanded_author_note {
            depth_injections.push(DepthInjection {
                depth: *depth,
                category_rank: 2,
                order: 0,
                seq: next_seq,
                message: AssembledMessage {
                    role: *role,
                    content: content.clone(),
                    source_tag: "author_note".to_owned(),
                },
            });
            next_seq += 1;
        }

        for wi in &wi_after_an {
            depth_injections.push(DepthInjection {
                depth: an_depth,
                category_rank: 3,
                order: wi.order,
                seq: next_seq,
                message: world_info_to_message(wi),
            });
            next_seq += 1;
        }
    }

    for wi in &wi_at_depth {
        depth_injections.push(DepthInjection {
            depth: wi.depth,
            category_rank: 4,
            order: wi.order,
            seq: next_seq,
            message: world_info_to_message(wi),
        });
        next_seq += 1;
    }

    let mut summary_diagnostics: Vec<EngineDiagnostic> = Vec::new();
    if let Some(summary) = input.summary.as_ref().filter(|s| s.enabled) {
        if let Some(expanded_summary) = expand_non_empty(&summary.content, &macro_ctx, &mut rng) {
            let anchor_valid = match summary
                .covered_until_msg_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                None => true,
                Some(anchor_id) => {
                    if !input.active_branch_msg_ids.is_empty() {
                        input.active_branch_msg_ids.iter().any(|id| id == anchor_id)
                    } else {
                        input.history.iter().any(|m| m.id == anchor_id)
                    }
                }
            };
            if anchor_valid {
                depth_injections.push(DepthInjection {
                    depth: summary.inject_depth,
                    category_rank: 0,
                    order: -100,
                    seq: next_seq,
                    message: AssembledMessage {
                        role: PromptRole::System,
                        content: format!("[前情提要]\n{expanded_summary}"),
                        source_tag: "chat_summary".to_owned(),
                    },
                });
            } else {
                summary_diagnostics.push(EngineDiagnostic::new(
                    DuskErrorCode::InvalidInput,
                    "chat_summary_branch_mismatch",
                    "story summary anchor is not on the active branch and was skipped",
                ));
            }
        }
    }

    // 4. Materialize all non-history prompt slots in `Preset.prompt_order`.
    enum PromptSlot {
        Messages(Vec<AssembledMessage>),
        ChatHistoryPlaceholder,
    }

    let mut slots: Vec<PromptSlot> = Vec::new();
    let mut char_system_emitted = false;
    let mut roster_emitted = extra_char_roster_block.is_none();
    let mut memory_emitted = input.memory_context.is_none();
    let mut wi_before_emitted = false;
    let mut wi_after_emitted = false;
    let mut wi_an_emitted = !has_explicit_an_marker;

    if persona_pos == PersonaInjectionPosition::TopOfPrompt {
        if let Some(content) = &expanded_persona {
            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                role: PromptRole::System,
                content: content.clone(),
                source_tag: "persona".to_owned(),
            }]));
        }
    }

    for item in &input.preset.prompt_order {
        if !item.enabled {
            continue;
        }

        match item.kind {
            PromptBlockKind::System | PromptBlockKind::Custom => {
                let mut block_msgs = Vec::new();
                if let Some(raw_content) = &item.content {
                    if let Some(expanded) = expand_non_empty(raw_content, &macro_ctx, &mut rng) {
                        block_msgs.push(AssembledMessage {
                            role: PromptRole::from(item.role.unwrap_or(MessageRole::System)),
                            content: expanded,
                            source_tag: item.id.clone(),
                        });
                    }
                }
                // Attach character-level system_prompt alongside `main_system` when no dedicated
                // `char_system_prompt` marker is present.
                if item.id == "main_system" && !has_explicit_char_sys_marker && !char_system_emitted
                {
                    if let Some(char_sys) = &expanded_char_system {
                        block_msgs.push(AssembledMessage {
                            role: PromptRole::System,
                            content: char_sys.clone(),
                            source_tag: "char_system_prompt".to_owned(),
                        });
                        char_system_emitted = true;
                    }
                }
                if !block_msgs.is_empty() {
                    slots.push(PromptSlot::Messages(block_msgs));
                }
            }
            PromptBlockKind::Marker => match item.id.as_str() {
                "char_system_prompt" => {
                    if !char_system_emitted {
                        if let Some(char_sys) = &expanded_char_system {
                            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                                role: PromptRole::System,
                                content: char_sys.clone(),
                                source_tag: "char_system_prompt".to_owned(),
                            }]));
                            char_system_emitted = true;
                        }
                    }
                }
                "world_info_before" => {
                    if !wi_before_emitted {
                        wi_before_emitted = true;
                        if !wi_before_char.is_empty() {
                            let msgs = wi_before_char
                                .iter()
                                .map(|wi| world_info_to_message(wi))
                                .collect();
                            slots.push(PromptSlot::Messages(msgs));
                        }
                    }
                }
                "persona" => {
                    if persona_pos == PersonaInjectionPosition::InPrompt {
                        if let Some(content) = &expanded_persona {
                            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                                role: PromptRole::System,
                                content: content.clone(),
                                source_tag: "persona".to_owned(),
                            }]));
                        }
                    }
                }
                "char_description" => {
                    let mut desc_msgs = Vec::new();
                    if let Some(content) = &expanded_description {
                        desc_msgs.push(AssembledMessage {
                            role: PromptRole::System,
                            content: content.clone(),
                            source_tag: "char_description".to_owned(),
                        });
                    }
                    if !roster_emitted {
                        if let Some(roster) = extra_char_roster_block {
                            desc_msgs.push(AssembledMessage {
                                role: PromptRole::System,
                                content: roster.to_owned(),
                                source_tag: "group_roster".to_owned(),
                            });
                            roster_emitted = true;
                        }
                    }
                    if !desc_msgs.is_empty() {
                        slots.push(PromptSlot::Messages(desc_msgs));
                    }
                }
                "char_personality" => {
                    if let Some(content) = &expanded_personality {
                        slots.push(PromptSlot::Messages(vec![AssembledMessage {
                            role: PromptRole::System,
                            content: content.clone(),
                            source_tag: "char_personality".to_owned(),
                        }]));
                    }
                }
                "scenario" => {
                    if let Some(content) = &expanded_scenario {
                        slots.push(PromptSlot::Messages(vec![AssembledMessage {
                            role: PromptRole::System,
                            content: content.clone(),
                            source_tag: "scenario".to_owned(),
                        }]));
                    }
                }
                "world_info_after" => {
                    if !wi_after_emitted {
                        wi_after_emitted = true;
                        if !wi_after_char.is_empty() {
                            let msgs = wi_after_char
                                .iter()
                                .map(|wi| world_info_to_message(wi))
                                .collect();
                            slots.push(PromptSlot::Messages(msgs));
                        }
                    }
                }
                "dialogue_examples" => {
                    if let Some(content) = &expanded_examples {
                        slots.push(PromptSlot::Messages(vec![AssembledMessage {
                            role: PromptRole::System,
                            content: content.clone(),
                            source_tag: "dialogue_examples".to_owned(),
                        }]));
                    }
                }
                "author_note" => {
                    if !wi_an_emitted {
                        wi_an_emitted = true;
                        let mut an_msgs = Vec::new();
                        for wi in &wi_before_an {
                            an_msgs.push(world_info_to_message(wi));
                        }
                        if let Some((_, role, content)) = &expanded_author_note {
                            an_msgs.push(AssembledMessage {
                                role: *role,
                                content: content.clone(),
                                source_tag: "author_note".to_owned(),
                            });
                        }
                        for wi in &wi_after_an {
                            an_msgs.push(world_info_to_message(wi));
                        }
                        if !an_msgs.is_empty() {
                            slots.push(PromptSlot::Messages(an_msgs));
                        }
                    }
                }
                "chat_history" => {
                    if !roster_emitted {
                        if let Some(roster) = extra_char_roster_block {
                            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                                role: PromptRole::System,
                                content: roster.to_owned(),
                                source_tag: "group_roster".to_owned(),
                            }]));
                            roster_emitted = true;
                        }
                    }
                    if !memory_emitted {
                        if let Some(mem) = &input.memory_context {
                            let mut mem_msgs = Vec::new();
                            if let Some(core_text) = mem.format_core_block() {
                                mem_msgs.push(AssembledMessage {
                                    role: PromptRole::System,
                                    content: core_text,
                                    source_tag: "memory_core".to_owned(),
                                });
                            }
                            if let Some(recall_text) = mem.format_recall_block() {
                                mem_msgs.push(AssembledMessage {
                                    role: PromptRole::System,
                                    content: recall_text,
                                    source_tag: "memory_recall".to_owned(),
                                });
                            }
                            if !mem_msgs.is_empty() {
                                slots.push(PromptSlot::Messages(mem_msgs));
                            }
                        }
                        memory_emitted = true;
                    }
                    slots.push(PromptSlot::ChatHistoryPlaceholder);
                }
                "post_history" => {
                    if let Some(content) = &expanded_post_history {
                        slots.push(PromptSlot::Messages(vec![AssembledMessage {
                            role: PromptRole::System,
                            content: content.clone(),
                            source_tag: "post_history".to_owned(),
                        }]));
                    }
                }
                _ => {
                    // Unknown custom marker: ignore gracefully without dropping known blocks.
                }
            },
        }
    }

    if !roster_emitted {
        if let Some(roster) = extra_char_roster_block {
            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                role: PromptRole::System,
                content: roster.to_owned(),
                source_tag: "group_roster".to_owned(),
            }]));
        }
    }

    if !memory_emitted {
        if let Some(mem) = &input.memory_context {
            let mut mem_msgs = Vec::new();
            if let Some(core_text) = mem.format_core_block() {
                mem_msgs.push(AssembledMessage {
                    role: PromptRole::System,
                    content: core_text,
                    source_tag: "memory_core".to_owned(),
                });
            }
            if let Some(recall_text) = mem.format_recall_block() {
                mem_msgs.push(AssembledMessage {
                    role: PromptRole::System,
                    content: recall_text,
                    source_tag: "memory_recall".to_owned(),
                });
            }
            if !mem_msgs.is_empty() {
                slots.push(PromptSlot::Messages(mem_msgs));
            }
        }
    }

    if persona_pos == PersonaInjectionPosition::BottomOfPrompt {
        if let Some(content) = &expanded_persona {
            slots.push(PromptSlot::Messages(vec![AssembledMessage {
                role: PromptRole::System,
                content: content.clone(),
                source_tag: "persona".to_owned(),
            }]));
        }
    }

    // 5. Compute fixed token cost (all non-history messages + depth injections).
    let mut fixed_tokens: u32 = 0;
    for slot in &slots {
        if let PromptSlot::Messages(msgs) = slot {
            for msg in msgs {
                fixed_tokens =
                    fixed_tokens.saturating_add(estimate_chat_message_tokens(&msg.content));
            }
        }
    }
    for inj in &depth_injections {
        fixed_tokens =
            fixed_tokens.saturating_add(estimate_chat_message_tokens(&inj.message.content));
    }

    // 6. Trim conversation history from newest to oldest within remaining budget
    //    and optional `context.max_history_messages` cap.
    let mut diagnostics = extra_diagnostics;
    diagnostics.extend(wi_eval.diagnostics);
    diagnostics.extend(wi_regex_diagnostics);
    diagnostics.extend(summary_diagnostics);
    let history_budget = available_prompt_budget.saturating_sub(fixed_tokens);
    let (kept_history, trimmed_history_count) = if has_chat_history_marker {
        let max_msgs = input
            .preset
            .context
            .as_ref()
            .and_then(|c| c.max_history_messages)
            .filter(|&v| v > 0)
            .map(|v| v as usize);
        let (sliced, pre_trimmed) = match max_msgs {
            Some(limit) if input.history.len() > limit => {
                let cut = input.history.len() - limit;
                (&input.history[cut..], cut)
            }
            _ => (input.history.as_slice(), 0),
        };
        let transformed_history: Vec<PromptHistoryMessage>;
        let effective_history = if ordered_scripts.is_empty() {
            sliced
        } else {
            let slice_len = sliced.len();
            transformed_history = sliced
                .iter()
                .enumerate()
                .map(|(idx, turn)| {
                    let placement = match turn.role {
                        PromptRole::User => Some(RegexPlacement::UserInput),
                        PromptRole::Assistant => Some(RegexPlacement::AiOutput),
                        PromptRole::System => None,
                    };
                    let Some(placement) = placement else {
                        return turn.clone();
                    };
                    let depth = u32::try_from(slice_len - 1 - idx).unwrap_or(u32::MAX);
                    let res = apply_regex_scripts(
                        &turn.content,
                        &ordered_scripts,
                        placement,
                        Some(depth),
                        RegexExecutionTrack::Prompt,
                        regex_limits,
                    );
                    diagnostics.extend(res.diagnostics);
                    PromptHistoryMessage {
                        id: turn.id.clone(),
                        role: turn.role,
                        speaker_name: turn.speaker_name.clone(),
                        content: res.text,
                    }
                })
                .collect();
            transformed_history.as_slice()
        };
        let (kept, budget_trimmed) = trim_history_to_budget(effective_history, history_budget);
        (kept, pre_trimmed + budget_trimmed)
    } else {
        (Vec::new(), 0)
    };

    // 7. Merge depth injections into the kept history slice.
    let mut history_with_depth = Some(weave_depth_injections(kept_history, depth_injections));

    // 8. Flatten all slots into the final ordered message list.
    let mut final_messages: Vec<AssembledMessage> = Vec::new();

    for slot in slots {
        match slot {
            PromptSlot::Messages(msgs) => final_messages.extend(msgs),
            PromptSlot::ChatHistoryPlaceholder => {
                if let Some(depth_msgs) = history_with_depth.take() {
                    final_messages.extend(depth_msgs);
                }
            }
        }
    }

    // If `chat_history` marker was omitted/disabled but depth injections exist, still emit them
    // so activated AtDepth World Info or Author's Note are not silently dropped.
    if let Some(remaining_depth_msgs) = history_with_depth.take() {
        final_messages.extend(remaining_depth_msgs);
    }

    let estimated_prompt_tokens = final_messages.iter().fold(0u32, |acc, msg| {
        acc.saturating_add(estimate_chat_message_tokens(&msg.content))
    });

    let activated_world_info: Vec<ActivatedWorldInfoEntry> = wi_eval
        .activated
        .into_iter()
        .filter(|entry| match entry.position {
            WorldInfoPosition::BeforeChar => wi_before_emitted,
            WorldInfoPosition::AfterChar => wi_after_emitted,
            WorldInfoPosition::BeforeAn | WorldInfoPosition::AfterAn => wi_an_emitted,
            WorldInfoPosition::AtDepth => true,
        })
        .collect();
    let activated_world_info_uids = activated_world_info
        .iter()
        .map(|entry| entry.uid.clone())
        .collect();

    Ok(PromptAssemblyOutput {
        messages: final_messages,
        estimated_prompt_tokens,
        activated_world_info_uids,
        activated_world_info,
        skipped_budget_uids: wi_eval.skipped_budget_uids,
        suppressed_temporal: wi_eval.suppressed_temporal,
        trimmed_history_count,
        diagnostics,
    })
}

fn expand_non_empty(raw: &str, ctx: &MacroContext<'_>, rng: &mut StdRng) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let expanded = expand_macros_with_rng(raw, ctx, rng);
    if expanded.trim().is_empty() {
        None
    } else {
        Some(expanded)
    }
}

fn world_info_to_message(entry: &ActivatedWorldInfoEntry) -> AssembledMessage {
    AssembledMessage {
        role: PromptRole::from(entry.role),
        content: entry.content.clone(),
        source_tag: format!("world_info:{}", entry.uid),
    }
}

fn trim_history_to_budget(
    history: &[PromptHistoryMessage],
    history_budget: u32,
) -> (Vec<AssembledMessage>, usize) {
    if history.is_empty() {
        return (Vec::new(), 0);
    }

    let mut kept_reversed: Vec<AssembledMessage> = Vec::new();
    let mut used: u32 = 0;

    for turn in history.iter().rev() {
        let cost = estimate_chat_message_tokens(&turn.content);
        let next_total = used.saturating_add(cost);
        if next_total > history_budget {
            // Stop immediately to preserve a contiguous suffix of recent conversation turns.
            break;
        }
        used = next_total;
        kept_reversed.push(AssembledMessage {
            role: turn.role,
            content: turn.content.clone(),
            source_tag: "chat_history".to_owned(),
        });
    }

    kept_reversed.reverse();
    let trimmed = history.len().saturating_sub(kept_reversed.len());
    (kept_reversed, trimmed)
}

fn weave_depth_injections(
    history: Vec<AssembledMessage>,
    mut injections: Vec<DepthInjection>,
) -> Vec<AssembledMessage> {
    if injections.is_empty() {
        return history;
    }

    let history_len = history.len();
    // Group injections by target slot index in `0..=history_len`:
    // - `depth == 0` -> index `history_len` (after the newest message)
    // - `depth == 1` -> index `history_len - 1` (immediately before the newest message)
    // - `depth >= history_len` -> index `0` (before the oldest kept message)
    injections.sort_by(|a, b| {
        let idx_a = history_len.saturating_sub(usize::try_from(a.depth).unwrap_or(usize::MAX));
        let idx_b = history_len.saturating_sub(usize::try_from(b.depth).unwrap_or(usize::MAX));
        idx_a
            .cmp(&idx_b)
            .then_with(|| b.depth.cmp(&a.depth))
            .then_with(|| a.category_rank.cmp(&b.category_rank))
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| a.seq.cmp(&b.seq))
    });

    let mut buckets: Vec<Vec<AssembledMessage>> = vec![Vec::new(); history_len + 1];
    for inj in injections {
        let idx = history_len.saturating_sub(usize::try_from(inj.depth).unwrap_or(usize::MAX));
        if let Some(bucket) = buckets.get_mut(idx) {
            bucket.push(inj.message);
        }
    }

    let mut merged = Vec::with_capacity(history_len + buckets.iter().map(Vec::len).sum::<usize>());
    let mut bucket_iter = buckets.into_iter();
    for msg in history {
        if let Some(before) = bucket_iter.next() {
            merged.extend(before);
        }
        merged.push(msg);
    }
    if let Some(after_last) = bucket_iter.next() {
        merged.extend(after_last);
    }

    merged
}

/// Inserts a concise system continuation instruction anchored to the trailing `Assistant`
/// message being continued.
///
/// - If trailing `System` blocks (e.g. `post_history`, bottom `persona`, or `depth == 0`
///   system Author's Note) follow the target `Assistant` message, the target `Assistant`
///   message is moved to the very end with the continuation instruction right before it so
///   prefill/continuation anchors stay intact across OpenAI, Claude, and Gemini.
/// - If a `User` block appears after the target `Assistant` message (e.g. a `depth == 0`
///   user-role Author's Note), appends a concise `User` continuation directive at the end.
pub fn apply_continue_prompt(messages: &mut Vec<AssembledMessage>, speaker_name: &str) {
    let trimmed_speaker = speaker_name.trim();
    let instruction = if trimmed_speaker.is_empty() {
        "请紧接着上一条回复的末尾自然续写，不要重复已写出的内容，保持相同的口吻、视角与叙事节奏。"
            .to_owned()
    } else {
        format!(
            "请以「{trimmed_speaker}」的身份紧接着上一条回复的末尾自然续写，不要重复已写出的内容，保持相同的口吻、视角与叙事节奏。"
        )
    };
    let sys_msg = AssembledMessage {
        role: PromptRole::System,
        content: instruction.clone(),
        source_tag: "continue_instruction".to_owned(),
    };

    if let Some(last_assistant_idx) = messages
        .iter()
        .rposition(|m| m.role == PromptRole::Assistant)
    {
        let trailing_has_user = messages[last_assistant_idx + 1..]
            .iter()
            .any(|m| m.role == PromptRole::User);
        if trailing_has_user {
            messages.push(AssembledMessage {
                role: PromptRole::User,
                content: instruction,
                source_tag: "continue_instruction".to_owned(),
            });
            return;
        }
        let target_assistant = messages.remove(last_assistant_idx);
        messages.push(sys_msg);
        messages.push(target_assistant);
        return;
    }

    messages.push(sys_msg);
}

/// Appends a user-perspective impersonation directive so the LLM drafts the next message for
/// `{{user}}` without persisting anything to chat history.
pub fn apply_impersonate_prompt(
    messages: &mut Vec<AssembledMessage>,
    user_name: &str,
    persona_desc: &str,
    draft_hint: Option<&str>,
) {
    let name = if user_name.trim().is_empty() {
        "User"
    } else {
        user_name.trim()
    };
    let mut prompt =
        format!("[代写指令]\n请完全代入「{name}」的身份与口吻，承接当前对话写出下一条自然回应。");
    let persona_trimmed = persona_desc.trim();
    if !persona_trimmed.is_empty() {
        prompt.push_str("\n角色设定参考：");
        prompt.push_str(persona_trimmed);
    }
    if let Some(hint) = draft_hint.map(str::trim).filter(|s| !s.is_empty()) {
        prompt.push_str("\n请围绕或延续以下草稿意图来写：");
        prompt.push_str(hint);
    }
    prompt.push_str(&format!(
        "\n直接输出「{name}」的发言与动作正文，不要添加角色名前缀、解释或多余提示。"
    ));
    messages.push(AssembledMessage {
        role: PromptRole::User,
        content: prompt,
        source_tag: "impersonate_instruction".to_owned(),
    });
}

/// Merges a streamed continuation delta onto the existing swipe content verbatim without
/// inserting synthetic spaces (preserving mid-word continuations such as `"wor"` + `"ld"`).
pub fn merge_continued_text(existing: &str, continuation: &str) -> String {
    if continuation.is_empty() {
        return existing.to_owned();
    }
    if existing.is_empty() {
        return continuation.to_owned();
    }
    let mut out = String::with_capacity(existing.len() + continuation.len());
    out.push_str(existing);
    out.push_str(continuation);
    out
}

/// Builds a concise, deterministic summarization prompt for either incremental or full
/// rolling story summary generation.
pub fn build_summary_prompt(
    chat_title: &str,
    existing_summary: Option<&str>,
    turns: &[(String, String)],
) -> Vec<AssembledMessage> {
    let system_prompt = "你是一个精准、克制的角色扮演剧情记录官。请用简洁客观的中文第三人称整理前情提要，重点保留：\n\
1. 核心事件进展与当前场景状态；\n\
2. 人物关系变化、关键承诺与情绪转折；\n\
3. 重要物品、地点、时间线与尚未解决的伏笔。\n\
要求：只输出整理后的前情提要正文，不要添加标题、寒暄、元评论或代码块；篇幅控制在 200~450 字内。";

    let mut user_body = String::new();
    let title = chat_title.trim();
    if !title.is_empty() {
        user_body.push_str(&format!("对话主题：{title}\n\n"));
    }
    if let Some(prev) = existing_summary.map(str::trim).filter(|s| !s.is_empty()) {
        user_body.push_str("【已有前情提要】\n");
        user_body.push_str(prev);
        user_body.push_str("\n\n【新增对话记录】\n");
    } else {
        user_body.push_str("【对话记录】\n");
    }

    for (speaker, content) in turns {
        let label = if speaker.trim().is_empty() {
            "角色"
        } else {
            speaker.trim()
        };
        let text = content.trim();
        if !text.is_empty() {
            user_body.push_str(&format!("{label}：{text}\n"));
        }
    }

    if existing_summary.is_some_and(|s| !s.trim().is_empty()) {
        user_body.push_str("\n请将新增对话融合进已有前情提要，输出一份完整、连贯的最新前情提要。");
    } else {
        user_body.push_str("\n请根据以上对话整理一份清晰连贯的前情提要。");
    }

    vec![
        AssembledMessage {
            role: PromptRole::System,
            content: system_prompt.to_owned(),
            source_tag: "summary_system".to_owned(),
        },
        AssembledMessage {
            role: PromptRole::User,
            content: user_body,
            source_tag: "summary_transcript".to_owned(),
        },
    ]
}
