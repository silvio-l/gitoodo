//! Answers to the questions an agent asks its terminal, given by the worker's host itself.
//!
//! Agents ask the terminal at start and now and then: who it is (device attributes, version),
//! where the cursor is, its size in cells, which modes it supports, its colours. A worker starts
//! without a viewer, and a viewer that watches is often not focused, so these questions went
//! unanswered: agents then wait for a timeout before they draw (about 250 ms at every start of
//! some agents) and fall back to plain defaults (no colour blending against the background).
//!
//! The host owns these questions: it answers each one at once from its own screen (the cursor
//! after everything the agent drew before the question, the size, the modes) and from the
//! terminal's fixed colours, and it takes the question out of what viewers get, so neither the
//! app's terminal nor a real terminal behind `gitoodo attach` answers it a second time. Questions
//! it does not own (keyboard protocol flags, sizes in pixels, terminal capabilities by name, the
//! current cursor style) pass through unchanged; an agent learns from the answer to the device
//! attributes it sends after them that they are not supported here.
//!
//! An agent that asks whether the terminal reads its status sequences (`OSC 7501;?`) is told yes,
//! with the states and kinds the live state reads (`gitoodo_core::agent::live::status_of`): it
//! then reports working, waiting, blocked (and on what) or a failed turn that way, and its
//! screen stops reading its window title for it.

use crate::screen::Screen;

/// What the host answers to the identity questions: a VT100 with advanced video (the answer
/// xterm-compatible terminals and the app's terminal give).
const PRIMARY_ATTRIBUTES: &[u8] = b"\x1b[?1;2c";
/// Secondary device attributes: an xterm of a version with SGR mouse reports (agents and editors
/// check the number before they turn on mouse reports).
const SECONDARY_ATTRIBUTES: &[u8] = b"\x1b[>0;276;0c";

/// The terminal's colours (as `src/ui/tokens.css` and `src/views/dashboard/terminalTheme.ts`
/// draw them; the surface is dark whatever the app's appearance): text, background, cursor.
pub const FOREGROUND: (u8, u8, u8) = (0xf0, 0xf0, 0xf0);
pub const BACKGROUND: (u8, u8, u8) = (0x08, 0x08, 0x08);
pub const CURSOR: (u8, u8, u8) = (0x7a, 0xca, 0xca);
/// The 16 ANSI colours of the terminal theme (black, red, … bright white).
pub const ANSI: [(u8, u8, u8); 16] = [
    (0x24, 0x24, 0x24),
    (0xe8, 0x83, 0x88),
    (0xa8, 0xcc, 0x8c),
    (0xdb, 0xbd, 0x77),
    (0x8a, 0xab, 0xed),
    (0xd6, 0xa0, 0xd1),
    (0x7a, 0xca, 0xca),
    (0xd4, 0xd4, 0xd4),
    (0xa0, 0xa0, 0xa0),
    (0xf2, 0x9d, 0xa2),
    (0xb9, 0xdf, 0x9b),
    (0xee, 0xd4, 0x9a),
    (0xad, 0xc6, 0xff),
    (0xe6, 0xb6, 0xe1),
    (0x9b, 0xde, 0xde),
    (0xf5, 0xf5, 0xf5),
];

/// A cut-off question at the end of a read is kept for the next one up to this length; longer
/// sequences are no questions the host owns.
const MAX_PENDING: usize = 256;

/// A question the host answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// `CSI c`: primary device attributes.
    PrimaryAttributes,
    /// `CSI > c`: secondary device attributes.
    SecondaryAttributes,
    /// `CSI > q`: the terminal's name and version.
    Version,
    /// `CSI 5 n`: status.
    Status,
    /// `CSI 6 n` (`CSI ? 6 n` with `private`): the cursor position.
    Cursor { private: bool },
    /// `CSI ? Pm $ p` (`CSI Pm $ p` without `private`): is a mode set.
    Mode { private: bool, mode: u16 },
    /// `CSI 18 t`: the text area in cells.
    TextAreaCells,
    /// `CSI ? 996 n`: dark or light.
    ColourScheme,
    /// `OSC 10/11/12 ; ?` and `OSC 4 ; n ; ?`: a colour. `bel` keeps the question's terminator.
    Colours { slots: Vec<Slot>, bel: bool },
    /// `OSC 7501 ; ?`: does the terminal read status sequences. `bel` as above.
    StatusProbe { bel: bool },
}

/// A colour a program asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Foreground,
    Background,
    Cursor,
    Palette(u8),
}

