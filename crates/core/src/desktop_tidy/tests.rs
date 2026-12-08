use super::*;
use crate::desktop_turn::{HOLD_SECS, OWN, take};
use std::cell::RefCell;

/// A desktop whose apps a test sets; it answers `list-apps` and `close-app` like Agent Desktop
/// and records every command.
#[derive(Default)]
struct Fake {
    apps: RefCell<Vec<(String, String)>>,
    /// Names whose graceful close fails (an open dialog).
    stubborn: Vec<String>,
    /// `list-apps` fails (no desktop session).
    blind: bool,
    log: RefCell<Vec<String>>,
}

impl Fake {
    fn with(apps: &[(&str, &str)]) -> Self {
        let fake = Self::default();
        fake.set(apps);
        fake
    }

    fn set(&self, apps: &[(&str, &str)]) {
        *self.apps.borrow_mut() = apps
            .iter()
            .map(|(n, i)| ((*n).to_owned(), (*i).to_owned()))
            .collect();
    }

    fn run(&self, args: &[&str]) -> Option<Vec<u8>> {
        self.log.borrow_mut().push(args.join(" "));
        match args {
            ["list-apps"] if self.blind => None,
            ["list-apps"] => {
                let apps: Vec<_> = self
                    .apps
                    .borrow()
                    .iter()
                    .map(|(n, i)| serde_json::json!({"name": n, "pid": 1, "presentation": "foreground", "process_instance": i}))
                    .chain([serde_json::json!({"name": "helper", "pid": 2, "presentation": "background", "process_instance": "bg"})])
                    .collect();
                Some(
                    serde_json::to_vec(&serde_json::json!({"ok": true, "data": {"apps": apps}}))
                        .unwrap(),
                )
            }
            ["close-app", name, rest @ ..] => {
                let forced = rest == ["--force"];
                if !forced && self.stubborn.iter().any(|s| s == name) {
                    return Some(br#"{"ok":false,"error":{"code":"ACTION_FAILED"}}"#.to_vec());
                }
                self.apps.borrow_mut().retain(|(n, _)| n != name);
                Some(br#"{"ok":true}"#.to_vec())
            }
            _ => None,
        }
    }

    fn closes(&self) -> Vec<String> {
        self.log
            .borrow()
            .iter()
            .filter(|c| c.starts_with("close-app"))
            .cloned()
            .collect()
    }
}

const NOW: i64 = 1_000_000;

fn grant(state: &Path, session: &str, now: i64) {
    assert_eq!(
        take(state, OWN, session, "test", now, || None, 0).unwrap(),
        crate::desktop_turn::Turn::Granted
    );
}

fn start(state: &Path, fake: &Fake, session: &str, now: i64) -> Option<Outcome> {
    let previous = crate::desktop_turn::last_lease(state, OWN);
    grant(state, session, now);
    begin(
        state,
        OWN,
        session,
        previous.as_ref(),
        now,
        || None,
        &mut |a| fake.run(a),
    )
    .unwrap()
}

#[test]
fn only_apps_with_a_window_count() {
    let reply = br#"{"ok":true,"data":{"apps":[
        {"name":"Notepad.exe","pid":8,"presentation":"foreground","process_instance":"w:1"},
        {"name":"csd-power","pid":9,"presentation":"background","process_instance":"x:2"},
        {"name":"imagent","pid":10,"process_instance":"m:3"}]}}"#;
    assert_eq!(
        parse(reply),
        Some(vec![App {
            name: "Notepad.exe".into(),
            instance: "w:1".into()
        }])
    );
    assert_eq!(parse(br#"{"ok":false}"#), None);
    assert_eq!(parse(b"not json"), None);
}

#[test]
fn the_plan_closes_only_what_started_during_the_turn() {
    let before = Before {
        session: "s".into(),
        since: 0,
        instances: vec!["mail".into(), "term-old".into()],
    };
    let app = |name: &str, instance: &str| App {
        name: name.into(),
        instance: instance.into(),
    };
    let now = [
        app("Mail", "mail"),
        app("TextEdit", "te-1"),
        app("TextEdit", "te-2"),
        app("Terminal", "term-old"),
        app("Terminal", "term-new"),
        app("Finder", "finder-new"),
        app("Gitoodo", "gitoodo-new"),
    ];
    assert_eq!(
        plan(&before, &now),
        Plan {
            close: vec!["TextEdit".into()],
            left: vec!["Terminal".into()],
        }
    );
}

#[test]
fn giving_the_desktop_back_closes_the_apps_the_turn_opened() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[("Mail", "mail")]);
    assert_eq!(start(state, &fake, "repo#1", NOW), None);
    fake.set(&[("Mail", "mail"), ("Notes", "notes"), ("TextEdit", "te")]);
    let fake = Fake {
        stubborn: vec!["TextEdit".into()],
        ..fake
    };
    let (held, outcome) =
        finish(state, OWN, "repo#1", NOW + 5, || None, &mut |a| fake.run(a)).unwrap();
    assert!(held);
    let outcome = outcome.unwrap();
    assert_eq!(outcome.closed, ["Notes"]);
    assert_eq!(outcome.forced, ["TextEdit"]);
    assert_eq!(
        *fake.apps.borrow(),
        [("Mail".to_owned(), "mail".to_owned())]
    );
    assert!(load(state, OWN).is_none());
}

