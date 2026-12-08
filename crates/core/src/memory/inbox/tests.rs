//! "Remember?" cards (#2236): bundling per run, global only, the three decisions and their history.

use super::*;
use crate::memory::learn::Proposal;
use crate::memory::{Change, Kind, NewEntry, Scope};
use crate::model::ForgeKind;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

fn propose(store: &mut Store, scope: Scope, text: &str, issue: &str, run: Option<&str>) -> i64 {
    store
        .propose(Proposal {
            scope,
            kind: Kind::Procedure,
            text: text.into(),
            issue: issue.into(),
            run: run.map(str::to_owned),
            from_answer: false,
        })
        .unwrap()
        .entry
        .id
}

/// Writes a run on an entry, as an older build's run could have made two proposals.
fn set_run(store: &Store, id: i64, run: &str) {
    store
        .conn
        .execute(
            "UPDATE entries SET run = ?2 WHERE id = ?1",
            rusqlite::params![id, run],
        )
        .unwrap();
}

fn accounts() -> Vec<AccountLink> {
    vec![AccountLink {
        id: "nas".into(),
        kind: ForgeKind::Gitea,
        base_url: "http://forge.local:3300/".into(),
    }]
}

#[test]
fn proposals_of_one_run_share_a_card_and_repo_ones_get_none() {
    let (_dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#4",
        Some("run-1"),
    );
    let b = propose(
        &mut store,
        Scope::Global,
        "Release notes are written in English.",
        "nas/o/r#4",
        Some("run-2"),
    );
    set_run(&store, b, "run-1");
    // Another run, another card; a repository's proposal stays on the memory page (#2241).
    let c = propose(
        &mut store,
        Scope::Global,
        "Workers wait for the lab machine before UI tests.",
        "nas/o/r#9",
        Some("run-3"),
    );
    propose(
        &mut store,
        Scope::repo("nas", "o/r").unwrap(),
        "This repo builds with make.",
        "nas/o/r#9",
        Some("run-4"),
    );
    // A person's own entry is active at once and waits for nobody.
    store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: "A person's note".into(),
            origin: Origin::Human,
            status: Status::Active,
            pinned: false,
        })
        .unwrap();
    let cards = store.inbox(&accounts()).unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].key, "run:run-1");
    assert_eq!(
        cards[0].entries.iter().map(|e| e.id).collect::<Vec<_>>(),
        [a, b]
    );
    assert_eq!(
        cards[0].tokens,
        cards[0].entries.iter().map(|e| e.tokens).sum::<usize>()
    );
    let issue = cards[0].issue.as_ref().unwrap();
    assert_eq!(
        (issue.account.as_str(), issue.repo.as_str(), issue.number),
        ("nas", "o/r", 4)
    );
    assert_eq!(
        issue.url.as_deref(),
        Some("http://forge.local:3300/o/r/issues/4")
    );
    assert_eq!(cards[1].entries[0].id, c);
    // Without the account the card still names the issue, without a link.
    assert!(
        store.inbox(&[]).unwrap()[0]
            .issue
            .as_ref()
            .unwrap()
            .url
            .is_none()
    );
}

#[test]
fn older_proposals_without_a_run_share_the_card_of_their_issue() {
    let (_dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#4",
        None,
    );
    let b = propose(
        &mut store,
        Scope::Global,
        "Release notes are written in English.",
        "nas/o/r#4",
        None,
    );
    let lone = store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: "Proposed by the optimisation".into(),
            origin: Origin::Optimization,
            status: Status::Proposed,
            pinned: false,
        })
        .unwrap()
        .id;
    let cards = store.inbox(&accounts()).unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].key, "issue:nas/o/r#4");
    assert_eq!(cards[0].entries.len(), 2);
    assert_eq!((cards[0].entries[0].id, cards[0].entries[1].id), (a, b));
    assert_eq!(cards[1].key, format!("entry:{lone}"));
    assert!(cards[1].issue.is_none());
}

