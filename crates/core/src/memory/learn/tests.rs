//! Workers learn (#2073): proposals, duplicates, status changes and the secret check.

use super::*;
use crate::memory::{Change, Filter, Status, Store};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

fn proposal(scope: Scope, text: &str, issue: &str) -> Proposal {
    Proposal {
        scope,
        kind: Kind::Fact,
        text: text.into(),
        issue: issue.into(),
        run: None,
        from_answer: false,
    }
}

fn repo() -> Scope {
    Scope::repo("acc", "o/r").unwrap()
}

#[test]
fn the_same_words_or_nearly_are_the_same_entry() {
    for (a, b) in [
        (
            "Forgejo merges only fast-forward.",
            "forgejo  merges only FAST-FORWARD",
        ),
        (
            "Use fast-forward merges on Forgejo",
            "On Forgejo, use fast-forward merges only",
        ),
        (
            "The dev forge token is in the login keychain, service `forge-dev`.",
            "Dev forge token: login keychain, service forge-dev",
        ),
        (
            "Releases go through the release workflow",
            "Releases always go through the release workflow",
        ),
    ] {
        assert!(similar(a, b), "{a} ~ {b}");
        assert!(similar(b, a), "{b} ~ {a}");
    }
}

#[test]
fn other_identifiers_numbers_or_a_negation_are_another_entry() {
    for (a, b) in [
        (
            "Dev forge token: login keychain, service forge-dev, account ci",
            "Dev forge token: login keychain, service forge-prod, account ci",
        ),
        (
            "The test lab NAS is on port 3300",
            "The test lab NAS is on port 3000",
        ),
        ("Use squash merges", "Never use squash merges"),
        ("Benutze Squash-Merges", "Benutze keine Squash-Merges"),
        (
            "Builds need the Xcode command line tools",
            "Windows builds need Visual Studio with the C++ workload",
        ),
        ("", "anything"),
    ] {
        assert!(!similar(a, b), "{a} !~ {b}");
    }
}

#[test]
fn a_proposal_waits_as_proposed_and_counts_its_issue() {
    let (_dir, mut store) = store();
    let learned = store
        .propose(proposal(
            repo(),
            "Tests need GITOODO_UI_AUTOMATION=1",
            "acc/o/r#1",
        ))
        .unwrap();
    assert_eq!(learned.outcome, Outcome::New);
    let entry = learned.entry;
    assert_eq!(entry.status, Status::Proposed);
    assert_eq!(entry.origin, Origin::Worker);
    assert_eq!(entry.scope, repo());
    assert_eq!(entry.seen_in, 1);
    let history = store.history(entry.id).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].note.as_deref(), Some("proposed on acc/o/r#1"));
}

#[test]
fn concurrent_workers_share_one_entry_and_confirm_it_once() {
    let (dir, store) = store();
    let start = std::sync::Barrier::new(3);
    std::thread::scope(|threads| {
        for number in 1..=3 {
            let mut writer = Store::open_in(dir.path()).unwrap();
            let start = &start;
            threads.spawn(move || {
                start.wait();
                writer
                    .propose(proposal(
                        repo(),
                        "Review deployments in pairs",
                        &format!("acc/o/r#{number}"),
                    ))
                    .unwrap();
            });
        }
    });
    let entries = store.list(&Filter::default()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].seen_in, 3);
    assert_eq!(entries[0].status, Status::Active);
    assert_eq!(store.history(entries[0].id).unwrap().len(), 2);
}

