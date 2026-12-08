//! Worker transcripts (#749): the terminal output of one worker run, kept on this machine so a
//! failed or stalled run can still be read after the worker ended or the dispatcher restarted.
//!
//! - Where: `<log dir>/runs/<run id>.log.gz` (finished), `<run id>.2.log.gz` for the next attempt
//!   of the same run, and so on. Local only; never part of feedback or an upload.
//! - What: the worker's output as plain text. Escape sequences are removed, carriage returns and
//!   cursor jumps become line breaks, every line goes through [`super::redact::scrub`].
//! - Bounded: the first [`HEAD_BYTES`] and the newest output up to [`MAX_BYTES`] in total; what
//!   lies in between is replaced by one marker line. While the worker runs the text sits in
//!   `<stem>.log` (head) and at most two `<stem>.tail-<n>.log` chunks, so the files never pass
//!   [`MAX_BYTES`] together; the run's `<stem>.log.lock` keeps the budget pruner away from them.
//! - Finished: when the output ends the parts are joined and gzipped. Parts a crashed process
//!   left behind are finished by [`finish_orphans`] at the next service start.
//! - Pruned with everything else in the log folder by [`super::budget`] (total size, age).

use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use super::redact::scrub;
use super::writer::LOCK_SUFFIX;

/// Folder below the log folder that holds the transcripts.
pub const DIR: &str = "runs";
/// Output kept from the start of a run.
pub const HEAD_BYTES: u64 = 256 * 1024;
/// Most text kept per run (head and tail together, before compression).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Size of one tail chunk; the two newest are kept.
const CHUNK_BYTES: u64 = (MAX_BYTES - HEAD_BYTES) / 2;
/// A longer line is cut into pieces of this size.
const MAX_LINE: usize = 8 * 1024;
/// Highest attempt number tried for one run.
const MAX_ATTEMPTS: u32 = 99;
const FINISHED: &str = ".log.gz";
const GAP_MARKER: &str = "[... earlier output left out to keep the transcript small ...]\n";

/// The transcript folder of `log_dir`.
#[must_use]
pub fn dir(log_dir: &Path) -> PathBuf {
    log_dir.join(DIR)
}

/// Escape-sequence state of the terminal stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Esc {
    Text,
    /// After `ESC`.
    Start,
    /// Inside `ESC [ ...` until the final byte.
    Csi,
    /// Inside `ESC ] ...` (or `P`, `X`, `^`, `_` strings) until `BEL` or `ESC \`.
    Str,
    /// `ESC` inside a string: `\` ends it.
    StrEnd,
}

/// Maximum number of distinct status/redraw lines tracked in one contiguous TUI redraw block.
const MAX_ACTIVE_KEYS: usize = 16;

/// How a line ended (or started) in the terminal stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineSource {
    /// Normal newline (`\n` or `\r\n`) or forced line wrap.
    Normal,
    /// Carriage return without `\n` (in-place overwrite of the current row).
    BareCr,
    /// CSI cursor jump (`H`, `f`, `E`, `F`, `d`, `A`, `B`).
    CursorJump,
}

/// Normalized identity of a spinner, status toggle or TUI redraw line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StatusKey {
    /// Standalone spinner or toggle glyph (e.g. `⣽`, `●`, `○`, `✻`, `◐`).
    PureGlyph,
    /// Spinner-prefixed or status-hint line with volatile counters/timers normalized.
    Spinner(String),
    /// Toggle-prefixed line (`●`/`○`/`⏺` + text) with only trailing timers normalized.
    Toggle(String),
    /// TUI chrome line (horizontal rules, bare prompt) repeated inside a redraw block.
    Chrome(String),
    /// Non-spinner line overwritten in place via bare `\r` with volatile progress normalized.
    Overwrite(String),
    /// Non-spinner line redrawn via a CSI cursor jump (exact match, plus trailing timer).
    CursorRedraw(String),
}

/// One status/redraw entry currently active in a contiguous TUI animation block.
#[derive(Debug)]
struct ActiveEntry {
    key: StatusKey,
    /// Trimmed body of the first (emitted) line without any leading spinner/toggle glyph.
    emitted_body: String,
    /// Latest suppressed line (without trailing `\n`) when its body differed from `emitted_body`.
    last_changed: Option<Vec<u8>>,
}

/// Turns terminal output into plain lines: no escape sequences or control characters, `\r` and
/// cursor moves to another line become line breaks, blank runs collapse to one empty line, and
/// consecutive spinner/TUI status redraws collapse so real output stays compact and readable.
#[derive(Debug)]
pub struct Plain {
    state: Esc,
    line: Vec<u8>,
    /// Whether any non-blank line has been emitted yet (suppresses leading blank lines).
    emitted_any: bool,
    /// A blank line was seen and will be emitted before the next non-suppressed line.
    pending_blank: bool,
    /// A `\r` was seen and awaits the next byte to tell `\r\n` (normal) from bare `\r` (redraw).
    pending_cr: bool,
    /// How the current line started (a bare `\r` or backward CSI cursor jump marks a redraw).
    line_source: LineSource,
    /// First numeric parameter parsed inside the current CSI sequence.
    csi_param: u16,
    /// Whether we are still before the first `;` in the current CSI sequence.
    csi_in_first: bool,
    /// Whether at least one digit was seen in the first CSI parameter.
    csi_has_digit: bool,
    /// Approximate 1-based cursor row tracked across newlines and CSI moves.
    cursor_row: u16,
    /// Bottom row of an active backward-jump TUI redraw region (`0` when not in a redraw).
    redraw_bottom: u16,
    /// Contiguous TUI spinner/status redraw block currently being collapsed.
    active: Vec<ActiveEntry>,
}

