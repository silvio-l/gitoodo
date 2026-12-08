//! Typing a line into a worker's agent and sending it off, the one way every caller does it:
//! reminders, "continue" after a usage limit, cleanup reminders, instructions from the overview
//! (also to every session at once), pause and resume.
//!
//! The text goes in first, the Enter on its own after [`SUBMIT_DELAY`]: an agent that reads a
//! long, fast burst of keys as a paste takes an Enter inside it as part of the paste, and the
//! line stays in its input box unsent. A look at the screen afterwards checks that the input box
//! no longer holds the line, and presses Enter again if it does ([`RETRIES`] times, waiting
//! longer each time).
//!
//! A Gitoodo line that still sits unsent in the input box from earlier (an older build pressed
//! its Enter inside the paste, or every retry failed) is sent off on its own: at the agent's
//! next turn end and once after a dispatcher took the worker over ([`submit_stale`]), and before
//! any new line is typed on top of it ([`type_line`]). Only Gitoodo's own lines are recognised,
//! by their known starts ([`own_line`]); what a person typed is never touched.

use crate::pty_host::PtyWorker;
use gitoodo_core::agent::AgentKind;
use std::sync::Arc;
use std::time::Duration;

/// Pause between a line's text and its Enter: an agent that reads a burst of keys as a paste
/// would otherwise take the Enter as a line break inside it.
pub(crate) const SUBMIT_DELAY: Duration = Duration::from_millis(250);
/// First wait after the Enter before the screen is read; doubles with every retry.
pub(crate) const CHECK_DELAY: Duration = Duration::from_secs(1);
/// Extra Enters for a line that still sits in the input box.
pub(crate) const RETRIES: u32 = 2;
/// Leading characters (whitespace left out) of a line that identify it in the input box.
const HEAD_CHARS: usize = 24;

/// What sending a line needs of a worker: keys in, its screen out.
pub(crate) trait Terminal: Send + Sync + 'static {
    /// Keys for the agent.
    ///
    /// # Errors
    /// The terminal is closed.
    fn write_input(&self, bytes: &[u8]) -> std::io::Result<()>;
    /// The text its terminal shows now, row by row.
    fn screen_text(&self) -> String;
}

impl Terminal for PtyWorker {
    fn write_input(&self, bytes: &[u8]) -> std::io::Result<()> {
        Self::write_input(self, bytes)
    }
    fn screen_text(&self) -> String {
        Self::screen_text(self)
    }
}

/// How a line's sending ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Submitted {
    /// The input box no longer holds it (after this many extra Enters).
    Sent { retries: u32 },
    /// Still in the input box after every retry, or the terminal closed.
    Stuck,
}

/// Types `line` into the worker of `issue` and sends it off: the text now (one bracketed paste
/// for Codex, `typed_line::keys`), the Enter on its own after [`SUBMIT_DELAY`] and its check in
/// the background ([`submit`]). Only the text's write can fail here.
///
/// # Errors
/// The terminal is closed.
///
/// A Gitoodo line left unsent in the input box ([`own_line`]) gets its Enter first, so the new
/// line is not glued to it; the new text follows after [`CHECK_DELAY`]. Never while a person
/// left text there (`typed_line::pending`): the caller does not type then anyway.
pub(crate) fn type_line<T: Terminal>(
    worker: &Arc<T>,
    agent: impl Into<Option<AgentKind>>,
    issue: &str,
    line: &str,
) -> std::io::Result<()> {
    let keys = crate::typed_line::keys(agent.into(), line);
    let stale = !crate::typed_line::pending(issue) && own_line(&worker.screen_text()).is_some();
    if stale {
        worker.write_input(b"\r")?;
        tracing::info!(
            event = "dispatch.stale_line_submitted",
            issue,
            "an unsent Gitoodo line in the input box goes off before the new one"
        );
    } else {
        worker.write_input(&keys)?;
    }
    let (worker, issue, line) = (Arc::clone(worker), issue.to_owned(), line.to_owned());
    std::thread::spawn(move || {
        if stale {
            std::thread::sleep(CHECK_DELAY);
            if let Err(e) = worker.write_input(&keys) {
                tracing::warn!(event = "dispatch.submit_failed", issue, error = %e, "a line could not be typed");
                return;
            }
        }
        submit(&*worker, &issue, &line, std::thread::sleep);
    });
    Ok(())
}

