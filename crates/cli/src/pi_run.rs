//! `gitoodo pi-run -- <program> [args…]` (#2477): runs a Pi worker and shows its progress.
//! Pi's print mode (`-p`) writes its answer only when the turn ends; until then the worker's
//! screen stayed black, its transcript empty, and its silence looked like a hang. This wrapper
//! starts Pi in RPC mode (`--mode rpc`, replacing the `-- <prompt>` suffix of
//! [`gitoodo_core::agent::worker::pi_args`] with JSON commands on stdin) and writes the events
//! as readable lines: the wait for the model, every model call, each tool call by name with its
//! result status, and the answer text as it streams. Terminal input reaches Pi too: Escape (or
//! `/interrupt`) aborts the current turn, and entered lines queue as follow-up messages. Tool
//! arguments and tool results never reach the screen and are skipped in constant memory while
//! streaming.
//!
//! The child gets this process's environment as the dispatcher cleaned it (no keys or tokens),
//! never more. On Windows, the child is spawned suspended, assigned to a kill-on-close job object
//! before running any code, and then resumed so terminating this wrapper also ends Pi and all its
//! subprocesses. Exit code: the child's, and never success unless Pi confirmed a completed
//! assistant turn (`agent_end` with `stopReason == "stop"`).
//!
//! A turn that failed at the account's usage limit or quota
//! (`gitoodo_core::agent::limit_notice::pi_quota`) is reported like the other agents' limits:
//! the status sequence says `error` with `kind=limit` and the reset the error names, and the
//! session stays open. The dispatcher locks Pi's login until that reset and then types
//! "continue", which goes to Pi as the next message.

use std::io::{BufRead, BufReader, Read, Write as _};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Build the worker command on the machine that resolved Pi.
///
/// # Errors
/// Returns an error if the current Gitoodo executable cannot be located.
pub fn wrap(program: &str, args: &[String]) -> Result<(String, Vec<String>), String> {
    let own = std::env::current_exe()
        .map_err(|e| format!("Gitoodo's own program cannot be found: {e}"))?;
    Ok((
        own.display().to_string(),
        gitoodo_core::agent::worker::pi_run_args(program, args),
    ))
}

/// What to run: the Pi program and its worker arguments (`pi_args`, with optional `-- <prompt>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiRun {
    pub program: String,
    pub args: Vec<String>,
}

/// Reads `-- <program> [args…]`.
///
/// # Errors
/// A missing separator or program.
pub fn parse(words: &[&str]) -> Result<PiRun, String> {
    let usage = "usage: gitoodo pi-run -- <program> [args…]";
    let [separator, program, args @ ..] = words else {
        return Err(usage.to_owned());
    };
    if *separator != "--" || program.trim().is_empty() {
        return Err(usage.to_owned());
    }
    Ok(PiRun {
        program: (*program).to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    })
}

/// Splits `args` into Pi RPC CLI flags (`--mode rpc` added) and the initial prompt that followed
/// `--` (if any), which is sent as a JSON `prompt` command on stdin.
#[must_use]
pub fn rpc_args(args: &[String]) -> (Vec<String>, Option<String>) {
    let separator = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    let mut flags = args[..separator].to_vec();
    flags.extend(["--mode".into(), "rpc".into()]);
    let prompt = if separator + 1 < args.len() {
        Some(args[separator + 1..].join("\n"))
    } else {
        None
    };
    (flags, prompt)
}

/// Maximum characters retained from a `delta` field before streaming and discarding the rest in
/// O(1) memory. Any real LLM `text_delta` chunk fits well within this limit, while a multi-megabyte
/// `toolcall_delta` cannot bypass the memory cap even when `"delta"` precedes `"type"` in JSON.
const MAX_TEXT_DELTA_CHARS: usize = 65_536;

/// Maximum nesting depth allowed while skipping arbitrary JSON payloads.
const MAX_JSON_DEPTH: usize = 128;

/// Minimal view of `assistantMessageEvent` inside `message_update`.
///
/// Only `text_delta` retains `delta`; all other event kinds (such as `toolcall_delta`, which can
/// carry multi-megabyte file contents) skip or cap `delta` in O(1) memory regardless of JSON key
/// order, and all other fields (such as `partial`) are skipped without allocating.
#[derive(Debug, Default)]
struct AssistantMessageEvent {
    kind: Option<String>,
    delta: Option<String>,
}

/// Minimal view of a message inside `agent_end.messages`; `content` and all other fields are
/// skipped without allocating.
#[derive(Debug, Default)]
struct MessageSummary {
    role: Option<String>,
    stop_reason: Option<String>,
    error_message: Option<String>,
}

/// Retains only the last `assistant` message in O(1) memory,
/// matching `pi_worker.mjs` (`findLast((m) => m.role === "assistant")`).
#[derive(Debug, Default)]
struct LastAssistantMessage(Option<MessageSummary>);

/// Flat projection of one Pi JSON event. Streaming fields directly lets the parser skip large
/// unused fields like `args`, `result`, `content`, and `toolcall_delta` in O(1) memory regardless
/// of field order.
#[derive(Debug, Default)]
struct PiEvent {
    kind: Option<String>,
    assistant_message_event: Option<AssistantMessageEvent>,
    tool_name: Option<String>,
    is_error: Option<bool>,
    aborted: Option<bool>,
    command: Option<String>,
    success: Option<bool>,
    error: Option<String>,
    attempt: Option<u64>,
    max_attempts: Option<u64>,
    error_message: Option<String>,
    messages: Option<LastAssistantMessage>,
    /// `agent_end` of a failed attempt Pi retries by itself (`willRetry`).
    will_retry: Option<bool>,
}

/// Single-pass streaming RFC 8259 JSON reader with O(1) memory string capping and value skipping.
struct JsonReader<'a, R> {
    reader: &'a mut R,
    peeked: Option<u8>,
}

impl<'a, R: Read> JsonReader<'a, R> {
    fn new(reader: &'a mut R) -> Self {
        Self {
            reader,
            peeked: None,
        }
    }