#[test]
fn duplicates_are_merged_and_three_issues_confirm_a_proposal() {
    let (_dir, mut store) = store();
    let first = store
        .propose(proposal(
            Scope::Global,
            "Forgejo merges only fast-forward.",
            "acc/o/r#1",
        ))
        .unwrap()
        .entry;
    // The same issue again (a restarted run) counts once.
    let again = store
        .propose(proposal(
            Scope::Global,
            "forgejo merges only fast-forward",
            "acc/o/r#1",
        ))
        .unwrap();
    assert_eq!(again.outcome, Outcome::Known);
    assert_eq!((again.entry.id, again.entry.seen_in), (first.id, 1));
    // A near duplicate from another issue: merged, the text stays.
    let second = store
        .propose(proposal(
            Scope::Global,
            "On Forgejo merges are only fast-forward",
            "acc/o/other#7",
        ))
        .unwrap();
    assert_eq!(second.outcome, Outcome::Known);
    assert_eq!(second.entry.status, Status::Proposed);
    assert_eq!(second.entry.seen_in, 2);
    assert_eq!(second.entry.text, "Forgejo merges only fast-forward.");
    let third = store
        .propose(proposal(
            Scope::Global,
            "Forgejo: merges only fast-forward",
            "acc/x/y#3",
        ))
        .unwrap();
    assert_eq!(third.outcome, Outcome::Confirmed);
    assert_eq!(third.entry.status, Status::Active);
    assert_eq!(third.entry.version, 2);
    let history = store.history(first.id).unwrap();
    assert_eq!(history[1].change, Change::Confirmed);
    assert_eq!(history[1].origin, Origin::Worker);
    assert_eq!(
        history[1].note.as_deref(),
        Some("proposed by workers of 3 issues")
    );
    // One entry in all.
    let all = store
        .list(&Filter {
            statuses: Vec::new(),
            ..Filter::default()
        })
        .unwrap();
    assert_eq!(all.len(), 1);
    // A fourth issue: known, still one version more is not made.
    let fourth = store
        .propose(proposal(
            Scope::Global,
            "Forgejo merges only fast-forward",
            "acc/x/z#4",
        ))
        .unwrap();
    assert_eq!(fourth.outcome, Outcome::Known);
    assert_eq!(fourth.entry.version, 2);
}