/// Sends off a Gitoodo line that sits unsent in the input box of the worker of `issue`
/// ([`own_line`]): the Enter through [`submit`], with its look at the screen and its retries.
/// The caller asks only while the agent sits idle at its prompt. Nothing happens while a person
/// left text in the input line (`typed_line::pending`) or when the box holds anything else.
/// `true` when the Enter goes off.
pub(crate) fn submit_stale<T: Terminal>(worker: &Arc<T>, issue: &str) -> bool {
    if crate::typed_line::pending(issue) {
        return false;
    }
    let Some(line) = own_line(&worker.screen_text()) else {
        return false;
    };
    tracing::info!(
        event = "dispatch.stale_line_submitted",
        issue,
        "a Gitoodo line sat unsent in the idle agent's input box; Enter"
    );
    let (worker, issue) = (Arc::clone(worker), issue.to_owned());
    std::thread::spawn(move || submit(&*worker, &issue, line, std::thread::sleep));
    true
}

/// The Enter for a `line` typed already, after [`SUBMIT_DELAY`]; then, while the screen still
/// shows the line in the input box ([`holds_line`]), up to [`RETRIES`] more, each after a
/// longer wait. `sleep` waits (tests pass a stub).
pub(crate) fn submit<T: Terminal + ?Sized>(
    worker: &T,
    issue: &str,
    line: &str,
    mut sleep: impl FnMut(Duration),
) -> Submitted {
    sleep(SUBMIT_DELAY);
    let mut wait = CHECK_DELAY;
    let mut retries = 0;
    loop {
        if let Err(e) = worker.write_input(b"\r") {
            tracing::warn!(event = "dispatch.submit_failed", issue, error = %e, "the Enter for a typed line could not be sent");
            return Submitted::Stuck;
        }
        sleep(wait);
        if !holds_line(&worker.screen_text(), line) {
            return Submitted::Sent { retries };
        }
        if retries == RETRIES {
            tracing::warn!(
                event = "dispatch.submit_failed",
                issue,
                retries,
                "a typed line still sits unsent in the agent's input box"
            );
            return Submitted::Stuck;
        }
        retries += 1;
        tracing::info!(
            event = "dispatch.submit_retry",
            issue,
            attempt = retries,
            "the typed line is still in the input box; Enter again"
        );
        wait = wait.saturating_mul(2);
    }
}

/// A row that starts an agent's input line: its prompt mark, maybe inside a box.
fn prompt_row(row: &str) -> bool {
    let rest = row.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '┃'));
    rest.starts_with(['❯', '›', '>'])
}

/// A row that closes an input box: nothing but a border.
fn border_row(row: &str) -> bool {
    let row = row.trim();
    !row.is_empty()
        && row
            .chars()
            .all(|c| matches!(c, '─' | '━' | '╰' | '╯' | '└' | '┘' | '▔' | '▁'))
}

/// What the agent's input box on `screen` holds, squashed (no whitespace, no box border,
/// lowercase): the rows from the last prompt mark down to the box's border, the mark itself
/// left out. `None` without a prompt mark (a plain shell).
fn input_box(screen: &str) -> Option<String> {
    let rows: Vec<&str> = screen.lines().collect();
    let at = rows.iter().rposition(|row| prompt_row(row))?;
    let first = rows[at]
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '┃'))
        .trim_start_matches(['❯', '›', '>']);
    Some(
        std::iter::once(first)
            .chain(
                rows[at + 1..]
                    .iter()
                    .copied()
                    .take_while(|row| !border_row(row)),
            )
            .map(squash)
            .collect(),
    )
}

/// `text` without whitespace and box borders, in lowercase: how it compares with an input box
/// whose rows wrap anywhere.
fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '│' | '┃'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the agent's input box on `screen` still holds `line` unsent: the rows from the last
/// prompt mark down to the box's border contain the line's start, or a collapsed paste
/// ("[Pasted text #1]"). A sent line sits above the input box in the conversation, so the last
/// prompt mark is the empty input line then.
pub(crate) fn holds_line(screen: &str, line: &str) -> bool {
    let Some(input) = input_box(screen) else {
        return false;
    };
    let head: String = squash(line).chars().take(HEAD_CHARS).collect();
    input.contains("[pastedtext") || (!head.is_empty() && input.contains(&head))
}