impl Default for Plain {
    fn default() -> Self {
        Self {
            state: Esc::Text,
            line: Vec::new(),
            emitted_any: false,
            pending_blank: false,
            pending_cr: false,
            line_source: LineSource::Normal,
            csi_param: 0,
            csi_in_first: false,
            csi_has_digit: false,
            cursor_row: 0,
            redraw_bottom: 0,
            active: Vec::new(),
        }
    }
}

impl Plain {
    /// Feeds `bytes`; `emit` gets every finished line (newline included, not yet scrubbed).
    pub fn feed(&mut self, bytes: &[u8], emit: &mut dyn FnMut(&[u8])) {
        for &b in bytes {
            if self.pending_cr {
                self.pending_cr = false;
                if self.state == Esc::Text && b == b'\n' {
                    self.end_line(LineSource::Normal, emit);
                    self.advance_row(1);
                    self.line_source = self.row_source();
                    continue;
                }
                self.end_line(LineSource::BareCr, emit);
                self.line_source = LineSource::BareCr;
            }
            match self.state {
                Esc::Text => match b {
                    0x1b => self.state = Esc::Start,
                    b'\n' => {
                        self.end_line(LineSource::Normal, emit);
                        self.advance_row(1);
                        self.line_source = self.row_source();
                    }
                    b'\r' => self.pending_cr = true,
                    b'\t' => self.push(b'\t', emit),
                    0..=0x1f | 0x7f => {}
                    _ => self.push(b, emit),
                },
                Esc::Start => {
                    self.state = match b {
                        b'[' => {
                            self.csi_param = 0;
                            self.csi_in_first = true;
                            self.csi_has_digit = false;
                            Esc::Csi
                        }
                        b']' | b'P' | b'X' | b'^' | b'_' => Esc::Str,
                        _ => Esc::Text,
                    };
                }
                Esc::Csi => self.feed_csi(b, emit),
                Esc::Str => match b {
                    0x07 => self.state = Esc::Text,
                    0x1b => self.state = Esc::StrEnd,
                    _ => {}
                },
                Esc::StrEnd => {
                    self.state = if b == b'\\' { Esc::Text } else { Esc::Str };
                }
            }
        }
    }

    fn feed_csi(&mut self, b: u8, emit: &mut dyn FnMut(&[u8])) {
        if b.is_ascii_digit() && self.csi_in_first {
            self.csi_param = self
                .csi_param
                .saturating_mul(10)
                .saturating_add(u16::from(b - b'0'));
            self.csi_has_digit = true;
            return;
        }
        if b == b';' {
            self.csi_in_first = false;
            return;
        }
        if !(0x40..=0x7e).contains(&b) {
            return;
        }
        self.state = Esc::Text;
        let param = if self.csi_has_digit && self.csi_param > 0 {
            self.csi_param
        } else {
            1
        };
        // Cursor to another row: what follows is another line on the screen.
        match b {
            b'A' | b'F' => {
                self.end_line(LineSource::Normal, emit);
                let base = self.cursor_row.max(param.saturating_add(1));
                self.redraw_bottom = self.redraw_bottom.max(base - 1);
                self.cursor_row = base - param;
                self.line_source = LineSource::CursorJump;
            }
            b'B' | b'E' => {
                self.end_line(LineSource::Normal, emit);
                self.advance_row(param);
                self.line_source = self.row_source();
            }
            b'H' | b'f' | b'd' => {
                self.end_line(LineSource::Normal, emit);
                if param <= self.cursor_row {
                    self.redraw_bottom = self.redraw_bottom.max(self.cursor_row);
                    self.line_source = LineSource::CursorJump;
                } else if param <= self.redraw_bottom {
                    self.line_source = LineSource::CursorJump;
                } else {
                    self.redraw_bottom = 0;
                    self.line_source = LineSource::Normal;
                }
                self.cursor_row = param;
            }
            _ => {}
        }
    }

    fn advance_row(&mut self, n: u16) {
        self.cursor_row = self.cursor_row.saturating_add(n);
        if self.cursor_row > self.redraw_bottom {
            self.redraw_bottom = 0;
        }
    }

    const fn row_source(&self) -> LineSource {
        if self.redraw_bottom > 0 {
            LineSource::CursorJump
        } else {
            LineSource::Normal
        }
    }

    /// Ends a partial line (at the end of the output) and flushes any final progress redraw.
    pub fn finish(&mut self, emit: &mut dyn FnMut(&[u8])) {
        if self.pending_cr {
            self.pending_cr = false;
            self.end_line(LineSource::Normal, emit);
            self.line_source = LineSource::Normal;
        } else if !self.line.is_empty() {
            self.end_line(LineSource::Normal, emit);
            self.line_source = LineSource::Normal;
        }
        self.flush_active(emit);
    }

    fn push(&mut self, b: u8, emit: &mut dyn FnMut(&[u8])) {
        self.line.push(b);
        if self.line.len() >= MAX_LINE {
            self.end_line(LineSource::Normal, emit);
            self.line_source = LineSource::Normal;
        }
    }

