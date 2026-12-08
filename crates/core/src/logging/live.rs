//! Redaction of live worker output (worker dashboard, #306): the terminal stream a viewer sees
//! goes through the same [`super::redact::scrub`] as transcripts and log lines, so a token the
//! app knows (registered value) or one shaped like a credential never reaches the screen.
//!
//! Output arrives in arbitrary chunks, so a secret can be split between two of them.
//! [`StreamRedactor`] therefore holds back the unfinished tail: everything up to the last line
//! break goes out at once; within a long line it cuts in front of the last two words (a
//! `Bearer <value>` pair stays together). The held tail goes out with the next chunk, on
//! [`StreamRedactor::flush`] (the caller flushes after a short idle pause) or once it grows past
//! [`MAX_HOLD`]; ahead of a size change all but its last two words go
//! ([`StreamRedactor::release_words`]). Escape sequences pass through unchanged; invalid UTF-8 becomes U+FFFD. A
//! character is never cut: an idle flush keeps its unfinished last character back until the
//! rest arrives (a program may pause between the bytes of one character, and both halves would
//! otherwise show as U+FFFD); only [`StreamRedactor::finish`] at the stream's end lets it go.

use super::redact::scrub;

/// A tail after the last line break up to this length is held back whole.
const LINE_HOLD: usize = 512;
/// More than this is never held back: it goes out even mid-word.
pub const MAX_HOLD: usize = 4096;

#[derive(Debug, Default)]
pub struct StreamRedactor {
    pending: Vec<u8>,
}

impl StreamRedactor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds `bytes`; returns the redacted output that is safe to show now (may be empty).
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.pending.extend_from_slice(bytes);
        let cut = safe_cut(&self.pending);
        if cut == 0 {
            return Vec::new();
        }
        let ready: Vec<u8> = self.pending.drain(..cut).collect();
        clean(&ready)
    }

    /// Whether output is held back (the caller then flushes after an idle pause).
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Everything held back, redacted, but an unfinished last character, which waits for its
    /// remaining bytes.
    pub fn flush(&mut self) -> Vec<u8> {
        let cut = self.pending.len() - unfinished_tail(&self.pending);
        let ready: Vec<u8> = self.pending.drain(..cut).collect();
        clean(&ready)
    }

    /// What can go out ahead of a size change: the held tail but its last two words (and the
    /// gap between them), the same rule as within a long line. A secret the next chunk may
    /// still complete stays held; the rest of the output drawn for the old size goes now.
    pub fn release_words(&mut self) -> Vec<u8> {
        let mut gaps = self
            .pending
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, b)| is_gap(**b) || is_break(**b));
        let _last = gaps.next();
        let Some((cut, _)) = gaps.next() else {
            return Vec::new();
        };
        let ready: Vec<u8> = self.pending.drain(..cut).collect();
        clean(&ready)
    }

    /// Everything held back, redacted, at the end of the stream.
    pub fn finish(&mut self) -> Vec<u8> {
        let rest = std::mem::take(&mut self.pending);
        clean(&rest)
    }
}

fn clean(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    scrub(&String::from_utf8_lossy(bytes)).into_bytes()
}

fn is_break(b: u8) -> bool {
    b == b'\n' || b == b'\r'
}

fn is_gap(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == 0x1b
}

/// How many leading bytes of `pending` can be redacted and shown now.
fn safe_cut(pending: &[u8]) -> usize {
    let len = pending.len();
    let line = pending
        .iter()
        .rposition(|b| is_break(*b))
        .map_or(0, |i| i + 1);
    if len - line <= LINE_HOLD {
        return line;
    }
    // A long line: keep the last two words (and the gap between them) back.
    let tail = &pending[line..];
    let mut gaps = tail.iter().enumerate().rev().filter(|(_, b)| is_gap(**b));
    let _last = gaps.next();
    if let Some((before, _)) = gaps.next() {
        let cut = line + before;
        if len - cut <= LINE_HOLD {
            return cut;
        }
    }
    if len > MAX_HOLD {
        return utf8_boundary(pending);
    }
    line
}

/// `pending.len()`, minus an unfinished UTF-8 character at the end.
fn utf8_boundary(pending: &[u8]) -> usize {
    pending.len() - unfinished_tail(pending)
}

