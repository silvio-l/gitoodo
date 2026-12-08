//! A person's say on the optimisation's proposals: accepting a rule cut as this installation's
//! rule text (and its staleness when Gitoodo's own text changes), removing a change's entries,
//! and a note on an entry that the next run must answer.

use super::super::*;
use crate::memory::{Edit, Kind, MemoryError, NewEntry, Scope};
use crate::orchestration::brief::{self, Rules};

const RELEASE_CUT: &str = "Never touch milestones, releases or tags; they are the user's. Say so or ask with `gitoodo ask` if needed.";

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

fn add(store: &mut Store, text: &str, origin: Origin, pinned: bool) -> i64 {
    store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: text.into(),
            origin,
            status: Status::Active,
            pinned,
        })
        .unwrap()
        .id
}

fn answer(json: &str) -> Response {
    parse_response(json).unwrap()
}

/// One run with the release cut proposed.
fn cut_run(s: &mut Store) -> Run {
    let response = answer(&format!(
        r#"{{"cuts": [{{"rule": "release", "text": "{}", "reason": "fewer words"}}]}}"#,
        RELEASE_CUT
    ));
    s.submit_optimization(&response, &harness_rules()).unwrap()
}

/// This build's rules with Gitoodo's own text of `name` changed, as a later version would ship.
fn rules_with_changed(name: &str) -> Vec<Rule> {
    harness_rules()
        .into_iter()
        .map(|mut r| {
            if r.name == name {
                r.text.push_str(" Also a new sentence.");
            }
            r
        })
        .collect()
}

#[test]
fn an_accepted_cut_is_this_installations_rule_until_undone() {
    let (dir, mut s) = store();
    let run = cut_run(&mut s);
    assert_eq!(run.cuts[0].state, CutState::Proposed);
    assert!(run.cuts[0].base.is_some());
    assert!(s.rule_overrides(&harness_rules()).unwrap().is_empty());

    let run = s.apply_cut(run.id, 1, &harness_rules()).unwrap();
    assert_eq!(run.cuts[0].state, CutState::Applied);
    let local = s.rule_overrides(&harness_rules()).unwrap();
    assert_eq!(local.get("release").map(String::as_str), Some(RELEASE_CUT));
    // Briefs on this installation carry the accepted text, every other rule stays Gitoodo's.
    let rules = Rules::load(dir.path()).unwrap();
    assert_eq!(rules.release(), RELEASE_CUT);
    assert_eq!(rules.signing(), brief::SIGNING_RULE);
    // The input shows the optimiser what runs here.
    let input = s
        .optimization_input(harness_rules(), jiff::Timestamp::now(), UNUSED_DAYS)
        .unwrap();
    let release = input.rules.iter().find(|r| r.name == "release").unwrap();
    assert_eq!(release.text, brief::RELEASE_RULE);
    assert_eq!(release.local.as_deref(), Some(RELEASE_CUT));
    // Applied twice is refused; a reject must undo first.
    assert!(matches!(
        s.apply_cut(run.id, 1, &harness_rules()),
        Err(MemoryError::CutState {
            index: 1,
            state: "applied"
        })
    ));
    assert!(matches!(
        s.reject_optimization(run.id, None, Some(1)),
        Err(MemoryError::CutState {
            index: 1,
            state: "applied"
        })
    ));

    let run = s.undo_cut(run.id, 1).unwrap();
    assert_eq!(run.cuts[0].state, CutState::Undone);
    assert!(s.rule_overrides(&harness_rules()).unwrap().is_empty());
    assert_eq!(
        Rules::load(dir.path()).unwrap().release(),
        brief::RELEASE_RULE
    );
    // Undone, it can be accepted again.
    let run = s.apply_cut(run.id, 1, &harness_rules()).unwrap();
    assert_eq!(run.cuts[0].state, CutState::Applied);
}

