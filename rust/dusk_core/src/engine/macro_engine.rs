//! Single-pass deterministic macro expander for DuskTavern v0.1 core macros.
//!
//! Aligned with `docs/ST_COMPAT_SPEC.md` §4.1 and `docs/plans/v0.1-mvp-plan.md` Task V1-4:
//! - Strictly single-pass: replacement values are written directly to the output buffer and are
//!   NEVER re-scanned, preventing chained macro injection or infinite expansion loops.
//! - Dice macro `{{roll:NdM}}` enforces `1 <= N <= 100` and `1 <= M <= 10_000` (with optional
//!   `+K` / `-K` modifier); invalid or out-of-range expressions are preserved verbatim.
//! - Local time macros (`{{time}}`, `{{date}}`, `{{weekday}}`) use explicit `(now, utc_offset_seconds)`
//!   so execution is 100% deterministic and requires no platform tzdb files.

use jiff::civil::{DateTime, Weekday};
use jiff::tz::Offset;
use jiff::Timestamp;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

/// Maximum dice count `N` accepted by `{{roll:NdM}}` to prevent CPU DoS.
pub const MAX_ROLL_DICE_COUNT: u32 = 100;

/// Maximum dice sides `M` accepted by `{{roll:NdM}}` to prevent overflow/DoS.
pub const MAX_ROLL_DICE_SIDES: u32 = 10_000;

/// Maximum absolute constant modifier `K` in `{{roll:NdM+K}}` / `{{roll:NdM-K}}`.
const MAX_ROLL_MODIFIER: i64 = 1_000_000;

/// Read-only context supplied to the single-pass macro expander.
#[derive(Debug, Clone)]
pub struct MacroContext<'a> {
    pub char_name: &'a str,
    pub user_name: &'a str,
    pub persona: &'a str,
    pub description: &'a str,
    pub personality: &'a str,
    pub scenario: &'a str,
    pub last_message: &'a str,
    pub last_user_message: &'a str,
    pub last_char_message: &'a str,
    pub now: Timestamp,
    /// Local timezone offset from UTC in seconds (e.g., `+28800` for UTC+08:00).
    pub utc_offset_seconds: i32,
    /// Optional deterministic RNG seed for `{{random::...}}` and `{{roll:...}}`.
    pub rng_seed: Option<u64>,
}

impl Default for MacroContext<'_> {
    fn default() -> Self {
        Self {
            char_name: "",
            user_name: "",
            persona: "",
            description: "",
            personality: "",
            scenario: "",
            last_message: "",
            last_user_message: "",
            last_char_message: "",
            now: Timestamp::UNIX_EPOCH,
            utc_offset_seconds: 0,
            rng_seed: None,
        }
    }
}

impl MacroContext<'_> {
    /// Converts `(self.now, self.utc_offset_seconds)` to a civil [`DateTime`].
    /// Falls back to UTC if `utc_offset_seconds` is outside `jiff::tz::Offset` bounds.
    fn local_datetime(&self) -> DateTime {
        let offset = Offset::from_seconds(self.utc_offset_seconds).unwrap_or(Offset::UTC);
        offset.to_datetime(self.now)
    }
}

/// Expands all supported v0.1 macros in `template` using a single-pass scanner.
///
/// Uses `StdRng::seed_from_u64(seed)` when `ctx.rng_seed` is `Some(seed)`, or OS entropy
/// otherwise.
pub fn expand_macros(template: &str, ctx: &MacroContext<'_>) -> String {
    let mut rng = match ctx.rng_seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_entropy(),
    };
    expand_macros_with_rng(template, ctx, &mut rng)
}

