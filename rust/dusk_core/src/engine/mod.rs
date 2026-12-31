//! Pure, IO-free roleplay processing engine (tokenizer, macros, World Info, prompt builder).
//!
//! Aligned with `docs/ARCHITECTURE.md` §3, `docs/ST_COMPAT_SPEC.md` §3 / §4.1 / §6.1,
//! and Milestone v0.1 Task V1-4.

use crate::domain::common::DuskErrorCode;

pub mod group_sched;
pub mod macro_engine;
pub mod model_catalog;
pub mod prompt_build;
pub mod regex_pipe;
pub mod tokenizer;
pub mod world_info;

/// Non-fatal structured diagnostic emitted during engine execution.
///
/// Reuses [`DuskErrorCode`] (e.g., `RegexUnsupported`) per `docs/ARCHITECTURE.md` §4.3
/// so FFI callers and debug inspectors surface consistent, sanitized diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDiagnostic {
    pub code: DuskErrorCode,
    pub source_id: String,
    pub detail: String,
}

impl EngineDiagnostic {
    pub fn new(
        code: DuskErrorCode,
        source_id: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code,
            source_id: source_id.into(),
            detail: detail.into(),
        }
    }
}

pub use group_sched::{
    schedule_next_speaker, GroupScheduleInput, GroupScheduleOutcome, GroupScheduleReason,
};
pub use macro_engine::{
    expand_macros, expand_macros_with_rng, MacroContext, MAX_ROLL_DICE_COUNT, MAX_ROLL_DICE_SIDES,
};
pub use prompt_build::{
    apply_continue_prompt, apply_impersonate_prompt, build_group_swap_prompt, build_prompt,
    build_summary_prompt, merge_continued_text, AssembledMessage, GroupSwapPromptInput,
    PromptAssemblyInput, PromptAssemblyOutput, PromptHistoryMessage, PromptMemoryContext,
    PromptMemoryCoreBlock, PromptMemoryEpisodeItem, PromptRole,
};
pub use regex_pipe::{
    apply_regex_scripts, collect_ordered_scripts, compile_and_match_regex, RegexApplyResult,
    RegexExecutionTrack, RegexLimits, DEFAULT_MAX_REGEX_INPUT_BYTES, DEFAULT_REGEX_BACKTRACK_LIMIT,
};
pub use tokenizer::{
    estimate_chat_message_tokens, estimate_tokens, is_cjk_char, MESSAGE_OVERHEAD_TOKENS,
};
pub use world_info::{
    evaluate_world_info, evaluate_world_info_with_expander, ActivatedWorldInfoEntry,
    ActivationReason, SuppressedTemporalEntry, TemporalSuppressionReason, WorldInfoEvaluation,
    WorldInfoScanConfig, WorldInfoScanInput, MAX_WORLD_INFO_RECURSION_STEPS,
};