    fn end_line(&mut self, end_source: LineSource, emit: &mut dyn FnMut(&[u8])) {
        let blank = self.line.iter().all(u8::is_ascii_whitespace);
        if blank {
            self.line.clear();
            if self.emitted_any {
                self.pending_blank = true;
            }
            return;
        }
        let source = combine_source(self.line_source, end_source);
        let text = String::from_utf8_lossy(&self.line);
        if let Some((key, body)) = classify_status(&text, source) {
            if let Some(entry) = self.active.iter_mut().find(|e| e.key == key) {
                // Blank lines between frames of the same TUI animation belong to the redraw.
                self.pending_blank = false;
                if body != entry.emitted_body {
                    entry.last_changed = Some(self.line.clone());
                }
                self.line.clear();
                return;
            }
            if self.active.len() >= MAX_ACTIVE_KEYS {
                let oldest = self.active.remove(0);
                Self::emit_changed(oldest.last_changed, emit);
            }
            self.emit_pending_blank(emit);
            self.emit_current(emit);
            self.active.push(ActiveEntry {
                key,
                emitted_body: body,
                last_changed: None,
            });
            return;
        }
        self.flush_active(emit);
        self.emit_pending_blank(emit);
        self.emit_current(emit);
    }

    fn emit_pending_blank(&mut self, emit: &mut dyn FnMut(&[u8])) {
        if self.pending_blank {
            self.pending_blank = false;
            emit(b"\n");
        }
    }

    fn emit_current(&mut self, emit: &mut dyn FnMut(&[u8])) {
        self.emitted_any = true;
        self.line.push(b'\n');
        emit(&self.line);
        self.line.clear();
    }

    fn flush_active(&mut self, emit: &mut dyn FnMut(&[u8])) {
        for entry in self.active.drain(..) {
            Self::emit_changed(entry.last_changed, emit);
        }
    }

    fn emit_changed(changed: Option<Vec<u8>>, emit: &mut dyn FnMut(&[u8])) {
        if let Some(mut line) = changed {
            line.push(b'\n');
            emit(&line);
        }
    }
}

fn combine_source(start: LineSource, end: LineSource) -> LineSource {
    match (start, end) {
        (LineSource::BareCr, _) | (_, LineSource::BareCr) => LineSource::BareCr,
        (LineSource::CursorJump, _) | (_, LineSource::CursorJump) => LineSource::CursorJump,
        (LineSource::Normal, LineSource::Normal) => LineSource::Normal,
    }
}

fn is_spinner_symbol(c: char) -> bool {
    matches!(
        c,
        '\u{2800}'..='\u{28FF}'
            | '\u{25D0}'..='\u{25D5}'
            | '\u{25DC}'..='\u{25E1}'
            | '\u{25F0}'..='\u{25F7}'
            | '·'
            | '✢'
            | '✳'
            | '✶'
            | '✻'
            | '✽'
            | '✦'
            | '✧'
    )
}

fn is_toggle_symbol(c: char) -> bool {
    matches!(c, '●' | '○' | '◉' | '◎' | '⏺')
}

fn is_braille_or_circle(c: char) -> bool {
    matches!(
        c,
        '\u{2800}'..='\u{28FF}'
            | '\u{25D0}'..='\u{25D5}'
            | '\u{25DC}'..='\u{25E1}'
            | '\u{25F0}'..='\u{25F7}'
    )
}