    fn next_byte(&mut self) -> Result<Option<u8>, ()> {
        if let Some(b) = self.peeked.take() {
            return Ok(Some(b));
        }
        let mut buf = [0u8; 1];
        match self.reader.read(&mut buf) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(buf[0])),
            Err(_) => Err(()),
        }
    }

    fn peek_byte(&mut self) -> Result<Option<u8>, ()> {
        if self.peeked.is_none() {
            self.peeked = self.next_byte()?;
        }
        Ok(self.peeked)
    }

    fn skip_ws(&mut self) -> Result<(), ()> {
        while let Some(b) = self.peek_byte()? {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.peeked = None;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), ()> {
        match self.next_byte()? {
            Some(b) if b == expected => Ok(()),
            _ => Err(()),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), ()> {
        for &expected in literal {
            self.expect_byte(expected)?;
        }
        Ok(())
    }

    fn read_hex_u16(&mut self) -> Result<u16, ()> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let b = self.next_byte()?.ok_or(())?;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(()),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn read_escape(&mut self) -> Result<char, ()> {
        match self.next_byte()?.ok_or(())? {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\x08'),
            b'f' => Ok('\x0c'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => {
                let first = self.read_hex_u16()?;
                if (0xD800..=0xDBFF).contains(&first) {
                    self.expect_byte(b'\\')?;
                    self.expect_byte(b'u')?;
                    let second = self.read_hex_u16()?;
                    if !(0xDC00..=0xDFFF).contains(&second) {
                        return Err(());
                    }
                    let cp = 0x1_0000
                        + ((u32::from(first) - 0xD800) << 10)
                        + (u32::from(second) - 0xDC00);
                    char::from_u32(cp).ok_or(())
                } else if (0xDC00..=0xDFFF).contains(&first) {
                    Err(())
                } else {
                    char::from_u32(u32::from(first)).ok_or(())
                }
            }
            _ => Err(()),
        }
    }

    fn read_utf8_char(&mut self, first: u8) -> Result<char, ()> {
        let len = match first {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return Err(()),
        };
        let mut bytes = [first, 0, 0, 0];
        for slot in &mut bytes[1..len] {
            *slot = self.next_byte()?.ok_or(())?;
        }
        std::str::from_utf8(&bytes[..len])
            .ok()
            .and_then(|s| s.chars().next())
            .ok_or(())
    }

    fn read_string_into(
        &mut self,
        mut out: Option<&mut String>,
        max_chars: usize,
    ) -> Result<(), ()> {
        self.skip_ws()?;
        self.expect_byte(b'"')?;
        let mut kept = 0usize;
        loop {
            let b = self.next_byte()?.ok_or(())?;
            match b {
                b'"' => return Ok(()),
                0x00..=0x1F => return Err(()),
                b'\\' => {
                    let ch = self.read_escape()?;
                    if kept < max_chars
                        && let Some(buf) = out.as_deref_mut()
                    {
                        buf.push(ch);
                        kept += 1;
                    }
                }
                0x20..=0x7F => {
                    if kept < max_chars
                        && let Some(buf) = out.as_deref_mut()
                    {
                        buf.push(char::from(b));
                        kept += 1;
                    }
                }
                _ => {
                    let ch = self.read_utf8_char(b)?;
                    if kept < max_chars
                        && let Some(buf) = out.as_deref_mut()
                    {
                        buf.push(ch);
                        kept += 1;
                    }
                }
            }
        }
    }

    fn read_string(&mut self, max_chars: usize) -> Result<String, ()> {
        let mut out = String::new();
        self.read_string_into(Some(&mut out), max_chars)?;
        Ok(out)
    }

    fn read_nullable_string(&mut self, max_chars: usize) -> Result<Option<String>, ()> {
        self.skip_ws()?;
        if self.peek_byte()? == Some(b'n') {
            self.expect_literal(b"null")?;
            return Ok(None);
        }
        self.read_string(max_chars).map(Some)
    }

    fn read_nullable_bool(&mut self) -> Result<Option<bool>, ()> {
        self.skip_ws()?;
        match self.peek_byte()? {
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(Some(true))
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(Some(false))
            }
            Some(b'n') => {
                self.expect_literal(b"null")?;
                Ok(None)
            }
            _ => Err(()),
        }
    }

    fn read_nullable_u64(&mut self) -> Result<Option<u64>, ()> {
        self.skip_ws()?;
        if self.peek_byte()? == Some(b'n') {
            self.expect_literal(b"null")?;
            return Ok(None);
        }
        let first = self.next_byte()?.ok_or(())?;
        if !first.is_ascii_digit() {
            return Err(());
        }
        let mut value = u64::from(first - b'0');
        if first == b'0' {
            if matches!(self.peek_byte()?, Some(b'0'..=b'9')) {
                return Err(());
            }
            return Ok(Some(0));
        }
        while let Some(b @ b'0'..=b'9') = self.peek_byte()? {
            self.peeked = None;
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(u64::from(b - b'0')))
                .ok_or(())?;
        }
        Ok(Some(value))
    }

    fn skip_number(&mut self) -> Result<(), ()> {
        if self.peek_byte()? == Some(b'-') {
            self.peeked = None;
        }
        match self.next_byte()? {
            Some(b'0') => {}
            Some(b'1'..=b'9') => {
                while matches!(self.peek_byte()?, Some(b'0'..=b'9')) {
                    self.peeked = None;
                }
            }
            _ => return Err(()),
        }
        if self.peek_byte()? == Some(b'.') {
            self.peeked = None;
            if !matches!(self.next_byte()?, Some(b'0'..=b'9')) {
                return Err(());
            }
            while matches!(self.peek_byte()?, Some(b'0'..=b'9')) {
                self.peeked = None;
            }
        }
        if matches!(self.peek_byte()?, Some(b'e' | b'E')) {
            self.peeked = None;
            if matches!(self.peek_byte()?, Some(b'+' | b'-')) {
                self.peeked = None;
            }
            if !matches!(self.next_byte()?, Some(b'0'..=b'9')) {
                return Err(());
            }
            while matches!(self.peek_byte()?, Some(b'0'..=b'9')) {
                self.peeked = None;
            }
        }
        Ok(())
    }

    fn skip_value(&mut self, depth: usize) -> Result<(), ()> {
        if depth > MAX_JSON_DEPTH {
            return Err(());
        }
        self.skip_ws()?;
        match self.peek_byte()? {
            Some(b'"') => self.read_string_into(None, 0),
            Some(b't') => self.expect_literal(b"true"),
            Some(b'f') => self.expect_literal(b"false"),
            Some(b'n') => self.expect_literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.skip_number(),
            Some(b'[') => {
                self.peeked = None;
                self.skip_ws()?;
                if self.peek_byte()? == Some(b']') {
                    self.peeked = None;
                    return Ok(());
                }
                loop {
                    self.skip_value(depth + 1)?;
                    self.skip_ws()?;
                    match self.next_byte()? {
                        Some(b',') => {}
                        Some(b']') => return Ok(()),
                        _ => return Err(()),
                    }
                }
            }
            Some(b'{') => {
                self.peeked = None;
                self.skip_ws()?;
                if self.peek_byte()? == Some(b'}') {
                    self.peeked = None;
                    return Ok(());
                }
                loop {
                    self.read_string_into(None, 0)?;
                    self.skip_ws()?;
                    self.expect_byte(b':')?;
                    self.skip_value(depth + 1)?;
                    self.skip_ws()?;
                    match self.next_byte()? {
                        Some(b',') => {}
                        Some(b'}') => return Ok(()),
                        _ => return Err(()),
                    }
                }
            }
            _ => Err(()),
        }
    }

    fn read_object(
        &mut self,
        mut on_field: impl FnMut(&mut Self, &str) -> Result<(), ()>,
    ) -> Result<(), ()> {
        self.skip_ws()?;
        self.expect_byte(b'{')?;
        self.skip_ws()?;
        if self.peek_byte()? == Some(b'}') {
            self.peeked = None;
            return Ok(());
        }
        loop {
            let key = self.read_string(64)?;
            self.skip_ws()?;
            self.expect_byte(b':')?;
            on_field(self, &key)?;
            self.skip_ws()?;
            match self.next_byte()? {
                Some(b',') => {}
                Some(b'}') => return Ok(()),
                _ => return Err(()),
            }
        }
    }

    fn read_assistant_message_event(&mut self) -> Result<Option<AssistantMessageEvent>, ()> {
        self.skip_ws()?;
        if self.peek_byte()? == Some(b'n') {
            self.expect_literal(b"null")?;
            return Ok(None);
        }
        let mut kind: Option<String> = None;
        let mut delta: Option<String> = None;
        self.read_object(|this, key| match key {
            "type" => {
                kind = this.read_nullable_string(64)?;
                if kind.as_deref() != Some("text_delta") {
                    delta = None;
                }
                Ok(())
            }
            "delta" => {
                if matches!(kind.as_deref(), Some(k) if k != "text_delta") {
                    this.skip_value(1)
                } else {
                    delta = this.read_nullable_string(MAX_TEXT_DELTA_CHARS)?;
                    Ok(())
                }
            }
            _ => this.skip_value(1),
        })?;
        if kind.as_deref() != Some("text_delta") {
            delta = None;
        }
        Ok(Some(AssistantMessageEvent { kind, delta }))
    }

    fn read_message_summary(&mut self) -> Result<MessageSummary, ()> {
        let mut msg = MessageSummary::default();
        self.read_object(|this, key| match key {
            "role" => {
                msg.role = this.read_nullable_string(64)?;
                Ok(())
            }
            "stopReason" => {
                msg.stop_reason = this.read_nullable_string(64)?;
                Ok(())
            }
            "errorMessage" => {
                msg.error_message = this.read_nullable_string(400)?;
                Ok(())
            }
            _ => this.skip_value(1),
        })?;
        Ok(msg)
    }

    fn read_last_assistant_message(&mut self) -> Result<Option<LastAssistantMessage>, ()> {
        self.skip_ws()?;
        if self.peek_byte()? == Some(b'n') {
            self.expect_literal(b"null")?;
            return Ok(None);
        }
        self.expect_byte(b'[')?;
        self.skip_ws()?;
        let mut last = None;
        if self.peek_byte()? == Some(b']') {
            self.peeked = None;
            return Ok(Some(LastAssistantMessage(last)));
        }
        loop {
            let msg = self.read_message_summary()?;
            if msg.role.as_deref() == Some("assistant") {
                last = Some(msg);
            }
            self.skip_ws()?;
            match self.next_byte()? {
                Some(b',') => {}
                Some(b']') => return Ok(Some(LastAssistantMessage(last))),
                _ => return Err(()),
            }
        }
    }

    fn read_pi_event(&mut self) -> Result<PiEvent, ()> {
        let mut event = PiEvent::default();
        self.read_object(|this, key| match key {
            "type" => {
                event.kind = this.read_nullable_string(64)?;
                Ok(())
            }
            "assistantMessageEvent" => {
                event.assistant_message_event = this.read_assistant_message_event()?;
                Ok(())
            }
            "toolName" => {
                event.tool_name = this.read_nullable_string(256)?;
                Ok(())
            }
            "isError" => {
                event.is_error = this.read_nullable_bool()?;
                Ok(())
            }
            "aborted" => {
                event.aborted = this.read_nullable_bool()?;
                Ok(())
            }
            "willRetry" => {
                event.will_retry = this.read_nullable_bool()?;
                Ok(())
            }
            "command" => {
                event.command = this.read_nullable_string(64)?;
                Ok(())
            }
            "success" => {
                event.success = this.read_nullable_bool()?;
                Ok(())
            }
            "error" => {
                event.error = this.read_nullable_string(400)?;
                Ok(())
            }
            "attempt" => {
                event.attempt = this.read_nullable_u64()?;
                Ok(())
            }
            "maxAttempts" => {
                event.max_attempts = this.read_nullable_u64()?;
                Ok(())
            }
            "errorMessage" => {
                event.error_message = this.read_nullable_string(200)?;
                Ok(())
            }
            "messages" => {
                event.messages = this.read_last_assistant_message()?;
                Ok(())
            }
            _ => this.skip_value(1),
        })?;
        self.skip_ws()?;
        if self.peek_byte()?.is_some() {
            return Err(());
        }
        Ok(event)
    }
}

