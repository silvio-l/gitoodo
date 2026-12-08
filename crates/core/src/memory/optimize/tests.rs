use super::super::{Edit, Kind, NewEntry, Scope};
use super::*;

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

const DUP_A: &str = "Dev forge token: login keychain, service forge-dev, account ci";
const DUP_B: &str = "The token for the development forge can be found in the login keychain \
                     under the service forge-dev with the account ci";
const WORDY: &str = "When the release build fails on the signing step, it is usually the case \
                     that the build should simply be done again without a signature, because \
                     signing belongs to the release process and not to a normal build";
const PINNED: &str = "Merges into dev are always fast-forward only, and the branch has to be \
                      rebased onto origin/dev before the merge is done through the API";
const OLD: &str = "The old test server answers on port 8080";
const PORT_A: &str = "The e2e forge listens on port 3300";
const PORT_B: &str = "The e2e forge listens on port 3000";

/// The memory the fixture answer works on: ids 1 to 7 in the order above; the pinned entry is a
/// person's, the rest came from workers.
fn fixture_store() -> (tempfile::TempDir, Store) {
    let (dir, mut s) = store();
    assert_eq!(add(&mut s, DUP_A, Origin::Worker, false), 1);
    assert_eq!(add(&mut s, DUP_B, Origin::Worker, false), 2);
    assert_eq!(add(&mut s, WORDY, Origin::Worker, false), 3);
    assert_eq!(add(&mut s, PINNED, Origin::Human, true), 4);
    assert_eq!(add(&mut s, OLD, Origin::Worker, false), 5);
    assert_eq!(add(&mut s, PORT_A, Origin::Worker, false), 6);
    assert_eq!(add(&mut s, PORT_B, Origin::Worker, false), 7);
    (dir, s)
}

/// An agent's answer as it ends its session: some words, then the JSON in a fenced block.
const FIXTURE: &str = r#"I looked at the 7 entries and the rule texts.

```json
{
  "changes": [
    {"action": "merge", "ids": [1, 2], "text": "Dev forge token: login keychain, service forge-dev, account ci", "reason": "same location twice"},
    {"action": "shorten", "ids": [3], "text": "Release build fails at signing: rebuild unsigned; signing is for releases only.", "reason": "wordy"},
    {"action": "shorten", "ids": [4], "text": "dev merges: fast-forward only; rebase on origin/dev, merge via API.", "reason": "wordy"},
    {"action": "archive", "ids": [5], "reason": "unused for 200 days"},
    {"action": "conflict", "ids": [6, 7], "reason": "two different ports for the e2e forge"}
  ],
  "cuts": [
    {"rule": "release", "text": "Never touch milestones, releases or tags; they are the user's. Say so or ask with `gitoodo ask` if needed.", "reason": "same rule, fewer words"}
  ]
}
```
"#;

fn rules_fixture() -> Vec<Rule> {
    harness_rules()
}

fn submit(s: &mut Store) -> Run {
    let response = parse_response(FIXTURE).unwrap();
    s.submit_optimization(&response, &rules_fixture()).unwrap()
}

fn text(s: &Store, id: i64) -> String {
    s.get(id).unwrap().unwrap().text
}

fn status(s: &Store, id: i64) -> Status {
    s.get(id).unwrap().unwrap().status
}

#[test]
fn reference_documents_are_protected_and_never_changed_by_a_run() {
    let (_dir, mut s) = fixture_store();
    let doc = s
        .add_document(
            &crate::memory::documents::DocumentInput {
                title: "Premium".into(),
                summary: "What premium means.".into(),
                aliases: vec!["Premium-Qualität".into()],
                text: "Fast, calm, never loses input.".into(),
                source: None,
            },
            Origin::Human,
        )
        .unwrap();
    // The document has id 1 like the first entry: a change of entry 1 is no change of it.
    assert_eq!(doc.id, 1);
    let input = s
        .optimization_input(harness_rules(), jiff::Timestamp::now(), 90)
        .unwrap();
    assert_eq!(input.documents.len(), 1);
    assert!(input.documents[0].protected);
    assert!(
        input
            .format
            .contains("`documents` are the person's reference documents")
    );
    let run = submit(&mut s);
    s.approve_optimization(run.id, None, Origin::Human).unwrap();
    assert_eq!(status(&s, 5), Status::Archived);
    let after = s.document(doc.id).unwrap().unwrap();
    assert_eq!(after, doc);
}