#[test]
fn a_person_approves_a_proposal_at_once() {
    let (_dir, mut store) = store();
    let id = store
        .propose(proposal(
            Scope::Global,
            "Prefers German issue titles",
            "acc/o/r#1",
        ))
        .unwrap()
        .entry
        .id;
    let entry = store
        .edit(
            id,
            crate::memory::Edit {
                status: Some(Status::Active),
                ..Default::default()
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!(entry.status, Status::Active);
    assert_eq!(store.history(id).unwrap()[1].change, Change::Approved);
}

#[test]
fn a_repo_proposal_meets_global_entries_and_other_repositories_stay_apart() {
    let (_dir, mut store) = store();
    let global = store
        .propose(proposal(
            Scope::Global,
            "The NAS forge is on port 3300",
            "acc/o/r#1",
        ))
        .unwrap()
        .entry;
    let merged = store
        .propose(proposal(repo(), "NAS forge is on port 3300", "acc/o/r#2"))
        .unwrap();
    assert_eq!(merged.entry.id, global.id);
    // A global proposal meets its own repository's entry.
    let own = store
        .propose(proposal(
            repo(),
            "Run make e2e before a pull request",
            "acc/o/r#3",
        ))
        .unwrap()
        .entry;
    let met = store
        .propose(proposal(
            Scope::Global,
            "Run make e2e before every pull request",
            "acc/o/r#4",
        ))
        .unwrap();
    assert_eq!(met.entry.id, own.id);
    // Another repository's entry is not this one's duplicate.
    let other = store
        .propose(proposal(
            Scope::repo("acc", "o/other").unwrap(),
            "Run make e2e before a pull request",
            "acc/o/other#1",
        ))
        .unwrap();
    assert_eq!(other.outcome, Outcome::New);
    assert_ne!(other.entry.id, own.id);
}

#[test]
fn archived_and_disputed_entries_stay_as_a_person_left_them() {
    let (_dir, mut store) = store();
    let id = store
        .propose(proposal(
            Scope::Global,
            "Builds run on the NAS",
            "acc/o/r#1",
        ))
        .unwrap()
        .entry
        .id;
    store.archive(id, Origin::Human).unwrap();
    for issue in ["acc/o/r#2", "acc/o/r#3", "acc/o/r#4"] {
        let learned = store
            .propose(proposal(Scope::Global, "Builds run on the NAS", issue))
            .unwrap();
        assert_eq!(learned.outcome, Outcome::Known);
        assert_eq!(learned.entry.status, Status::Archived);
    }
    assert!(
        remembered(
            &store
                .propose(proposal(
                    Scope::Global,
                    "Builds run on the NAS",
                    "acc/o/r#5"
                ))
                .unwrap()
        )
        .contains("archived")
    );
}

#[test]
fn a_dispute_marks_the_entry_and_keeps_it() {
    let (_dir, mut store) = store();
    let entry = store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Location,
            text: "Test token: login keychain, service old-forge".into(),
            origin: Origin::Human,
            status: Status::Active,
            pinned: false,
        })
        .unwrap();
    let (disputed, changed) = store
        .dispute(
            entry.id,
            "  the service is called forge-dev now  ",
            ("acc", "o/r"),
            "acc/o/r#9",
        )
        .unwrap();
    assert!(changed);
    assert_eq!(disputed.status, Status::Disputed);
    assert_eq!(disputed.text, entry.text, "kept as it was");
    assert_eq!(
        disputed.note.as_deref(),
        Some("acc/o/r#9: the service is called forge-dev now")
    );
    let history = store.history(entry.id).unwrap();
    assert_eq!(history[1].change, Change::Disputed);
    assert_eq!(history[1].origin, Origin::Worker);
    assert_eq!(
        history[1].note.as_deref(),
        Some("acc/o/r#9: the service is called forge-dev now")
    );
    // Disputing again changes nothing.
    let (_, again) = store
        .dispute(entry.id, "still wrong", ("acc", "o/r"), "acc/o/r#10")
        .unwrap();
    assert!(!again);
    assert_eq!(store.history(entry.id).unwrap().len(), 2);
    // A person restores it: the reason goes, the history keeps it.
    let restored = store
        .edit(
            entry.id,
            crate::memory::Edit {
                status: Some(Status::Active),
                ..Default::default()
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!(restored.note, None);
    assert_eq!(store.history(entry.id).unwrap()[2].change, Change::Restored);
    // Undo of the restore: disputed again, with its reason.
    let reverted = store.revert(entry.id, 2, Origin::Human).unwrap();
    assert_eq!(reverted.status, Status::Disputed);
    assert_eq!(
        reverted.note.as_deref(),
        Some("acc/o/r#9: the service is called forge-dev now")
    );
}

#[test]
fn a_worker_disputes_only_what_applies_to_its_repository() {
    let (_dir, mut store) = store();
    let other = store
        .add(NewEntry {
            scope: Scope::repo("acc", "o/other").unwrap(),
            kind: Kind::Fact,
            text: "Other repository note".into(),
            origin: Origin::Human,
            status: Status::Active,
            pinned: false,
        })
        .unwrap();
    assert!(matches!(
        store.dispute(other.id, "wrong", ("acc", "o/r"), "acc/o/r#1"),
        Err(MemoryError::NotFound(_))
    ));
    assert!(matches!(
        store.dispute(999, "wrong", ("acc", "o/r"), "acc/o/r#1"),
        Err(MemoryError::NotFound(999))
    ));
    assert_eq!(store.get(other.id).unwrap().unwrap().status, Status::Active);
}

#[test]
fn secrets_are_refused_in_proposals_and_reasons() {
    let (dir, mut store) = store();
    let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0".repeat(2));
    let err = store
        .propose(proposal(
            Scope::Global,
            &format!("The CI token is {token}"),
            "acc/o/r#1",
        ))
        .unwrap_err();
    assert!(matches!(err, MemoryError::Secret(_)));
    assert!(!err.to_string().contains(&token));
    let id = store
        .propose(proposal(
            Scope::Global,
            "CI token: login keychain, service ci",
            "acc/o/r#1",
        ))
        .unwrap()
        .entry
        .id;
    let err = store
        .dispute(
            id,
            &format!("the token is {token} now"),
            ("acc", "o/r"),
            "acc/o/r#1",
        )
        .unwrap_err();
    assert!(matches!(err, MemoryError::Secret(_)));
    assert_eq!(store.get(id).unwrap().unwrap().status, Status::Proposed);
    // Through the worker's request, too: the message names the kind, never the value.
    let message = apply(
        dir.path(),
        ("acc", "o/r"),
        ("acc/o/r#1", "run-1"),
        &WorkerMemory::Remember {
            scope: LearnScope::Global,
            kind: Kind::Fact,
            text: format!("password={token}"),
            from_answer: false,
            everywhere: true,
        },
    )
    .unwrap_err();
    assert!(message.starts_with(REFUSED), "{message}");
    assert!(!message.contains(&token), "{message}");
}

#[test]
fn reasons_must_say_something_short() {
    assert!(matches!(validate_reason("  "), Err(MemoryError::Empty)));
    assert!(matches!(
        validate_reason(&"x".repeat(MAX_REASON_CHARS + 1)),
        Err(MemoryError::ReasonTooLong { .. })
    ));
    assert_eq!(validate_reason(" outdated ").unwrap(), "outdated");
}

#[test]
fn a_workers_requests_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let remember = |issue: &str, from_answer: bool| {
        apply(
            dir.path(),
            ("acc", "o/r"),
            (issue, issue),
            &WorkerMemory::Remember {
                scope: LearnScope::Global,
                kind: Kind::Preference,
                text: "The user wants changelog entries in English".into(),
                from_answer,
                everywhere: true,
            },
        )
    };
    let first = remember("acc/o/r#1", true).unwrap();
    assert!(first.starts_with("proposed as memory #1"), "{first}");
    let store = Store::open_in(dir.path()).unwrap();
    let entry = store.get(1).unwrap().unwrap();
    assert_eq!(entry.scope, Scope::Global);
    assert_eq!(entry.kind, Kind::Preference);
    assert_eq!(
        store.history(1).unwrap()[0].note.as_deref(),
        Some("from a person's answer on acc/o/r#1")
    );
    drop(store);
    assert!(remember("acc/o/r#2", false).unwrap().contains("2 of 3"));
    assert!(remember("acc/o/r#3", false).unwrap().contains("active now"));
    assert!(remember("acc/o/r#4", false).unwrap().contains("in use"));

    let disputed = apply(
        dir.path(),
        ("acc", "o/r"),
        ("acc/o/r#5", "run-5"),
        &WorkerMemory::Dispute {
            id: 1,
            reason: "the changelog is German since November".into(),
        },
    )
    .unwrap();
    assert!(disputed.contains("disputed now"), "{disputed}");
    let missing = apply(
        dir.path(),
        ("acc", "o/r"),
        ("acc/o/r#5", "run-5"),
        &WorkerMemory::Dispute {
            id: 42,
            reason: "wrong".into(),
        },
    )
    .unwrap_err();
    assert_eq!(missing, "memory: no memory entry 42");
}

#[test]
fn the_request_survives_the_wire() {
    for request in [
        WorkerMemory::Remember {
            scope: LearnScope::Repo,
            kind: Kind::Location,
            text: "x".into(),
            from_answer: true,
            everywhere: true,
        },
        WorkerMemory::Dispute {
            id: 3,
            reason: "old".into(),
        },
    ] {
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<WorkerMemory>(&json).unwrap(),
            request
        );
    }
    let plain: WorkerMemory =
        serde_json::from_str(r#"{"op":"remember","scope":"global","kind":"fact","text":"t"}"#)
            .unwrap();
    assert!(matches!(
        plain,
        WorkerMemory::Remember {
            from_answer: false,
            ..
        }
    ));
}

fn worker_remember(dir: &std::path::Path, run: &str, text: &str) -> Result<String, String> {
    apply(
        dir,
        ("acc", "o/r"),
        ("acc/o/r#7", run),
        &WorkerMemory::Remember {
            scope: LearnScope::Global,
            kind: Kind::Procedure,
            text: text.into(),
            from_answer: false,
            everywhere: true,
        },
    )
}

/// #2236: a run proposes one new entry; the second is refused with the first one's number,
/// a merge into an existing entry still goes through, and the next run may propose again.
#[test]
fn a_run_proposes_at_most_one_new_entry() {
    let dir = tempfile::tempdir().unwrap();
    let first = worker_remember(
        dir.path(),
        "run-a",
        "Signing fails offline: rebuild unsigned.",
    );
    assert!(first.unwrap().starts_with("proposed as memory #1"));
    let second = worker_remember(
        dir.path(),
        "run-a",
        "The NAS forge needs fast-forward merges.",
    )
    .unwrap_err();
    assert!(second.starts_with(REFUSED), "{second}");
    assert!(second.contains("already proposed memory #1"), "{second}");
    assert!(second.contains("at most 1 entry"), "{second}");
    // The same note again is a merge, not a second entry.
    let again = worker_remember(
        dir.path(),
        "run-a",
        "Signing fails offline: rebuild unsigned",
    )
    .unwrap();
    assert!(again.contains("merged into memory #1"), "{again}");
    let next = worker_remember(
        dir.path(),
        "run-b",
        "The NAS forge needs fast-forward merges.",
    );
    assert!(next.unwrap().starts_with("proposed as memory #2"));
    let store = Store::open_in(dir.path()).unwrap();
    assert_eq!(store.list(&Filter::default()).unwrap().len(), 2);
}

/// #2236: more than 40 words or a text over the token cap is refused with what to do about it,
/// and nothing is stored; a person's own entry may be longer.
#[test]
fn long_proposals_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let words = vec!["word"; MAX_PROPOSAL_WORDS + 1].join(" ");
    let refused = worker_remember(dir.path(), "run-a", &words).unwrap_err();
    assert!(refused.contains("41 words, at most 40"), "{refused}");
    let at_limit = vec!["word"; MAX_PROPOSAL_WORDS].join(" ");
    assert!(check_proposal_size(&at_limit).is_ok());
    let dense = format!("Use {}", "/very/long/path/segment".repeat(20));
    let refused = worker_remember(dir.path(), "run-a", &dense).unwrap_err();
    assert!(refused.contains("tokens, at most 80"), "{refused}");
    let store = Store::open_in(dir.path()).unwrap();
    assert!(store.list(&Filter::default()).unwrap().is_empty());
    // The refusals did not use up the run's proposal.
    drop(store);
    assert!(worker_remember(dir.path(), "run-a", "Short and useful.").is_ok());
}