/// Expands all supported v0.1 macros in `template` using a caller-owned RNG instance.
///
/// Sharing one RNG across multiple prompt blocks avoids repeating the same random draw when
/// running with a fixed seed.
pub fn expand_macros_with_rng<R: Rng + ?Sized>(
    template: &str,
    ctx: &MacroContext<'_>,
    rng: &mut R,
) -> String {
    if !template.contains("{{") {
        return template.to_owned();
    }

    let mut out = String::with_capacity(template.len());
    let mut cursor = 0usize;

    while cursor < template.len() {
        let rest = &template[cursor..];
        let Some(rel_open) = rest.find("{{") else {
            out.push_str(rest);
            break;
        };

        let open_idx = cursor + rel_open;
        out.push_str(&template[cursor..open_idx]);

        let after_open = open_idx + 2;
        let tail = &template[after_open..];

        // Peel off extra leading `{` so triple braces like `{{{char}}}` emit `{<char>}`
        // consistently with `{{{{char}}}}` -> `{{<char>}}`.
        if tail.starts_with('{') {
            out.push('{');
            cursor = open_idx + 1;
            continue;
        }

        // Comment macro `{{// ...}}` (allowing optional leading whitespace like `{{ // ...}}`)
        // supports nested `{{...}}` sequences inside comments via balanced delimiter depth tracking.
        if tail.trim_start().starts_with("//") {
            if let Some(comment_end) = find_balanced_comment_end(template, after_open) {
                cursor = comment_end;
                continue;
            }
            // Unclosed comment macro: preserve verbatim to avoid silently truncating text.
            out.push_str(&template[open_idx..]);
            break;
        }

        let Some(rel_close) = tail.find("}}") else {
            out.push_str(&template[open_idx..]);
            break;
        };

        let inner = &tail[..rel_close];
        // If another `{{` occurs before `}}`, the outer `{{` is unmatched literal text.
        if let Some(rel_nested_open) = inner.find("{{") {
            let nested_open_idx = after_open + rel_nested_open;
            out.push_str(&template[open_idx..nested_open_idx]);
            cursor = nested_open_idx;
            continue;
        }

        let macro_end = after_open + rel_close + 2;
        let raw_token = &template[open_idx..macro_end];

        match resolve_macro(inner, ctx, rng) {
            MacroResolution::Replace(value) => {
                out.push_str(&value);
                cursor = macro_end;
            }
            MacroResolution::ReplaceRef(value) => {
                out.push_str(value);
                cursor = macro_end;
            }
            MacroResolution::Trim => {
                let trimmed_len = out.trim_end().len();
                out.truncate(trimmed_len);
                let mut next_cursor = macro_end;
                for ch in template[macro_end..].chars() {
                    if ch.is_whitespace() {
                        next_cursor += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                cursor = next_cursor;
            }
            MacroResolution::KeepLiteral => {
                out.push_str(raw_token);
                cursor = macro_end;
            }
        }
    }

    out
}

enum MacroResolution<'a> {
    Replace(String),
    ReplaceRef(&'a str),
    Trim,
    KeepLiteral,
}

/// Finds the byte index right after the closing `}}` of a `{{// ...}}` comment macro,
/// tracking nested `{{` / `}}` pairs so comments mentioning macros like `{{// note {{char}} }}`
/// are stripped completely.
fn find_balanced_comment_end(template: &str, after_open: usize) -> Option<usize> {
    let bytes = template.as_bytes();
    let mut pos = after_open;
    let mut depth: usize = 1;

    while pos + 1 < bytes.len() {
        if bytes[pos] == b'{' && bytes[pos + 1] == b'{' {
            depth = depth.saturating_add(1);
            pos += 2;
        } else if bytes[pos] == b'}' && bytes[pos + 1] == b'}' {
            depth -= 1;
            pos += 2;
            if depth == 0 {
                return Some(pos);
            }
        } else {
            pos += 1;
        }
    }

    None
}

fn resolve_macro<'a, R: Rng + ?Sized>(
    inner: &str,
    ctx: &'a MacroContext<'a>,
    rng: &mut R,
) -> MacroResolution<'a> {
    // Check parametric macros first (case-insensitive prefix, preserving argument case).
    if let Some(rest) = strip_ascii_prefix_ignore_case(inner, "random") {
        if let Some(choices_str) = rest.strip_prefix("::") {
            let choices: Vec<&str> = choices_str.split("::").collect();
            return pick_random_choice(&choices, rng);
        }
        if let Some(choices_str) = rest.strip_prefix(':') {
            let choices: Vec<&str> = choices_str.split(',').collect();
            return pick_random_choice(&choices, rng);
        }
    }

    if let Some(rest) = strip_ascii_prefix_ignore_case(inner, "roll") {
        if let Some(expr) = rest.strip_prefix("::").or_else(|| rest.strip_prefix(':')) {
            if let Some(total) = evaluate_dice_expression(expr, rng) {
                return MacroResolution::Replace(total.to_string());
            }
            return MacroResolution::KeepLiteral;
        }
    }

    // Simple zero-argument macros (ASCII case-insensitive).
    let trimmed = inner.trim();
    if trimmed.eq_ignore_ascii_case("char") {
        MacroResolution::ReplaceRef(ctx.char_name)
    } else if trimmed.eq_ignore_ascii_case("user") {
        MacroResolution::ReplaceRef(ctx.user_name)
    } else if trimmed.eq_ignore_ascii_case("persona") {
        MacroResolution::ReplaceRef(ctx.persona)
    } else if trimmed.eq_ignore_ascii_case("description") {
        MacroResolution::ReplaceRef(ctx.description)
    } else if trimmed.eq_ignore_ascii_case("personality") {
        MacroResolution::ReplaceRef(ctx.personality)
    } else if trimmed.eq_ignore_ascii_case("scenario") {
        MacroResolution::ReplaceRef(ctx.scenario)
    } else if trimmed.eq_ignore_ascii_case("lastMessage") {
        MacroResolution::ReplaceRef(ctx.last_message)
    } else if trimmed.eq_ignore_ascii_case("lastUserMessage") {
        MacroResolution::ReplaceRef(ctx.last_user_message)
    } else if trimmed.eq_ignore_ascii_case("lastCharMessage") {
        MacroResolution::ReplaceRef(ctx.last_char_message)
    } else if trimmed.eq_ignore_ascii_case("time") {
        let dt = ctx.local_datetime();
        MacroResolution::Replace(format!("{:02}:{:02}", dt.hour(), dt.minute()))
    } else if trimmed.eq_ignore_ascii_case("date") {
        let dt = ctx.local_datetime();
        MacroResolution::Replace(format!(
            "{:04}-{:02}-{:02}",
            dt.year(),
            dt.month(),
            dt.day()
        ))
    } else if trimmed.eq_ignore_ascii_case("weekday") {
        let dt = ctx.local_datetime();
        MacroResolution::ReplaceRef(weekday_name(dt.weekday()))
    } else if trimmed.eq_ignore_ascii_case("newline") {
        MacroResolution::ReplaceRef("\n")
    } else if trimmed.eq_ignore_ascii_case("trim") {
        MacroResolution::Trim
    } else {
        MacroResolution::KeepLiteral
    }
}

