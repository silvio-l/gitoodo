//! The screen of a worker's terminal as a viewer would see it: every output byte goes through a
//! terminal emulator, so a viewer that attaches later (a tile, the session view, a dispatcher
//! back from an update) gets the current screen instead of a tail of raw output.
//!
//! Agents redraw only the cells that change (a spinner, a timer, a token count), placed by
//! cursor moves. After a while the bounded tail of raw output holds nothing but such partial
//! redraws; replayed on an empty terminal they leave a few fragments at scattered places. The
//! snapshot draws the whole screen instead, with the lines that scrolled off above it.

use std::num::NonZeroU16;

/// Lines above the screen a snapshot carries (the session view's scrollback).
pub const HISTORY_LINES: usize = 1000;

/// Enters the alternate screen (full-screen programs).
const ALTERNATE: &str = "\x1b[?1049h";

pub struct Screen {
    parser: vt100::Parser<Signals>,
}

/// What the agent tells its terminal about itself (#1427): the window title it sets and its
/// status sequence (`OSC 7501`). The live state falls back on them while its hooks are quiet
/// (`gitoodo_core::agent::live`).
#[derive(Default)]
struct Signals {
    title: Option<String>,
    status: Option<gitoodo_core::agent::live::AgentStatus>,
    /// The host told the agent that this terminal reads status sequences
    /// ([`Screen::note_status_probe`]).
    probed: bool,
}

/// The longest title kept.
const TITLE_MAX: usize = 256;

impl vt100::Callbacks for Signals {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let text = String::from_utf8_lossy(title);
        self.title = Some(text.chars().take(TITLE_MAX).collect());
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        let [b"7501", rest @ ..] = params else {
            return;
        };
        if let Some(status) = gitoodo_core::agent::live::status_of(rest) {
            self.status = Some(status);
        } else if gitoodo_core::agent::live::status_cleared(rest) {
            self.status = None;
        }
    }
}

fn cells(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN)
}