/// #2241: memory keeps lessons for every repository. A worker's lesson about its repository
/// becomes a note of it, whether it was proposed for the repository or (by mistake) for every
/// repository; a lesson the rules cannot place needs the worker's `--everywhere`.
#[test]
fn a_workers_lessons_go_to_memory_or_to_their_repository_as_notes() {
    let dir = tempfile::tempdir().unwrap();
    let remember = |issue: &str, scope: LearnScope, text: &str, everywhere: bool| {
        apply(
            dir.path(),
            ("forge", "acme/phone"),
            (issue, issue),
            &WorkerMemory::Remember {
                scope,
                kind: Kind::Procedure,
                text: text.into(),
                from_answer: false,
                everywhere,
            },
        )
    };
    // For the repository: a note, and the same lesson from a second issue counts on it.
    let noted = remember(
        "forge/acme/phone#12",
        LearnScope::Repo,
        "Run the call-screen tests with the emulator's audio switched off.",
        false,
    )
    .unwrap();
    assert!(
        noted.starts_with("noted for acme/phone as note #1"),
        "{noted}"
    );
    let again = remember(
        "forge/acme/phone#15",
        LearnScope::Repo,
        "Run the call-screen tests with the emulator's audio switched off.",
        false,
    )
    .unwrap();
    assert!(again.contains("merged into note #1"), "{again}");
    // For every repository, but about this one's tests: a note too, and the worker reads why.
    let rerouted = remember(
        "forge/acme/phone#16",
        LearnScope::Global,
        "The jitter buffer latency test is flaky under load; run it with --test-threads=1.",
        true,
    )
    .unwrap();
    assert!(
        rerouted.starts_with("noted for acme/phone as note #2"),
        "{rerouted}"
    );
    assert!(rerouted.contains("not a memory entry"), "{rerouted}");
    // About the workflow: memory.
    let harness = remember(
        "forge/acme/phone#17",
        LearnScope::Global,
        "Rebase the branch on origin/dev before pushing; the forge only takes fast-forward \
         merges.",
        false,
    )
    .unwrap();
    assert!(harness.starts_with("proposed as memory #1"), "{harness}");
    // The rules cannot tell: refused with both ways out, then confirmed by the worker.
    let unsure = remember(
        "forge/acme/phone#18",
        LearnScope::Global,
        "Prefer small, focused changes.",
        false,
    )
    .unwrap_err();
    assert!(unsure.starts_with(REFUSED), "{unsure}");
    assert!(
        unsure.contains("--scope repo") && unsure.contains("--everywhere"),
        "{unsure}"
    );
    let confirmed = remember(
        "forge/acme/phone#18",
        LearnScope::Global,
        "Prefer small, focused changes.",
        true,
    )
    .unwrap();
    assert!(
        confirmed.starts_with("proposed as memory #2"),
        "{confirmed}"
    );

    let store = Store::open_in(dir.path()).unwrap();
    let entries = store.list(&Filter::default()).unwrap();
    assert!(entries.iter().all(|e| e.scope == Scope::Global));
    assert_eq!(entries.len(), 2);
    let notes = store.notes("forge", "acme/phone", true).unwrap();
    assert_eq!(
        notes.iter().map(|n| (n.id, n.seen)).collect::<Vec<_>>(),
        [(1, 2), (2, 1)]
    );
    assert_eq!(
        notes[0].sources,
        ["forge/acme/phone#12", "forge/acme/phone#15"]
    );
}

