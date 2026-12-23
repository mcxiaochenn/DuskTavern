//! Zero-dependency SSE frame parser and incremental `<think>...</think>` splitter.
//!
//! Designed for streaming LLM responses across arbitrary TCP chunk boundaries:
//! - [`SseParser`] handles UTF-8 multi-byte splits, CRLF/LF/CR (including `\r` and `\n` split
//!   across consecutive chunks), comment keep-alive lines, multi-line `data:` concatenation,
//!   leading UTF-8 BOM stripping, and strict memory caps to prevent OOM DoS.
//! - [`ThinkTagSplitter`] incrementally separates `<think>...</think>` reasoning blocks from
//!   normal content even when tags are split across chunk boundaries.

use bytes::{Buf, BytesMut};

use crate::domain::common::{DuskError, DuskErrorCode};

/// Maximum buffered byte length of a single SSE line (4 MiB).
pub const MAX_SSE_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum accumulated byte length of a single SSE event's `data` payload (8 MiB).
pub const MAX_SSE_EVENT_BYTES: usize = 8 * 1024 * 1024;

/// One decoded Server-Sent Event frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

/// Incremental, bounded Server-Sent Events parser.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: BytesMut,
    seen_first_line: bool,
    current_event: Option<String>,
    current_id: Option<String>,
    current_data: String,
    has_data: bool,
}

impl SseParser {
    /// Creates a fresh SSE frame parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds an arbitrary chunk of bytes from the HTTP response body and returns all complete
    /// [`SseEvent`] frames parsed so far.
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, DuskError> {
        if !chunk.is_empty() {
            self.buf.extend_from_slice(chunk);
        }
        self.drain_lines(false)
    }

    /// Flushes any trailing line/event upon stream EOF.
    pub fn finish(&mut self) -> Result<Vec<SseEvent>, DuskError> {
        let mut events = self.drain_lines(true)?;
        if !self.buf.is_empty() {
            let line = String::from_utf8_lossy(&self.buf).into_owned();
            self.buf.clear();
            self.process_line(&line, &mut events)?;
        }
        if let Some(ev) = self.flush_current_event() {
            events.push(ev);
        }
        Ok(events)
    }

    fn drain_lines(&mut self, eof: bool) -> Result<Vec<SseEvent>, DuskError> {
        let mut events = Vec::new();

        loop {
            let Some(pos) = self.buf.iter().position(|&b| b == b'\n' || b == b'\r') else {
                if self.buf.len() > MAX_SSE_LINE_BYTES {
                    return Err(DuskError::new(
                        DuskErrorCode::FormatCorrupted,
                        "error.llm.sse_frame_too_large",
                        format!("SSE line exceeded maximum size of {MAX_SSE_LINE_BYTES} bytes"),
                        false,
                    ));
                }
                break;
            };

            // If `\r` is the very last byte and EOF has not arrived, wait for the next chunk
            // so a split `\r\n` is not misread as two separate line endings (a fake blank line).
            if self.buf[pos] == b'\r' && pos + 1 == self.buf.len() && !eof {
                if pos > MAX_SSE_LINE_BYTES {
                    return Err(DuskError::new(
                        DuskErrorCode::FormatCorrupted,
                        "error.llm.sse_frame_too_large",
                        format!("SSE line exceeded maximum size of {MAX_SSE_LINE_BYTES} bytes"),
                        false,
                    ));
                }
                break;
            }

            if pos > MAX_SSE_LINE_BYTES {
                return Err(DuskError::new(
                    DuskErrorCode::FormatCorrupted,
                    "error.llm.sse_frame_too_large",
                    format!("SSE line exceeded maximum size of {MAX_SSE_LINE_BYTES} bytes"),
                    false,
                ));
            }

            let consume_delim =
                if self.buf[pos] == b'\r' && pos + 1 < self.buf.len() && self.buf[pos + 1] == b'\n'
                {
                    2
                } else {
                    1
                };

            let line_bytes = self.buf.split_to(pos);
            self.buf.advance(consume_delim);

            let line = String::from_utf8_lossy(&line_bytes);
            self.process_line(&line, &mut events)?;
        }

        Ok(events)
    }

