//! Dual-path scoped regex execution pipeline with hard safety budgets.
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §5 and `docs/plans/v0.3-execution-plan.md` TASK 2:
//! - Parses `/pattern/flags` (`g`, `i`, `m`, `s`, `u`) and bare regex patterns.
//! - Routes linear patterns to Rust's [`regex::Regex`] fast path (guaranteed linear time).
//! - Routes look-around (`(?=`, `(?!`, `(?<=`, `(?<!`) and backreference (`\1`–`\9`, `\k<`)
//!   patterns to [`fancy_regex::Regex`] with an explicit `backtrack_limit` (`100_000` by default)
//!   and hard input-size guard (`256 KiB` by default). Note that `fancy-regex` 0.14 matches
//!   backreferences (`\1`, etc.) literally (case-sensitively) even when `i` is set.
//! - Emits explicit [`EngineDiagnostic`] entries (`RegexUnsupported` / `RegexBudgetExceeded`) on
//!   unsupported syntax/flags or budget exhaustion without mutating the original text or silently
//!   downgrading.

use fancy_regex::{
    Error as FancyError, Regex as FancyRegex, RegexBuilder as FancyRegexBuilder,
    RuntimeError as FancyRuntimeError,
};
use regex::{
    Captures as FastCaptures, Regex as FastRegex, RegexBuilder as FastRegexBuilder, Replacer,
};

use crate::domain::character::{RegexPlacement, RegexScript};
use crate::domain::common::DuskErrorCode;
use crate::engine::EngineDiagnostic;

/// Default maximum backtracking steps allowed for `fancy-regex` extended scripts.
pub const DEFAULT_REGEX_BACKTRACK_LIMIT: usize = 100_000;

/// Default maximum input size (in bytes) permitted per regex script invocation (`256 KiB`).
pub const DEFAULT_MAX_REGEX_INPUT_BYTES: usize = 256 * 1024;

/// Maximum compiled regex size limit passed to the underlying `regex` engine (`10 MiB`).
const MAX_COMPILED_REGEX_SIZE_BYTES: usize = 10 * 1024 * 1024;

/// Safety limits applied to every regex compile/execute call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegexLimits {
    pub backtrack_limit: usize,
    pub max_input_bytes: usize,
}

impl Default for RegexLimits {
    fn default() -> Self {
        Self {
            backtrack_limit: DEFAULT_REGEX_BACKTRACK_LIMIT,
            max_input_bytes: DEFAULT_MAX_REGEX_INPUT_BYTES,
        }
    }
}

/// Execution track governing dual-track isolation (`display_only` vs `prompt_only` vs persist).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegexExecutionTrack {
    /// Prompt assembly track: executes scripts with `prompt_only == true`.
    Prompt,
    /// Display projection track: executes scripts with `display_only == true` (never persists).
    Display,
    /// Persistence track: executes scripts where both `display_only` and `prompt_only` are `false`.
    Persist,
}

/// Result of applying a sequence of regex scripts onto a piece of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexApplyResult {
    pub text: String,
    pub diagnostics: Vec<EngineDiagnostic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedFlags {
    global: bool,
    case_insensitive: bool,
    multi_line: bool,
    dot_matches_new_line: bool,
    #[allow(dead_code)]
    unicode: bool,
}

impl ParsedFlags {
    fn bare_default() -> Self {
        Self {
            global: true,
            case_insensitive: false,
            multi_line: false,
            dot_matches_new_line: false,
            unicode: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedRegex<'a> {
    pattern: &'a str,
    flags: ParsedFlags,
}

enum CompiledRegex {
    Fast(FastRegex),
    Fancy(FancyRegex),
}

struct TemplateReplacer<'a>(&'a str);

impl Replacer for TemplateReplacer<'_> {
    fn replace_append(&mut self, caps: &FastCaptures<'_>, dst: &mut String) {
        expand_replacement(self.0, |idx| caps.get(idx).map(|m| m.as_str()), dst);
    }
}

/// Concatenates scripts in canonical execution order: preset/global scripts first, then
/// character-scoped scripts.
pub fn collect_ordered_scripts<'a>(
    preset_scripts: &'a [RegexScript],
    char_scripts: &'a [RegexScript],
) -> Vec<&'a RegexScript> {
    let mut ordered = Vec::with_capacity(preset_scripts.len() + char_scripts.len());
    ordered.extend(preset_scripts.iter());
    ordered.extend(char_scripts.iter());
    ordered
}

