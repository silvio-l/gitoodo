//! The one-time move of repository entries to notes (memory schema version 5, #2241).

use crate::memory::{Origin, Status, Store, path_in};
use rusqlite::params;

fn count(store: &Store, sql: &str) -> i64 {
    store.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Counts as stated in the pull request: entries by scope and status, notes.
fn counts(store: &Store) -> (i64, i64, i64, i64) {
    (
        count(
            store,
            "SELECT count(*) FROM entries WHERE account IS NULL AND status != 'archived'",
        ),
        count(
            store,
            "SELECT count(*) FROM entries WHERE account IS NOT NULL AND status != 'archived'",
        ),
        count(
            store,
            "SELECT count(*) FROM entries WHERE status = 'archived'",
        ),
        count(
            store,
            "SELECT count(*) FROM sqlite_master WHERE name = 'repo_notes'",
        ),
    )
}

#[test]
fn repository_entries_become_notes_once_and_are_archived_with_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    {
        let store = Store::open_at_version(&path, 4).unwrap();
        let insert = |account: Option<&str>, repo: Option<&str>, text: &str, status: &str| {
            store
                .conn()
                .execute(
                    "INSERT INTO entries (account, repo, kind, text, origin, status, created,
                                          updated)
                     VALUES (?1, ?2, 'procedure', ?3, 'worker', ?4, '2026-10-01T00:00:00Z',
                             '2026-10-01T00:00:00Z')",
                    params![account, repo, text, status],
                )
                .unwrap();
            let id = store.conn().last_insert_rowid();
            store
                .conn()
                .execute(
                    "INSERT INTO history (entry_id, version, at, change, origin, account, repo,
                                          kind, text, status, pinned)
                     VALUES (?1, 1, '2026-10-01T00:00:00Z', 'created', 'worker', ?2, ?3,
                             'procedure', ?4, ?5, 0)",
                    params![id, account, repo, text, status],
                )
                .unwrap();
            id
        };
        insert(None, None, "Answer in the language of the issue.", "active");
        insert(None, None, "Prefer small pull requests.", "proposed");
        let active = insert(Some("forge"), Some("acme/app"), "Run make e2e.", "active");
        for issue in ["forge/acme/app#1", "forge/acme/app#2"] {
            store
                .conn()
                .execute(
                    "INSERT INTO sightings (entry_id, issue, at) VALUES (?1, ?2, 't')",
                    params![active, issue],
                )
                .unwrap();
        }
        insert(
            Some("forge"),
            Some("acme/app"),
            "The CI runs on push.",
            "proposed",
        );
        insert(Some("forge"), Some("acme/web"), "Wrong claim.", "disputed");
        insert(Some("forge"), Some("acme/web"), "Old.", "archived");
        // Before: 2 global entries in use, 3 repository entries in use, 1 archived, no notes.
        assert_eq!(counts(&store), (2, 3, 1, 0));
    }
    let store = Store::open(&path).unwrap();
    // After: the global entries stay, every repository entry is archived, two became notes.
    assert_eq!(counts(&store), (2, 0, 4, 1));
    let notes = store.all_notes().unwrap();
    let moved: Vec<(&str, &str, i64, Vec<String>)> = notes
        .iter()
        .map(|n| (n.repo.as_str(), n.text.as_str(), n.seen, n.sources.clone()))
        .collect();
    assert_eq!(
        moved,
        vec![
            ("acme/app", "Run make e2e.", 2, vec!["memory #3".to_owned()]),
            (
                "acme/app",
                "The CI runs on push.",
                1,
                vec!["memory #4".to_owned()]
            ),
        ]
    );
    assert_eq!(notes[0].entry_id, Some(3));
    assert!(notes.iter().all(|n| n.run_id.is_none()));
    let entry = store.get(3).unwrap().unwrap();
    assert_eq!(entry.status, Status::Archived);
    let history = store.history(3).unwrap();
    let last = history.last().unwrap();
    assert_eq!((history.len(), last.version), (2, 2));
    assert_eq!(
        (last.status, last.origin),
        (Status::Archived, Origin::Optimization)
    );
    assert!(last.note.as_deref().unwrap().contains("note of acme/app"));
    let disputed = store.history(5).unwrap();
    assert!(
        disputed
            .last()
            .unwrap()
            .note
            .as_deref()
            .unwrap()
            .contains("not handed over")
    );
    assert_eq!(
        store.history(6).unwrap().len(),
        1,
        "an archived entry stays as it was"
    );
    assert!(dir.path().join("memory.sqlite.v4.bak").exists());
    drop(store);
    // Opening again moves nothing twice.
    let store = Store::open(&path).unwrap();
    assert_eq!(store.all_notes().unwrap().len(), 2);
}