#[test]
fn a_near_duplicate_or_a_confirmed_entry_makes_no_new_card() {
    let (_dir, mut store) = store();
    propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#1",
        Some("r1"),
    );
    propose(
        &mut store,
        Scope::Global,
        "Signing fails offline, rebuild unsigned",
        "nas/o/r#2",
        Some("r2"),
    );
    let cards = store.inbox(&[]).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].entries[0].seen_in, 2);
    // The third issue confirms it (three-issue rule): active, no card any more.
    propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned",
        "nas/o/r#3",
        Some("r3"),
    );
    assert!(store.inbox(&[]).unwrap().is_empty());
}

#[test]
fn remember_remove_and_edit_act_at_once_and_land_in_the_history() {
    let (dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#1",
        Some("r1"),
    );
    let b = propose(
        &mut store,
        Scope::Global,
        "Release notes are written in English.",
        "nas/o/r#2",
        Some("r2"),
    );
    let c = propose(
        &mut store,
        Scope::Global,
        "Workers wait for the lab machine.",
        "nas/o/r#3",
        Some("r3"),
    );
    drop(store);
    let decide = |id: i64, decision: Decision| {
        handle(dir.path(), &[], &[], &Request::Decide { id, decision })
    };

    let reply = decide(a, Decision::Remember { text: None });
    assert!(reply.refused.is_none());
    assert_eq!(reply.cards.len(), 2);
    let reply = decide(b, Decision::Remove);
    assert_eq!(reply.cards.len(), 1);
    let reply = decide(
        c,
        Decision::Remember {
            text: Some("Workers wait for the lab Mac before UI tests.".into()),
        },
    );
    assert!(reply.cards.is_empty());

    let store = Store::open_in(dir.path()).unwrap();
    let a = store.get(a).unwrap().unwrap();
    assert_eq!(a.status, Status::Active);
    let last = |id: i64| store.history(id).unwrap().pop().unwrap();
    assert_eq!(
        (last(a.id).change, last(a.id).origin),
        (Change::Approved, Origin::Human)
    );
    assert_eq!(store.get(b).unwrap().unwrap().status, Status::Archived);
    assert_eq!(last(b).change, Change::Archived);
    let edited = store.get(c).unwrap().unwrap();
    assert_eq!(
        (edited.status, edited.text.as_str()),
        (
            Status::Active,
            "Workers wait for the lab Mac before UI tests."
        )
    );
    // Text and approval are one version: one step back undoes both.
    assert_eq!(edited.version, 2);
    assert_eq!(last(c).change, Change::Approved);
}

#[test]
fn a_decided_or_missing_entry_is_refused_and_a_bad_text_keeps_the_card() {
    let (dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#1",
        Some("r1"),
    );
    store.archive(a, Origin::Human).unwrap();
    let b = propose(
        &mut store,
        Scope::Global,
        "Release notes are written in English.",
        "nas/o/r#2",
        Some("r2"),
    );
    drop(store);
    let decide = |id: i64, decision: Decision| {
        handle(dir.path(), &[], &[], &Request::Decide { id, decision })
    };
    assert_eq!(
        decide(a, Decision::Remove).refused,
        Some(Refusal::Decided { id: a })
    );
    assert_eq!(
        decide(99, Decision::Remove).refused,
        Some(Refusal::NotFound { id: 99 })
    );
    let reply = decide(
        b,
        Decision::Remember {
            text: Some("  ".into()),
        },
    );
    assert_eq!(reply.refused, Some(Refusal::Empty));
    assert_eq!(reply.cards.len(), 1);
}

