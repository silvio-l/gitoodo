use super::*;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

fn new(text: &str) -> NewEntry {
    NewEntry {
        scope: Scope::Global,
        kind: Kind::Location,
        text: text.into(),
        origin: Origin::Human,
        status: Status::Active,
        pinned: false,
    }
}

fn repo(account: &str, name: &str) -> Scope {
    Scope::repo(account, name).unwrap()
}

#[test]
fn a_new_file_has_the_current_schema() {
    let (dir, store) = store();
    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, i64::try_from(schema::MIGRATIONS.len()).unwrap());
    for table in ["entries", "history", "sightings"] {
        let n: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{table}");
    }
    assert!(dir.path().join(FILE_NAME).exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(dir.path().join(FILE_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn entries_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let id = Store::open_in(dir.path())
        .unwrap()
        .add(new(
            "The NAS forge token: login keychain, service nas-forge",
        ))
        .unwrap()
        .id;
    let store = Store::open_in(dir.path()).unwrap();
    assert_eq!(
        store.get(id).unwrap().unwrap().text,
        "The NAS forge token: login keychain, service nas-forge"
    );
}

#[test]
fn a_migration_keeps_every_entry_and_leaves_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    let id = {
        let mut store = Store::open(&path).unwrap();
        store.add(new("keep me")).unwrap().id
    };
    // A later build adds a column: one step more.
    let mut migrations = schema::MIGRATIONS.to_vec();
    migrations.push("ALTER TABLE entries ADD COLUMN extra TEXT NOT NULL DEFAULT '';");
    let store = Store::open_with(&path, &migrations).unwrap();
    assert_eq!(store.get(id).unwrap().unwrap().text, "keep me");
    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, i64::try_from(migrations.len()).unwrap());
    let extra: String = store
        .conn
        .query_row("SELECT extra FROM entries WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(extra, "");
    let backup = dir
        .path()
        .join(format!("memory.sqlite.v{}.bak", schema::MIGRATIONS.len()));
    let old = Store::open(&backup).unwrap();
    assert_eq!(old.get(id).unwrap().unwrap().text, "keep me");
}

#[test]
fn a_file_of_version_1_learns_to_learn() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    {
        let store = Store::open_with(&path, &schema::MIGRATIONS[..1]).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO entries (kind, text, origin, status, created, updated)
                 VALUES ('fact', 'from version 1', 'human', 'active', 't', 't')",
                [],
            )
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let entry = store.get(1).unwrap().unwrap();
    assert_eq!(entry.text, "from version 1");
    assert_eq!((entry.note, entry.seen_in), (None, 0));
    let backup = Connection::open(dir.path().join("memory.sqlite.v1.bak")).unwrap();
    let version: i64 = backup
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 1);
}

#[test]
fn a_failed_migration_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    let id = Store::open(&path)
        .unwrap()
        .add(new("still here"))
        .unwrap()
        .id;
    let mut broken = schema::MIGRATIONS.to_vec();
    broken.push("ALTER TABLE entries ADD COLUMN extra TEXT; THIS IS NOT SQL;");
    assert!(Store::open_with(&path, &broken).is_err());
    let store = Store::open(&path).unwrap();
    assert_eq!(store.get(id).unwrap().unwrap().text, "still here");
    let columns: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('entries') WHERE name = 'extra'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(columns, 0);
}

#[test]
fn a_newer_or_damaged_file_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    Store::open(&path)
        .unwrap()
        .add(new("from the future"))
        .unwrap();
    {
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
    }
    assert!(matches!(
        Store::open(&path),
        Err(MemoryError::NewerSchema { found: 99, .. })
    ));
    let conn = Connection::open(&path).unwrap();
    let n: i64 = conn
        .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);

    let junk = dir.path().join("junk.sqlite");
    std::fs::write(
        &junk,
        b"this is no database, just bytes that stay as they are",
    )
    .unwrap();
    assert!(matches!(Store::open(&junk), Err(MemoryError::Corrupt)));
    assert_eq!(
        std::fs::read(&junk).unwrap(),
        b"this is no database, just bytes that stay as they are"
    );
}