fn is_tui_rule(trimmed: &str) -> bool {
    let mut count = 0usize;
    for c in trimmed.chars() {
        if !matches!(c, '─' | '━' | '═' | '┄' | '┅' | '┈' | '┉') {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn has_tui_status_hint(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.contains("esc to interrupt")
        || lower.contains("esc to cancel")
        || lower.contains("shift+tab to cycle")
        || lower.contains("? for shortcuts")
}

/// Classifies a non-blank line as a spinner, status toggle or TUI redraw, returning its
/// deduplication key and its meaningful body (used to detect whether progress text changed).
fn classify_status(line: &str, source: LineSource) -> Option<(StatusKey, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_whitespace() || is_spinner_symbol(c) || is_toggle_symbol(c))
        || (source == LineSource::BareCr && matches!(trimmed, "|" | "/" | "-" | "\\"))
    {
        return Some((StatusKey::PureGlyph, String::new()));
    }
    let first = trimmed.chars().next()?;
    let after_first = &trimmed[first.len_utf8()..];
    let has_gap = after_first.starts_with(char::is_whitespace);
    if is_spinner_symbol(first) && (has_gap || is_braille_or_circle(first)) {
        let body = after_first.trim();
        return Some((
            StatusKey::Spinner(normalize_status_text(body)),
            body.to_owned(),
        ));
    }
    if is_toggle_symbol(first) && has_gap {
        let body = after_first.trim();
        return Some((
            StatusKey::Toggle(normalize_toggle_text(body)),
            body.to_owned(),
        ));
    }
    if has_tui_status_hint(trimmed) {
        return Some((
            StatusKey::Spinner(normalize_status_text(trimmed)),
            trimmed.to_owned(),
        ));
    }
    if is_tui_rule(trimmed) || matches!(trimmed, "❯" | "›") {
        return Some((StatusKey::Chrome(trimmed.to_owned()), trimmed.to_owned()));
    }
    match source {
        LineSource::BareCr => Some((
            StatusKey::Overwrite(normalize_status_text(trimmed)),
            trimmed.to_owned(),
        )),
        LineSource::CursorJump => {
            let kept = line.trim_end();
            Some((
                StatusKey::CursorRedraw(normalize_toggle_text(kept)),
                kept.to_owned(),
            ))
        }
        LineSource::Normal => None,
    }
}

/// Normalizes volatile counters, elapsed durations, percentages and progress bars in spinner or
/// carriage-return progress lines so frames of the same operation share one key.
fn normalize_status_text(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'['
            && let Some(end) = progress_bar_end(s, i)
        {
            out.push_str("[#]");
            i = end;
            continue;
        }
        if bytes[i].is_ascii_digit() {
            i = skip_number_with_unit(s, i);
            // Collapse adjacent duration/counter tokens (`1m 03s` -> `#`, matching `59s` -> `#`).
            let trimmed_len = out.trim_end_matches(' ').len();
            if out[..trimmed_len].ends_with('#') {
                out.truncate(trimmed_len);
            } else {
                out.push('#');
            }
            continue;
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out.trim_end().to_owned()
}

/// If `s[start..]` starts with `[...]` whose body consists only of progress-bar characters and
/// has at least 2 chars, returns the byte index right after `]`.
fn progress_bar_end(s: &str, start: usize) -> Option<usize> {
    let rest = &s[start + 1..];
    let rel_end = rest.find(']')?;
    let inside = &rest[..rel_end];
    if inside.chars().count() >= 2
        && inside.chars().all(|c| {
            matches!(
                c,
                '=' | '-'
                    | '>'
                    | '<'
                    | '#'
                    | '█'
                    | '▓'
                    | '▒'
                    | '░'
                    | '━'
                    | '─'
                    | '•'
                    | '·'
                    | ' '
            )
        })
    {
        Some(start + 1 + rel_end + 1)
    } else {
        None
    }
}

/// Advances past a numeric token (integer, decimal, clock `mm:ss`, plus optional unit suffix
/// like `s`, `ms`, `m`, `h`, `k`, `MB`).
fn skip_number_with_unit(s: &str, start: usize) -> usize {
    let bytes = s.as_bytes();
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    while i + 1 < bytes.len() && matches!(bytes[i], b'.' | b':') && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    let tail = &s[i..];
    for unit in [
        "KiB", "MiB", "GiB", "ms", "KB", "MB", "GB", "k", "K", "m", "M", "g", "G", "s", "h", "d",
    ] {
        if let Some(after) = tail.strip_prefix(unit)
            && after
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphabetic())
        {
            return i + unit.len();
        }
    }
    i
}

/// For `●`/`○`/`⏺` status lines and cursor-redrawn lines, only normalizes a trailing elapsed-time
/// parenthetical (such as `(12s)` or `(1m 03s · esc to interrupt)`) so distinct numbered items
/// (e.g. `● Step 1` vs `● Step 2`) stay distinct.
fn normalize_toggle_text(s: &str) -> String {
    let trimmed = s.trim_end();
    if let Some(open) = trimmed.rfind('(')
        && trimmed.ends_with(')')
    {
        let inner = &trimmed[open + 1..trimmed.len() - 1];
        if looks_like_status_paren(inner) {
            let prefix = trimmed[..open].trim_end();
            return format!("{prefix} ({})", normalize_status_text(inner));
        }
    }
    trimmed.to_owned()
}

fn looks_like_status_paren(inner: &str) -> bool {
    let lower = inner.to_ascii_lowercase();
    if lower.contains("esc to ") || lower.contains("tokens") || lower.contains("thinking") {
        return true;
    }
    // Pure duration like `12s`, `1m 03s`, `0.4s`, `00:12`.
    let tokens: Vec<&str> = inner.split_whitespace().collect();
    !tokens.is_empty()
        && tokens.iter().all(|t| {
            let b = t.as_bytes();
            !b.is_empty()
                && b[0].is_ascii_digit()
                && (t.ends_with("ms")
                    || t.ends_with('s')
                    || t.ends_with('m')
                    || t.ends_with('h')
                    || t.contains(':'))
        })
}

/// Whether `name` is safe as a file stem (a run ID, no path parts).
fn valid_run(run_id: &str) -> bool {
    !run_id.is_empty()
        && run_id.len() <= 64
        && run_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn stem_for(run_id: &str, attempt: u32) -> String {
    if attempt <= 1 {
        run_id.to_owned()
    } else {
        format!("{run_id}.{attempt}")
    }
}

/// The transcript of one worker run while it is written.
#[derive(Debug)]
pub struct Transcript {
    dir: PathBuf,
    stem: String,
    plain: Plain,
    head: Option<File>,
    head_len: u64,
    tail: Option<File>,
    tail_index: u32,
    tail_len: u64,
    /// Text dropped with an old tail chunk.
    dropped: u64,
    /// Held for the life of the transcript; tells the pruner the parts are live.
    lock: Option<File>,
}

impl Transcript {
    /// Starts the transcript of `run_id` in `<log_dir>/runs/`, as the next free attempt.
    /// `None` when the run ID is not a plain name or the folder cannot be written; the worker
    /// runs without a transcript then.
    #[must_use]
    pub fn create(log_dir: &Path, run_id: &str) -> Option<Self> {
        if !valid_run(run_id) {
            return None;
        }
        let dir = dir(log_dir);
        fs::create_dir_all(&dir).ok()?;
        for attempt in 1..=MAX_ATTEMPTS {
            let stem = stem_for(run_id, attempt);
            let finished = dir.join(format!("{stem}{FINISHED}"));
            let head = dir.join(format!("{stem}.log"));
            if finished.exists() || head.exists() {
                continue;
            }
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.join(format!("{stem}.log{LOCK_SUFFIX}")))
                .ok();
            if let Some(lock) = &lock
                && lock.try_lock().is_err()
            {
                continue;
            }
            let file = OpenOptions::new()
                .create_new(true)
                .append(true)
                .open(&head)
                .ok()?;
            return Some(Self {
                dir,
                stem,
                plain: Plain::default(),
                head: Some(file),
                head_len: 0,
                tail: None,
                tail_index: 0,
                tail_len: 0,
                dropped: 0,
                lock,
            });
        }
        None
    }

    /// Where the finished transcript will be.
    #[must_use]
    pub fn finished_path(&self) -> PathBuf {
        self.dir.join(format!("{}{FINISHED}", self.stem))
    }

    /// Adds terminal output. Write errors are swallowed; a transcript never stops a worker.
    pub fn write(&mut self, bytes: &[u8]) {
        let mut plain = std::mem::take(&mut self.plain);
        plain.feed(bytes, &mut |line| self.line(line));
        self.plain = plain;
    }

    fn line(&mut self, raw: &[u8]) {
        let text = scrub(&String::from_utf8_lossy(raw));
        let bytes = text.as_bytes();
        let len = bytes.len() as u64;
        if self.tail.is_none() && self.tail_index == 0 && self.head_len + len <= HEAD_BYTES {
            if let Some(head) = self.head.as_mut() {
                let _ = head.write_all(bytes);
            }
            self.head_len += len;
            return;
        }
        if self.tail.is_none() || self.tail_len + len > CHUNK_BYTES {
            self.next_chunk();
        }
        if let Some(tail) = self.tail.as_mut() {
            let _ = tail.write_all(bytes);
        }
        self.tail_len += len;
    }

    fn chunk_path(&self, index: u32) -> PathBuf {
        chunk_path(&self.dir, &self.stem, index)
    }

    /// Opens the next tail chunk and drops the one before the previous.
    fn next_chunk(&mut self) {
        self.tail_index += 1;
        if self.tail_index > 2 {
            let old = self.chunk_path(self.tail_index - 2);
            self.dropped += fs::metadata(&old).map_or(0, |m| m.len());
            let _ = fs::remove_file(old);
        }
        self.tail = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.chunk_path(self.tail_index))
            .ok();
        self.tail_len = 0;
    }

    /// Ends the transcript: the parts become `<stem>.log.gz`. Returns its path, `None` when it
    /// could not be written (the parts stay for [`finish_orphans`]).
    pub fn finish(mut self) -> Option<PathBuf> {
        let mut plain = std::mem::take(&mut self.plain);
        plain.finish(&mut |line| self.line(line));
        self.head = None;
        self.tail = None;
        let done = compress(&self.dir, &self.stem, self.dropped > 0);
        if done.is_some() {
            let _ = fs::remove_file(self.dir.join(format!("{}.log{LOCK_SUFFIX}", self.stem)));
        }
        drop(self.lock.take());
        done
    }
}

fn chunk_path(dir: &Path, stem: &str, index: u32) -> PathBuf {
    dir.join(format!("{stem}.tail-{index}.log"))
}

/// The tail chunks of `stem` in `dir`, oldest first.
fn chunks(dir: &Path, stem: &str) -> Vec<(u32, PathBuf)> {
    let prefix = format!("{stem}.tail-");
    let mut found: Vec<(u32, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let index = name
                .strip_prefix(&prefix)?
                .strip_suffix(".log")?
                .parse()
                .ok()?;
            Some((index, entry.path()))
        })
        .collect();
    found.sort();
    found
}