#[test]
fn the_fixture_answer_gives_diffs_and_savings() {
    let (_dir, mut s) = fixture_store();
    let before = total_tokens(&s.list(&Filter::default()).unwrap());
    let run = submit(&mut s);
    assert!(run.skipped.is_empty(), "{:?}", run.skipped);
    assert_eq!(run.id, 1);
    let states: Vec<_> = run.changes.iter().map(|c| (c.action, c.state)).collect();
    assert_eq!(
        states,
        [
            (Action::Merge, State::Applied),
            (Action::Shorten, State::Applied),
            (Action::Shorten, State::Pending),
            (Action::Archive, State::Applied),
            (Action::Conflict, State::Reported),
        ]
    );
    // The merge: both old texts go, the new one comes (here it equals the first).
    let merge = &run.changes[0];
    assert_eq!(merge.diff, format!("  {DUP_A}\n- {DUP_B}"));
    assert_eq!(
        merge.tokens_before,
        estimate_tokens(DUP_A) + estimate_tokens(DUP_B)
    );
    assert_eq!(merge.saved(), signed(estimate_tokens(DUP_B)));
    let shorten = &run.changes[1];
    assert!(
        shorten
            .diff
            .starts_with(&format!("- {WORDY}\n+ Release build"))
    );
    assert!(shorten.saved() > 0);
    assert_eq!(run.changes[3].diff, format!("- {OLD}"));
    assert_eq!(run.changes[3].tokens_after, 0);
    assert_eq!(run.changes[4].saved(), 0);
    assert!(run.changes[4].diff.is_empty());

    // Savings: applied, waiting for a person, and in every brief through the rule cut.
    let savings = run.savings();
    assert_eq!(
        savings.applied,
        merge.saved() + shorten.saved() + run.changes[3].saved()
    );
    assert_eq!(savings.pending, run.changes[2].saved());
    assert!(savings.cuts > 0);
    let after = total_tokens(&s.list(&Filter::default()).unwrap());
    assert_eq!(signed(before) - signed(after), savings.applied);

    // The store: merged into #1, #2 archived, #3 shorter, #5 archived, the conflict untouched.
    assert_eq!(text(&s, 1), DUP_A);
    assert_eq!(status(&s, 2), Status::Archived);
    assert!(text(&s, 3).starts_with("Release build fails"));
    assert_eq!(status(&s, 5), Status::Archived);
    assert_eq!((text(&s, 6), text(&s, 7)), (PORT_A.into(), PORT_B.into()));
    // Every change is a version by the optimisation.
    let history = s.history(3).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].origin, Origin::Optimization);
    assert_eq!(history[1].text, text(&s, 3));
    // #1 kept its text: the merge wrote no version for it.
    assert_eq!(s.history(1).unwrap().len(), 1);

    // The run is kept as it was returned.
    assert_eq!(s.optimization(run.id).unwrap(), run);
    assert_eq!(s.optimizations(10).unwrap(), vec![run]);
}

#[test]
fn a_pinned_or_human_entry_changes_only_after_approval() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    let waiting = &run.changes[2];
    assert!(waiting.protected);
    assert_eq!(waiting.state, State::Pending);
    assert_eq!(text(&s, 4), PINNED);
    assert_eq!(s.history(4).unwrap().len(), 1);

    // Rejecting keeps the entry; approving a rejected change is refused.
    let mut other = s.reject_optimization(run.id, Some(3), None).unwrap();
    assert_eq!(other.changes[2].state, State::Rejected);
    assert!(matches!(
        s.approve_optimization(run.id, Some(3), Origin::Human),
        Err(MemoryError::ChangeState {
            index: 3,
            state: "rejected"
        })
    ));
    assert_eq!(text(&s, 4), PINNED);

    // A fresh run: a person approves, the entry changes and stays pinned.
    other = submit(&mut s);
    assert!(
        other
            .changes
            .iter()
            .all(|c| c.state != State::Applied || !c.protected)
    );
    let waiting: Vec<_> = other
        .changes
        .iter()
        .filter(|c| c.state == State::Pending)
        .map(|c| c.index)
        .collect();
    assert!(!waiting.is_empty());
    let approved = s
        .approve_optimization(other.id, None, Origin::Human)
        .unwrap();
    assert!(approved.changes.iter().all(|c| c.state != State::Pending));
    let entry = s.get(4).unwrap().unwrap();
    assert!(entry.text.starts_with("dev merges"));
    assert!(entry.pinned);
    assert_eq!(s.history(4).unwrap().last().unwrap().origin, Origin::Human);
}

