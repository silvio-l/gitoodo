//! One change for several entries (#2236): one transaction, Remove archives and Restore undoes it,
//! only archived entries are deleted for good.

use super::*;
use crate::memory::{Change, Kind, NewEntry};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

fn add(store: &mut Store, text: &str, status: Status) -> i64 {
    store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: text.into(),
            origin: Origin::Worker,
            status,
            pinned: false,
        })
        .unwrap()
        .id
}

#[test]
fn remove_archives_with_history_and_restore_brings_the_status_back() {
    let (_d, mut store) = store();
    let proposed = add(&mut store, "Rebase on dev before a merge", Status::Proposed);
    let active = add(
        &mut store,
        "The forge merges fast-forward only",
        Status::Active,
    );
    let removed = store
        .change_many(&[proposed, active], &BatchChange::Remove, Origin::Human)
        .unwrap();
    assert!(removed.iter().all(|e| e.status == Status::Archived));
    let history = store.history(proposed).unwrap();
    assert_eq!(
        history.len(),
        2,
        "the removal is a version, nothing is lost"
    );
    assert_eq!(history[1].change, Change::Archived);

    let restored = store
        .change_many(&[proposed, active], &BatchChange::Restore, Origin::Human)
        .unwrap();
    let statuses: Vec<Status> = restored.iter().map(|e| e.status).collect();
    assert_eq!(statuses, [Status::Proposed, Status::Active]);
}

#[test]
fn a_refusal_for_one_entry_changes_none() {
    let (_d, mut store) = store();
    let archived = add(&mut store, "Old note", Status::Archived);
    let active = add(&mut store, "Current note", Status::Active);
    assert!(matches!(
        store.change_many(&[archived, active], &BatchChange::Restore, Origin::Human),
        Err(MemoryError::NotArchived(id)) if id == active
    ));
    assert_eq!(
        store.get(archived).unwrap().unwrap().status,
        Status::Archived
    );
    assert!(matches!(
        store.change_many(&[active, 99], &BatchChange::Remove, Origin::Human),
        Err(MemoryError::NotFound(99))
    ));
    assert_eq!(store.get(active).unwrap().unwrap().status, Status::Active);
}

#[test]
fn remember_and_scope_apply_to_every_ticked_entry() {
    let (_d, mut store) = store();
    let a = add(&mut store, "One", Status::Proposed);
    let b = add(&mut store, "Two", Status::Proposed);
    let remembered = store
        .change_many(&[a, b], &BatchChange::Remember, Origin::Human)
        .unwrap();
    assert!(remembered.iter().all(|e| e.status == Status::Active));
    let scope = Scope::repo("acc", "owner/repo").unwrap();
    let moved = store
        .change_many(
            &[a, b],
            &BatchChange::Scope {
                scope: scope.clone(),
            },
            Origin::Human,
        )
        .unwrap();
    assert!(moved.iter().all(|e| e.scope == scope));
}

#[test]
fn only_archived_entries_are_deleted_and_never_partly() {
    let (_d, mut store) = store();
    let archived = add(&mut store, "Gone", Status::Archived);
    let active = add(&mut store, "Kept", Status::Active);
    assert!(matches!(
        store.delete_archived(&[archived, active]),
        Err(MemoryError::NotArchived(id)) if id == active
    ));
    assert!(store.get(archived).unwrap().is_some());
    store.delete_archived(&[archived]).unwrap();
    assert!(store.get(archived).unwrap().is_none());
    assert!(matches!(
        store.history(archived),
        Err(MemoryError::NotFound(_))
    ));
}