/// #2241, the user's own examples (anonymised): five lessons workers proposed for every
/// repository, each about one repository, its stack, its tools or a person. Even confirmed with
/// `--everywhere`, none becomes a memory entry or a "Remember?" card; each is a note of the
/// repository it came from.
#[test]
fn repository_lessons_never_become_memory_cards() {
    const LESSONS: [&str; 5] = [
        // One repository's latency test.
        "When a latency check over a jitter-buffer replay flaps between two levels about 20 ms \
         apart, replay the same arrivals with the receive path started later: the buffer is \
         anchored on a start-up transient, not on a regression.",
        // A linter version and test helpers of one stack.
        "Since Clippy 1.99, allow-unwrap-in-tests no longer exempts helper functions in \
         integration tests; put #![cfg(test)] at the top of each integration test file.",
        // A database trick of one project.
        "On macOS workers a throwaway mysqld (Homebrew mysql@8.4) can run from a datadir in the \
         scratchpad; pass a short --socket and connect over TCP on a spare port.",
        // A command for working on Gitoodo itself.
        "'gitoodo trace OWNER/REPO#N --local' shows the work state of a referenced issue; with \
         --output also the log of an earlier worker run.",
        // A person.
        "Satellite workers refuse 'gitoodo worker follow-up'. Mara does not create follow-up \
         issues: put complete drafts into the pull request description; never ask Mara.",
    ];
    let dir = tempfile::tempdir().unwrap();
    for (n, text) in LESSONS.iter().enumerate() {
        let issue = format!("forge/acme/phone#{}", 100 + n);
        let message = apply(
            dir.path(),
            ("forge", "acme/phone"),
            (&issue, &issue),
            &WorkerMemory::Remember {
                scope: LearnScope::Global,
                kind: Kind::Procedure,
                text: (*text).into(),
                from_answer: false,
                everywhere: true,
            },
        )
        .unwrap();
        assert!(
            message.starts_with("noted for acme/phone") && message.contains("not a memory entry"),
            "{text}: {message}"
        );
    }
    let store = Store::open_in(dir.path()).unwrap();
    assert!(store.list(&Filter::default()).unwrap().is_empty());
    assert!(store.inbox(&[]).unwrap().is_empty());
    assert_eq!(store.notes("forge", "acme/phone", true).unwrap().len(), 5);
}