#[test]
fn a_changed_built_in_rule_drops_the_accepted_text_and_marks_it_stale() {
    let (dir, mut s) = store();
    let run = cut_run(&mut s);
    s.apply_cut(run.id, 1, &harness_rules()).unwrap();
    // A later Gitoodo changes its own release rule: the old shortening never masks it.
    let newer = rules_with_changed("release");
    assert!(s.rule_overrides(&newer).unwrap().is_empty());
    let after = s.optimization(run.id).unwrap();
    assert_eq!(after.cuts[0].state, CutState::Stale);
    assert!(after.cuts[0].note.as_deref().unwrap().contains("release"));
    let left: i64 = s
        .conn
        .query_row("SELECT count(*) FROM rule_overrides", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(
        Rules::load(dir.path()).unwrap().release(),
        brief::RELEASE_RULE
    );

    // A proposed cut made from the former text goes stale when accepted, and is not used.
    let (_dir, mut s) = store();
    let run = cut_run(&mut s);
    let run = s.apply_cut(run.id, 1, &newer).unwrap();
    assert_eq!(run.cuts[0].state, CutState::Stale);
    assert!(s.rule_overrides(&newer).unwrap().is_empty());
}

#[test]
fn a_cut_from_before_the_digest_is_compared_by_its_diff() {
    let (_dir, mut s) = store();
    let run = cut_run(&mut s);
    // As runs recorded before the digest was kept.
    s.conn
        .execute(
            "UPDATE optimizations SET run = json_remove(run, '$.cuts[0].base')",
            [],
        )
        .unwrap();
    assert_eq!(s.optimization(run.id).unwrap().cuts[0].base, None);
    let applied = s.apply_cut(run.id, 1, &harness_rules()).unwrap();
    assert_eq!(applied.cuts[0].state, CutState::Applied);
    assert!(applied.cuts[0].base.is_some());
    let (_dir, mut s) = store();
    let run = cut_run(&mut s);
    s.conn
        .execute(
            "UPDATE optimizations SET run = json_remove(run, '$.cuts[0].base')",
            [],
        )
        .unwrap();
    let stale = s
        .apply_cut(run.id, 1, &rules_with_changed("release"))
        .unwrap();
    assert_eq!(stale.cuts[0].state, CutState::Stale);
}

#[test]
fn a_later_cut_of_the_same_rule_replaces_the_earlier_one() {
    let (_dir, mut s) = store();
    let first = cut_run(&mut s);
    s.apply_cut(first.id, 1, &harness_rules()).unwrap();
    let second = s
        .submit_optimization(
            &answer(r#"{"cuts": [{"rule": "release", "text": "Milestones, releases and tags are the user's: never touch them.", "reason": "shorter"}]}"#),
            &harness_rules(),
        )
        .unwrap();
    s.apply_cut(second.id, 1, &harness_rules()).unwrap();
    let local = s.rule_overrides(&harness_rules()).unwrap();
    assert!(local["release"].starts_with("Milestones"));
    let earlier = s.optimization(first.id).unwrap();
    assert_eq!(earlier.cuts[0].state, CutState::Undone);
    assert!(
        earlier.cuts[0]
            .note
            .as_deref()
            .unwrap()
            .contains("replaced")
    );
    // Undoing the earlier, replaced one is refused: it is not in use.
    assert!(s.undo_cut(first.id, 1).is_err());
}

#[test]
fn a_cut_keeps_the_placeholders_the_brief_fills_in() {
    let (_dir, mut s) = store();
    let run = s
        .submit_optimization(
            &answer(r#"{"cuts": [
                {"rule": "machine", "text": "You run on a worker machine with its own tools.", "reason": "short"},
                {"rule": "scratch", "text": "Checks over ssh go into `~/scratch/<run>`; remove it when done.", "reason": "short"}
            ]}"#),
            &harness_rules(),
        )
        .unwrap();
    assert_eq!(run.cuts.len(), 1, "{:?}", run.skipped);
    assert!(run.skipped[0].contains("<machine>"), "{:?}", run.skipped);
    s.apply_cut(run.id, 1, &harness_rules()).unwrap();
    let rules = Rules::new(s.rule_overrides(&harness_rules()).unwrap());
    assert_eq!(
        rulesinternal-notes("abc123"),
        "Checks over ssh go into `~/scratch/abc123`; remove it when done."
    );
    assert_eq!(
        rules.machine("mb", "macos", false),
        brief::machine_rule("mb", "macos", false)
    );
}

#[test]
fn the_machine_rule_on_the_main_computer_never_says_it_runs_elsewhere() {
    let worker = "You run on `<machine>` (<system>), a worker machine, not the computer Gitoodo runs on. Install what is missing.";
    let rules = Rules::new([("machine".to_owned(), worker.to_owned())].into());
    assert_eq!(
        rules.machine("mb", "macos", false),
        "You run on `mb` (macos), a worker machine, not the computer Gitoodo runs on. Install what is missing."
    );
    assert_eq!(
        rules.machine("studio", "macos", true),
        "You run on `studio` (macos), the computer Gitoodo runs on. Install what is missing."
    );
    // Without the wording to swap, the main computer keeps Gitoodo's own text.
    let short = Rules::new(
        [(
            "machine".to_owned(),
            "On `<machine>` (<system>): install what is missing.".to_owned(),
        )]
        .into(),
    );
    assert_eq!(
        short.machine("studio", "macos", true),
        brief::machine_rule("studio", "macos", true)
    );
    assert_eq!(
        short.machine("mb", "linux", false),
        "On `mb` (linux): install what is missing."
    );
}

#[test]
fn accepted_texts_reach_the_worker_brief() {
    let local = [
        (
            "instruction".to_owned(),
            "Follow the instruction.".to_owned(),
        ),
        (
            "language".to_owned(),
            "Write in <language> on the forge.".to_owned(),
        ),
        ("agents".to_owned(), "No sub-agents.".to_owned()),
    ]
    .into();
    let rules = Rules::new(local);
    let section = brief::instruction_section("ann", "2026-11-30T00:00:00Z", "Do it");
    assert!(section.contains(brief::INSTRUCTION_RULE));
    let carried = rules.in_text(&section);
    assert!(carried.contains("Follow the instruction."), "{carried}");
    assert!(!carried.contains(brief::INSTRUCTION_RULE));
    assert_eq!(
        rules.language(crate::forge_language::Locale::ALL[0]),
        format!(
            "Write in {} on the forge.",
            crate::forge_language::Locale::ALL[0].english_name()
        )
    );
    assert_eq!(rules.agents(false), "No sub-agents.");
    assert_eq!(rules.agents(true), brief::agent_rule(true));
    assert_eq!(Rules::default().ask(), crate::question_render::ask_rule());
}

/// A pinned entry by a person, with one waiting shortening of it.
fn waiting_change(s: &mut Store) -> (i64, Run) {
    let id = add(
        s,
        "The build server uses the Strata provider for its disks, set up in the admin panel",
        Origin::Human,
        true,
    );
    let run = s
        .submit_optimization(
            &answer(&format!(
                r#"{{"changes": [{{"action": "shorten", "ids": [{id}], "text": "Build server disks: Strata provider.", "reason": "wordy"}}]}}"#
            )),
            &harness_rules(),
        )
        .unwrap();
    assert_eq!(run.changes[0].state, State::Pending);
    (id, run)
}

#[test]
fn a_note_sets_the_waiting_change_aside_and_the_next_run_must_answer_it() {
    let (_dir, mut s) = store();
    let (id, run) = waiting_change(&mut s);
    let digest = rules_digest(&harness_rules());
    assert!(!s.optimization_due(&digest, false).unwrap());

    s.review_entries(&[id], "  Strata is no longer used there.  ")
        .unwrap();
    let entry = s.get(id).unwrap().unwrap();
    assert_eq!(
        entry.review.as_deref(),
        Some("Strata is no longer used there.")
    );
    // A note is no new version of the entry: a later proposal for it is not stale.
    assert_eq!(entry.version, 1);
    let set_aside = s.optimization(run.id).unwrap();
    assert_eq!(set_aside.changes[0].state, State::Revisit);
    assert_eq!(
        set_aside.changes[0].review.as_deref(),
        Some("Strata is no longer used there.")
    );
    assert!(
        s.approve_optimization(run.id, Some(1), Origin::Human)
            .is_err()
    );
    // The note makes a run due and is part of what the optimiser reads.
    assert!(s.optimization_due(&digest, false).unwrap());
    let input = s
        .optimization_input(harness_rules(), jiff::Timestamp::now(), UNUSED_DAYS)
        .unwrap();
    let json = serde_json::to_value(&input).unwrap();
    assert_eq!(
        json["entries"][0]["review"],
        "Strata is no longer used there."
    );
    assert!(input.format.contains("review"));

    // An answer that leaves the note out says so, and the note waits on.
    let ignored = s
        .submit_optimization(&Response::default(), &harness_rules())
        .unwrap();
    assert!(
        ignored
            .skipped
            .iter()
            .any(|w| w.contains(&format!("entry #{id}"))),
        "{:?}",
        ignored.skipped
    );
    assert!(s.get(id).unwrap().unwrap().review.is_some());

    // A rewrite answers it: it may be longer, it waits for the person, and shows the note.
    let rewrite = format!(
        r#"{{"changes": [{{"action": "rewrite", "ids": [{id}], "text": "The build server no longer uses the Strata provider for its disks; they are local now, set up in the admin panel.", "reason": "the person says Strata is gone"}}]}}"#
    );
    let answered = s
        .submit_optimization(&answer(&rewrite), &harness_rules())
        .unwrap();
    let change = &answered.changes[0];
    assert_eq!(change.action, Action::Rewrite);
    assert_eq!(change.state, State::Pending);
    assert!(change.saved() < 0);
    assert_eq!(
        change.review.as_deref(),
        Some("Strata is no longer used there.")
    );
    // The note is used up; approving writes the new text.
    assert_eq!(s.get(id).unwrap().unwrap().review, None);
    assert!(!answered.skipped.iter().any(|w| w.contains("note")));
    s.approve_optimization(answered.id, Some(1), Origin::Human)
        .unwrap();
    assert!(s.get(id).unwrap().unwrap().text.contains("no longer uses"));
}

#[test]
fn an_answer_to_a_note_waits_for_the_person_even_on_an_unprotected_entry() {
    let (_dir, mut s) = store();
    let id = add(
        &mut s,
        "The old test server answers on port 8080",
        Origin::Worker,
        false,
    );
    s.review_entries(&[id], "That server is gone.").unwrap();
    let run = s
        .submit_optimization(
            &answer(&format!(
                r#"{{"changes": [{{"action": "archive", "ids": [{id}], "reason": "the server is gone"}}]}}"#
            )),
            &harness_rules(),
        )
        .unwrap();
    assert_eq!(run.changes[0].state, State::Pending);
    assert_eq!(s.get(id).unwrap().unwrap().status, Status::Active);
    // Keep answers a note too: reported, nothing to apply.
    s.reject_optimization(run.id, Some(1), None).unwrap();
    s.review_entries(&[id], "Check again.").unwrap();
    let kept = s
        .submit_optimization(
            &answer(&format!(
                r#"{{"changes": [{{"action": "keep", "ids": [{id}], "reason": "a worker used it yesterday"}}]}}"#
            )),
            &harness_rules(),
        )
        .unwrap();
    assert_eq!(kept.changes[0].state, State::Reported);
    assert_eq!(kept.changes[0].review.as_deref(), Some("Check again."));
    assert_eq!(s.get(id).unwrap().unwrap().review, None);
}

#[test]
fn rewrite_and_keep_answer_only_a_note() {
    let (_dir, mut s) = store();
    let id = add(
        &mut s,
        "The e2e forge listens on port 3300",
        Origin::Worker,
        false,
    );
    let run = s
        .submit_optimization(
            &answer(&format!(
                r#"{{"changes": [
                    {{"action": "rewrite", "ids": [{id}], "text": "The e2e forge listens on port 3300 of the NAS", "reason": "clearer"}},
                    {{"action": "keep", "ids": [{id}], "reason": "fine"}}
                ]}}"#
            )),
            &harness_rules(),
        )
        .unwrap();
    assert!(run.changes.is_empty());
    assert_eq!(run.skipped.len(), 2, "{:?}", run.skipped);
    assert!(run.skipped.iter().all(|w| w.contains("note")));
    s.review_entries(&[id], "Is it still 3300?").unwrap();
    let run = s
        .submit_optimization(
            &answer(&format!(
                r#"{{"changes": [{{"action": "keep", "ids": [{id}]}}]}}"#
            )),
            &harness_rules(),
        )
        .unwrap();
    assert!(run.skipped[0].contains("reason"), "{:?}", run.skipped);
}