/// One event of Pi's JSON stream as the line the terminal shows, `None` for what it does not
/// show. Records are split on `\n` only (Pi's framing rule), so a U+2028 inside the JSON is
/// no line break.
fn shown(event: &PiEvent) -> Option<String> {
    match event.kind.as_deref()? {
        "turn_start" => Some("\n▸ Calling the model …\n".to_owned()),
        "message_update" => {
            let delta = event.assistant_message_event.as_ref()?;
            (delta.kind.as_deref() == Some("text_delta"))
                .then(|| delta.delta.as_deref().unwrap_or(""))
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        }
        "tool_execution_start" => {
            let name = event.tool_name.as_deref().unwrap_or("?");
            Some(format!("\n▸ {name}\n"))
        }
        "tool_execution_end" => {
            let name = event.tool_name.as_deref().unwrap_or("?");
            let status = if event.is_error == Some(true) {
                "failed"
            } else {
                "completed"
            };
            Some(format!("  {name} {status}\n"))
        }
        "auto_retry_start" => {
            let attempt = event.attempt.unwrap_or(0);
            let max = event.max_attempts.unwrap_or(0);
            let error = event.error_message.as_deref().unwrap_or("");
            Some(format!(
                "\n▸ Model error, retry {attempt} of {max}: {error}\n"
            ))
        }
        "compaction_start" => Some("\n▸ Compacting context …\n".to_owned()),
        _ => None,
    }
}

/// Confirmed turn state from Pi's JSON stream.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// No confirmed `agent_end` with an assistant `"stop"` yet, a new turn started after an
    /// earlier `agent_end`, or a malformed/truncated JSON line broke the stream.
    Incomplete,
    /// `agent_end` confirmed a completed assistant turn (`stopReason == "stop"`).
    Finished,
    /// `agent_end` (or a refused RPC prompt) reported a failed turn.
    Failed(String),
}

/// Interprets an `agent_end` event from its last assistant message.
///
/// Missing/empty `messages`, no assistant message, or a missing/unknown `stopReason` stays
/// `Outcome::Incomplete` so an unconfirmed `agent_end` never counts as success. The end of an
/// attempt Pi retries by itself (`willRetry`) is no outcome yet either.
fn agent_end_outcome(event: &PiEvent) -> Outcome {
    if event.will_retry == Some(true) {
        return Outcome::Incomplete;
    }
    let Some(last) = event.messages.as_ref().and_then(|m| m.0.as_ref()) else {
        return Outcome::Incomplete;
    };
    let fallback = match last.stop_reason.as_deref() {
        Some("stop") => return Outcome::Finished,
        Some("length") => "Response was truncated: the model reached its output token limit.",
        Some("error") => "Request failed",
        Some("aborted") => "Request aborted",
        Some(_) | None => return Outcome::Incomplete,
    };
    Outcome::Failed(
        last.error_message
            .clone()
            .unwrap_or_else(|| fallback.to_owned()),
    )
}

/// Reads a single `\n`-terminated record from a `BufRead` without buffering the whole line.
struct LineSlice<'a, R> {
    reader: &'a mut R,
    hit_newline: bool,
    eof: bool,
    io_error: Option<std::io::Error>,
}

impl<'a, R: BufRead> LineSlice<'a, R> {
    fn new(reader: &'a mut R) -> Self {
        Self {
            reader,
            hit_newline: false,
            eof: false,
            io_error: None,
        }
    }