/// A piece of the agent's output: what viewers get, or a question the host answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Output(Vec<u8>),
    Query(Query),
}

/// Splits the agent's output into what viewers get and the questions the host answers, across
/// reads (a question can be cut between two).
#[derive(Debug, Default)]
pub struct Queries {
    pending: Vec<u8>,
}

impl Queries {
    pub fn new() -> Self {
        Self::default()
    }

    /// The parts of `bytes` in order. A question cut off at the end is held back until the
    /// next read completes it (or shows it is none).
    pub fn split(&mut self, bytes: &[u8]) -> Vec<Part> {
        if self.pending.is_empty() && !bytes.contains(&0x1b) {
            return vec![Part::Output(bytes.to_vec())];
        }
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut parts = Vec::new();
        let mut plain = 0;
        let mut i = 0;
        while let Some(at) = data[i..].iter().position(|&b| b == 0x1b).map(|p| p + i) {
            match sequence(&data[at..]) {
                Scan::Partial if data.len() - at <= MAX_PENDING => {
                    self.pending = data[at..].to_vec();
                    data.truncate(at);
                    break;
                }
                Scan::Partial | Scan::Other(0) => i = at + 1,
                Scan::Other(len) => i = at + len,
                Scan::Query(query, len) => {
                    if at > plain {
                        parts.push(Part::Output(data[plain..at].to_vec()));
                    }
                    parts.push(Part::Query(query));
                    plain = at + len;
                    i = plain;
                }
            }
        }
        if data.len() > plain {
            parts.push(Part::Output(data[plain..].to_vec()));
        }
        parts
    }
}

enum Scan {
    /// The sequence is not complete yet.
    Partial,
    /// A sequence of this length the host leaves alone (0: no sequence it parses).
    Other(usize),
    Query(Query, usize),
}

/// The escape sequence at the start of `s` (which starts with ESC).
fn sequence(s: &[u8]) -> Scan {
    match s.get(1) {
        None => Scan::Partial,
        Some(b'[') => csi(s),
        Some(b']') => osc(s),
        Some(_) => Scan::Other(0),
    }
}

fn csi(s: &[u8]) -> Scan {
    let mut i = 2;
    while let Some(&b) = s.get(i) {
        match b {
            0x20..=0x3f => i += 1,
            0x40..=0x7e => {
                let len = i + 1;
                return match csi_query(&s[2..i], b) {
                    Some(q) => Scan::Query(q, len),
                    None => Scan::Other(len),
                };
            }
            // Not a well-formed sequence: leave it to the terminal.
            _ => return Scan::Other(0),
        }
    }
    Scan::Partial
}

/// The question of `CSI body final`, if the host owns it.
fn csi_query(body: &[u8], last: u8) -> Option<Query> {
    let body = std::str::from_utf8(body).ok()?;
    let (prefix, rest) = match body.as_bytes().first() {
        Some(p @ (b'?' | b'>' | b'=' | b'<')) => (Some(*p), &body[1..]),
        _ => (None, body),
    };
    let (params, intermediate) = match rest.find(|c: char| (' '..='/').contains(&c)) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let zero = params.is_empty() || params == "0";
    match (prefix, params, intermediate, last) {
        (None, _, "", b'c') if zero => Some(Query::PrimaryAttributes),
        (Some(b'>'), _, "", b'c') if zero => Some(Query::SecondaryAttributes),
        (Some(b'>'), _, "", b'q') if zero => Some(Query::Version),
        (None, "5", "", b'n') => Some(Query::Status),
        (None, "6", "", b'n') => Some(Query::Cursor { private: false }),
        (Some(b'?'), "6", "", b'n') => Some(Query::Cursor { private: true }),
        (Some(b'?'), "996", "", b'n') => Some(Query::ColourScheme),
        (None, "18", "", b't') => Some(Query::TextAreaCells),
        (p @ (None | Some(b'?')), mode, "$", b'p') => Some(Query::Mode {
            private: p.is_some(),
            mode: mode.parse().ok()?,
        }),
        _ => None,
    }
}

fn osc(s: &[u8]) -> Scan {
    let mut i = 2;
    while let Some(&b) = s.get(i) {
        let (end, bel) = match b {
            0x07 => (i + 1, true),
            0x1b => match s.get(i + 1) {
                None => return Scan::Partial,
                Some(b'\\') => (i + 2, false),
                Some(_) => return Scan::Other(0),
            },
            _ => {
                i += 1;
                continue;
            }
        };
        let body = &s[2..i];
        if body == b"7501;?" {
            return Scan::Query(Query::StatusProbe { bel }, end);
        }
        return match colour_query(body, bel) {
            Some(q) => Scan::Query(q, end),
            None => Scan::Other(end),
        };
    }
    Scan::Partial
}