#[test]
fn a_note_is_checked_like_other_texts() {
    let (_dir, mut s) = store();
    let id = add(
        &mut s,
        "The e2e forge listens on port 3300",
        Origin::Worker,
        false,
    );
    let long = "x ".repeat(MAX_NOTE_CHARS);
    assert!(matches!(
        s.review_entries(&[id], &long),
        Err(MemoryError::NoteTooLong { .. })
    ));
    assert!(matches!(
        s.review_entries(&[id], "password=hunter2hunter2"),
        Err(MemoryError::Secret(_))
    ));
    assert!(matches!(
        s.review_entries(&[999], "gone"),
        Err(MemoryError::NotFound(999))
    ));
    s.archive(id, Origin::Human).unwrap();
    assert!(matches!(
        s.review_entries(&[id], "outdated"),
        Err(MemoryError::NotInUse(_))
    ));
    // One entry refused leaves the others without the note.
    let other = add(
        &mut s,
        "Merges into dev are fast-forward only",
        Origin::Human,
        false,
    );
    assert!(s.review_entries(&[other, id], "check").is_err());
    assert_eq!(s.get(other).unwrap().unwrap().review, None);
    // An empty note withdraws it; archiving drops it.
    s.review_entries(&[other], "check").unwrap();
    s.review_entries(&[other], "  ").unwrap();
    assert_eq!(s.get(other).unwrap().unwrap().review, None);
    s.review_entries(&[other], "check").unwrap();
    s.edit(
        other,
        Edit {
            status: Some(Status::Archived),
            ..Edit::default()
        },
        Origin::Human,
    )
    .unwrap();
    assert_eq!(s.get(other).unwrap().unwrap().review, None);
}