/// Length of the unfinished UTF-8 character `bytes` ends with (0 to 3): a lead byte and fewer
/// continuation bytes than it announces. Whatever comes before does not matter, so invalid
/// bytes earlier on do not hide it.
fn unfinished_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(4) {
        let b = bytes[bytes.len() - back];
        if b & 0xc0 == 0x80 {
            continue;
        }
        let need = match b {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return 0,
        };
        return if back < need { back } else { 0 };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::redact::register_secret;

    fn run(chunks: &[&[u8]]) -> String {
        let mut r = StreamRedactor::new();
        let mut out = Vec::new();
        for chunk in chunks {
            out.extend(r.push(chunk));
        }
        out.extend(r.flush());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_registered_token_split_across_chunks_is_redacted() {
        register_secret("live-secret-0123456789abcdef");
        let text = run(&[b"push with live-secret-0123", b"456789abcdef done\r\n"]);
        assert_eq!(text, "push with [redacted] done\r\n");
    }

    #[test]
    fn a_scheme_and_its_value_stay_together() {
        let text = run(&[
            b"curl -H 'Authorization: Bearer ",
            b"abcdefghijklmnopqrstuvwxyz0123' x\n",
        ]);
        assert!(!text.contains("abcdefghijklmnop"), "{text}");
        let mut r = StreamRedactor::new();
        // A full line goes out at once; the unfinished one waits.
        assert_eq!(r.push(b"line one\nghp_"), b"line one\n".to_vec());
        assert!(r.has_pending());
        let rest = String::from_utf8(r.push(b"0123456789abcdefghijABCDEFGHIJ\n")).unwrap();
        assert!(!rest.contains("0123456789abcdef"), "{rest}");
    }

    #[test]
    fn escape_sequences_and_plain_text_pass_unchanged() {
        let raw: &[u8] = b"\x1b[1mbold\x1b[0m \x1b[38;2;10;20;30mtoken check ok\x1b[0m\r\n";
        assert_eq!(run(&[raw]).as_bytes(), raw);
    }

    #[test]
    fn long_output_without_breaks_is_not_held_forever() {
        let mut r = StreamRedactor::new();
        let long = "x".repeat(MAX_HOLD + 10);
        let out = r.push(long.as_bytes());
        assert_eq!(out.len(), MAX_HOLD + 10);
        // A long line with words keeps only its last two words back.
        let words = "word ".repeat(200);
        let out = r.push(words.as_bytes());
        assert!(out.len() >= words.len() - 16, "{}", out.len());
        assert!(r.has_pending());
    }

    /// Ahead of a size change the held tail goes but its last two words: a secret that may
    /// continue in the next chunk stays held and is redacted whole.
    #[test]
    fn a_size_change_releases_all_but_the_last_two_words() {
        register_secret("words-secret-abcdef0123456789");
        let mut r = StreamRedactor::new();
        assert!(
            r.push(b"\x1b[H> drawn for the old size, url words-secret-abc")
                .is_empty()
        );
        let before = String::from_utf8(r.release_words()).unwrap();
        assert_eq!(before, "\x1b[H> drawn for the old size,");
        let mut after = r.push(b"def0123456789 ok\n");
        after.extend(r.finish());
        let after = String::from_utf8(after).unwrap();
        assert_eq!(after, " url [redacted] ok\n");
        // One word or none: nothing to release.
        let mut r = StreamRedactor::new();
        assert!(r.push(b"ghp_abc").is_empty());
        assert!(r.release_words().is_empty());
    }

    /// The U+FFFD under the agent's status line: a frame's bytes came in two reads with a pause
    /// between them, the idle flush let the first half of a box-drawing character go, and both
    /// halves showed as replacement characters.
    #[test]
    fn an_idle_flush_never_cuts_a_character() {
        let line = "─".repeat(40);
        let bytes = line.as_bytes();
        for split in 1..bytes.len() {
            let mut r = StreamRedactor::new();
            let mut out = r.push(&bytes[..split]);
            out.extend(r.flush());
            out.extend(r.push(&bytes[split..]));
            out.extend(r.flush());
            out.extend(r.finish());
            assert_eq!(String::from_utf8(out).unwrap(), line, "split at {split}");
        }
        assert_eq!(unfinished_tail(b"ok\xe2\x94"), 2);
        assert_eq!(unfinished_tail(b"\xff\xf0\x9f\x98"), 3);
        assert_eq!(unfinished_tail("─".as_bytes()), 0);
        assert_eq!(unfinished_tail(b"\x80\x80"), 0);
        // At the end of the stream nothing is held back.
        let mut r = StreamRedactor::new();
        assert!(r.push(b"x\xe2").is_empty());
        assert_eq!(r.flush(), b"x".to_vec());
        assert!(r.has_pending());
        assert_eq!(String::from_utf8(r.finish()).unwrap(), "\u{fffd}");
    }

    #[test]
    fn a_character_cut_by_the_chunking_survives() {
        let euro = "€".as_bytes();
        let mut first = vec![b'a'; MAX_HOLD + 1];
        first.extend_from_slice(&euro[..1]);
        let text = run(&[&first, &euro[1..], b"\n"]);
        assert!(text.ends_with("a€\n"), "{}", &text[text.len() - 8..]);
    }
}