/// `OSC 10;?`, `OSC 11;?`, `OSC 12;?` (one or more in a row: `10;?;?` asks for 10 and 11) and
/// `OSC 4;n;?[;m;?…]`. A body that sets a colour or mixes setting and asking is left alone.
fn colour_query(body: &[u8], bel: bool) -> Option<Query> {
    let body = std::str::from_utf8(body).ok()?;
    let mut fields = body.split(';');
    let first: u8 = fields.next()?.parse().ok()?;
    let rest: Vec<&str> = fields.collect();
    let slots = match first {
        4 => {
            if rest.is_empty() || !rest.len().is_multiple_of(2) {
                return None;
            }
            rest.chunks(2)
                .map(|pair| match pair {
                    [n, "?"] => n.parse().ok().map(Slot::Palette),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?
        }
        10..=12 => {
            if rest.is_empty()
                || rest.iter().any(|f| *f != "?")
                || usize::from(first - 10) + rest.len() > 3
            {
                return None;
            }
            (0..rest.len())
                .map(|k| match usize::from(first - 10) + k {
                    0 => Slot::Foreground,
                    1 => Slot::Background,
                    _ => Slot::Cursor,
                })
                .collect()
        }
        _ => return None,
    };
    Some(Query::Colours { slots, bel })
}

/// The answer to `query` from the terminal's state now (`screen` holds everything the agent
/// drew before the question). A mode the app's terminal does not support is reported as not
/// recognised.
pub fn answer(query: &Query, screen: &Screen) -> Vec<u8> {
    match query {
        Query::PrimaryAttributes => PRIMARY_ATTRIBUTES.to_vec(),
        Query::SecondaryAttributes => SECONDARY_ATTRIBUTES.to_vec(),
        Query::Version => {
            format!("\x1bP>|gitoodo({})\x1b\\", env!("CARGO_PKG_VERSION")).into_bytes()
        }
        Query::Status => b"\x1b[0n".to_vec(),
        Query::Cursor { private } => {
            let (row, col) = screen.cursor();
            let mark = if *private { "?" } else { "" };
            format!("\x1b[{mark}{};{}R", row + 1, col + 1).into_bytes()
        }
        Query::Mode { private, mode } => {
            // 1 set, 2 reset, 0 not recognised.
            let state = if *private {
                screen
                    .private_mode(*mode)
                    .map_or(0, |on| if on { 1 } else { 2 })
            } else {
                0
            };
            let mark = if *private { "?" } else { "" };
            format!("\x1b[{mark}{mode};{state}$y").into_bytes()
        }
        Query::TextAreaCells => {
            let (cols, rows) = screen.size();
            format!("\x1b[8;{rows};{cols}t").into_bytes()
        }
        // The surface is always dark.
        Query::ColourScheme => b"\x1b[?997;1n".to_vec(),
        // Yes, and which states and kinds it reads (`gitoodo_core::agent::live::status_of`).
        Query::StatusProbe { bel } => {
            let end = if *bel { "\x07" } else { "\x1b\\" };
            format!(
                "\x1b]7501;?states={};kinds={}{end}",
                gitoodo_core::agent::live::STATUS_STATES,
                gitoodo_core::agent::live::STATUS_KINDS,
            )
            .into_bytes()
        }
        Query::Colours { slots, bel } => {
            let end = if *bel { "\x07" } else { "\x1b\\" };
            let mut out = String::new();
            for slot in slots {
                let (code, colour) = match *slot {
                    Slot::Foreground => ("10".to_owned(), FOREGROUND),
                    Slot::Background => ("11".to_owned(), BACKGROUND),
                    Slot::Cursor => ("12".to_owned(), CURSOR),
                    Slot::Palette(n) => (format!("4;{n}"), palette(n)),
                };
                let (r, g, b) = colour;
                out.push_str(&format!(
                    "\x1b]{code};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}"
                ));
            }
            out.into_bytes()
        }
    }
}

/// Colour `n` of the 256-colour palette: the theme's 16, then the standard 6×6×6 cube and the
/// grey ramp.
pub fn palette(n: u8) -> (u8, u8, u8) {
    const LEVELS: [u8; 6] = [0, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
    match n {
        0..=15 => ANSI[usize::from(n)],
        16..=231 => {
            let i = n - 16;
            (
                LEVELS[usize::from(i / 36)],
                LEVELS[usize::from(i / 6 % 6)],
                LEVELS[usize::from(i % 6)],
            )
        }
        _ => {
            let v = 8 + (n - 232) * 10;
            (v, v, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(chunks: &[&[u8]]) -> Vec<Part> {
        let mut q = Queries::new();
        chunks.iter().flat_map(|c| q.split(c)).collect()
    }

    fn out(s: &[u8]) -> Part {
        Part::Output(s.to_vec())
    }

    /// What Claude Code 2.1 sends at start (recorded): version, keyboard flags, then device
    /// attributes as the end marker; after the answer it asks for synchronized output and
    /// pixel mouse reports, the cell size in pixels and device attributes again.
    #[test]
    fn claude_codes_start_questions_are_answered_and_the_rest_passes() {
        let first: &[u8] = b"\x1b[?2004h\x1b[>0q\x1b[?u\x1b[c";
        assert_eq!(
            parts(&[first]),
            vec![
                out(b"\x1b[?2004h"),
                Part::Query(Query::Version),
                out(b"\x1b[?u"),
                Part::Query(Query::PrimaryAttributes),
            ]
        );
        let second: &[u8] = b"\x1b[?2026$p\x1b[16t\x1b[?1016$p\x1b[c";
        assert_eq!(
            parts(&[second]),
            vec![
                Part::Query(Query::Mode {
                    private: true,
                    mode: 2026
                }),
                out(b"\x1b[16t"),
                Part::Query(Query::Mode {
                    private: true,
                    mode: 1016
                }),
                Part::Query(Query::PrimaryAttributes),
            ]
        );
    }

    /// What Codex 0.169 sends at start (recorded): it waits for the cursor position and the
    /// colours before it draws, and blends its panels against the background it is told.
    #[test]
    fn codexs_start_questions_are_answered() {
        let start: &[u8] = b"\x1b[>7u\x1b[?u\x1b[c\x1b[6n\x1b]10;?\x1b\\\x1b]11;?\x1b\\";
        assert_eq!(
            parts(&[start]),
            vec![
                out(b"\x1b[>7u\x1b[?u"),
                Part::Query(Query::PrimaryAttributes),
                Part::Query(Query::Cursor { private: false }),
                Part::Query(Query::Colours {
                    slots: vec![Slot::Foreground],
                    bel: false
                }),
                Part::Query(Query::Colours {
                    slots: vec![Slot::Background],
                    bel: false
                }),
            ]
        );
    }

    /// A question cut between two reads is answered once it is complete; output around it
    /// stays in order and nothing is lost.
    #[test]
    fn a_question_cut_between_reads_is_answered_once_complete() {
        let got = parts(&[b"hello \x1b", b"[6", b"n world \x1b]1", b"1;?\x07!"]);
        assert_eq!(
            got,
            vec![
                out(b"hello "),
                Part::Query(Query::Cursor { private: false }),
                out(b" world "),
                Part::Query(Query::Colours {
                    slots: vec![Slot::Background],
                    bel: true
                }),
                out(b"!"),
            ]
        );
    }

    /// Ordinary drawing (colours, cursor moves, titles, colour changes) passes untouched, also
    /// when cut between reads.
    #[test]
    fn drawing_passes_untouched() {
        let drawing: &[u8] = b"\x1b[1;31mred\x1b[0m\x1b[5;10H\x1b]0;title\x07\x1b]11;#101010\x07\x1b[2J\x1b7\x1b8\xe2\x94\x80";
        let joined: Vec<u8> = parts(&[&drawing[..7], &drawing[7..30], &drawing[30..]])
            .into_iter()
            .flat_map(|p| match p {
                Part::Output(b) => b,
                Part::Query(q) => panic!("not a question: {q:?}"),
            })
            .collect();
        assert_eq!(joined, drawing);
    }

    #[test]
    fn answers_come_from_the_screen() {
        let mut screen = Screen::new(100, 30);
        screen.process(b"\x1b[?1049h\x1b[?2004h\x1b[12;7Hx");
        assert_eq!(
            answer(&Query::Cursor { private: false }, &screen),
            b"\x1b[12;8R"
        );
        assert_eq!(
            answer(&Query::Cursor { private: true }, &screen),
            b"\x1b[?12;8R"
        );
        assert_eq!(answer(&Query::TextAreaCells, &screen), b"\x1b[8;30;100t");
        let mode = |m| {
            answer(
                &Query::Mode {
                    private: true,
                    mode: m,
                },
                &screen,
            )
        };
        assert_eq!(mode(1049), b"\x1b[?1049;1$y");
        assert_eq!(mode(2004), b"\x1b[?2004;1$y");
        assert_eq!(mode(1), b"\x1b[?1;2$y");
        assert_eq!(mode(2026), b"\x1b[?2026;2$y");
        assert_eq!(mode(1016), b"\x1b[?1016;0$y");
        assert_eq!(answer(&Query::PrimaryAttributes, &screen), b"\x1b[?1;2c");
        assert_eq!(
            answer(&Query::SecondaryAttributes, &screen),
            b"\x1b[>0;276;0c"
        );
        assert!(answer(&Query::Version, &screen).starts_with(b"\x1bP>|gitoodo("));
        assert_eq!(
            answer(
                &Query::Colours {
                    slots: vec![Slot::Background],
                    bel: false
                },
                &screen
            ),
            b"\x1b]11;rgb:0808/0808/0808\x1b\\"
        );
        assert_eq!(
            answer(
                &Query::Colours {
                    slots: vec![Slot::Foreground, Slot::Palette(1)],
                    bel: true
                },
                &screen
            ),
            b"\x1b]10;rgb:f0f0/f0f0/f0f0\x07\x1b]4;1;rgb:e8e8/8383/8888\x07"
        );
    }

    /// The agent asks whether the terminal reads its status sequences (`OSC 7501;?`); the host
    /// says yes with the states and kinds it reads, in the question's terminator. A status the
    /// agent writes is drawing, not a question.
    #[test]
    fn the_status_sequence_question_is_answered() {
        let q = |s: &[u8]| parts(&[s]);
        assert_eq!(
            q(b"\x1b]7501;?\x1b\\"),
            vec![Part::Query(Query::StatusProbe { bel: false })]
        );
        assert_eq!(
            q(b"\x1b]7501;?\x07"),
            vec![Part::Query(Query::StatusProbe { bel: true })]
        );
        assert_eq!(
            q(b"\x1b]7501;state=working:app=claude-code\x07"),
            vec![out(b"\x1b]7501;state=working:app=claude-code\x07")]
        );
        let screen = Screen::new(80, 24);
        assert_eq!(
            answer(&Query::StatusProbe { bel: false }, &screen),
            b"\x1b]7501;?states=idle,working,done,blocked,error;kinds=permission,question,auth,limit\x1b\\"
        );
        assert!(answer(&Query::StatusProbe { bel: true }, &screen).ends_with(b"\x07"));
    }

    #[test]
    fn colour_questions_and_settings_are_told_apart() {
        let q = |s: &[u8]| parts(&[s]);
        assert_eq!(
            q(b"\x1b]4;1;?;200;?\x07"),
            vec![Part::Query(Query::Colours {
                slots: vec![Slot::Palette(1), Slot::Palette(200)],
                bel: true
            })]
        );
        assert_eq!(
            q(b"\x1b]10;?;?\x1b\\"),
            vec![Part::Query(Query::Colours {
                slots: vec![Slot::Foreground, Slot::Background],
                bel: false
            })]
        );
        // Setting colours is drawing, not a question.
        assert_eq!(
            q(b"\x1b]4;1;#ff0000\x07"),
            vec![out(b"\x1b]4;1;#ff0000\x07")]
        );
        assert_eq!(
            q(b"\x1b]4;1;?;2;#00ff00\x07"),
            vec![out(b"\x1b]4;1;?;2;#00ff00\x07")]
        );
        assert_eq!(palette(16), (0, 0, 0));
        assert_eq!(palette(196), (0xff, 0, 0));
        assert_eq!(palette(232), (8, 8, 8));
        assert_eq!(palette(255), (0xee, 0xee, 0xee));
    }

    /// A lone ESC at the end, or a long OSC (a hyperlink, a title) cut off, never holds output
    /// back for long: past the limit it passes on.
    #[test]
    fn long_unfinished_sequences_pass_on() {
        let mut q = Queries::new();
        assert_eq!(q.split(b"a\x1b"), vec![out(b"a")]);
        assert_eq!(q.split(b"Mb"), vec![out(b"\x1bMb")]);
        let mut long = b"\x1b]8;;https://example.invalid/".to_vec();
        long.extend(std::iter::repeat_n(b'x', 400));
        assert_eq!(q.split(&long), vec![out(&long)]);
    }
}