impl Screen {
    /// An empty screen of `cols` × `rows` cells.
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            parser: vt100::Parser::new_with_callbacks(
                cells(rows),
                cells(cols),
                HISTORY_LINES,
                Signals::default(),
            ),
        }
    }

    /// Takes the worker's output.
    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    /// Follows the terminal's new size; zero sizes are ignored.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let (now_rows, now_cols) = self.parser.screen().size();
        if (now_cols.get(), now_rows.get()) != (cols, rows) {
            self.parser.set_size(cells(rows), cells(cols));
        }
    }

    /// The agent's latest window title and status sequence (#1427).
    pub fn signals(&self) -> gitoodo_core::agent::live::TerminalSignals {
        let signals = self.parser.callbacks();
        gitoodo_core::agent::live::TerminalSignals {
            title: signals.title.clone(),
            status: signals.status.clone(),
            probed: signals.probed,
        }
    }

    /// Notes that the agent asked whether this terminal reads status sequences and the host said
    /// yes (`terminal_queries`): from now on its title no longer counts for its state.
    pub fn note_status_probe(&mut self) {
        self.parser.callbacks_mut().probed = true;
    }

    /// The size in cells (columns, rows).
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.parser.screen().size();
        (cols.get(), rows.get())
    }

    /// The cursor (row, column), counted from 0.
    pub fn cursor(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }

    /// Whether the private mode `mode` (`CSI ? mode h`) is set, for the modes the app's terminal
    /// supports; `None` for others. Synchronized output and focus reports are supported but not
    /// followed here: they are reported as not set.
    pub fn private_mode(&self, mode: u16) -> Option<bool> {
        use vt100::{MouseProtocolEncoding as Enc, MouseProtocolMode as Mouse};
        let screen = self.parser.screen();
        let mouse = screen.mouse_protocol_mode();
        Some(match mode {
            1 => screen.application_cursor(),
            9 => mouse == Mouse::Press,
            25 => !screen.hide_cursor(),
            47 | 1047 | 1049 => screen.alternate_screen(),
            66 => screen.application_keypad(),
            1000 => mouse == Mouse::PressRelease,
            1002 => mouse == Mouse::ButtonMotion,
            1003 => mouse == Mouse::AnyMotion,
            1005 => screen.mouse_protocol_encoding() == Enc::Utf8,
            1006 => screen.mouse_protocol_encoding() == Enc::Sgr,
            2004 => screen.bracketed_paste(),
            1004 | 2026 => false,
            _ => return None,
        })
    }

    /// Bytes that draw this screen on a fresh terminal of the same size: the lines that scrolled
    /// off (they end up in the viewer's scrollback), then the screen itself cell by cell with the
    /// cursor, its visibility and the input modes. Empty while nothing was drawn yet.
    pub fn snapshot(&self) -> Vec<u8> {
        let screen = self.parser.screen();
        if screen.contents().trim().is_empty() && screen.scrollback_len() == 0 {
            return Vec::new();
        }
        let mut out = String::new();
        if screen.alternate_screen() {
            out.push_str(ALTERNATE);
        } else if screen.scrollback_len() > 0 {
            // Every line, the scrolled-off ones and the screen's, one after the other: on a
            // terminal of this height the scrolled-off ones end up above it. The screen is
            // then drawn again exactly, cursor and all.
            let mut all = String::new();
            let mut state = vt100::capture::BasicFormattedCaptureState::new();
            let _ = screen.write_contents_formatted_basic(
                &mut all,
                vt100::capture::BasicFormattedCaptureRange::Full(&mut state),
            );
            let mut first = true;
            for line in all.split('\n') {
                if !first {
                    out.push_str("\r\n");
                }
                first = false;
                out.push_str(line.trim_end_matches(' '));
            }
            out.push_str("\x1b[m");
        }
        out.push_str(&screen.state_formatted());
        out.into_bytes()
    }

    /// The screen's visible text, row by row (a wrapped row joins the next one): what the
    /// dispatcher reads off a worker's screen (its input line, its background work).
    pub fn text(&self) -> String {
        self.parser.screen().contents()
    }

    /// The screen's visible rows, one line each, also where a row ran on into the next: an
    /// agent that pads its rows to the full width (or a Windows console that redraws them so)
    /// leaves every row wrapped, and [`Self::text`] would join the whole screen into one line.
    pub fn rows_text(&self) -> String {
        let screen = self.parser.screen();
        let (_, cols) = screen.size();
        screen
            .rows(0, cols.get())
            .map(|row| row.trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Terminal bytes for a run started again after its host was lost (#1566): `earlier` (the
/// run's last lines from its transcript, plain text) and below it one dim line `note`, which
/// the new output follows. Control characters in `earlier` are dropped, so nothing from it
/// changes the terminal's modes.
pub fn earlier_screen(earlier: Option<&str>, note: &str) -> Vec<u8> {
    let mut out = String::new();
    for line in earlier.unwrap_or_default().lines() {
        out.extend(line.chars().filter(|c| *c == '\t' || !c.is_control()));
        out.push_str("\r\n");
    }
    if !out.is_empty() {
        out.push_str("\r\n");
    }
    out.push_str("\x1b[2m\u{2500}\u{2500} ");
    out.extend(note.chars().filter(|c| !c.is_control()));
    out.push_str(" \u{2500}\u{2500}\x1b[m\r\n\r\n");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1566: the last screen from the transcript, then the quiet note, then the new output;
    /// escape sequences in the transcript text cannot reach the terminal.
    #[test]
    fn the_earlier_screen_comes_before_a_quiet_note_and_the_new_output() {
        let earlier = "> Fix the preview\n\x1b[?1049h* Done\n\n  tests pass";
        let mut screen = Screen::new(40, 12);
        screen.process(&earlier_screen(Some(earlier), "Session resumed"));
        screen.process(b"new output");
        let text = screen.rows_text();
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows[0], "> Fix the preview");
        assert_eq!(rows[1], "[?1049h* Done");
        assert_eq!(rows[3], "  tests pass");
        assert_eq!(rows[5], "\u{2500}\u{2500} Session resumed \u{2500}\u{2500}");
        assert_eq!(rows[7], "new output");
        assert_eq!(screen.private_mode(1049), Some(false));
        // Without any earlier text the note stands alone at the top.
        let mut empty = Screen::new(40, 4);
        empty.process(&earlier_screen(None, "Session resumed"));
        assert!(
            empty
                .rows_text()
                .starts_with("\u{2500}\u{2500} Session resumed")
        );
    }
    use gitoodo_core::agent::live::AgentStatus;

    /// The terminal fallback of the live state (#1427): the latest title and status sequence.
    #[test]
    fn it_keeps_the_agents_title_and_status_sequence() {
        let mut screen = Screen::new(40, 5);
        assert_eq!(screen.signals().title, None);
        screen.process("\x1b]0;\u{2810} Fixing tests\x07".as_bytes());
        screen.process(b"\x1b]7501;state=working\x07");
        let signals = screen.signals();
        assert_eq!(signals.title.as_deref(), Some("\u{2810} Fixing tests"));
        assert_eq!(signals.status, Some(AgentStatus::Working));
        assert!(!signals.probed);
        screen.process(b"\x1b]7501;state=blocked;kind=permission\x1b\\");
        assert_eq!(screen.signals().status, Some(AgentStatus::NeedsYou));
        // Other sequences and a task's own status leave it alone.
        screen.process(b"\x1b]7;file:///tmp\x07");
        screen.process(b"\x1b]7501;state=working:app=claude-code:id=b7f2\x07");
        assert_eq!(screen.signals().status, Some(AgentStatus::NeedsYou));
        screen.process(b"\x1b]7501;state=blocked:app=claude-code:kind=auth\x07");
        assert_eq!(
            screen.signals().status,
            Some(AgentStatus::Auth {
                msg: None,
                waits: false
            })
        );
        // Leaving takes it back.
        screen.process(b"\x1b]7501;state=clear\x07");
        assert_eq!(screen.signals().status, None);
        screen.note_status_probe();
        assert!(screen.signals().probed);
    }

    /// A status line redrawn in place the way agents do it: back to its row, then only the
    /// changed cells, placed by cursor moves.
    fn tick(n: u32) -> Vec<u8> {
        format!("\x1b[4A\x1b[16G{:>2}s\x1b[4B\r", n % 60).into_bytes()
    }

    fn drawn(bytes: &[u8], cols: u16, rows: u16) -> String {
        let mut viewer = Screen::new(cols, rows);
        viewer.process(bytes);
        viewer.text()
    }

    /// The bug (tiles almost empty after a long run or an app restart): the raw tail of a long
    /// run holds only the partial redraws, which on an empty terminal leave fragments. The
    /// snapshot draws the whole screen.
    #[test]
    fn a_late_viewer_gets_the_whole_screen_not_the_last_partial_redraws() {
        let mut worker = Screen::new(60, 12);
        let mut raw = Vec::new();
        let mut feed = |bytes: &[u8], screen: &mut Screen| {
            raw.extend_from_slice(bytes);
            screen.process(bytes);
        };
        feed(b"\x1b[1m> Fix the preview\x1b[m\r\n\r\n", &mut worker);
        feed(b"* Whisking... ( 0s)\r\n\r\n> \r\n\r\n", &mut worker);
        for n in 1..20_000 {
            feed(&tick(n), &mut worker);
        }
        let tail = &raw[raw.len() - 4096..];
        let from_tail = drawn(tail, 60, 12);
        assert!(!from_tail.contains("Whisking"), "{from_tail}");
        assert!(!from_tail.contains("Fix the preview"), "{from_tail}");

        let from_snapshot = drawn(&worker.snapshot(), 60, 12);
        assert_eq!(from_snapshot, worker.text());
        assert!(
            from_snapshot.contains("> Fix the preview"),
            "{from_snapshot}"
        );
        assert!(
            from_snapshot.contains("* Whisking... (19s)"),
            "{from_snapshot}"
        );
    }

    /// Cursor, colours and input modes come along; the viewer goes on from the snapshot with
    /// the live output exactly as the worker's own terminal does.
    #[test]
    fn live_output_after_the_snapshot_lands_where_it_belongs() {
        let mut worker = Screen::new(40, 6);
        worker.process(b"\x1b[?2004h\x1b[31mred\x1b[m line\r\n* Working ( 0s)\r\n> ");
        let mut viewer = Screen::new(40, 6);
        viewer.process(&worker.snapshot());
        let more = b"\x1b[1A\x1b[12G 7s\x1b[1B\r> typed";
        worker.process(more);
        viewer.process(more);
        assert_eq!(viewer.text(), worker.text());
        assert!(
            viewer.text().contains("* Working ( 7s)"),
            "{}",
            viewer.text()
        );
        assert_eq!(
            viewer.parser.screen().cursor_position(),
            worker.parser.screen().cursor_position()
        );
        assert!(viewer.parser.screen().bracketed_paste());
        let red = viewer.parser.screen().cell(0, 0).unwrap();
        assert_eq!(red.fgcolor(), vt100::Color::Idx(1));
    }

    /// The lines that scrolled off come first, so the session view can scroll back to them.
    #[test]
    fn scrolled_off_lines_come_before_the_screen() {
        let mut worker = Screen::new(30, 4);
        for n in 0..10 {
            worker.process(format!("line {n}\r\n").as_bytes());
        }
        let mut viewer = Screen::new(30, 4);
        viewer.process(&worker.snapshot());
        assert_eq!(viewer.text(), worker.text());
        assert_eq!(viewer.parser.screen().scrollback_len(), 7);
        viewer.parser.screen_mut().set_scrollback(7);
        assert!(
            viewer.text().starts_with("line 0\nline 1"),
            "{}",
            viewer.text()
        );
    }

    /// The screen follows the terminal's size; a later viewer draws at that size.
    #[test]
    fn the_snapshot_is_drawn_for_the_current_size() {
        let mut worker = Screen::new(120, 40);
        worker.resize(50, 8);
        worker.resize(0, 3);
        assert_eq!(worker.size(), (50, 8));
        worker.process(b"\x1b[8;1H\x1b[2K* Whisking...\x1b[1;40Hcorner");
        let text = drawn(&worker.snapshot(), 50, 8);
        assert_eq!(text, worker.text());
        assert!(
            text.starts_with(&format!("{}corner", " ".repeat(39))),
            "{text}"
        );
        assert!(text.ends_with("* Whisking..."), "{text}");
    }

    /// Full-screen programs stay on the alternate screen; an empty terminal has nothing to send.
    #[test]
    fn the_alternate_screen_and_an_empty_terminal() {
        assert!(Screen::new(20, 5).snapshot().is_empty());
        let mut worker = Screen::new(20, 5);
        worker.process(b"\x1b[?1049h\x1b[3;3Hmenu");
        let mut viewer = Screen::new(20, 5);
        viewer.process(&worker.snapshot());
        assert!(viewer.parser.screen().alternate_screen());
        assert_eq!(viewer.text(), worker.text());
    }

    /// Wide characters, true colour and the agents' symbols keep their cells, on the screen and
    /// in the lines above it.
    #[test]
    fn wide_symbols_and_colours_keep_their_cells() {
        let mut worker = Screen::new(60, 12);
        for n in 0..30 {
            let line = format!("\x1b[38;2;200;100;0m⏺ line {n}\x1b[m 日本 ✻ done\r\n");
            worker.process(line.as_bytes());
        }
        worker.process("✻ Whisking… ( 0s · ↓ 1.2k tokens)\r\n> ".as_bytes());
        let mut viewer = Screen::new(60, 12);
        viewer.process(&worker.snapshot());
        assert_eq!(viewer.text(), worker.text());
        let screen = viewer.parser.screen();
        assert_eq!(screen.cursor_position(), (11, 2));
        assert_eq!(
            screen.cell(0, 0).unwrap().fgcolor(),
            vt100::Color::Rgb(200, 100, 0)
        );
        assert!(screen.cell(0, 10).unwrap().is_wide());
        assert_eq!(screen.scrollback_len(), 20);
    }
}

/// Recorded agent terminals replayed through the screen (#905): the idle prompt of two coding
/// agents at a first size, then resized twice, as the session view does when it opens and when
/// the window changes. Each fixture line is `{"size":[cols,rows]}` or `{"out":"<base64>"}`; the
/// recordings had personal paths replaced by text of the same width and the notifications to the
/// hosting terminal removed.
#[cfg(test)]
mod replay {
    use super::*;
    use base64::Engine as _;

    enum Step {
        Out(Vec<u8>),
        Size(u16, u16),
    }

    const CLAUDE: &str = include_str!("screen_fixtures/claude-idle.jsonl");
    const CODEX: &str = include_str!("screen_fixtures/codex-idle.jsonl");

    fn steps(fixture: &str) -> Vec<Step> {
        fixture
            .lines()
            .map(|line| {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                if let Some(size) = v.get("size") {
                    let n = |i: usize| u16::try_from(size[i].as_u64().unwrap()).unwrap();
                    Step::Size(n(0), n(1))
                } else {
                    let data = v["out"].as_str().unwrap();
                    Step::Out(
                        base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .unwrap(),
                    )
                }
            })
            .collect()
    }

    fn apply(screen: &mut Screen, steps: &[Step]) {
        for step in steps {
            match step {
                Step::Out(bytes) => screen.process(bytes),
                Step::Size(cols, rows) => screen.resize(*cols, *rows),
            }
        }
    }

    /// The worker's screen: every size change at its place in the output.
    fn worker(steps: &[Step]) -> Screen {
        let mut screen = Screen::new(80, 24);
        apply(&mut screen, steps);
        screen
    }

    fn fixtures() -> [(&'static str, Vec<Step>); 2] {
        [("claude", steps(CLAUDE)), ("codex", steps(CODEX))]
    }

    /// A viewer that attaches at any point, starts with the snapshot and then follows the
    /// stream, size changes in order, ends with exactly the worker's screen.
    #[test]
    fn a_viewer_following_the_ordered_stream_matches_the_worker() {
        for (name, all) in fixtures() {
            let expected = worker(&all).text();
            assert!(!expected.trim().is_empty(), "{name}");
            for at in 0..all.len() {
                let start = worker(&all[..at]);
                let (cols, rows) = start.size();
                let mut viewer = Screen::new(cols, rows);
                viewer.process(&start.snapshot());
                apply(&mut viewer, &all[at..]);
                assert_eq!(viewer.text(), expected, "{name}, attached at step {at}");
            }
        }
    }

    /// What a viewer that fitted itself and ignored the worker's size draws: the grid two
    /// columns narrower than the worker's, the same output.
    fn narrow(all: &[Step]) -> Screen {
        let (cols, rows) = worker(all).size();
        let mut narrow = Screen::new(cols - 2, rows);
        for step in all {
            if let Step::Out(bytes) = step {
                narrow.process(bytes);
            }
        }
        narrow
    }

    /// The bug, as it showed: with a grid narrower than the worker's, the full-width rule of
    /// the prompt box wraps, and the status line runs into it; the worker's own screen has every
    /// rule on a row of its own.
    #[test]
    fn a_viewer_narrower_than_the_worker_runs_the_status_line_into_the_rule() {
        let all = steps(CLAUDE);
        let merged = |text: &str| {
            text.lines()
                .any(|line| line.contains('─') && line.contains("auto mode"))
        };
        let truth = worker(&all).text();
        assert!(!merged(&truth), "{truth}");
        assert!(
            truth
                .lines()
                .filter(|line| line.contains('─'))
                .all(|line| line.trim().chars().all(|c| c == '─')),
            "{truth}"
        );
        let broken = narrow(&all).text();
        assert!(merged(&broken), "{broken}");
    }

    /// The same for a prompt without rules: the screen scrolls (the prompt is no longer on the
    /// row the agent put it on) and the right-aligned notice loses its end.
    #[test]
    fn a_viewer_narrower_than_the_worker_shifts_the_prompt_and_cuts_the_notice() {
        let all = steps(CODEX);
        let row = |text: &str, what: &str| text.lines().position(|line| line.contains(what));
        let truth = worker(&all).text();
        let broken = narrow(&all).text();
        assert!(truth.contains("/status\n"), "{truth}");
        assert!(!broken.contains("/status\n"), "{broken}");
        let prompt = row(&truth, "Ask Codex").unwrap();
        let shifted = row(&broken, "Ask Codex").unwrap();
        assert!(shifted < prompt, "{prompt} {shifted}\n{broken}");
    }

    /// Box drawing and wide symbols come through whole: no replacement characters, and the
    /// rules of the prompt box fill their rows without a broken cell.
    #[test]
    fn the_idle_prompt_has_whole_characters_and_unbroken_rules() {
        for (name, all) in fixtures() {
            let text = worker(&all).rows_text();
            assert!(
                !worker(&all).text().lines().any(|l| l.starts_with("■ You")),
                "the screen's rows run on into each other, as on the worker machine"
            );
            assert!(!text.contains('\u{fffd}'), "{name}:\n{text}");
        }
        let claude = worker(&steps(CLAUDE));
        let (cols, _) = claude.size();
        let text = claude.text();
        let rules = text
            .lines()
            .filter(|line| line.chars().filter(|c| *c == '─').count() == usize::from(cols))
            .count();
        assert!(rules >= 2, "the prompt box has its rules:\n{text}");
        // The prompt shows once, not again in a wrapped row.
        assert_eq!(text.matches('❯').count(), 1, "{text}");
    }

    /// The questions in the recorded start of both agents are found even when the output
    /// arrives in small pieces, and taking them out changes nothing the screen draws.
    #[test]
    fn the_recorded_questions_are_taken_out_without_changing_the_screen() {
        use crate::terminal_queries::{Part, Queries, Query, Slot};
        for (name, all) in fixtures() {
            let mut queries = Queries::new();
            let mut asked = Vec::new();
            let mut kept = Vec::new();
            for step in &all {
                match step {
                    Step::Out(bytes) => {
                        for piece in bytes.chunks(5) {
                            for part in queries.split(piece) {
                                match part {
                                    Part::Output(out) => kept.push(Step::Out(out)),
                                    Part::Query(q) => asked.push(q),
                                }
                            }
                        }
                    }
                    Step::Size(c, r) => kept.push(Step::Size(*c, *r)),
                }
            }
            assert!(
                asked.contains(&Query::PrimaryAttributes),
                "{name}: {asked:?}"
            );
            if name == "codex" {
                assert!(
                    asked.contains(&Query::Cursor { private: false }),
                    "{asked:?}"
                );
                let background = Query::Colours {
                    slots: vec![Slot::Background],
                    bel: false,
                };
                assert!(asked.contains(&background), "{asked:?}");
            }
            assert_eq!(worker(&kept).text(), worker(&all).text(), "{name}");
        }
    }

    /// The recorded screen of a Codex resolver that sat at its usage-limit notice on a Windows
    /// worker machine for 45 minutes while it read "working" (personal paths replaced): the
    /// screen the supervisor reads holds the notice, and its reset reads in the machine's zone.
    #[test]
    fn the_limit_notice_of_a_recorded_codex_screen_is_found() {
        use gitoodo_core::agent::{AgentKind, limit_notice};
        let all = steps(include_str!("screen_fixtures/codex-limit.jsonl"));
        let text = worker(&all).rows_text();
        assert!(
            !worker(&all).text().lines().any(|l| l.starts_with("■ You")),
            "the screen's rows run on into each other, as on the worker machine"
        );
        let now = 1_795_165_200; // 2026-11-20T09:00:00Z
        let tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
        let notice = limit_notice::find(AgentKind::Codex, &text, now, &tz).expect("notice");
        // Nov 24th, 2026 2:39 PM at UTC+1.
        assert_eq!(notice.until, Some(1_795_527_540));
        assert!(
            notice.line.contains("try again at Nov 24th, 2026 2:39 PM"),
            "{}",
            notice.line
        );
        // Gemini CLI's words are not on it.
        assert!(limit_notice::find(AgentKind::Gemini, &text, now, &tz).is_none());
    }

    /// The raw output of a fixture, for the byte tail a prompt check reads first.
    fn bytes(all: &[Step]) -> Vec<u8> {
        all.iter()
            .filter_map(|s| match s {
                Step::Out(b) => Some(b.clone()),
                Step::Size(..) => None,
            })
            .flatten()
            .collect()
    }

    /// Real screens of the Windows worker machine (its console drawing for a terminal of
    /// 190x36): Claude Code's folder trust dialog is found as the prompt it is, from the rows
    /// and from the output; Codex's line about its background terminal counts as background
    /// work read row by row; no prompt is found where none is.
    #[test]
    fn prompts_and_background_work_are_read_off_recorded_windows_screens() {
        use gitoodo_core::stall::{StallCause, background_work, blocking_prompt};
        let trust = steps(include_str!("screen_fixtures/claude-trust-windows.jsonl"));
        let rows = worker(&trust).rows_text();
        assert_eq!(blocking_prompt(&rows), Some(StallCause::TrustPrompt));
        assert_eq!(
            crate::dispatcher::prompt_on(&[], &rows),
            Some(StallCause::TrustPrompt)
        );
        assert_eq!(
            crate::dispatcher::prompt_on(&bytes(&trust), ""),
            Some(StallCause::TrustPrompt)
        );
        let codex = steps(include_str!("screen_fixtures/codex-limit.jsonl"));
        let rows = worker(&codex).rows_text();
        assert!(background_work(&rows), "{rows}");
        assert_eq!(crate::dispatcher::prompt_on(&bytes(&codex), &rows), None);
        // The rows padded to the full width are blank at their ends; the prompt stays in reach.
        let padded: String = worker(&trust)
            .rows_text()
            .lines()
            .map(|l| format!("{l:<190}\n"))
            .chain(std::iter::repeat_n(format!("{:190}\n", ""), 30))
            .collect();
        assert_eq!(blocking_prompt(&padded), Some(StallCause::TrustPrompt));
    }

    /// Claude Code on the Windows worker machine at its weekly limit with a spent monthly
    /// budget: its notice and the dialog it opens; the login waits for the reset it names.
    #[test]
    fn a_recorded_claude_limit_on_windows_is_found_with_its_reset() {
        use gitoodo_core::agent::{AgentKind, limit_notice};
        let all = steps(include_str!("screen_fixtures/claude-limit-windows.jsonl"));
        let rows = worker(&all).rows_text();
        let now = 1_795_165_200; // 2026-11-20T09:00:00Z
        let tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
        let notice = limit_notice::find(AgentKind::ClaudeCode, &rows, now, &tz)
            .unwrap_or_else(|| panic!("{rows}"));
        // Nov 22, 7am Europe/Berlin.
        assert_eq!(notice.until, Some(1_795_327_200), "{}", notice.line);
    }
}