#[test]
fn ticked_entries_take_one_change_and_remove_is_undone() {
    let (dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#1",
        Some("r1"),
    );
    let b = propose(
        &mut store,
        Scope::Global,
        "Release notes are written in English.",
        "nas/o/r#2",
        Some("r2"),
    );
    let c = propose(
        &mut store,
        Scope::Global,
        "Workers wait for the lab machine.",
        "nas/o/r#3",
        Some("r3"),
    );
    drop(store);
    let repo = Scope::repo("nas", "o/r").unwrap();
    let repos = [repo.clone()];
    let batch = |ids: Vec<i64>, change: BatchChange| {
        handle(dir.path(), &[], &repos, &Request::Batch { ids, change })
    };

    let reply = batch(vec![a, b], BatchChange::Remove);
    assert_eq!(reply.refused, None);
    assert_eq!(reply.cards.len(), 1);
    assert_eq!(
        reply.repos, repos,
        "Change scope offers the configured repositories"
    );
    // Undo: both wait as cards again.
    let reply = batch(vec![a, b], BatchChange::Restore);
    assert_eq!(reply.cards.len(), 3);
    // A decided entry in the selection refuses the whole batch.
    let reply = handle(
        dir.path(),
        &[],
        &repos,
        &Request::Decide {
            id: a,
            decision: Decision::Remember { text: None },
        },
    );
    assert_eq!(reply.cards.len(), 2);
    let reply = batch(vec![b, a], BatchChange::Remove);
    assert_eq!(reply.refused, Some(Refusal::Decided { id: a }));
    assert_eq!(reply.cards.len(), 2, "nothing changed");
    // A proposal for one repository leaves the cards; it waits on the memory page.
    let reply = batch(
        vec![b, c],
        BatchChange::Scope {
            scope: repo.clone(),
        },
    );
    assert!(reply.cards.is_empty());
    let store = Store::open_in(dir.path()).unwrap();
    let moved = store.get(c).unwrap().unwrap();
    assert_eq!((moved.status, moved.scope), (Status::Proposed, repo));
}

#[test]
fn a_removed_card_entry_comes_back_with_restore() {
    let (dir, mut store) = store();
    let a = propose(
        &mut store,
        Scope::Global,
        "Signing fails offline: rebuild unsigned.",
        "nas/o/r#1",
        Some("r1"),
    );
    drop(store);
    let decide = |id: i64, decision: Decision| {
        handle(dir.path(), &[], &[], &Request::Decide { id, decision })
    };
    assert!(decide(a, Decision::Remove).cards.is_empty());
    let reply = decide(a, Decision::Restore);
    assert_eq!(reply.refused, None);
    assert_eq!(reply.cards.len(), 1);
    assert_eq!(
        decide(a, Decision::Restore).refused,
        Some(Refusal::NotArchived { id: a })
    );
}

#[test]
fn no_memory_file_means_no_cards_and_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let reply = handle(dir.path(), &[], &[], &Request::List);
    assert!(reply.cards.is_empty() && reply.refused.is_none());
    assert!(!crate::memory::path_in(dir.path()).exists());
}

#[test]
fn issue_links_follow_the_forge() {
    assert_eq!(
        issue_url(ForgeKind::GitHub, "https://api.github.com", "o/r", 3).as_deref(),
        Some("https://github.com/o/r/issues/3")
    );
    assert_eq!(
        issue_url(ForgeKind::GitLab, "https://gl.example/", "g/s/r", 3).as_deref(),
        Some("https://gl.example/g/s/r/-/issues/3")
    );
    assert_eq!(issue_url(ForgeKind::Gitea, "file:///x", "o/r", 3), None);
}

#[test]
fn requests_read_as_the_app_sends_them() {
    let list: Request = serde_json::from_str(r#"{"action":"list"}"#).unwrap();
    assert_eq!(list, Request::List);
    let edit: Request =
        serde_json::from_str(r#"{"action":"decide","id":3,"decision":"remember","text":"x"}"#)
            .unwrap();
    assert_eq!(
        edit,
        Request::Decide {
            id: 3,
            decision: Decision::Remember {
                text: Some("x".into())
            }
        }
    );
    let remove: Request =
        serde_json::from_str(r#"{"action":"decide","id":3,"decision":"remove"}"#).unwrap();
    assert_eq!(
        remove,
        Request::Decide {
            id: 3,
            decision: Decision::Remove
        }
    );
    let batch: Request =
        serde_json::from_str(r#"{"action":"batch","ids":[3,4],"change":"remember"}"#).unwrap();
    assert_eq!(
        batch,
        Request::Batch {
            ids: vec![3, 4],
            change: BatchChange::Remember
        }
    );
}