    /// Discards any remaining bytes of the current line up to and including `\n` in O(1) memory.
    fn drain(mut self) -> std::io::Result<()> {
        if let Some(error) = self.io_error.take() {
            return Err(error);
        }
        while !self.hit_newline && !self.eof {
            let available = self.reader.fill_buf()?;
            if available.is_empty() {
                self.eof = true;
                break;
            }
            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                self.reader.consume(pos + 1);
                self.hit_newline = true;
            } else {
                let len = available.len();
                self.reader.consume(len);
            }
        }
        Ok(())
    }
}

impl<R: BufRead> Read for LineSlice<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.hit_newline || self.eof || out.is_empty() {
            return Ok(0);
        }
        let available = match self.reader.fill_buf() {
            Ok(buf) => buf,
            Err(error) => {
                self.io_error = Some(std::io::Error::new(error.kind(), error.to_string()));
                return Err(error);
            }
        };
        if available.is_empty() {
            self.eof = true;
            return Ok(0);
        }
        let limit = available.len().min(out.len());
        match available[..limit].iter().position(|&b| b == b'\n') {
            Some(pos) => {
                out[..pos].copy_from_slice(&available[..pos]);
                self.reader.consume(pos + 1);
                self.hit_newline = true;
                Ok(pos)
            }
            None => {
                out[..limit].copy_from_slice(&available[..limit]);
                self.reader.consume(limit);
                Ok(limit)
            }
        }
    }
}

enum LineParse {
    Eof,
    Blank,
    Event(Box<PiEvent>),
    Malformed,
}

/// Reads and parses the next `\n`-delimited JSON record from `reader` in bounded memory.
fn read_next_event<R: BufRead>(reader: &mut R) -> std::io::Result<LineParse> {
    // Skip blank lines and detect EOF without entering the JSON parser.
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(LineParse::Eof);
        }
        let mut ws = 0;
        while ws < available.len() && matches!(available[ws], b' ' | b'\t' | b'\r') {
            ws += 1;
        }
        if ws < available.len() && available[ws] == b'\n' {
            reader.consume(ws + 1);
            return Ok(LineParse::Blank);
        }
        if ws == available.len() {
            reader.consume(ws);
            continue;
        }
        reader.consume(ws);
        break;
    }

    let mut slice = LineSlice::new(reader);
    let parsed = JsonReader::new(&mut slice).read_pi_event();
    slice.drain()?;
    Ok(match parsed {
        Ok(event) => LineParse::Event(Box::new(event)),
        Err(()) => LineParse::Malformed,
    })
}

/// Consumes Pi's JSON event stream, invoking `on_text` for progress output and `on_event` for
/// lifecycle coordination (such as `agent_settled`), and returning the final turn outcome.
fn consume_stream_with<R: BufRead>(
    reader: &mut R,
    mut on_text: impl FnMut(&str),
    mut on_event: impl FnMut(&PiEvent),
) -> std::io::Result<Outcome> {
    let mut outcome = Outcome::Incomplete;
    loop {
        match read_next_event(reader)? {
            LineParse::Eof => break,
            LineParse::Blank => {}
            LineParse::Malformed => {
                // Diagnostics arrive on stderr. An incomplete JSON record can contain
                // tool output, so never copy its raw bytes into the preview, and never
                // treat a stream with a truncated record as a confirmed turn.
                outcome = Outcome::Incomplete;
            }
            LineParse::Event(event) => {
                match event.kind.as_deref() {
                    Some("agent_end") => {
                        outcome = agent_end_outcome(&event);
                    }
                    Some("agent_start" | "turn_start") => {
                        outcome = Outcome::Incomplete;
                    }
                    Some("response")
                        if event.command.as_deref() == Some("prompt")
                            && event.success == Some(false) =>
                    {
                        let message = event
                            .error
                            .clone()
                            .unwrap_or_else(|| "the agent refused the prompt".to_owned());
                        outcome = Outcome::Failed(message);
                    }
                    _ => {}
                }
                if let Some(text) = shown(&event) {
                    on_text(&text);
                }
                on_event(&event);
            }
        }
    }
    Ok(outcome)
}

#[cfg(test)]
fn consume_stream<R: BufRead>(
    reader: &mut R,
    on_text: impl FnMut(&str),
) -> std::io::Result<Outcome> {
    consume_stream_with(reader, on_text, |_| {})
}

/// Parsed user action from the worker terminal's byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UserInput {
    Interrupt,
    Message(String),
}

/// How long a lone `0x1b` byte waits for a following CSI (`[`) or SS3 (`O`) byte before counting
/// as a bare Escape interrupt.
const ESCAPE_TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscState {
    Normal,
    Pending,
    Csi,
    Ss3,
}

/// Incremental parser for terminal input bytes: distinguishes bare Escape (`0x1b`) from CSI/SS3
/// escape sequences (arrow keys, bracketed paste markers), even when split across reads, and
/// collects entered lines.
struct InputParser {
    line: Vec<u8>,
    esc: EscState,
    last_was_cr: bool,
    echo: bool,
}

impl InputParser {
    const fn new(echo: bool) -> Self {
        Self {
            line: Vec::new(),
            esc: EscState::Normal,
            last_was_cr: false,
            echo,
        }
    }

    const fn has_pending_escape(&self) -> bool {
        matches!(self.esc, EscState::Pending)
    }

    fn has_draft(&self) -> bool {
        !String::from_utf8_lossy(&self.line).trim().is_empty()
    }

    fn flush_pending_escape(&mut self, mut on_input: impl FnMut(UserInput)) {
        if self.esc == EscState::Pending {
            self.esc = EscState::Normal;
            self.line.clear();
            on_input(UserInput::Interrupt);
        }
    }

    fn feed(&mut self, bytes: &[u8], mut on_input: impl FnMut(UserInput)) {
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            match self.esc {
                EscState::Pending => {
                    if b == b'[' {
                        self.esc = EscState::Csi;
                        i += 1;
                        continue;
                    }
                    if b == b'O' {
                        self.esc = EscState::Ss3;
                        i += 1;
                        continue;
                    }
                    // Not CSI/SS3: the preceding 0x1b was a bare Escape; re-process `b`.
                    self.esc = EscState::Normal;
                    self.line.clear();
                    on_input(UserInput::Interrupt);
                    continue;
                }
                EscState::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        self.esc = EscState::Normal;
                    }
                    i += 1;
                    continue;
                }
                EscState::Ss3 => {
                    self.esc = EscState::Normal;
                    i += 1;
                    continue;
                }
                EscState::Normal => {}
            }
            if b == b'\n' && self.last_was_cr {
                self.last_was_cr = false;
                i += 1;
                continue;
            }
            self.last_was_cr = false;
            match b {
                0x1b => {
                    self.esc = EscState::Pending;
                }
                b'\r' | b'\n' => {
                    self.last_was_cr = b == b'\r';
                    if self.echo {
                        show("\n");
                    }
                    let text = String::from_utf8_lossy(&self.line).trim().to_owned();
                    self.line.clear();
                    if text == "/interrupt" {
                        on_input(UserInput::Interrupt);
                    } else if !text.is_empty() {
                        on_input(UserInput::Message(text));
                    }
                }
                0x7f | 0x08 => {
                    if pop_utf8_char(&mut self.line) && self.echo {
                        show("\x08 \x08");
                    }
                }
                b'\t' | 0x20.. => {
                    self.line.push(b);
                    if self.echo
                        && let Ok(s) = std::str::from_utf8(&[b])
                    {
                        show(s);
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn pop_utf8_char(buf: &mut Vec<u8>) -> bool {
    let Some(mut last) = buf.pop() else {
        return false;
    };
    while (last & 0xC0) == 0x80 {
        let Some(prev) = buf.pop() else {
            break;
        };
        last = prev;
    }
    true
}

/// Restores Unix terminal settings on drop after disabling canonical input buffering so Escape
/// reaches `pi-run` immediately without waiting for Enter.
#[cfg(unix)]
struct TermiosGuard {
    original: nix::sys::termios::Termios,
}

#[cfg(unix)]
impl TermiosGuard {
    fn enter_cbreak() -> Option<Self> {
        use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
        let stdin = std::io::stdin();
        let original = tcgetattr(&stdin).ok()?;
        let mut raw = original.clone();
        raw.local_flags
            .remove(LocalFlags::ICANON | LocalFlags::ECHO);
        tcsetattr(&stdin, SetArg::TCSANOW, &raw).ok()?;
        Some(Self { original })
    }
}

#[cfg(unix)]
impl Drop for TermiosGuard {
    fn drop(&mut self) {
        use nix::sys::termios::{SetArg, tcsetattr};
        let stdin = std::io::stdin();
        let _ = tcsetattr(&stdin, SetArg::TCSANOW, &self.original);
    }
}

/// Spawns a dedicated writer thread for Pi's stdin so `RpcState` never holds its mutex across a
/// potentially blocking pipe write. Dropping the returned sender closes the pipe cleanly.
fn spawn_stdin_writer(mut stdin: impl std::io::Write + Send + 'static) -> mpsc::Sender<String> {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        while let Ok(line) = rx.recv() {
            if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                break;
            }
        }
    });
    tx
}