/// Joins head and tail chunks of `stem` into `<stem>.log.gz` and removes the parts.
fn compress(dir: &Path, stem: &str, gap: bool) -> Option<PathBuf> {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    let head = dir.join(format!("{stem}.log"));
    let chunks = chunks(dir, stem);
    let gap = gap || chunks.first().is_some_and(|(index, _)| *index > 1);
    let target = dir.join(format!("{stem}{FINISHED}"));
    let partial = dir.join(format!("{stem}.log.gz.part"));
    let written = (|| -> std::io::Result<()> {
        let mut out = GzEncoder::new(File::create(&partial)?, Compression::default());
        if let Ok(mut file) = File::open(&head) {
            std::io::copy(&mut file, &mut out)?;
        }
        if gap {
            out.write_all(GAP_MARKER.as_bytes())?;
        }
        for (_, path) in &chunks {
            if let Ok(mut file) = File::open(path) {
                std::io::copy(&mut file, &mut out)?;
            }
        }
        out.finish()?.sync_all()?;
        fs::rename(&partial, &target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&partial);
        return None;
    }
    let _ = fs::remove_file(&head);
    for (_, path) in chunks {
        let _ = fs::remove_file(path);
    }
    Some(target)
}

/// Finishes the transcripts whose writer is gone (a crashed dispatcher or satellite): parts
/// without a held lock are joined and compressed. Returns the finished files.
pub fn finish_orphans(log_dir: &Path) -> Vec<PathBuf> {
    let dir = dir(log_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let heads: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".log")?;
            (!stem.contains(".tail-")).then(|| stem.to_owned())
        })
        .collect();
    let mut done = Vec::new();
    for stem in heads {
        let lock_path = dir.join(format!("{stem}.log{LOCK_SUFFIX}"));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path);
        let Ok(lock) = lock else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        if let Some(path) = compress(&dir, &stem, false) {
            done.push(path);
        }
        drop(lock);
        let _ = fs::remove_file(lock_path);
    }
    done
}

/// The transcripts of `run_id` in `log_dir`, by attempt: finished files and the head of a run
/// still being written.
#[must_use]
pub fn find(log_dir: &Path, run_id: &str) -> Vec<PathBuf> {
    if !valid_run(run_id) {
        return Vec::new();
    }
    let dir = dir(log_dir);
    (1..=MAX_ATTEMPTS)
        .map(|attempt| stem_for(run_id, attempt))
        .map_while(|stem| {
            let finished = dir.join(format!("{stem}{FINISHED}"));
            let live = dir.join(format!("{stem}.log"));
            if finished.exists() {
                Some(finished)
            } else if live.exists() {
                Some(live)
            } else {
                None
            }
        })
        .collect()
}