/// Applies all matching scripts for `(placement, depth, track)` sequentially onto `text`.
///
/// Any script that fails compilation, uses unsupported flags, exceeds `limits.max_input_bytes`,
/// or trips `limits.backtrack_limit` is aborted without altering the text produced prior to that
/// script, and an [`EngineDiagnostic`] is recorded in [`RegexApplyResult::diagnostics`].
pub fn apply_regex_scripts(
    text: &str,
    scripts: &[&RegexScript],
    placement: RegexPlacement,
    depth: Option<u32>,
    track: RegexExecutionTrack,
    limits: RegexLimits,
) -> RegexApplyResult {
    let mut current = text.to_owned();
    let mut diagnostics = Vec::new();

    for script in scripts {
        if script.disabled || !script.placement.contains(&placement) {
            continue;
        }
        if !script_matches_track(script, track) {
            continue;
        }
        if let Some(d) = depth {
            if script.min_depth.is_some_and(|min_d| d < min_d)
                || script.max_depth.is_some_and(|max_d| d > max_d)
            {
                continue;
            }
        }
        if script.find_regex.trim().is_empty() {
            continue;
        }

        let source_id = script_source_id(script);
        if current.len() > limits.max_input_bytes {
            diagnostics.push(EngineDiagnostic::new(
                DuskErrorCode::RegexBudgetExceeded,
                source_id,
                format!(
                    "input size ({} bytes) exceeds max_input_bytes ({} bytes)",
                    current.len(),
                    limits.max_input_bytes
                ),
            ));
            continue;
        }

        let parsed = match parse_regex_literal(&script.find_regex, source_id) {
            Ok(parsed) => parsed,
            Err(diag) => {
                diagnostics.push(diag);
                continue;
            }
        };
        if parsed.pattern.is_empty() {
            diagnostics.push(EngineDiagnostic::new(
                DuskErrorCode::RegexUnsupported,
                source_id,
                "empty regex pattern is not supported",
            ));
            continue;
        }

        let compiled = match compile_regex(&parsed, source_id, limits) {
            Ok(re) => re,
            Err(diag) => {
                diagnostics.push(diag);
                continue;
            }
        };

        match apply_compiled(
            &compiled,
            &current,
            &script.replace_string,
            parsed.flags.global,
            source_id,
        ) {
            Ok(replaced) => current = replaced,
            Err(diag) => diagnostics.push(diag),
        }
    }

    RegexApplyResult {
        text: current,
        diagnostics,
    }
}

/// Compiles `pattern` (either `/pattern/flags` or a bare pattern) using the dual-path engine and
/// tests whether it matches `haystack`.
///
/// Case sensitivity semantics: `case_sensitive_default` supplies the default when the pattern
/// does not explicitly specify the `i` flag (`case_insensitive = flags.case_insensitive ||
/// !case_sensitive_default`).
pub fn compile_and_match_regex(
    pattern: &str,
    case_sensitive_default: bool,
    haystack: &str,
    limits: RegexLimits,
) -> Result<bool, EngineDiagnostic> {
    if haystack.len() > limits.max_input_bytes {
        return Err(EngineDiagnostic::new(
            DuskErrorCode::RegexBudgetExceeded,
            pattern,
            format!(
                "input size ({} bytes) exceeds max_input_bytes ({} bytes)",
                haystack.len(),
                limits.max_input_bytes
            ),
        ));
    }

    let mut parsed = parse_regex_literal(pattern, pattern)?;
    if parsed.pattern.is_empty() {
        return Err(EngineDiagnostic::new(
            DuskErrorCode::RegexUnsupported,
            pattern,
            "empty regex pattern is not supported",
        ));
    }
    parsed.flags.case_insensitive = parsed.flags.case_insensitive || !case_sensitive_default;

    let compiled = compile_regex(&parsed, pattern, limits)?;
    match compiled {
        CompiledRegex::Fast(re) => Ok(re.is_match(haystack)),
        CompiledRegex::Fancy(re) => re
            .is_match(haystack)
            .map_err(|err| classify_fancy_runtime_error(pattern, err)),
    }
}

fn script_matches_track(script: &RegexScript, track: RegexExecutionTrack) -> bool {
    match track {
        RegexExecutionTrack::Prompt => script.prompt_only,
        RegexExecutionTrack::Display => script.display_only,
        RegexExecutionTrack::Persist => !script.display_only && !script.prompt_only,
    }
}

fn script_source_id(script: &RegexScript) -> &str {
    if !script.id.trim().is_empty() {
        script.id.as_str()
    } else if !script.script_name.trim().is_empty() {
        script.script_name.as_str()
    } else {
        "regex_script"
    }
}