#[test]
fn an_entry_a_person_edited_is_protected_too() {
    let (_dir, mut s) = store();
    let id = add(&mut s, WORDY, Origin::Worker, false);
    s.edit(
        id,
        Edit {
            text: Some(format!("{WORDY}, always")),
            ..Edit::default()
        },
        Origin::Human,
    )
    .unwrap();
    let response = Response {
        changes: vec![Proposal {
            action: Action::Shorten,
            ids: vec![id],
            text: Some("Rebuild unsigned when signing fails.".into()),
            reason: String::new(),
        }],
        cuts: Vec::new(),
    };
    let run = s.submit_optimization(&response, &[]).unwrap();
    assert!(run.changes[0].protected);
    assert!(run.changes[0].entries[0].human);
    assert_eq!(run.changes[0].state, State::Pending);
}

#[test]
fn undo_writes_the_former_versions_back() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    let undone = s.undo_optimization(run.id, None, Origin::Human).unwrap();
    let states: Vec<_> = undone.changes.iter().map(|c| c.state).collect();
    assert_eq!(
        states,
        [
            State::Undone,
            State::Undone,
            State::Pending,
            State::Undone,
            State::Reported
        ]
    );
    for (id, old) in [(1, DUP_A), (2, DUP_B), (3, WORDY), (5, OLD)] {
        let entry = s.get(id).unwrap().unwrap();
        assert_eq!(
            (entry.text.as_str(), entry.status),
            (old, Status::Active),
            "#{id}"
        );
    }
    // Nothing is lost: the optimised text stays in the history, the undo is one more version.
    let history = s.history(3).unwrap();
    assert_eq!(history.len(), 3);
    assert!(history[1].text.starts_with("Release build"));
    assert_eq!(history[2].change, VersionChange::Reverted);
    // A second undo has nothing left to do; one change by its number is refused now.
    assert_eq!(
        s.undo_optimization(run.id, None, Origin::Human).unwrap(),
        undone
    );
    assert!(matches!(
        s.undo_optimization(run.id, Some(1), Origin::Human),
        Err(MemoryError::ChangeState { index: 1, .. })
    ));
}

#[test]
fn undo_of_one_change_leaves_the_others() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    let undone = s.undo_optimization(run.id, Some(4), Origin::Human).unwrap();
    assert_eq!(undone.changes[3].state, State::Undone);
    assert_eq!(undone.changes[1].state, State::Applied);
    assert_eq!(status(&s, 5), Status::Active);
    assert!(text(&s, 3).starts_with("Release build"));
    assert!(undone.savings().applied < run.savings().applied);
}

#[test]
fn an_entry_changed_since_is_neither_undone_nor_applied() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    // A person edits the shortened entry and the pinned one after the run.
    for id in [3, 4] {
        s.edit(
            id,
            Edit {
                text: Some("A person's newer text".into()),
                ..Edit::default()
            },
            Origin::Human,
        )
        .unwrap();
    }
    let undone = s.undo_optimization(run.id, Some(2), Origin::Human).unwrap();
    assert_eq!(undone.changes[1].state, State::Applied);
    assert_eq!(
        undone.changes[1].note.as_deref(),
        Some("not undone: entry #3 changed since")
    );
    assert_eq!(text(&s, 3), "A person's newer text");
    let approved = s
        .approve_optimization(run.id, Some(3), Origin::Human)
        .unwrap();
    assert_eq!(approved.changes[2].state, State::Stale);
    assert_eq!(text(&s, 4), "A person's newer text");
}