#[test]
fn add_get_list_and_remove() {
    let (_dir, mut store) = store();
    let a = store.add(new("  global location  ")).unwrap();
    assert_eq!(a.text, "global location");
    assert_eq!((a.version, a.use_count, a.last_used.clone()), (1, 0, None));
    assert_eq!(a.created, a.updated);
    let b = store
        .add(NewEntry {
            scope: repo("acc1", "owner/app"),
            kind: Kind::Preference,
            pinned: true,
            ..new("squash merges here")
        })
        .unwrap();
    let c = store
        .add(NewEntry {
            scope: repo("acc2", "owner/app"),
            status: Status::Proposed,
            origin: Origin::Worker,
            ..new("other account")
        })
        .unwrap();
    let ids = |f: &Filter| -> Vec<i64> { store.list(f).unwrap().iter().map(|e| e.id).collect() };
    // Pinned first.
    assert_eq!(ids(&Filter::default()), vec![b.id, a.id, c.id]);
    let applies = Filter {
        scope: ScopeFilter::AppliesTo {
            account: "acc1".into(),
            repo: "Owner/App".into(),
        },
        ..Filter::default()
    };
    assert_eq!(ids(&applies), vec![b.id, a.id]);
    let global = Filter {
        scope: ScopeFilter::Global,
        ..Filter::default()
    };
    assert_eq!(ids(&global), vec![a.id]);
    let proposed = Filter {
        statuses: vec![Status::Proposed],
        ..Filter::default()
    };
    assert_eq!(ids(&proposed), vec![c.id]);
    let prefs = Filter {
        kind: Some(Kind::Preference),
        ..Filter::default()
    };
    assert_eq!(ids(&prefs), vec![b.id]);

    store.remove(b.id).unwrap();
    assert_eq!(store.get(b.id).unwrap(), None);
    assert!(matches!(store.remove(b.id), Err(MemoryError::NotFound(_))));
    assert!(matches!(store.history(b.id), Err(MemoryError::NotFound(_))));
    let orphans: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM history WHERE entry_id = ?1",
            [b.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
}

#[test]
fn scopes_are_checked() {
    assert!(Scope::repo("", "o/r").is_err());
    assert!(Scope::repo("a", "noslash").is_err());
    assert!(Scope::repo("a", "o/ r").is_err());
    assert!(Scope::repo("a", "o//r").is_err());
    assert_eq!(
        Scope::repo(" a ", "group/sub/name/").unwrap(),
        Scope::Repo {
            account: "a".into(),
            repo: "group/sub/name".into()
        }
    );
    assert_eq!(repo("a", "o/r").label(), "o/r (a)");
}

#[test]
fn edits_archive_and_revert_keep_every_version() {
    let (_dir, mut store) = store();
    let id = store
        .add(NewEntry {
            status: Status::Proposed,
            origin: Origin::Worker,
            ..new("first text")
        })
        .unwrap()
        .id;
    let approved = store
        .edit(
            id,
            Edit {
                status: Some(Status::Active),
                ..Edit::default()
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!((approved.version, approved.status), (2, Status::Active));
    let edited = store
        .edit(
            id,
            Edit {
                text: Some("second text".into()),
                kind: Some(Kind::Procedure),
                pinned: Some(true),
                scope: Some(repo("a", "o/r")),
                ..Edit::default()
            },
            Origin::Optimization,
        )
        .unwrap();
    assert_eq!(edited.version, 3);
    assert_eq!(edited.origin, Origin::Worker, "the entry keeps its author");
    // Nothing new: no version.
    let same = store
        .edit(
            id,
            Edit {
                text: Some(" second text ".into()),
                ..Edit::default()
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!(same.version, 3);
    let archived = store.archive(id, Origin::Human).unwrap();
    assert_eq!((archived.status, archived.version), (Status::Archived, 4));
    assert!(store.list(&Filter::default()).unwrap().is_empty());

    let reverted = store.revert(id, 1, Origin::Human).unwrap();
    assert_eq!(reverted.text, "first text");
    assert_eq!(reverted.status, Status::Proposed);
    assert_eq!(reverted.scope, Scope::Global);
    assert_eq!(reverted.kind, Kind::Location);
    assert!(!reverted.pinned);
    assert_eq!(reverted.version, 5);

    let history = store.history(id).unwrap();
    let changes: Vec<(i64, Change, Origin)> = history
        .iter()
        .map(|v| (v.version, v.change, v.origin))
        .collect();
    assert_eq!(
        changes,
        vec![
            (1, Change::Created, Origin::Worker),
            (2, Change::Approved, Origin::Human),
            (3, Change::Edited, Origin::Optimization),
            (4, Change::Archived, Origin::Human),
            (5, Change::Reverted, Origin::Human),
        ]
    );
    assert_eq!(history[2].text, "second text");
    assert_eq!(history[2].scope, repo("a", "o/r"));
    assert!(matches!(
        store.revert(id, 9, Origin::Human),
        Err(MemoryError::NoVersion { version: 9, .. })
    ));
    // Restoring from the archive.
    store.archive(id, Origin::Human).unwrap();
    store
        .edit(
            id,
            Edit {
                status: Some(Status::Active),
                ..Edit::default()
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!(
        store.history(id).unwrap().last().unwrap().change,
        Change::Restored
    );
    assert!(matches!(
        store.edit(404, Edit::default(), Origin::Human),
        Err(MemoryError::NotFound(404))
    ));
}

#[test]
fn use_counts_add_up_without_a_version() {
    let (_dir, mut store) = store();
    let id = store.add(new("used often")).unwrap().id;
    store.mark_used(&[id, id, 999]).unwrap();
    let entry = store.get(id).unwrap().unwrap();
    assert_eq!(entry.use_count, 2);
    assert!(entry.last_used.is_some());
    assert_eq!(entry.version, 1);
    assert_eq!(store.history(id).unwrap().len(), 1);
}

#[test]
fn secrets_and_bad_texts_are_refused_and_nothing_is_stored() {
    let (_dir, mut store) = store();
    for text in [
        "forge token 0123456789abcdef0123456789abcdef01234567",
        "ghp_abcdefghijklmnopqrstuvwxyz0123",
        "password=hunter2",
    ] {
        let err = store.add(new(text)).unwrap_err();
        assert!(matches!(err, MemoryError::Secret(_)), "{text}");
        let message = err.to_string();
        assert!(message.contains("never the secret itself"), "{message}");
        assert!(!message.contains("hunter2") && !message.contains("ghp_"));
    }
    assert!(matches!(store.add(new("   ")), Err(MemoryError::Empty)));
    let long = "word ".repeat(MAX_TEXT_CHARS);
    assert!(matches!(
        store.add(new(&long)),
        Err(MemoryError::TooLong { .. })
    ));
    assert!(
        store
            .list(&Filter {
                statuses: vec![],
                ..Filter::default()
            })
            .unwrap()
            .is_empty()
    );

    let id = store.add(new("harmless")).unwrap().id;
    assert!(matches!(
        store.edit(
            id,
            Edit {
                text: Some("API_TOKEN=abc123xyz".into()),
                ..Edit::default()
            },
            Origin::Worker
        ),
        Err(MemoryError::Secret(SecretKind::Assignment))
    ));
    assert_eq!(store.get(id).unwrap().unwrap().text, "harmless");
}

#[test]
fn token_estimates_per_entry_and_in_total() {
    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcde"), 2);
    // Many short words count at least one each.
    assert_eq!(estimate_tokens("a b c d e f"), 6);
    assert_eq!(estimate_tokens("Schlüssel"), 3);
    let (_dir, mut store) = store();
    let a = store.add(new("one two three four")).unwrap();
    let b = store.add(new("x".repeat(40).as_str())).unwrap();
    assert_eq!((a.tokens, b.tokens), (5, 10));
    let all = store.list(&Filter::default()).unwrap();
    assert_eq!(total_tokens(&all), 15);
}

#[test]
fn words_round_trip() {
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.as_str()), Some(*kind));
    }
    for status in Status::ALL {
        assert_eq!(Status::parse(status.as_str()), Some(*status));
    }
    for origin in Origin::ALL {
        assert_eq!(Origin::parse(origin.as_str()), Some(*origin));
    }
    assert_eq!(Kind::parse("secret"), None);
    let json = serde_json::to_value(repo("a", "o/r")).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"type": "repo", "account": "a", "repo": "o/r"})
    );
}