fn parse_regex_literal<'a>(
    raw: &'a str,
    source_id: &str,
) -> Result<ParsedRegex<'a>, EngineDiagnostic> {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix('/') {
        if let Some(close_rel) = find_closing_unescaped_slash(after_open) {
            let pattern = &after_open[..close_rel];
            let flag_str = &after_open[close_rel + 1..];
            let mut flags = ParsedFlags {
                global: false,
                case_insensitive: false,
                multi_line: false,
                dot_matches_new_line: false,
                unicode: false,
            };
            for ch in flag_str.chars() {
                match ch {
                    'g' => flags.global = true,
                    'i' => flags.case_insensitive = true,
                    'm' => flags.multi_line = true,
                    's' => flags.dot_matches_new_line = true,
                    'u' => flags.unicode = true,
                    other => {
                        return Err(EngineDiagnostic::new(
                            DuskErrorCode::RegexUnsupported,
                            source_id,
                            format!("unsupported regex flag '{other}'"),
                        ));
                    }
                }
            }
            return Ok(ParsedRegex { pattern, flags });
        }
    }

    Ok(ParsedRegex {
        pattern: trimmed,
        flags: ParsedFlags::bare_default(),
    })
}

fn find_closing_unescaped_slash(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        i -= 1;
        if bytes[i] == b'/' {
            // Count immediately preceding backslashes; an even count means `/` is unescaped.
            let mut backslashes = 0usize;
            let mut j = i;
            while j > 0 && bytes[j - 1] == b'\\' {
                backslashes += 1;
                j -= 1;
            }
            if backslashes % 2 == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Heuristic detector for syntax features that require `fancy-regex` instead of linear `regex`.
fn needs_fancy_regex(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    let mut i = 0usize;
    let mut in_char_class = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if !in_char_class && i + 1 < bytes.len() {
                let next = bytes[i + 1];
                if next.is_ascii_digit() && next != b'0' {
                    return true;
                }
                if next == b'k' && i + 2 < bytes.len() && bytes[i + 2] == b'<' {
                    return true;
                }
            }
            if i + 1 < bytes.len() {
                let step = pattern[i + 1..].chars().next().map_or(1, char::len_utf8);
                i += 1 + step;
            } else {
                i += 1;
            }
            continue;
        }

        if b == b'[' && !in_char_class {
            in_char_class = true;
            i += 1;
            continue;
        }
        if b == b']' && in_char_class {
            in_char_class = false;
            i += 1;
            continue;
        }

        if !in_char_class && b == b'(' && i + 2 < bytes.len() && bytes[i + 1] == b'?' {
            let third = bytes[i + 2];
            if third == b'=' || third == b'!' {
                return true;
            }
            if third == b'<' && i + 3 < bytes.len() {
                let fourth = bytes[i + 3];
                if fourth == b'=' || fourth == b'!' {
                    return true;
                }
            }
        }

        i += 1;
    }

    false
}

fn compile_regex(
    parsed: &ParsedRegex<'_>,
    source_id: &str,
    limits: RegexLimits,
) -> Result<CompiledRegex, EngineDiagnostic> {
    if !needs_fancy_regex(parsed.pattern) {
        let fast = FastRegexBuilder::new(parsed.pattern)
            .case_insensitive(parsed.flags.case_insensitive)
            .multi_line(parsed.flags.multi_line)
            .dot_matches_new_line(parsed.flags.dot_matches_new_line)
            .unicode(true)
            .size_limit(MAX_COMPILED_REGEX_SIZE_BYTES)
            .build();
        if let Ok(re) = fast {
            return Ok(CompiledRegex::Fast(re));
        }
        // Fallback to `fancy-regex` in case the pattern used an extended construct missed by the
        // heuristic (e.g., complex inline syntax). If `fancy-regex` also rejects it, report
        // `RegexUnsupported`.
    }

    let wrapped_pattern = wrap_inline_flags(parsed.pattern, parsed.flags);
    let fancy = FancyRegexBuilder::new(&wrapped_pattern)
        .backtrack_limit(limits.backtrack_limit)
        .delegate_size_limit(MAX_COMPILED_REGEX_SIZE_BYTES)
        .build()
        .map_err(|err| {
            EngineDiagnostic::new(
                DuskErrorCode::RegexUnsupported,
                source_id,
                format!("regex compile failed: {err}"),
            )
        })?;
    Ok(CompiledRegex::Fancy(fancy))
}

/// Applies `i`, `m`, and `s` flags via an inline non-capturing group because
/// `fancy_regex::RegexBuilder` does not expose `multi_line` / `dot_matches_new_line` setters.
/// Unicode mode stays enabled (`fancy-regex` rejects `(?-u)`).
fn wrap_inline_flags(pattern: &str, flags: ParsedFlags) -> String {
    let mut prefix = String::with_capacity(3);
    if flags.case_insensitive {
        prefix.push('i');
    }
    if flags.multi_line {
        prefix.push('m');
    }
    if flags.dot_matches_new_line {
        prefix.push('s');
    }
    if prefix.is_empty() {
        pattern.to_owned()
    } else {
        format!("(?{prefix}:{pattern})")
    }
}