/// The newest `max` lines of `run_id`'s latest attempt that wrote any text (#1566): what the
/// worker's terminal last showed, for a run started again after its host was lost. Reads a
/// finished transcript as well as the parts a crashed host left behind (head and tail chunks,
/// with the gap marker between them). `None` when the run left no text.
#[must_use]
pub fn last_lines(log_dir: &Path, run_id: &str, max: usize) -> Option<String> {
    let runs = dir(log_dir);
    find(log_dir, run_id).iter().rev().find_map(|path| {
        let text = if path.to_string_lossy().ends_with(FINISHED) {
            read(path, MAX_BYTES + GAP_MARKER.len() as u64).ok()?
        } else {
            live_text(&runs, path)
        };
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.iter().position(|l| !l.trim().is_empty())?;
        let last = lines.iter().rposition(|l| !l.trim().is_empty())?;
        let lines = &lines[first..=last];
        let kept = &lines[lines.len().saturating_sub(max)..];
        Some(kept.join("\n"))
    })
}

/// The text of a transcript still in parts (`<stem>.log` and its tail chunks).
fn live_text(runs: &Path, head: &Path) -> String {
    let Some(stem) = head
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".log"))
    else {
        return String::new();
    };
    let mut text = read(head, HEAD_BYTES).unwrap_or_default();
    let chunks = chunks(runs, stem);
    if chunks.first().is_some_and(|(index, _)| *index > 1) {
        text.push_str(GAP_MARKER);
    }
    for (_, path) in chunks {
        text.push_str(&read(&path, CHUNK_BYTES).unwrap_or_default());
    }
    text
}

/// Number and total size of the transcript files in `log_dir`.
#[must_use]
pub fn usage(log_dir: &Path) -> (u64, u64) {
    fs::read_dir(dir(log_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name().to_string_lossy().contains(".log")
                && !e.file_name().to_string_lossy().ends_with(LOCK_SUFFIX)
        })
        .filter_map(|e| e.metadata().ok())
        .filter(std::fs::Metadata::is_file)
        .fold((0, 0), |(n, bytes), m| (n + 1, bytes + m.len()))
}