    fn process_line(&mut self, raw_line: &str, out: &mut Vec<SseEvent>) -> Result<(), DuskError> {
        let line = if !self.seen_first_line {
            self.seen_first_line = true;
            raw_line.strip_prefix('\u{FEFF}').unwrap_or(raw_line)
        } else {
            raw_line
        };

        // Blank line dispatches the accumulated event if any `data:` field was received.
        if line.is_empty() {
            if let Some(ev) = self.flush_current_event() {
                out.push(ev);
            }
            return Ok(());
        }

        // Lines starting with `:` are SSE comments / keep-alive heartbeats.
        if line.starts_with(':') {
            return Ok(());
        }

        let (field, value) = match line.find(':') {
            Some(idx) => {
                let val = &line[idx + 1..];
                let stripped = val.strip_prefix(' ').unwrap_or(val);
                (&line[..idx], stripped)
            }
            None => (line, ""),
        };

        match field {
            "data" => {
                let extra = value.len().saturating_add(usize::from(self.has_data));
                if self.current_data.len().saturating_add(extra) > MAX_SSE_EVENT_BYTES {
                    return Err(DuskError::new(
                        DuskErrorCode::FormatCorrupted,
                        "error.llm.sse_frame_too_large",
                        format!(
                            "SSE event data exceeded maximum size of {MAX_SSE_EVENT_BYTES} bytes"
                        ),
                        false,
                    ));
                }
                if self.has_data {
                    self.current_data.push('\n');
                }
                self.current_data.push_str(value);
                self.has_data = true;
            }
            "event" => {
                self.current_event = Some(value.to_owned());
            }
            "id" => {
                if !value.contains('\0') {
                    self.current_id = Some(value.to_owned());
                }
            }
            _ => {
                // Ignore `retry` and unrecognized extension fields per SSE spec.
            }
        }

        Ok(())
    }

    fn flush_current_event(&mut self) -> Option<SseEvent> {
        if !self.has_data {
            self.current_event = None;
            return None;
        }
        self.has_data = false;
        let data = std::mem::take(&mut self.current_data);
        let event = self.current_event.take();
        let id = self.current_id.clone();
        Some(SseEvent { event, data, id })
    }
}

/// Output segment produced by [`ThinkTagSplitter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitSegment {
    Reasoning(String),
    Content(String),
}

const THINK_OPEN_TAG: &str = "<think>";
const THINK_CLOSE_TAG: &str = "</think>";

/// Streaming state machine that separates inline `<think>...</think>` tags from regular content.
///
/// Handles tags split arbitrarily across chunks without losing characters on EOF.
#[derive(Debug, Default)]
pub struct ThinkTagSplitter {
    in_think: bool,
    pending: String,
}

impl ThinkTagSplitter {
    /// Creates a new splitter starting in normal content mode.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds a streaming content delta and returns all ready [`SplitSegment`] chunks.
    pub fn push(&mut self, delta: &str) -> Vec<SplitSegment> {
        if delta.is_empty() {
            return Vec::new();
        }
        self.pending.push_str(delta);

        let mut segments = Vec::new();
        loop {
            let target = if self.in_think {
                THINK_CLOSE_TAG
            } else {
                THINK_OPEN_TAG
            };

            if let Some(idx) = find_ascii_ignore_case(&self.pending, target) {
                if idx > 0 {
                    let prefix = self.pending[..idx].to_owned();
                    push_merged_segment(&mut segments, self.in_think, prefix);
                }
                self.pending.drain(..idx + target.len());
                self.in_think = !self.in_think;
                continue;
            }

            // Retain only the longest suffix that could be a prefix of `target` (at most
            // `target.len() - 1` ASCII bytes, guaranteed to start on a valid UTF-8 boundary).
            let keep_len = trailing_ascii_prefix_overlap(&self.pending, target);
            let emit_len = self.pending.len().saturating_sub(keep_len);
            if emit_len > 0 {
                let ready = self.pending[..emit_len].to_owned();
                self.pending.drain(..emit_len);
                push_merged_segment(&mut segments, self.in_think, ready);
            }
            break;
        }

        segments
    }

    /// Flushes any buffered partial tag suffix on stream completion so no text is lost.
    pub fn finish(&mut self) -> Vec<SplitSegment> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let leftover = std::mem::take(&mut self.pending);
        let mut segments = Vec::new();
        push_merged_segment(&mut segments, self.in_think, leftover);
        segments
    }
}

fn push_merged_segment(segments: &mut Vec<SplitSegment>, is_reasoning: bool, text: String) {
    if text.is_empty() {
        return;
    }
    match (segments.last_mut(), is_reasoning) {
        (Some(SplitSegment::Reasoning(prev)), true) => prev.push_str(&text),
        (Some(SplitSegment::Content(prev)), false) => prev.push_str(&text),
        (_, true) => segments.push(SplitSegment::Reasoning(text)),
        (_, false) => segments.push(SplitSegment::Content(text)),
    }
}

/// Finds the byte index of an ASCII needle in `haystack` (ASCII case-insensitive).
/// Because `needle` is strictly ASCII, any matching slice starts and ends on UTF-8 boundaries.
fn find_ascii_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    for start in 0..=(h.len() - n.len()) {
        if h[start..start + n.len()].eq_ignore_ascii_case(n) {
            return Some(start);
        }
    }
    None
}

/// Returns the longest strict suffix length (`0..needle.len()`) of `haystack` that matches
/// a prefix of ASCII `needle` (ASCII case-insensitive).
fn trailing_ascii_prefix_overlap(haystack: &str, needle: &str) -> usize {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    let max_len = h.len().min(n.len().saturating_sub(1));
    for len in (1..=max_len).rev() {
        if h[h.len() - len..].eq_ignore_ascii_case(&n[..len]) {
            return len;
        }
    }
    0
}