/// How Gitoodo's own lines into a worker start: the reminders after a turn without a result
/// (local and satellite), the one about a named but unrecorded dependency, the build-output
/// reminders. Pause and resume are left out: whether they still apply depends on the pause the
/// person set since, and a stale one sent late could pause a resumed worker.
const OWN_STARTS: [&str; 5] = [
    "Gitoodo: your turn ended without a result",
    "Gitoodo: you named #",
    "Gitoodo: your worktree holds",
    // Incremental caches removed (#1418), and an older build's line about a waiting worker.
    "Gitoodo: the disk ran low",
    "Gitoodo: while you were waiting, Gitoodo removed",
];

/// The Gitoodo line the agent's input box on `screen` holds unsent, if any: the box starts with
/// one of [`OWN_STARTS`], or holds nothing but `continue` (after a usage limit). Text of a
/// person, a collapsed paste and an empty box are `None`.
pub(crate) fn own_line(screen: &str) -> Option<&'static str> {
    let input = input_box(screen)?;
    if input == crate::dispatcher::CONTINUE_LINE {
        return Some(crate::dispatcher::CONTINUE_LINE);
    }
    OWN_STARTS
        .into_iter()
        .find(|start| input.starts_with(&squash(start)))
}

/// callamingo #293 as it looked in production: an older build's reminder sat unsent in Claude
/// Code's input box, its Enter taken as a line break, the cursor on the empty row below it.
/// `busy`: the agent works on a turn of its own meanwhile (its spinner above the box).
#[cfg(test)]
pub(crate) fn stale_screen(busy: bool) -> String {
    let above = if busy {
        "✻ Gitifying… (6m 18s · ↓ 4.2k tokens · esc to interrupt)"
    } else {
        "✻ Baked for 6m 18s"
    };
    format!(
        "⏺ The compile and test are still running in the background.\n\n{above}\n\n\
         ────────────────────────────────────────────────────────────\n\
         ❯\u{a0}Gitoodo: your turn ended without a result for this issue.\n\
         \x20 Finish it in one of these ways: deliver with `gitoodo worker\n\
         \x20 pr`; if a human must decide, run `gitoodo ask`; if it is too\n\
         \x20 big for one run, split it with `gitoodo worker split`; if\n\
         \x20 other issues must land first, run `gitoodo worker blocked\n\
         \x20 --on #N --reason \"why\"`. If you are still working, go on.\n\
         \x20 \n\
         ────────────────────────────────────────────────────────────\n\
         \x20 ⏵⏵ bypass permissions on (shift+tab to cycle) · 2 shells\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A worker that records every write and shows the screens it is given, one per look.
    #[derive(Default)]
    struct Fake {
        writes: Mutex<Vec<Vec<u8>>>,
        screens: Mutex<Vec<String>>,
    }

    impl Terminal for Fake {
        fn write_input(&self, bytes: &[u8]) -> std::io::Result<()> {
            self.writes.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }
        fn screen_text(&self) -> String {
            let mut screens = self.screens.lock().unwrap();
            if screens.len() > 1 {
                screens.remove(0)
            } else {
                screens.first().cloned().unwrap_or_default()
            }
        }
    }

    impl Fake {
        fn showing(screens: &[String]) -> Self {
            Self {
                writes: Mutex::default(),
                screens: Mutex::new(screens.to_vec()),
            }
        }
        fn writes(&self) -> Vec<Vec<u8>> {
            self.writes.lock().unwrap().clone()
        }
    }

    const LINE: &str = crate::dispatcher::NUDGE_LINE;

    /// Claude Code's screen with `input` in its input box.
    fn claude(input: &str) -> String {
        format!(
            "⏺ The compile and test are still running in the background.\n\n\
             ✻ Baked for 7m 34s · done 9:54 PM · 2 shells still running\n\n\
             ────────────────────────────────────────\n\
             ❯\u{a0}{input}\n\
             ────────────────────────────────────────\n\
             \x20 ⏵⏵ bypass permissions on · 2 shells\n"
        )
    }

    /// The production bug: Claude Code took the line with its Enter in one burst as a paste. The
    /// text and the Enter now go as separate writes, the Enter after the pause.
    #[test]
    fn the_text_and_the_enter_are_separate_writes_for_every_agent() {
        for agent in [AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Gemini] {
            let fake = Arc::new(Fake::showing(&[claude("")]));
            type_line(&fake, agent, "a/o/r#293", LINE).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while fake.writes().len() < 2 && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let writes = fake.writes();
            assert_eq!(writes.len(), 2, "{agent:?}");
            assert_eq!(
                writes[0],
                crate::typed_line::keys(Some(agent), LINE),
                "{agent:?}"
            );
            assert!(!writes[0].contains(&b'\r'), "{agent:?}");
            assert_eq!(writes[1], b"\r", "{agent:?}");
        }
    }

    #[test]
    fn a_sent_line_is_not_entered_again() {
        let fake = Fake::showing(&[claude("")]);
        let mut slept = Vec::new();
        assert_eq!(
            submit(&fake, "a/o/r#1", LINE, |d| slept.push(d)),
            Submitted::Sent { retries: 0 }
        );
        assert_eq!(fake.writes(), vec![b"\r".to_vec()]);
        assert_eq!(slept, vec![SUBMIT_DELAY, CHECK_DELAY]);
    }

    /// The line still in the input box gets another Enter, after a longer wait each time, until
    /// it is gone.
    #[test]
    fn a_line_left_in_the_input_box_is_entered_again_until_it_is_gone() {
        let stuck = claude(LINE);
        let fake = Fake::showing(&[stuck.clone(), claude("")]);
        let mut slept = Vec::new();
        assert_eq!(
            submit(&fake, "a/o/r#1", LINE, |d| slept.push(d)),
            Submitted::Sent { retries: 1 }
        );
        assert_eq!(fake.writes(), vec![b"\r".to_vec(), b"\r".to_vec()]);
        assert_eq!(slept, vec![SUBMIT_DELAY, CHECK_DELAY, CHECK_DELAY * 2]);

        let fake = Fake::showing(&[stuck]);
        let lines = gitoodo_core::logging::capture_json("dispatcher", || {
            assert_eq!(submit(&fake, "a/o/r#1", LINE, |_| {}), Submitted::Stuck);
        });
        assert_eq!(fake.writes().len(), 1 + RETRIES as usize);
        let events: Vec<&str> = lines.iter().filter_map(|l| l["event"].as_str()).collect();
        assert_eq!(
            events,
            [
                "dispatch.submit_retry",
                "dispatch.submit_retry",
                "dispatch.submit_failed"
            ]
        );
    }

    #[test]
    fn the_input_box_is_read_off_the_last_prompt_mark() {
        // Wrapped over several rows, and as a collapsed paste.
        let wrapped = claude(&format!("{}\n  {}", &LINE[..30], &LINE[30..60]));
        assert!(holds_line(&wrapped, LINE));
        assert!(holds_line(&claude("[Pasted text #1 +3 lines]"), LINE));
        // Sent: in the conversation above, the input box below it empty.
        let sent = format!(
            "❯ {LINE}\n\n✻ Thundering… (esc to interrupt)\n{}",
            claude("")
        );
        assert!(!holds_line(&sent, LINE));
        // Codex's composer, Gemini's boxed prompt.
        assert!(holds_line(&format!("› {LINE}\n\n  ? for shortcuts"), LINE));
        assert!(holds_line("╭──╮\n│ > continue │\n╰──╯", "continue"));
        assert!(!holds_line(
            "╭──╮\n│ >   Type your message │\n╰──╯",
            "continue"
        ));
        // No input box (a plain shell): nothing to retry.
        assert!(!holds_line(&format!("$ {LINE}"), LINE));
        // Placeholder text is not the line.
        assert!(!holds_line(&claude("Try \"fix lint errors\""), LINE));
    }

    /// The production screen of callamingo #293 holds Gitoodo's own reminder, busy or idle;
    /// every line Gitoodo types is recognised by its start, a person's text never.
    #[test]
    fn own_lines_are_told_apart_from_a_persons_text() {
        let reminder = Some("Gitoodo: your turn ended without a result");
        assert_eq!(own_line(&stale_screen(false)), reminder);
        assert_eq!(own_line(&stale_screen(true)), reminder);
        let own = [
            crate::dispatcher::NUDGE_LINE.to_owned(),
            crate::dispatcher::blocked_nudge(1789),
            gitoodo_core::hygiene::nudge::reminder(
                12 << 30,
                &["target".to_owned()],
                gitoodo_core::hygiene::nudge::Why::DiskLow,
            ),
            gitoodo_core::hygiene::nudge::cleared(12 << 30, &["target".to_owned()]),
            gitoodo_core::hygiene::nudge::trimmed(3 << 30),
            gitoodo_core::hygiene::nudge::trimmed_large(3 << 30),
            crate::dispatcher::CONTINUE_LINE.to_owned(),
        ];
        for line in &own {
            assert!(own_line(&claude(line)).is_some(), "{line}");
            // Wrapped anywhere, and with the cursor on an empty row below it.
            let wrapped = format!("{}\n  {}\n  ", &line[..5], &line[5..]);
            assert!(own_line(&claude(&wrapped)).is_some(), "{line}");
        }
        for person in [
            "",
            "please also fix the flaky test",
            "continue with the docs, then open the PR",
            "[Pasted text #1 +3 lines]",
            "Try \"fix lint errors\"",
            "why did Gitoodo: your turn ended without a result appear?",
            gitoodo_core::dispatcher_rpc::HOLD_INSTRUCTION,
            gitoodo_core::dispatcher_rpc::RESUME_INSTRUCTION,
        ] {
            assert_eq!(own_line(&claude(person)), None, "{person}");
        }
        // Sent: in the conversation above, the input box below it empty.
        let sent = format!(
            "❯ {LINE}\n\n✻ Thundering… (esc to interrupt)\n{}",
            claude("")
        );
        assert_eq!(own_line(&sent), None);
        assert_eq!(own_line(&format!("$ {LINE}")), None);
    }

    /// Waits until `fake` saw `n` writes (the Enter goes from a thread of its own).
    fn writes_after(fake: &Fake, n: usize) -> Vec<Vec<u8>> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while fake.writes().len() < n && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        fake.writes()
    }

    /// The stale line of the production screen gets its Enter, logged; a box with a person's
    /// text, or with the stale line while a person left text in it, gets nothing.
    #[test]
    fn a_stale_own_line_is_sent_a_persons_text_never() {
        let fake = Arc::new(Fake::showing(&[stale_screen(false), claude("")]));
        let lines = gitoodo_core::logging::capture_json("dispatcher", || {
            assert!(submit_stale(&fake, "stale/o/r#293"));
        });
        assert!(
            lines
                .iter()
                .any(|l| l["event"] == "dispatch.stale_line_submitted"),
            "{lines:?}"
        );
        assert_eq!(writes_after(&fake, 1), vec![b"\r".to_vec()]);

        let fake = Arc::new(Fake::showing(&[claude("please also fix the flaky test")]));
        assert!(!submit_stale(&fake, "stale/o/r#294"));
        let issue = "stale/o/r#295";
        crate::typed_line::note(issue, b"and the docs");
        let fake = Arc::new(Fake::showing(&[stale_screen(false)]));
        assert!(!submit_stale(&fake, issue));
        crate::typed_line::clear(issue);
        std::thread::sleep(SUBMIT_DELAY * 2);
        assert!(fake.writes().is_empty());
    }

    /// A new line typed on top of a stale own line is not glued to it: the stale line's Enter
    /// first, then the new text, then its own Enter.
    #[test]
    fn a_new_line_is_not_glued_to_a_stale_one() {
        let fake = Arc::new(Fake::showing(&[stale_screen(false), claude("")]));
        type_line(&fake, AgentKind::ClaudeCode, "stale/o/r#296", "continue").unwrap();
        assert_eq!(
            writes_after(&fake, 3),
            vec![b"\r".to_vec(), b"continue".to_vec(), b"\r".to_vec()]
        );
        // A person's half line stays: no Enter for it (the callers refuse to type then).
        let issue = "stale/o/r#297";
        crate::typed_line::note(issue, b"x");
        let fake = Arc::new(Fake::showing(&[stale_screen(false)]));
        type_line(&fake, AgentKind::ClaudeCode, issue, "continue").unwrap();
        crate::typed_line::clear(issue);
        assert_eq!(fake.writes()[0], b"continue".to_vec());
    }
}