#[test]
fn proposals_that_do_not_hold_are_skipped_with_the_reason() {
    let (_dir, mut s) = fixture_store();
    let repo_entry = s
        .add(NewEntry {
            scope: Scope::repo("acc", "owner/app").unwrap(),
            kind: Kind::Fact,
            text: "Repo only".into(),
            origin: Origin::Worker,
            status: Status::Active,
            pinned: false,
        })
        .unwrap()
        .id;
    s.archive(5, Origin::Human).unwrap();
    let answer = format!(
        r#"{{"changes": [
          {{"action": "shorten", "ids": [99], "text": "x"}},
          {{"action": "shorten", "ids": [3], "text": "Signing fails: rebuild unsigned."}},
          {{"action": "archive", "ids": [3]}},
          {{"action": "shorten", "ids": [1], "text": "{DUP_A} and more words here"}},
          {{"action": "shorten", "ids": [2], "text": "Token: ghp_abcdefghijklmnopqrstuvwxyz0123"}},
          {{"action": "archive", "ids": [5]}},
          {{"action": "merge", "ids": [6, {repo_entry}], "text": "e2e"}},
          {{"action": "merge", "ids": [6], "text": "e2e"}},
          {{"action": "archive", "ids": [7], "text": "why a text"}},
          {{"action": "conflict", "ids": [6, 7]}}
        ],
        "cuts": [
          {{"rule": "nope", "text": "short"}},
          {{"rule": "release", "text": "{long}"}}
        ]}}"#,
        long = "word ".repeat(400).trim()
    );
    let response = parse_response(&answer).unwrap();
    let run = s.submit_optimization(&response, &rules_fixture()).unwrap();
    assert_eq!(run.changes.len(), 1);
    assert_eq!(run.changes[0].entries[0].id, 3);
    let skipped = run.skipped.join("\n");
    for expected in [
        "change 1: there is no entry #99",
        "change 3: entry #3 is in an earlier change",
        "change 4: it saves no tokens",
        "change 5: the text looks like it contains",
        "change 6: entry #5 is archived",
        "change 7: entries of different scopes are not merged",
        "change 8: a merge needs two entries or more",
        "change 9: archive takes no text",
        "change 10: a conflict says in its reason what contradicts",
        "cut 1: there is no rule \"nope\"",
        "cut 2: it saves no tokens",
    ] {
        assert!(skipped.contains(expected), "{expected}\n{skipped}");
    }
    assert!(!skipped.contains("ghp_"));
    assert_eq!(text(&s, 2), DUP_B);
}

#[test]
fn rule_cuts_stay_proposals() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    assert_eq!(run.cuts.len(), 1);
    let cut = &run.cuts[0];
    assert_eq!(cut.rule, "release");
    assert_eq!(cut.state, CutState::Proposed);
    assert_eq!(
        cut.tokens_before,
        estimate_tokens(crate::orchestration::brief::RELEASE_RULE)
    );
    assert!(cut.diff.starts_with("- Never create"));
    // The harness keeps its rule; a person can refuse the proposal, and the next input lists it.
    assert!(
        harness_rules()
            .iter()
            .any(|r| r.name == "release" && r.text == crate::orchestration::brief::RELEASE_RULE)
    );
    let rejected = s.reject_optimization(run.id, None, Some(1)).unwrap();
    assert_eq!(rejected.cuts[0].state, CutState::Rejected);
    assert_eq!(rejected.savings().cuts, 0);
    let input = s
        .optimization_input(harness_rules(), jiff::Timestamp::now(), UNUSED_DAYS)
        .unwrap();
    assert!(
        input
            .earlier
            .iter()
            .any(|e| e.what == "cut of rule release")
    );
}