fn apply_compiled(
    compiled: &CompiledRegex,
    text: &str,
    replace_template: &str,
    global: bool,
    source_id: &str,
) -> Result<String, EngineDiagnostic> {
    match compiled {
        CompiledRegex::Fast(re) => {
            let out = if global {
                re.replace_all(text, TemplateReplacer(replace_template))
            } else {
                re.replace(text, TemplateReplacer(replace_template))
            };
            Ok(out.into_owned())
        }
        CompiledRegex::Fancy(re) => {
            apply_fancy_replace(re, text, replace_template, global, source_id)
        }
    }
}

fn apply_fancy_replace(
    re: &FancyRegex,
    text: &str,
    replace_template: &str,
    global: bool,
    source_id: &str,
) -> Result<String, EngineDiagnostic> {
    let mut out = String::with_capacity(text.len());
    let mut last_end = 0usize;
    let mut search_pos = 0usize;
    let mut matched_any = false;

    loop {
        match re.captures_from_pos(text, search_pos) {
            Ok(Some(caps)) => {
                let Some(m) = caps.get(0) else {
                    break;
                };
                matched_any = true;
                out.push_str(&text[last_end..m.start()]);
                expand_replacement(
                    replace_template,
                    |idx| caps.get(idx).map(|g| g.as_str()),
                    &mut out,
                );
                last_end = m.end();

                if !global {
                    break;
                }
                if m.start() == m.end() {
                    if m.end() >= text.len() {
                        break;
                    }
                    let step = text[m.end()..].chars().next().map_or(1, char::len_utf8);
                    search_pos = m.end() + step;
                } else {
                    search_pos = m.end();
                }
                if search_pos > text.len() {
                    break;
                }
            }
            Ok(None) => break,
            Err(err) => {
                return Err(classify_fancy_runtime_error(source_id, err));
            }
        }
    }

    if !matched_any {
        return Ok(text.to_owned());
    }
    out.push_str(&text[last_end..]);
    Ok(out)
}

fn classify_fancy_runtime_error(source_id: &str, err: FancyError) -> EngineDiagnostic {
    match err {
        FancyError::RuntimeError(FancyRuntimeError::BacktrackLimitExceeded) => {
            EngineDiagnostic::new(
                DuskErrorCode::RegexBudgetExceeded,
                source_id,
                "regex backtrack limit exceeded",
            )
        }
        FancyError::RuntimeError(FancyRuntimeError::StackOverflow) => EngineDiagnostic::new(
            DuskErrorCode::RegexBudgetExceeded,
            source_id,
            "regex runtime stack limit exceeded",
        ),
        FancyError::RuntimeError(other) => EngineDiagnostic::new(
            DuskErrorCode::RegexBudgetExceeded,
            source_id,
            format!("regex runtime limit exceeded: {other}"),
        ),
        other => EngineDiagnostic::new(
            DuskErrorCode::RegexUnsupported,
            source_id,
            format!("regex execution failed: {other}"),
        ),
    }
}

/// Expands replacement placeholders in a single left-to-right pass so captured content is never
/// recursively re-expanded:
/// - `$$` → literal `$`
/// - `$0` / `$&` / `{{match}}` → full match
/// - `$1`..`$9` → capture group N (empty string if unmatched)
fn expand_replacement<'a, F>(template: &str, get_group: F, dst: &mut String)
where
    F: Fn(usize) -> Option<&'a str>,
{
    let bytes = template.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'$' if i + 1 < bytes.len() => {
                let next = bytes[i + 1];
                let replacement = match next {
                    b'$' => Some("$"),
                    b'&' => Some(get_group(0).unwrap_or("")),
                    b'0'..=b'9' => {
                        let idx = usize::from(next - b'0');
                        Some(get_group(idx).unwrap_or(""))
                    }
                    _ => None,
                };
                if let Some(val) = replacement {
                    dst.push_str(&template[plain_start..i]);
                    dst.push_str(val);
                    i += 2;
                    plain_start = i;
                } else {
                    i += 1;
                }
            }
            b'{' if template[i..].starts_with("{{match}}") => {
                dst.push_str(&template[plain_start..i]);
                dst.push_str(get_group(0).unwrap_or(""));
                i += "{{match}}".len();
                plain_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if plain_start < bytes.len() {
        dst.push_str(&template[plain_start..]);
    }
}
