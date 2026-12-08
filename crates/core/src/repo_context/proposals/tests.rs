use super::*;

fn proposal(copy: &Path, before: &str, after: &str) -> Proposal {
    Proposal {
        id: String::new(),
        account: "forge".into(),
        repo: "acme/app".into(),
        file: "CLAUDE.md".into(),
        path: copy.join("CLAUDE.md"),
        before: before.into(),
        after: after.into(),
        at: "2026-11-30T08:00:00Z".into(),
        tokens_before: 10,
        tokens_after: 12,
        changes: Vec::new(),
    }
}

fn now() -> jiff::Timestamp {
    "2026-11-30T08:15:30.250Z".parse().unwrap()
}

#[test]
fn accepting_keeps_a_backup_and_writes_the_file() {
    let state = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    std::fs::write(copy.path().join("CLAUDE.md"), "old\n").unwrap();
    let stored = propose(state.path(), proposal(copy.path(), "old\n", "new\n"), 1_700).unwrap();
    assert_eq!(stored.id, "1700-CLAUDE.md");
    assert_eq!(list(state.path()).unwrap(), std::slice::from_ref(&stored));

    let backup = accept(state.path(), &stored.id, now()).unwrap();
    assert_eq!(
        backup,
        state
            .path()
            .join(BACKUP_DIR)
            .join("forge")
            .join("acme_app")
            .join("20261130T081530.250Z-CLAUDE.md")
    );
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "old\n");
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        "new\n"
    );
    assert!(list(state.path()).unwrap().is_empty());
    assert_eq!(
        accept(state.path(), &stored.id, now()),
        Err(ProposalError::Missing(stored.id.clone()))
    );
    // No temporary file is left next to the file.
    let left: Vec<_> = std::fs::read_dir(copy.path()).unwrap().collect();
    assert_eq!(left.len(), 1);
}

#[test]
fn a_file_changed_since_the_proposal_makes_it_stale() {
    let state = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    std::fs::write(copy.path().join("CLAUDE.md"), "edited by hand\n").unwrap();
    let stored = propose(state.path(), proposal(copy.path(), "old\n", "new\n"), 1_700).unwrap();
    let stale = accept(state.path(), &stored.id, now()).unwrap_err();
    assert_eq!(
        stale,
        ProposalError::Stale {
            file: "CLAUDE.md".into()
        }
    );
    assert!(stale.to_string().contains("outdated"));
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        "edited by hand\n"
    );
    assert!(!state.path().join(BACKUP_DIR).exists(), "no backup either");
    assert_eq!(list(state.path()).unwrap().len(), 1, "the proposal stays");
    // A file that is gone is stale too.
    std::fs::remove_file(copy.path().join("CLAUDE.md")).unwrap();
    assert!(matches!(
        accept(state.path(), &stored.id, now()),
        Err(ProposalError::Stale { .. })
    ));
}

#[test]
fn discarding_writes_nothing() {
    let state = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    std::fs::write(copy.path().join("CLAUDE.md"), "old\n").unwrap();
    let stored = propose(state.path(), proposal(copy.path(), "old\n", "new\n"), 1_700).unwrap();
    discard(state.path(), &stored.id).unwrap();
    assert!(list(state.path()).unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        "old\n"
    );
    assert!(!state.path().join(BACKUP_DIR).exists());
    assert_eq!(
        discard(state.path(), &stored.id),
        Err(ProposalError::Missing(stored.id))
    );
}

#[test]
fn a_newer_proposal_replaces_the_one_for_the_same_file() {
    let state = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    propose(
        state.path(),
        proposal(copy.path(), "old\n", "first\n"),
        1_700,
    )
    .unwrap();
    let other = Proposal {
        repo: "acme/web".into(),
        ..proposal(copy.path(), "old\n", "web\n")
    };
    propose(state.path(), other, 1_700).unwrap();
    let newer = propose(
        state.path(),
        proposal(copy.path(), "old\n", "second\n"),
        1_800,
    )
    .unwrap();
    let waiting = list(state.path()).unwrap();
    assert_eq!(waiting.len(), 2);
    assert!(waiting.iter().any(|p| p.repo == "acme/web"));
    assert_eq!(get(state.path(), &newer.id).unwrap().after, "second\n");
}

#[test]
fn an_id_never_leaves_the_proposals_folder() {
    let state = tempfile::tempdir().unwrap();
    std::fs::write(state.path().join("secret.json"), "{}").unwrap();
    for id in ["../secret", "..", "", "a/b", "a\\b"] {
        assert_eq!(
            get(state.path(), id),
            Err(ProposalError::Missing(id.to_owned()))
        );
        assert!(discard(state.path(), id).is_err());
    }
    assert!(state.path().join("secret.json").exists());
}

/// #2546: the settings of a repository show only its own proposals, whatever the name's case.
#[test]
fn a_repository_sees_only_its_own_proposals() {
    let state = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    let own = propose(state.path(), proposal(copy.path(), "a\n", "b\n"), 1_700).unwrap();
    let web = Proposal {
        repo: "acme/web".into(),
        ..proposal(copy.path(), "a\n", "c\n")
    };
    propose(state.path(), web, 1_701).unwrap();
    let other_account = Proposal {
        account: "other".into(),
        ..proposal(copy.path(), "a\n", "d\n")
    };
    propose(state.path(), other_account, 1_702).unwrap();
    assert_eq!(
        for_repo(state.path(), "forge", "Acme/App").unwrap(),
        vec![own]
    );
    assert!(
        for_repo(state.path(), "forge", "acme/none")
            .unwrap()
            .is_empty()
    );
}