/// Shared state between the stdout event loop and the terminal input forwarding thread.
struct RpcState {
    tx: Option<mpsc::Sender<String>>,
    next_id: u64,
    interrupted: bool,
    waiting_for_input: bool,
    has_draft: bool,
    stdin_closed: bool,
    /// The last turn failed at the usage limit: the session stays open for "continue".
    limit_hold: bool,
}

impl RpcState {
    fn new(tx: mpsc::Sender<String>) -> Self {
        Self {
            tx: Some(tx),
            next_id: 1,
            interrupted: false,
            waiting_for_input: false,
            has_draft: false,
            stdin_closed: false,
            limit_hold: false,
        }
    }

    fn write_json(&mut self, payload: &serde_json::Value) -> bool {
        let Some(tx) = self.tx.as_ref() else {
            return false;
        };
        let mut line = payload.to_string();
        line.push('\n');
        if tx.send(line).is_err() {
            self.tx = None;
            return false;
        }
        true
    }

    fn send_prompt(&mut self, message: &str, follow_up: bool) -> bool {
        let id = format!("prompt-{}", self.next_id);
        self.next_id += 1;
        let payload = if follow_up {
            serde_json::json!({
                "id": id,
                "type": "prompt",
                "message": message,
                "streamingBehavior": "followUp",
            })
        } else {
            serde_json::json!({
                "id": id,
                "type": "prompt",
                "message": message,
            })
        };
        self.write_json(&payload)
    }

    fn send_abort(&mut self) -> bool {
        let id = format!("abort-{}", self.next_id);
        self.next_id += 1;
        self.interrupted = true;
        self.write_json(&serde_json::json!({"id": id, "type": "abort"}))
    }

    fn close_stdin(&mut self) {
        self.tx = None;
    }

    /// Handles `agent_settled`, keeping the session open on abort or while the user has a
    /// non-empty draft in the input buffer (matching `pi_worker.mjs`).
    fn on_agent_settled(&mut self, aborted: bool) -> Option<&'static str> {
        let was_aborted = aborted || self.interrupted;
        self.interrupted = false;
        if !self.stdin_closed && self.limit_hold && !was_aborted {
            self.waiting_for_input = true;
            return Some(
                "\nThe usage limit is reached. This worker waits; it goes on with “continue” once the limit resets.\n",
            );
        }
        if !self.stdin_closed && (was_aborted || self.has_draft) {
            self.waiting_for_input = true;
            return was_aborted.then_some("\nInterrupted. Enter a message to continue.\n");
        }
        self.close_stdin();
        None
    }

    fn on_stdin_closed(&mut self) {
        self.stdin_closed = true;
        self.has_draft = false;
        if self.waiting_for_input {
            self.close_stdin();
        }
    }
}

fn apply_user_actions(state: &Arc<Mutex<RpcState>>, actions: &[UserInput], has_draft: bool) {
    let mut queued_notices = 0usize;
    if let Ok(mut s) = state.lock() {
        for action in actions {
            match action {
                UserInput::Interrupt => {
                    let _ = s.send_abort();
                }
                UserInput::Message(line) => {
                    let was_waiting = s.waiting_for_input;
                    s.waiting_for_input = false;
                    s.interrupted = false;
                    s.limit_hold = false;
                    let sent = s.send_prompt(line, !was_waiting);
                    if sent && !was_waiting {
                        queued_notices += 1;
                    } else if sent {
                        // The worker goes on: no longer at its limit or interrupted.
                        program_status("working");
                    }
                }
            }
        }
        s.has_draft = has_draft;
    }
    for _ in 0..queued_notices {
        show("\n[Message queued for the next turn]\n");
    }
}