/// Reads a transcript (finished or live) as text; at most `limit` bytes of it.
///
/// # Errors
/// The file cannot be read or decompressed.
pub fn read(path: &Path, limit: u64) -> std::io::Result<String> {
    let file = File::open(path)?;
    let mut text = Vec::new();
    if path.to_string_lossy().ends_with(".gz") {
        flate2::read::GzDecoder::new(file)
            .take(limit)
            .read_to_end(&mut text)?;
    } else {
        file.take(limit).read_to_end(&mut text)?;
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(input: &[u8]) -> String {
        let mut p = Plain::default();
        let mut out = Vec::new();
        p.feed(input, &mut |l| out.extend_from_slice(l));
        p.finish(&mut |l| out.extend_from_slice(l));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn escape_sequences_and_controls_are_removed() {
        let text = plain(
            b"\x1b[1;32mgreen\x1b[0m text\r\n\x1b]0;title\x07next\x1b[2;1Hrow two\x08\n\n\n\nend",
        );
        assert_eq!(text, "green text\nnext\nrow two\n\nend\n");
    }

    #[test]
    fn long_lines_are_cut() {
        let text = plain(&vec![b'x'; MAX_LINE * 2 + 10]);
        assert_eq!(text.lines().count(), 3);
    }

    #[test]
    fn a_run_keeps_head_and_newest_tail_within_the_cap_and_scrubs_secrets() {
        let log = tempfile::tempdir().unwrap();
        let mut t = Transcript::create(log.path(), "r-7k2m9q4xzt").unwrap();
        t.write(b"start\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz0123\n");
        t.write(concat!("key sk", "-ant-api03-AbCdEf0123456789_xyzXYZ-abcdefghij\n").as_bytes());
        let line = [b'y'; 1000];
        for i in 0..6000 {
            t.write(format!("{i:05} ").as_bytes());
            t.write(&line);
            t.write(b"\n");
            // The parts on disk never pass the cap while the run goes on.
            if i % 500 == 0 {
                let on_disk: u64 = fs::read_dir(dir(log.path()))
                    .unwrap()
                    .flatten()
                    .map(|e| e.metadata().unwrap().len())
                    .sum();
                assert!(on_disk <= MAX_BYTES, "{on_disk}");
            }
        }
        t.write(b"the end");
        let path = t.finish().unwrap();
        assert_eq!(path, dir(log.path()).join("r-7k2m9q4xzt.log.gz"));
        let text = read(&path, u64::MAX).unwrap();
        assert!(text.starts_with("start\n"));
        assert!(!text.contains("abcdefghijklmnopqrstuvwxyz0123"));
        assert!(!text.contains("AbCdEf0123456789"));
        assert!(text.contains(GAP_MARKER));
        assert!(text.ends_with("the end\n"));
        assert!(text.contains("05999 "));
        assert!(!text.contains("\n01000 "));
        assert!(text.len() as u64 <= MAX_BYTES + GAP_MARKER.len() as u64);
        // Only the finished file is left.
        let names: Vec<String> = fs::read_dir(dir(log.path()))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["r-7k2m9q4xzt.log.gz".to_owned()]);
        assert_eq!(find(log.path(), "r-7k2m9q4xzt"), vec![path]);
    }

    #[test]
    fn a_restart_of_the_run_gets_the_next_attempt() {
        let log = tempfile::tempdir().unwrap();
        let first = Transcript::create(log.path(), "r-aaaaaaaaaa").unwrap();
        first.finish().unwrap();
        let mut second = Transcript::create(log.path(), "r-aaaaaaaaaa").unwrap();
        second.write(b"again\n");
        assert_eq!(
            second.finished_path(),
            dir(log.path()).join("r-aaaaaaaaaa.2.log.gz")
        );
        assert_eq!(find(log.path(), "r-aaaaaaaaaa").len(), 2);
        second.finish().unwrap();
        assert!(Transcript::create(log.path(), "../escape").is_none());
    }

    #[test]
    fn parts_of_a_crashed_writer_are_finished_later_but_live_ones_stay() {
        let log = tempfile::tempdir().unwrap();
        let mut live = Transcript::create(log.path(), "r-bbbbbbbbbb").unwrap();
        live.write(b"still running\n");
        // A crashed writer left a head and a tail chunk without a held lock.
        let runs = dir(log.path());
        fs::write(runs.join("r-cccccccccc.log"), "head\n").unwrap();
        fs::write(runs.join("r-cccccccccc.tail-3.log"), "tail\n").unwrap();
        let done = finish_orphans(log.path());
        assert_eq!(done, vec![runs.join("r-cccccccccc.log.gz")]);
        let text = read(&done[0], u64::MAX).unwrap();
        assert_eq!(text, format!("head\n{GAP_MARKER}tail\n"));
        // The live run is untouched and still readable.
        assert!(runs.join("r-bbbbbbbbbb.log").exists());
        assert_eq!(
            read(&runs.join("r-bbbbbbbbbb.log"), u64::MAX).unwrap(),
            "still running\n"
        );
        live.finish().unwrap();
    }

    /// #1566: a run whose host was lost shows its last lines again, from the parts the host left
    /// as well as from a finished attempt; the newest attempt with text wins.
    #[test]
    fn the_last_lines_of_a_run_come_from_its_newest_attempt_with_text() {
        let log = tempfile::tempdir().unwrap();
        assert_eq!(last_lines(log.path(), "r-eeeeeeeeee", 10), None);
        let mut first = Transcript::create(log.path(), "r-eeeeeeeeee").unwrap();
        for i in 0..50 {
            first.write(format!("line {i}\n").as_bytes());
        }
        first.finish().unwrap();
        assert_eq!(
            last_lines(log.path(), "r-eeeeeeeeee", 3).as_deref(),
            Some("line 47\nline 48\nline 49")
        );
        // A second attempt whose host died: head and a later tail chunk, no lock held.
        let runs = dir(log.path());
        fs::write(runs.join("r-eeeeeeeeee.2.log"), "\nsecond head\n").unwrap();
        fs::write(runs.join("r-eeeeeeeeee.2.tail-2.log"), "tail a\ntail b\n\n").unwrap();
        assert_eq!(
            last_lines(log.path(), "r-eeeeeeeeee", 1000).as_deref(),
            Some(format!("second head\n{}tail a\ntail b", GAP_MARKER).as_str())
        );
        // A third attempt that drew nothing yet: the second one is still the last screen.
        let third = Transcript::create(log.path(), "r-eeeeeeeeee").unwrap();
        assert_eq!(
            last_lines(log.path(), "r-eeeeeeeeee", 2).as_deref(),
            Some("tail a\ntail b")
        );
        drop(third);
        assert_eq!(last_lines(log.path(), "../escape", 2), None);
    }

    #[test]
    fn the_budget_counts_and_prunes_transcripts() {
        use super::super::budget::{Budget, enforce, usage};
        let log = tempfile::tempdir().unwrap();
        let mut t = Transcript::create(log.path(), "r-dddddddddd").unwrap();
        t.write(b"output\n");
        let finished = t.finish().unwrap();
        let budget = Budget::default();
        assert_eq!(usage(log.path(), &budget).files, 1);
        assert_eq!(super::usage(log.path()).0, 1);
        let later =
            std::time::SystemTime::now() + budget.max_age + std::time::Duration::from_secs(60);
        let report = enforce(log.path(), &budget, later);
        assert_eq!(report.deleted, vec![finished]);
    }

    #[test]
    fn braille_spinner_and_toggle_redraws_collapse_to_few_lines() {
        let mut raw = String::from("Starting worker run\r\n");
        let frames = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '⣽', '⣾'];
        for i in 0..60 {
            let f = frames[i % frames.len()];
            raw.push_str(&format!("\x1b[2;1H{f} Running command...\r\n\r\n"));
        }
        for i in 0..40 {
            let dot = if i % 2 == 0 { '●' } else { '○' };
            raw.push_str(&format!("\x1b[3;1H{dot}"));
        }
        for i in 0..30 {
            let dot = if i % 2 == 0 { '●' } else { '○' };
            raw.push_str(&format!("\r{dot} Bash(cargo test)"));
        }
        raw.push_str("\r\nerror[E0308]: mismatched types\r\n  --> src/lib.rs:42:9\r\n");

        let text = plain(raw.as_bytes());
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines.len() <= 8,
            "expected spinner noise to collapse, got {} lines:\n{text}",
            lines.len()
        );
        assert!(text.contains("Starting worker run\n"), "{text}");
        assert!(text.contains("Running command...\n"), "{text}");
        assert!(text.contains("Bash(cargo test)\n"), "{text}");
        assert!(text.contains("error[E0308]: mismatched types\n"), "{text}");
        assert!(text.contains("  --> src/lib.rs:42:9\n"), "{text}");
    }

    #[test]
    fn claude_spinner_with_timers_and_footer_chrome_collapses() {
        let mut raw = String::from("Reading crates/core/src/lib.rs\r\n");
        let glyphs = ['·', '✢', '✳', '✶', '✻', '✽'];
        for sec in 1..=65 {
            let g = glyphs[sec % glyphs.len()];
            let dur = if sec < 60 {
                format!("{sec}s")
            } else {
                format!("1m {:02}s", sec - 60)
            };
            let tokens = 100 + sec * 50;
            raw.push_str(&format!(
                "\x1b[4A{g} Thundering… ({dur} · ↓ {tokens} tokens · esc to interrupt)\r\n\
                 ──────────────────────────────\r\n\
                 ❯\r\n\
                 ──────────────────────────────\r\n"
            ));
        }
        raw.push_str("✻ Baked for 1m 05s\r\nAll 42 tests passed.\r\n");

        let text = plain(raw.as_bytes());
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines.len() <= 8,
            "expected claude spinner block to collapse, got {} lines:\n{text}",
            lines.len()
        );
        assert!(text.contains("Reading crates/core/src/lib.rs\n"), "{text}");
        assert!(text.contains("Thundering… (1s"), "{text}");
        assert!(text.contains("Thundering… (1m 05s"), "{text}");
        assert!(text.contains("✻ Baked for 1m 05s\n"), "{text}");
        assert!(text.contains("All 42 tests passed.\n"), "{text}");
    }

    #[test]
    fn bare_cr_progress_collapses_while_normal_output_and_bullets_stay_intact() {
        let mut raw = String::new();
        for pct in (5..=100).step_by(5) {
            let bars = "=".repeat(pct / 10);
            let pad = " ".repeat(10 - pct / 10);
            raw.push_str(&format!("\rDownloading [{bars}{pad}] {pct}%"));
        }
        raw.push_str(
            "\r\n\
             ● Checked item 1\n\
             ● Checked item 2\n\
             ● Checked item 3\n\
             line 1\n\
             line 2\n\
             line 3\n\
             }\n\
             }\n\
             error: command failed with exit code 101\n",
        );

        let text = plain(raw.as_bytes());
        assert!(
            text.contains("Downloading [=         ] 10%") || text.contains("5%"),
            "{text}"
        );
        assert!(text.contains("Downloading [==========] 100%\n"), "{text}");
        assert_eq!(
            text.lines()
                .filter(|l| l.starts_with("Downloading "))
                .count(),
            2,
            "{text}"
        );
        assert!(
            text.contains("● Checked item 1\n● Checked item 2\n● Checked item 3\n"),
            "{text}"
        );
        assert!(text.contains("line 1\nline 2\nline 3\n}\n}\n"), "{text}");
        assert!(
            text.ends_with("error: command failed with exit code 101\n"),
            "{text}"
        );
    }

    #[test]
    fn transcript_stays_compact_under_heavy_spinner_spam() {
        let log = tempfile::tempdir().unwrap();
        let mut t = Transcript::create(log.path(), "r-spinner123").unwrap();
        t.write(b"cmd: cargo test\r\n");
        let frames = ['⣽', '⣾', '⣷', '⣯', '⣟', '⡿', '⢿', '⣻'];
        for i in 0..5000 {
            let f = frames[i % frames.len()];
            t.write(format!("\r{f} Running command... ({}s)", i / 10 + 1).as_bytes());
        }
        t.write(b"\r\nFAILED: assertion failed at foo.rs:12\r\n");
        let path = t.finish().unwrap();
        let text = read(&path, u64::MAX).unwrap();
        assert!(
            !text.contains(GAP_MARKER),
            "spinner spam should not trigger gap"
        );
        assert!(text.contains("cmd: cargo test\n"), "{text}");
        assert!(
            text.contains("FAILED: assertion failed at foo.rs:12\n"),
            "{text}"
        );
        assert!(
            text.lines().count() <= 5,
            "expected <= 5 lines, got {}:\n{text}",
            text.lines().count()
        );
    }

    #[test]
    fn sequential_cursor_positioned_output_keeps_duplicate_lines_while_tui_redraws_collapse() {
        // Sequential forward cursor moves (as emitted by ConPTY) must never drop repeated lines.
        let mut raw = String::from(
            "\x1b[1;1Hfn a() {\
             \x1b[2;1H    if x {\
             \x1b[3;1H    }\
             \x1b[4;1H}\
             \x1b[5;1Herror[E0308]: mismatched types\
             \x1b[6;1H  --> a.rs:1\
             \x1b[7;1Herror[E0308]: mismatched types\
             \x1b[8;1H  --> b.rs:2\r\n",
        );
        // A multi-line TUI redraw jumping backward with `\x1b[2A` collapses both spinner and
        // non-spinner status lines inside the redrawn block.
        let frames = ['⣽', '⣾', '⣷', '⣯'];
        for i in 1..=30 {
            let f = frames[i % frames.len()];
            raw.push_str(&format!(
                "\x1b[2A{f} Running tests... ({i}s)\r\nStatus: waiting for cargo\r\n"
            ));
        }
        raw.push_str("Done.\r\n");

        let text = plain(raw.as_bytes());
        assert_eq!(
            text.lines()
                .filter(|l| *l == "error[E0308]: mismatched types")
                .count(),
            2,
            "{text}"
        );
        assert!(text.contains("    }\n}\n"), "{text}");
        assert!(text.contains("Running tests... (1s)\n"), "{text}");
        assert!(text.contains("Running tests... (30s)\n"), "{text}");
        assert_eq!(
            text.lines()
                .filter(|l| *l == "Status: waiting for cargo")
                .count(),
            1,
            "{text}"
        );
        assert!(text.ends_with("Done.\n"), "{text}");
    }
}