#[test]
fn removing_a_changes_entries_archives_them_and_undo_puts_the_change_back() {
    let (_dir, mut s) = store();
    let (id, run) = waiting_change(&mut s);
    let removed = s.remove_change(run.id, 1, Origin::Human).unwrap();
    assert_eq!(removed.changes[0].state, State::Removed);
    let entry = s.get(id).unwrap().unwrap();
    assert_eq!(entry.status, Status::Archived);
    // Archived with its history: the version before is still there.
    assert_eq!(s.history(id).unwrap().len(), 2);
    assert!(s.remove_change(run.id, 1, Origin::Human).is_err());

    let back = s.undo_optimization(run.id, Some(1), Origin::Human).unwrap();
    assert_eq!(back.changes[0].state, State::Pending);
    assert_eq!(s.get(id).unwrap().unwrap().status, Status::Active);
    // The entry is as the change found it: approving still works.
    let approved = s
        .approve_optimization(run.id, Some(1), Origin::Human)
        .unwrap();
    assert_eq!(approved.changes[0].state, State::Applied);
    assert_eq!(
        s.get(id).unwrap().unwrap().text,
        "Build server disks: Strata provider."
    );
    // An applied change is not removed; it is undone.
    assert!(matches!(
        s.remove_change(run.id, 1, Origin::Human),
        Err(MemoryError::ChangeState {
            index: 1,
            state: "applied"
        })
    ));
}

#[test]
fn a_change_set_aside_for_a_note_can_still_be_removed() {
    let (_dir, mut s) = store();
    let (id, run) = waiting_change(&mut s);
    s.review_entries(&[id], "Strata is gone").unwrap();
    let removed = s.remove_change(run.id, 1, Origin::Human).unwrap();
    assert_eq!(removed.changes[0].state, State::Removed);
    // The entry left use, so its note went with it: the next run has nothing to answer.
    assert_eq!(s.get(id).unwrap().unwrap().review, None);
    let back = s.undo_optimization(run.id, Some(1), Origin::Human).unwrap();
    assert_eq!(back.changes[0].state, State::Revisit);
}