fn pick_random_choice<'a, R: Rng + ?Sized>(choices: &[&str], rng: &mut R) -> MacroResolution<'a> {
    if choices.is_empty() {
        return MacroResolution::ReplaceRef("");
    }
    let idx = rng.gen_range(0..choices.len());
    MacroResolution::Replace(choices[idx].to_owned())
}

fn strip_ascii_prefix_ignore_case<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let trimmed = input.trim_start();
    if trimmed.len() < prefix.len() || !trimmed.is_char_boundary(prefix.len()) {
        return None;
    }
    let (head, tail) = trimmed.split_at(prefix.len());
    if head.eq_ignore_ascii_case(prefix) {
        Some(tail)
    } else {
        None
    }
}

fn weekday_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// Parses and evaluates a bounded tabletop dice expression `[N]dM[(+|-)K]`.
///
/// Enforces `1 <= N <= MAX_ROLL_DICE_COUNT` (100), `1 <= M <= MAX_ROLL_DICE_SIDES` (10_000),
/// and `0 <= K <= 1_000_000`. Returns `None` on malformed or out-of-range inputs so the caller
/// preserves the original macro text without hanging or panicking.
fn evaluate_dice_expression<R: Rng + ?Sized>(expr: &str, rng: &mut R) -> Option<i64> {
    let compact: String = expr.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.is_empty() || !compact.is_ascii() {
        return None;
    }

    let d_pos = compact.find(['d', 'D'])?;
    let count_str = &compact[..d_pos];
    let after_d = &compact[d_pos + 1..];

    let count: u32 = if count_str.is_empty() {
        1
    } else {
        if !count_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        count_str.parse::<u32>().ok()?
    };
    if !(1..=MAX_ROLL_DICE_COUNT).contains(&count) {
        return None;
    }

    let (sides_str, modifier) = if let Some(sign_pos) = after_d.find(['+', '-']) {
        let sign = if after_d.as_bytes()[sign_pos] == b'+' {
            1i64
        } else {
            -1i64
        };
        let mod_str = &after_d[sign_pos + 1..];
        if mod_str.is_empty() || !mod_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mod_val = mod_str.parse::<i64>().ok()?;
        if mod_val > MAX_ROLL_MODIFIER {
            return None;
        }
        (&after_d[..sign_pos], sign.checked_mul(mod_val)?)
    } else {
        (after_d, 0i64)
    };

    if sides_str.is_empty() || !sides_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sides = sides_str.parse::<u32>().ok()?;
    if !(1..=MAX_ROLL_DICE_SIDES).contains(&sides) {
        return None;
    }

    let mut total: i64 = 0;
    for _ in 0..count {
        let roll = i64::from(rng.gen_range(1..=sides));
        total = total.checked_add(roll)?;
    }
    total.checked_add(modifier)
}
