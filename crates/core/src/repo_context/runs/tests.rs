use super::*;
use crate::memory::Kind;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

const REPO: (&str, &str) = ("forge", "acme/app");

fn ts(s: &str) -> jiff::Timestamp {
    s.parse().unwrap()
}

fn run(state: RunState, at: &str) -> Run {
    Run {
        id: 1,
        account: "forge".into(),
        repo: "acme/app".into(),
        at: at.into(),
        state,
        record: RunRecord {
            pull: Some(12),
            ..RunRecord::default()
        },
    }
}

fn size(tokens: usize, baseline: Option<usize>) -> Size {
    Size {
        at: "2026-11-20T00:00:00Z".into(),
        tokens,
        baseline,
        files: Vec::new(),
    }
}

#[test]
fn notes_or_clear_growth_make_a_repository_due_at_most_weekly() {
    let now = ts("2026-11-25T12:00:00Z");
    let base = Facts {
        enabled: true,
        ..Facts::default()
    };
    assert_eq!(due(&base, now), Err(NotDue::Nothing));
    let notes = Facts {
        waiting_notes: 2,
        ..base.clone()
    };
    assert_eq!(due(&notes, now), Ok(Due::Notes { count: 2 }));
    // Growth needs 20 % and 300 tokens over the baseline.
    let small = size(1100, Some(1000));
    let grown_size = size(1300, Some(1000));
    let tiny = size(500, Some(300));
    for (s, expect) in [
        (&small, Err(NotDue::Nothing)),
        (
            &grown_size,
            Ok(Due::Grown {
                baseline: 1000,
                tokens: 1300,
            }),
        ),
        (&tiny, Err(NotDue::Nothing)),
    ] {
        let facts = Facts {
            size: Some(s),
            ..base.clone()
        };
        assert_eq!(due(&facts, now), expect);
    }
    // A run six days ago: not yet; eight days ago: due again. A failed run does not count.
    let recent = [run(RunState::Merged, "2026-11-19T12:00:00Z")];
    let older = [run(RunState::Closed, "2026-11-17T12:00:00Z")];
    let failed = [run(RunState::Failed, "2026-11-25T11:00:00Z")];
    for (runs, expect) in [
        (&recent[..], Err(NotDue::Recent)),
        (&older[..], Ok(Due::Notes { count: 2 })),
        (&failed[..], Ok(Due::Notes { count: 2 })),
    ] {
        let facts = Facts {
            runs,
            ..notes.clone()
        };
        assert_eq!(due(&facts, now), expect);
    }
}

#[test]
fn an_open_pull_request_or_the_switch_holds_even_a_request() {
    let now = ts("2026-11-25T12:00:00Z");
    let open = [run(RunState::Open, "2026-10-01T00:00:00Z")];
    let recent = [run(RunState::Merged, "2026-11-25T00:00:00Z")];
    let requested = Facts {
        enabled: true,
        requested: true,
        waiting_notes: 3,
        ..Facts::default()
    };
    assert_eq!(due(&requested, now), Ok(Due::Requested));
    assert_eq!(
        due(
            &Facts {
                runs: &recent,
                ..requested.clone()
            },
            now
        ),
        Ok(Due::Requested),
        "a request skips the weekly limit"
    );
    assert_eq!(
        due(
            &Facts {
                runs: &open,
                ..requested.clone()
            },
            now
        ),
        Err(NotDue::OpenPull { pull: Some(12) })
    );
    assert_eq!(
        due(
            &Facts {
                enabled: false,
                ..requested
            },
            now
        ),
        Err(NotDue::Off)
    );
}

#[test]
fn a_recorded_run_takes_its_notes_and_blocks_until_its_pull_request_settles() {
    let (_dir, mut store) = store();
    let (a, _) = store
        .add_note(REPO, Kind::Fact, "Use make e2e.", "x#1")
        .unwrap();
    let (b, _) = store
        .add_note(REPO, Kind::Fact, "The CI is slow on Fridays.", "x#2")
        .unwrap();
    let (c, _) = store
        .add_note(REPO, Kind::Fact, "Deploys go through staging first.", "x#3")
        .unwrap();
    let first = store
        .record_context_size(
            REPO,
            &[FileSize {
                path: "CLAUDE.md".into(),
                tokens: 1000,
            }],
        )
        .unwrap();
    assert_eq!(first.baseline, Some(1000));
    let record = RunRecord {
        pull: Some(7),
        tokens_before: 1000,
        tokens_after: 900,
        notes_taken: vec![a.id],
        notes_skipped: vec![Skip {
            note: b.id,
            reason: "the code shows it".into(),
        }],
        ..RunRecord::default()
    };
    let id = store
        .record_context_run(REPO, RunState::Open, &record)
        .unwrap();
    let waiting: Vec<i64> = store
        .notes("forge", "acme/app", true)
        .unwrap()
        .iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(waiting, [c.id], "taken and skipped notes wait no longer");
    let runs = store.context_runs("forge", "acme/app").unwrap();
    assert_eq!(store.open_context_runs().unwrap().len(), 1);
    let facts = Facts {
        enabled: true,
        runs: &runs,
        waiting_notes: 1,
        requested: true,
        size: None,
    };
    assert_eq!(
        due(&facts, jiff::Timestamp::now()),
        Err(NotDue::OpenPull { pull: Some(7) })
    );
    // The baseline stays while the run is open, and a new size counts against it.
    let grown = store
        .record_context_size(
            REPO,
            &[FileSize {
                path: "CLAUDE.md".into(),
                tokens: 1500,
            }],
        )
        .unwrap();
    assert_eq!((grown.tokens, grown.baseline), (1500, Some(1000)));
    store.set_context_run_state(id, RunState::Merged).unwrap();
    assert!(store.open_context_runs().unwrap().is_empty());
    let after = store
        .record_context_size(
            REPO,
            &[FileSize {
                path: "CLAUDE.md".into(),
                tokens: 900,
            }],
        )
        .unwrap();
    assert_eq!(
        after.baseline,
        Some(900),
        "a settled run starts a new baseline"
    );
    let runs = store.context_runs("forge", "ACME/app").unwrap();
    assert_eq!(runs[0].state, RunState::Merged);
    assert_eq!(runs[0].record.tokens_after, 900);
}

#[test]
fn a_failed_run_leaves_the_notes_waiting() {
    let (_dir, mut store) = store();
    let (a, _) = store
        .add_note(REPO, Kind::Fact, "Use make e2e.", "x#1")
        .unwrap();
    store
        .record_context_run(
            REPO,
            RunState::Failed,
            &RunRecord {
                notes_taken: vec![a.id],
                error: Some("refused".into()),
                ..RunRecord::default()
            },
        )
        .unwrap();
    assert_eq!(store.notes("forge", "acme/app", true).unwrap().len(), 1);
}