#[test]
fn input_of_a_person_after_the_last_command_keeps_everything_open() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[]);
    start(state, &fake, "repo#1", NOW);
    fake.set(&[("Notes", "n")]);
    // Someone typed 10 s ago; the worker's last command was at NOW, 60 s ago.
    let (held, outcome) = finish(state, OWN, "repo#1", NOW + 60, || Some(10), &mut |a| {
        fake.run(a)
    })
    .unwrap();
    assert!(held);
    assert_eq!(outcome, None);
    assert!(fake.closes().is_empty());
    assert!(load(state, OWN).is_none());
}

#[test]
fn a_turn_a_person_ended_closes_nothing_later() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[]);
    start(state, &fake, "repo#1", NOW);
    fake.set(&[("Notes", "n")]);
    // The person's input ends the turn at the next request (the lease is removed).
    let ended = take(state, OWN, "repo#2", "", NOW + 30, || Some(1), 30).unwrap();
    assert_eq!(ended, crate::desktop_turn::Turn::Person);
    let (held, outcome) = finish(state, OWN, "repo#1", NOW + 31, || None, &mut |a| {
        fake.run(a)
    })
    .unwrap();
    assert!(!held);
    assert_eq!(outcome, None);
    assert!(fake.closes().is_empty());
}

#[test]
fn the_next_session_closes_what_a_turn_that_ran_out_left() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[("Mail", "mail")]);
    start(state, &fake, "repo#1", NOW);
    fake.set(&[("Mail", "mail"), ("Calculator", "calc")]);
    let later = NOW + HOLD_SECS + 1;
    let outcome = start(state, &fake, "repo#2", later).unwrap();
    assert_eq!(outcome.closed, ["Calculator"]);
    let note = load(state, OWN).unwrap();
    assert_eq!(note.session, "repo#2");
    assert_eq!(note.instances, ["mail"]);
}

#[test]
fn the_sweep_waits_for_a_running_turn_and_tidies_one_that_ran_out() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[]);
    start(state, &fake, "repo#1", NOW);
    fake.set(&[("Preview", "p")]);
    assert_eq!(
        sweep(state, OWN, NOW + 60, || None, &mut |a| fake.run(a)).unwrap(),
        None
    );
    assert!(fake.closes().is_empty());
    let outcome = sweep(state, OWN, NOW + HOLD_SECS + 1, || None, &mut |a| {
        fake.run(a)
    })
    .unwrap()
    .unwrap();
    assert_eq!(outcome.closed, ["Preview"]);
    assert!(load(state, OWN).is_none());
}

#[test]
fn without_a_readable_desktop_nothing_is_noted_or_closed() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake {
        blind: true,
        ..Fake::default()
    };
    start(state, &fake, "repo#1", NOW);
    assert!(load(state, OWN).is_none());
    let (held, outcome) =
        finish(state, OWN, "repo#1", NOW + 5, || None, &mut |a| fake.run(a)).unwrap();
    assert!(held);
    assert_eq!(outcome, None);
    assert!(fake.closes().is_empty());
}

#[test]
fn later_commands_of_the_same_turn_keep_its_note() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let fake = Fake::with(&[("Mail", "mail")]);
    start(state, &fake, "repo#1", NOW);
    fake.set(&[("Mail", "mail"), ("TextEdit", "te")]);
    start(state, &fake, "repo#1", NOW + 10);
    assert_eq!(load(state, OWN).unwrap().instances, ["mail"]);
    assert_eq!(
        fake.log
            .borrow()
            .iter()
            .filter(|c| *c == "list-apps")
            .count(),
        1
    );
}