/// Kills the child on drop if it has not been waited on yet.
struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
        match self.child.take() {
            Some(mut child) => child.wait(),
            None => Err(std::io::Error::other("child already waited")),
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn non_zero_exit(code: Option<i32>) -> ExitCode {
    ExitCode::from(
        code.and_then(|c| u8::try_from(c).ok())
            .filter(|c| *c != 0)
            .unwrap_or(1),
    )
}

/// Writes `text` to the worker's screen at once (a closed terminal is ignored).
fn show(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Reports the worker's live state (`working`, `done`, `error`, `clear`) to the terminal via
/// OSC 7501 (#2457). The dispatcher reads it off the PTY screen and fills the tile state so
/// that a Pi worker without hooks still shows "working" while it runs.
fn program_status(state: &str) {
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "\x1b]7501;state={state}\x1b\\");
    let _ = out.flush();
}

/// The status sequence of a failed turn (`message`, Pi's error): the usage limit with its reset
/// when the error says the account is at its limit or quota, else `error` with the text.
fn failed_status(message: &str, now: i64) -> (bool, String) {
    use gitoodo_core::agent::{limit_notice, live};
    match limit_notice::pi_quota(message, now, &jiff::tz::TimeZone::system()) {
        Some(until) => (true, live::limit_sequence(Some(message), until)),
        None => (false, live::status_sequence("error", None, Some(message))),
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Writes a failure line to standard error.
fn fail(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Detached threads forward terminal input (Escape to abort, entered lines as follow-ups) to
/// Pi's RPC stdin without keeping the Tokio runtime alive at worker exit. Splitting the raw
/// reader from the parser lets a lone 0x1b wait briefly for a split CSI/SS3 sequence.
fn spawn_input_forwarder(input_state: Arc<Mutex<RpcState>>, echo: bool) {
    let (raw_tx, raw_rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = [0u8; 256];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if raw_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    std::thread::spawn(move || {
        let mut parser = InputParser::new(echo);
        loop {
            let chunk = if parser.has_pending_escape() {
                match raw_rx.recv_timeout(ESCAPE_TIMEOUT) {
                    Ok(chunk) => Some(chunk),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let mut actions = Vec::new();
                        parser.flush_pending_escape(|a| actions.push(a));
                        apply_user_actions(&input_state, &actions, parser.has_draft());
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => None,
                }
            } else {
                raw_rx.recv().ok()
            };
            let Some(chunk) = chunk else {
                let mut actions = Vec::new();
                parser.flush_pending_escape(|a| actions.push(a));
                apply_user_actions(&input_state, &actions, false);
                if let Ok(mut s) = input_state.lock() {
                    s.on_stdin_closed();
                }
                break;
            };
            let mut actions = Vec::new();
            parser.feed(&chunk, |a| actions.push(a));
            apply_user_actions(&input_state, &actions, parser.has_draft());
        }
    });
}

/// Runs the worker; see the module docs.
pub async fn run(run: PiRun) -> ExitCode {
    tokio::task::spawn_blocking(move || run_blocking(&run))
        .await
        .unwrap_or(ExitCode::FAILURE)
}

fn run_blocking(run: &PiRun) -> ExitCode {
    let (flags, initial_prompt) = rpc_args(&run.args);
    let shim = gitoodo_core::agent::win_shim::direct(std::path::Path::new(&run.program));
    let mut command = Command::new(&shim.program);
    command
        .args(&shim.args)
        .args(&flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    shim.set_path(&mut command);
    #[cfg(windows)]
    let (mut child, _job) = {
        let job = match gitoodo_pipe_security::ChildJob::kill_on_close() {
            Ok(job) => job,
            Err(error) => {
                fail(&format!(
                    "gitoodo pi-run: job object could not be created: {error}"
                ));
                return ExitCode::FAILURE;
            }
        };
        let child = match job.spawn(&mut command) {
            Ok(child) => child,
            Err(error) => {
                fail(&format!(
                    "gitoodo pi-run: {} could not be started: {error}",
                    run.program
                ));
                return ExitCode::FAILURE;
            }
        };
        (child, job)
    };
    #[cfg(not(windows))]
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            fail(&format!(
                "gitoodo pi-run: {} could not be started: {error}",
                run.program
            ));
            return ExitCode::FAILURE;
        }
    };
    let (Some(child_stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        fail("gitoodo pi-run: missing stdio pipes");
        return ExitCode::FAILURE;
    };
    let guard = ChildGuard::new(child);
    let stdin_tx = spawn_stdin_writer(child_stdin);
    let state = Arc::new(Mutex::new(RpcState::new(stdin_tx)));

    if let Some(prompt) = initial_prompt
        && let Ok(mut s) = state.lock()
        && !s.send_prompt(&prompt, false)
    {
        fail("gitoodo pi-run: could not send initial prompt");
        return ExitCode::FAILURE;
    }

    #[cfg(unix)]
    let _termios = TermiosGuard::enter_cbreak();
    #[cfg(unix)]
    let echo = _termios.is_some();
    #[cfg(not(unix))]
    let echo = false;

    spawn_input_forwarder(Arc::clone(&state), echo);

    // The first line at once: while Pi waits for a busy model slot no event comes, and the
    // worker's card must not stay black. Emit OSC 7501 before the line so the terminal state is
    // "working" immediately without inserting an extra blank/escape line between output lines.
    program_status("working");
    show("▸ Pi started, waiting for the model …\n");
    let mut reader = BufReader::new(stdout);
    let outcome = match consume_stream_with(&mut reader, show, |event| {
        let notice = {
            let Ok(mut s) = state.lock() else {
                return;
            };
            match event.kind.as_deref() {
                Some("agent_end") => {
                    if let Outcome::Failed(message) = agent_end_outcome(event) {
                        let (limited, sequence) = failed_status(&message, now_secs());
                        if limited {
                            s.limit_hold = true;
                            show(&sequence);
                        }
                    }
                    None
                }
                Some("agent_settled") => s.on_agent_settled(event.aborted == Some(true)),
                Some("response")
                    if event.command.as_deref() == Some("prompt")
                        && event.success == Some(false) =>
                {
                    s.close_stdin();
                    None
                }
                _ => None,
            }
        };
        if let Some(text) = notice {
            show(text);
        }
    }) {
        Ok(outcome) => outcome,
        Err(error) => {
            program_status("error");
            fail(&format!("gitoodo pi-run: {error}"));
            return ExitCode::FAILURE;
        }
    };
    if let Ok(mut s) = state.lock() {
        s.close_stdin();
    }
    let code = guard.wait().ok().and_then(|s| s.code());
    match (&outcome, code) {
        (Outcome::Finished, Some(0)) => {
            program_status("done");
            ExitCode::SUCCESS
        }
        (Outcome::Failed(message), _) => {
            // The failure's text goes with the status, so the dispatcher keeps it.
            show(&failed_status(message, now_secs()).1);
            fail(&format!("\nError: {message}"));
            non_zero_exit(code)
        }
        (Outcome::Incomplete, Some(0)) => {
            program_status("error");
            fail("\nError: Pi exited without a completed turn");
            ExitCode::FAILURE
        }
        (_, _) => {
            program_status("error");
            non_zero_exit(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse_one(json: &str) -> PiEvent {
        let mut cursor = Cursor::new(format!("{json}\n"));
        match read_next_event(&mut cursor).unwrap() {
            LineParse::Event(event) => *event,
            _ => panic!("expected event for {json}"),
        }
    }

    #[test]
    fn the_command_line_names_the_program_after_the_separator() {
        let run = parse(&["--", "/opt/pi", "-p", "--", "task"]).unwrap();
        assert_eq!(
            run,
            PiRun {
                program: "/opt/pi".into(),
                args: vec!["-p".into(), "--".into(), "task".into()],
            }
        );
        assert!(parse(&["-p", "--", "task"]).is_err());
        assert!(parse(&["--"]).is_err());
        assert!(parse(&["--", "  "]).is_err());
    }

    #[test]
    fn rpc_mode_splits_options_and_initial_prompt() {
        let args: Vec<String> = ["--approve", "--no-session", "--", "task"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let (flags, prompt) = rpc_args(&args);
        assert_eq!(flags, ["--approve", "--no-session", "--mode", "rpc"]);
        assert_eq!(prompt.as_deref(), Some("task"));
        let bare: Vec<String> = ["--approve"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            rpc_args(&bare),
            (
                vec!["--approve".into(), "--mode".into(), "rpc".into()],
                None
            )
        );
    }

    #[test]
    fn the_screen_shows_progress_without_tool_payloads() {
        let call = parse_one(
            r#"{"type":"tool_execution_start","toolCallId":"1","toolName":"bash","args":{"command":"secret payload"}}"#,
        );
        assert_eq!(shown(&call).as_deref(), Some("\n▸ bash\n"));
        assert!(!shown(&call).unwrap().contains("secret payload"));
        let ok = parse_one(
            r#"{"type":"tool_execution_end","toolCallId":"1","toolName":"bash","isError":false,"result":{"content":"payload"}}"#,
        );
        assert_eq!(shown(&ok).as_deref(), Some("  bash completed\n"));
        assert!(!shown(&ok).unwrap().contains("payload"));
        let failed = parse_one(
            r#"{"type":"tool_execution_end","toolCallId":"1","toolName":"edit","isError":true}"#,
        );
        assert_eq!(shown(&failed).as_deref(), Some("  edit failed\n"));
        let turn = parse_one(r#"{"type":"turn_start"}"#);
        assert_eq!(shown(&turn).as_deref(), Some("\n▸ Calling the model …\n"));
    }

    #[test]
    fn answer_text_streams_but_tool_call_deltas_stay_out() {
        let text = parse_one(
            "{\"type\":\"message_update\",\"assistantMessageEvent\":{\"type\":\"text_delta\",\"delta\":\"Hello\u{2028}there\"}}",
        );
        assert_eq!(shown(&text).as_deref(), Some("Hello\u{2028}there"));
        let tool = parse_one(
            r#"{"type":"message_update","assistantMessageEvent":{"type":"toolcall_delta","delta":"{}"}}"#,
        );
        assert_eq!(shown(&tool), None);
        assert_eq!(
            tool.assistant_message_event
                .as_ref()
                .and_then(|e| e.delta.as_deref()),
            None,
            "toolcall_delta payload must be skipped during deserialization"
        );
        let retry = parse_one(
            r#"{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"errorMessage":"rate limited"}"#,
        );
        assert_eq!(
            shown(&retry).as_deref(),
            Some("\n▸ Model error, retry 1 of 3: rate limited\n")
        );
    }

    #[test]
    fn a_failed_turn_is_read_from_the_final_messages() {
        let end = parse_one(
            r#"{"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"boom"}]}"#,
        );
        assert_eq!(agent_end_outcome(&end), Outcome::Failed("boom".into()));
        let fine = parse_one(
            r#"{"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop"}]}"#,
        );
        assert_eq!(agent_end_outcome(&fine), Outcome::Finished);
        assert_eq!(
            agent_end_outcome(&parse_one(r#"{"type":"turn_end"}"#)),
            Outcome::Incomplete
        );
        // An attempt Pi retries by itself is no failed turn yet; its last attempt is.
        let retried = parse_one(
            r#"{"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"overloaded"}],"willRetry":true}"#,
        );
        assert_eq!(agent_end_outcome(&retried), Outcome::Incomplete);
        let last = parse_one(
            r#"{"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"overloaded"}],"willRetry":false}"#,
        );
        assert_eq!(
            agent_end_outcome(&last),
            Outcome::Failed("overloaded".into())
        );
    }

    #[test]
    fn large_tool_results_toolcall_deltas_and_agent_end_stream_in_bounded_memory() {
        /// Streams giant JSON lines (16 MiB `toolcall_delta` with `type` first, 16 MiB
        /// `toolcall_delta` with `delta` first, 16 MiB `tool_execution_end`, and 16 MiB
        /// `agent_end.messages`) piece by piece without allocating any line as one String.
        struct GiantStream {
            stage: usize,
            padding_left: usize,
        }

        impl Read for GiantStream {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let chunk: &[u8] = match self.stage {
                    0 => {
                        self.stage = 1;
                        br#"{"type":"message_update","assistantMessageEvent":{"type":"toolcall_delta","delta":""#
                    }
                    1 if self.padding_left > 0 => {
                        let n = self.padding_left.min(buf.len());
                        buf[..n].fill(b'a');
                        self.padding_left -= n;
                        return Ok(n);
                    }
                    1 => {
                        self.stage = 2;
                        self.padding_left = 16 * 1024 * 1024;
                        b"\"}}\n{\"type\":\"message_update\",\"assistantMessageEvent\":{\"delta\":\""
                    }
                    2 if self.padding_left > 0 => {
                        let n = self.padding_left.min(buf.len());
                        buf[..n].fill(b'b');
                        self.padding_left -= n;
                        return Ok(n);
                    }
                    2 => {
                        self.stage = 3;
                        self.padding_left = 16 * 1024 * 1024;
                        b"\",\"type\":\"toolcall_delta\"}}\n{\"type\":\"tool_execution_end\",\"toolName\":\"bash\",\"isError\":false,\"result\":{\"output\":\""
                    }
                    3 if self.padding_left > 0 => {
                        let n = self.padding_left.min(buf.len());
                        buf[..n].fill(b'x');
                        self.padding_left -= n;
                        return Ok(n);
                    }
                    3 => {
                        self.stage = 4;
                        self.padding_left = 16 * 1024 * 1024;
                        b"\"}}\n{\"type\":\"agent_end\",\"messages\":[{\"role\":\"toolResult\",\"content\":\""
                    }
                    4 if self.padding_left > 0 => {
                        let n = self.padding_left.min(buf.len());
                        buf[..n].fill(b'y');
                        self.padding_left -= n;
                        return Ok(n);
                    }
                    4 => {
                        self.stage = 5;
                        b"\"},{\"role\":\"assistant\",\"stopReason\":\"stop\"}]}\n"
                    }
                    _ => return Ok(0),
                };
                let n = chunk.len().min(buf.len());
                buf[..n].copy_from_slice(&chunk[..n]);
                Ok(n)
            }
        }

        let mut reader = BufReader::with_capacity(
            8192,
            GiantStream {
                stage: 0,
                padding_left: 16 * 1024 * 1024,
            },
        );
        let mut shown_lines = Vec::new();
        let outcome =
            consume_stream(&mut reader, |text| shown_lines.push(text.to_owned())).unwrap();
        assert_eq!(shown_lines, ["  bash completed\n"]);
        assert_eq!(outcome, Outcome::Finished);
    }

    #[test]
    fn delta_before_type_keeps_text_delta_and_caps_oversized_strings() {
        let text = parse_one(
            r#"{"type":"message_update","assistantMessageEvent":{"delta":"hello","type":"text_delta"}}"#,
        );
        assert_eq!(shown(&text).as_deref(), Some("hello"));

        let oversized_len = MAX_TEXT_DELTA_CHARS + 4096;
        let payload = format!(
            "{{\"type\":\"message_update\",\"assistantMessageEvent\":{{\"delta\":\"{}\",\"type\":\"text_delta\"}}}}",
            "z".repeat(oversized_len)
        );
        let capped = parse_one(&payload);
        assert_eq!(
            shown(&capped).as_deref().map(str::len),
            Some(MAX_TEXT_DELTA_CHARS),
            "delta must be capped during streaming so memory stays bounded regardless of key order"
        );
    }

    #[test]
    fn missing_or_truncated_agent_end_is_incomplete() {
        for input in [
            "",
            "{\"type\":\"turn_start\"}\n",
            "{\"type\":\"agent_end\"}\n",
            "{\"type\":\"agent_end\",\"messages\":[]}\n",
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"user\"}]}\n",
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"assistant\"}]}\n",
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"assistant\",\"stopReason\":\"err",
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"assistant\",\"stopReason\":\"stop\"}]}\n{\"type\":\"turn_start\"}\n",
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"assistant\",\"stopReason\":\"stop\"}]}\n{\"type\":\"agent_end\",",
        ] {
            let mut cursor = Cursor::new(input);
            let outcome = consume_stream(&mut cursor, |_| {}).unwrap();
            assert_eq!(outcome, Outcome::Incomplete, "{input:?}");
        }
    }

    #[test]
    fn trailing_tool_result_does_not_mask_aborted_assistant_message() {
        let mut cursor = Cursor::new(
            "{\"type\":\"agent_end\",\"messages\":[{\"role\":\"assistant\",\"stopReason\":\"aborted\"},{\"role\":\"toolResult\"}]}\n",
        );
        let outcome = consume_stream(&mut cursor, |_| {}).unwrap();
        assert_eq!(outcome, Outcome::Failed("Request aborted".into()));
    }

    #[test]
    fn input_parser_handles_escape_csi_bracketed_paste_and_interrupt_command() {
        let mut parser = InputParser::new(false);
        let mut actions = Vec::new();
        parser.feed(b"\x1b", |a| actions.push(a));
        assert!(parser.has_pending_escape());
        assert!(actions.is_empty());
        parser.flush_pending_escape(|a| actions.push(a));
        assert!(!parser.has_pending_escape());
        parser.feed(b"\x1b[200~hello world\x1b[201~\r\n", |a| actions.push(a));
        parser.feed(b"/interrupt\r", |a| actions.push(a));
        parser.feed(b"abx\x7fc\n", |a| actions.push(a));
        assert_eq!(
            actions,
            [
                UserInput::Interrupt,
                UserInput::Message("hello world".into()),
                UserInput::Interrupt,
                UserInput::Message("abc".into()),
            ]
        );
    }

    #[test]
    fn split_escape_sequences_do_not_interrupt_or_corrupt_input() {
        let mut parser = InputParser::new(false);
        let mut actions = Vec::new();
        parser.feed(b"hi ", |a| actions.push(a));
        assert!(parser.has_draft());
        parser.feed(b"\x1b", |a| actions.push(a));
        parser.feed(b"[A", |a| actions.push(a));
        parser.feed(b"\x1b", |a| actions.push(a));
        parser.feed(b"[200~there\x1b", |a| actions.push(a));
        parser.feed(b"[201~\r\n", |a| actions.push(a));
        assert!(!parser.has_draft());
        assert_eq!(actions, [UserInput::Message("hi there".into())]);
    }

    #[test]
    fn send_prompt_does_not_hold_rpc_state_mutex_across_blocking_stdin_write() {
        use std::sync::Condvar;

        struct BlockingWriter {
            started: Arc<(Mutex<bool>, Condvar)>,
            release: Arc<(Mutex<bool>, Condvar)>,
            written: Arc<Mutex<Vec<u8>>>,
        }

        impl std::io::Write for BlockingWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                {
                    let (lock, cv) = &*self.started;
                    *lock.lock().unwrap() = true;
                    cv.notify_all();
                }
                {
                    let (lock, cv) = &*self.release;
                    let mut go = lock.lock().unwrap();
                    while !*go {
                        go = cv.wait(go).unwrap();
                    }
                }
                self.written.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let started = Arc::new((Mutex::new(false), Condvar::new()));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let written = Arc::new(Mutex::new(Vec::new()));
        let tx = spawn_stdin_writer(BlockingWriter {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            written: Arc::clone(&written),
        });
        let state = Arc::new(Mutex::new(RpcState::new(tx)));

        assert!(state.lock().unwrap().send_prompt("long follow-up", true));

        // Wait until the writer thread is actively blocked inside `write`.
        {
            let (lock, cv) = &*started;
            let mut is_started = lock.lock().unwrap();
            while !*is_started {
                is_started = cv.wait(is_started).unwrap();
            }
        }

        // The stdout reader must still be able to lock `RpcState` immediately without deadlocking.
        assert!(
            state.try_lock().is_ok(),
            "RpcState mutex must not be held while stdin write is blocked"
        );

        // Unblock the writer and verify the JSON prompt reaches Pi's stdin.
        {
            let (lock, cv) = &*release;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        state.lock().unwrap().close_stdin();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while written.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let sent = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        assert!(sent.contains("\"message\":\"long follow-up\""), "{sent}");
        assert!(
            sent.contains("\"streamingBehavior\":\"followUp\""),
            "{sent}"
        );
    }

    #[test]
    fn agent_settled_keeps_session_open_while_user_has_a_draft() {
        let (tx, rx) = mpsc::channel();
        let mut state = RpcState::new(tx);
        state.has_draft = true;

        assert_eq!(state.on_agent_settled(false), None);
        assert!(state.waiting_for_input);
        assert!(
            state.tx.is_some(),
            "stdin must stay open while user types a draft"
        );

        // User finishes typing and submits the draft as a fresh prompt (not followUp).
        state.has_draft = false;
        let was_waiting = state.waiting_for_input;
        state.waiting_for_input = false;
        assert!(state.send_prompt("follow-up question", !was_waiting));
        let sent = rx.recv().unwrap();
        assert!(
            sent.contains("\"message\":\"follow-up question\""),
            "{sent}"
        );
        assert!(!sent.contains("followUp"), "{sent}");

        // Next turn settles with no draft -> stdin closes cleanly.
        assert_eq!(state.on_agent_settled(false), None);
        assert!(state.tx.is_none());
    }

    /// A turn that failed at the usage limit keeps the session open for "continue" and says so
    /// with the limit's status; any other failure closes it as before.
    #[test]
    fn a_usage_limit_keeps_the_session_open_for_continue() {
        let end = parse_one(
            r#"{"type":"agent_end","messages":[{"role":"assistant","stopReason":"error","errorMessage":"You have hit your ChatGPT usage limit (plus plan). Try again in ~12 min."}],"willRetry":false}"#,
        );
        let Outcome::Failed(message) = agent_end_outcome(&end) else {
            panic!("a failed turn");
        };
        let (limited, sequence) = failed_status(&message, 1_000);
        assert!(limited);
        let body = sequence
            .strip_prefix("\x1b]7501;")
            .and_then(|s| s.strip_suffix("\x1b\\"))
            .unwrap();
        assert_eq!(
            gitoodo_core::agent::live::status_of(&[body.as_bytes()]),
            Some(gitoodo_core::agent::live::AgentStatus::Limit {
                msg: Some(message.clone()),
                until: Some(1_000 + 12 * 60)
            })
        );
        assert!(!failed_status("overloaded", 1_000).0);

        let (tx, rx) = mpsc::channel();
        let mut state = RpcState::new(tx);
        state.limit_hold = true;
        assert!(state.on_agent_settled(false).is_some());
        assert!(state.waiting_for_input);
        assert!(state.tx.is_some(), "the session waits for \"continue\"");
        let shared = Arc::new(Mutex::new(state));
        apply_user_actions(&shared, &[UserInput::Message("continue".into())], false);
        let sent = rx.recv().unwrap();
        assert!(sent.contains("\"message\":\"continue\""), "{sent}");
        assert!(!sent.contains("followUp"), "{sent}");
        let mut state = shared.lock().unwrap();
        assert!(!state.limit_hold);
        // The next turn settles normally: the session closes.
        assert_eq!(state.on_agent_settled(false), None);
        assert!(state.tx.is_none());
    }

    #[test]
    fn osc_7501_reports_working_and_done() {
        use gitoodo_core::agent::live::{LiveState, status_state};
        // The byte sequences that `program_status` writes to stdout.
        let working = b"state=working";
        let done = b"state=done";
        let error = b"state=error";
        assert_eq!(status_state(&[working]), Some(LiveState::Working));
        assert_eq!(status_state(&[done]), Some(LiveState::Done));
        assert_eq!(status_state(&[error]), Some(LiveState::Done));
        assert_eq!(
            gitoodo_core::agent::live::status_of(&[error]),
            Some(gitoodo_core::agent::live::AgentStatus::Error { msg: None })
        );
    }
}