#[test]
fn parse_takes_plain_json_or_the_last_fenced_block() {
    assert_eq!(parse_response("{}").unwrap(), Response::default());
    let fenced = "```json\n{\"changes\": [{\"action\": \"archive\", \"ids\": [1]}]}\n```\nthen\n```json\n{\"cuts\": []}\n```";
    assert_eq!(parse_response(fenced).unwrap(), Response::default());
    assert!(matches!(
        parse_response("no json here"),
        Err(MemoryError::Response(_))
    ));
    assert!(parse_response(r#"{"changes": [], "extra": 1}"#).is_err());
    assert!(parse_response(r#"{"changes": [{"action": "delete", "ids": [1]}]}"#).is_err());
}

#[test]
fn the_input_marks_protected_and_long_unused_entries() {
    let (_dir, mut s) = fixture_store();
    s.conn
        .execute(
            "UPDATE entries SET created = '2026-01-01T00:00:00Z' WHERE id IN (5, 4)",
            [],
        )
        .unwrap();
    s.mark_used(&[6]).unwrap();
    s.conn
        .execute(
            "UPDATE entries SET created = '2026-01-01T00:00:00Z' WHERE id = 6",
            [],
        )
        .unwrap();
    let now: jiff::Timestamp = "2026-11-24T00:00:00Z".parse().unwrap();
    let input = s.optimization_input(harness_rules(), now, 90).unwrap();
    assert_eq!(input.entries.len(), 7);
    assert_eq!(input.format, FORMAT);
    let flags: Vec<_> = input
        .entries
        .iter()
        .map(|e| (e.entry.id, e.protected, e.unused))
        .collect();
    // #4 is pinned (never unused, protected); #5 is old and never used; #6 was used just now.
    assert_eq!(
        flags,
        [
            (4, true, false),
            (1, false, false),
            (2, false, false),
            (3, false, false),
            (5, false, true),
            (6, false, false),
            (7, false, false),
        ]
    );
    assert_eq!(
        input.tokens,
        total_tokens(&s.list(&Filter::default()).unwrap())
    );
    assert!(input.rules.iter().any(|r| r.name == "ask" && r.tokens > 0));
    let json = serde_json::to_value(&input).unwrap();
    assert_eq!(json["entries"][0]["pinned"], true);
    assert_eq!(json["entries"][0]["protected"], true);
}

#[test]
fn the_run_is_due_only_when_something_changed() {
    let (_dir, mut s) = store();
    let digest = rules_digest(&harness_rules());
    // The harness rules need reviewing even before the first memory entry exists.
    assert!(s.optimization_due(&digest, false).unwrap());
    assert!(s.optimization_due(&digest, true).unwrap());
    add(&mut s, OLD, Origin::Worker, false);
    assert!(s.optimization_due(&digest, false).unwrap());
    let run = s
        .submit_optimization(&Response::default(), &harness_rules())
        .unwrap();
    assert_eq!(run.rules_digest, digest);
    assert!(!s.optimization_due(&digest, false).unwrap());
    assert!(s.optimization_due("other rules", false).unwrap());
    // The history keeps seconds: a change in the same second as the run is not seen, so the
    // run's time is moved back as if it were earlier.
    s.conn
        .execute("UPDATE optimizations SET at = '2000-01-01T00:00:00Z'", [])
        .unwrap();
    s.conn
        .execute(
            "UPDATE optimizations SET run = json_set(run, '$.at', '2000-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    assert!(s.optimization_due(&digest, false).unwrap());
}

#[test]
fn the_job_is_added_once_and_runs_on_request() {
    let config = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    assert!(ensure_job(config.path(), state.path()).unwrap());
    let jobs = AutomationsConfig::load(config.path()).unwrap();
    let added = jobs.find(JOB_ID).unwrap();
    assert_eq!(added, &job());
    assert_eq!(added.precheck, Precheck::MemoryOptimization);
    assert!(matches!(added.schedule, Schedule::Cron { .. }));
    assert!(!crate::automations::queue_jobs::works_queue(&added.prompt));

    // Removed by a person, it stays removed.
    let mut jobs = jobs;
    jobs.remove(JOB_ID).unwrap();
    jobs.save(config.path()).unwrap();
    assert!(!ensure_job(config.path(), state.path()).unwrap());
    assert!(
        AutomationsConfig::load(config.path())
            .unwrap()
            .find(JOB_ID)
            .is_none()
    );

    // A request brings it back and leaves the marker and a run-now request.
    assert!(!requested(state.path()));
    request(config.path(), state.path()).unwrap();
    assert!(requested(state.path()));
    assert!(crate::automations::overview::run_now_requested(state.path()).contains(JOB_ID));
    clear_request(state.path());
    assert!(!requested(state.path()));

    // Switched off, a request is refused.
    let mut jobs = AutomationsConfig::load(config.path()).unwrap();
    jobs.set_enabled(JOB_ID, false).unwrap();
    jobs.save(config.path()).unwrap();
    let err = request(config.path(), state.path()).unwrap_err();
    assert!(err.contains("switched off"), "{err}");
}

#[test]
fn an_older_file_gets_the_runs_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = super::super::path_in(dir.path());
    {
        // Written as that version's build did: later columns do not exist yet.
        let old = Store::open_with(&path, &super::super::schema::MIGRATIONS[..2]).unwrap();
        old.conn
            .execute(
                "INSERT INTO entries (kind, text, origin, status, created, updated)
                 VALUES ('fact', 'from version two', 'human', 'active', 't', 't')",
                [],
            )
            .unwrap();
    }
    let mut s = Store::open(&path).unwrap();
    assert!(s.optimizations(5).unwrap().is_empty());
    let run = s
        .submit_optimization(&Response::default(), &harness_rules())
        .unwrap();
    assert_eq!(s.optimization(run.id).unwrap(), run);
    assert!(dir.path().join("memory.sqlite.v2.bak").exists());
}

#[test]
fn diff_marks_kept_removed_and_added_lines() {
    assert_eq!(diff("a\nb\nc", "a\nc\nd"), "  a\n- b\n  c\n+ d");
    assert_eq!(diff("", "new"), "+ new");
    assert_eq!(diff("old", ""), "- old");
}

#[test]
fn a_failed_run_rolls_back_entries_history_and_run_record() {
    let (_dir, mut s) = fixture_store();
    s.conn
        .execute_batch(
            "CREATE TRIGGER fail_run BEFORE UPDATE ON optimizations
        BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;",
        )
        .unwrap();
    assert!(
        s.submit_optimization(&parse_response(FIXTURE).unwrap(), &rules_fixture())
            .is_err()
    );
    assert_eq!(text(&s, 3), WORDY);
    assert_eq!(status(&s, 2), Status::Active);
    assert_eq!(s.history(3).unwrap().len(), 1);
    assert!(s.optimizations(20).unwrap().is_empty());
}

#[test]
fn failed_approval_and_undo_leave_versions_and_run_unchanged() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    let history = s.history(3).unwrap();
    s.conn
        .execute_batch(
            "CREATE TRIGGER fail_run BEFORE UPDATE ON optimizations
        BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;",
        )
        .unwrap();
    assert!(s.approve_optimization(run.id, None, Origin::Human).is_err());
    assert_eq!(text(&s, 4), PINNED);
    assert_eq!(s.history(4).unwrap().len(), 1);
    assert!(s.undo_optimization(run.id, None, Origin::Human).is_err());
    assert_eq!(s.history(3).unwrap(), history);
    assert_eq!(s.optimization(run.id).unwrap(), run);
}

#[test]
fn unchanged_memory_is_revisited_as_it_ages() {
    let (_dir, mut s) = store();
    add(&mut s, OLD, Origin::Worker, false);
    let mut run = s
        .submit_optimization(&Response::default(), &harness_rules())
        .unwrap();
    s.conn
        .execute("UPDATE history SET at = '2000-01-01T00:00:00Z'", [])
        .unwrap();
    run.at = "2001-01-01T00:00:00Z".into();
    s.save_run(&run).unwrap();
    assert!(s.optimization_due(&run.rules_digest, false).unwrap());
}

#[test]
fn pinning_alone_protects_worker_entries_from_archival() {
    let (_dir, mut s) = store();
    let id = add(&mut s, OLD, Origin::Worker, true);
    let response = Response {
        changes: vec![Proposal {
            action: Action::Archive,
            ids: vec![id],
            text: None,
            reason: "No longer used".into(),
        }],
        cuts: vec![],
    };
    let run = s.submit_optimization(&response, &[]).unwrap();
    assert_eq!(run.changes[0].state, State::Pending);
    assert!(!run.changes[0].entries[0].human);
    assert!(s.get(id).unwrap().unwrap().pinned);
    assert_eq!(status(&s, id), Status::Active);
    assert_eq!(s.history(id).unwrap().len(), 1);
}

#[test]
fn disputed_entries_are_never_optimized() {
    let (_dir, mut s) = store();
    let id = add(
        &mut s,
        "A disputed memory entry with outdated instructions",
        Origin::Worker,
        false,
    );
    s.edit(
        id,
        super::super::Edit {
            status: Some(Status::Disputed),
            ..super::super::Edit::default()
        },
        Origin::Human,
    )
    .unwrap();
    let response = parse_response(&format!(
        r#"{{"changes":[{{"action":"archive","ids":[{id}],"reason":"unused"}}]}}"#
    ))
    .unwrap();
    let run = s.submit_optimization(&response, &[]).unwrap();
    assert!(run.changes.is_empty());
    assert_eq!(run.skipped.len(), 1);
    assert_eq!(status(&s, id), Status::Disputed);
    assert!(
        s.optimization_input(vec![], jiff::Timestamp::now(), UNUSED_DAYS)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn discarding_all_leaves_nothing_waiting() {
    let (_dir, mut s) = fixture_store();
    let run = submit(&mut s);
    assert!(run.cuts.iter().any(|c| c.state == CutState::Proposed));
    let rejected = s.reject_optimization(run.id, None, None).unwrap();
    assert!(rejected.cuts.iter().all(|c| c.state == CutState::Rejected));
    assert!(rejected.changes.iter().all(|c| c.state != State::Pending));
}

#[path = "review_tests.rs"]
mod review;
