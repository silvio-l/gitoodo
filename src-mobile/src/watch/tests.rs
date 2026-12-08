use super::*;
use serde_json::json;

fn item(number: u64, since: &str, place: &str) -> serde_json::Value {
    json!({
        "account": "acc",
        "repo": "o/r",
        "number": number,
        "title": format!("Item {number}"),
        "waiting_since": since,
        "place": place,
    })
}

fn temp_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gitoodo-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("seen.json")
}

#[test]
fn a_new_wait_on_the_same_issue_is_new_again() {
    let a = key(&item(1, "2026-11-24T09:00:00Z", "question")).unwrap();
    let b = key(&item(1, "2026-11-24T10:00:00Z", "question")).unwrap();
    assert_ne!(a, b);
    assert_eq!(key(&json!({ "repo": "o/r" })), None);
}

#[test]
fn only_waiting_items_notify() {
    let items = [
        item(1, "t", "question"),
        item(2, "t", "approval"),
        item(3, "t", "other"),
        json!({ "account": "acc", "repo": "o/r", "number": 4, "waiting_since": "t" }),
    ];
    let found = fresh(&items, &BTreeSet::new());
    let numbers: Vec<u64> = found.iter().map(|f| f.target.number).collect();
    assert_eq!(numbers, [1, 2, 4]);
    assert!(found[1].approval);
    assert!(!found[0].approval);
}

#[test]
fn ids_are_stable_positive_and_per_issue() {
    let target = Target {
        account: "acc".into(),
        repo: "o/r".into(),
        number: 7,
    };
    let id = notification_id(&target);
    assert!(id > 0);
    assert_eq!(id, notification_id(&target.clone()));
    assert_ne!(
        id,
        notification_id(&Target {
            number: 8,
            ..target
        })
    );
}

#[test]
fn the_first_check_only_learns_the_list() {
    let watch = Watch::new(Some(temp_file("first")));
    let outcome = watch.checked(&[item(1, "t", "question")], Some("v1".into()));
    assert_eq!(outcome, Outcome::default());
    let outcome = watch.checked(
        &[item(1, "t", "question"), item(2, "t", "question")],
        Some("v2".into()),
    );
    assert_eq!(outcome.show.len(), 1);
    assert_eq!(outcome.show[0].target.number, 2);
    assert_eq!(watch.version().as_deref(), Some("v2"));
}

#[test]
fn a_notification_goes_once_its_item_leaves_the_list() {
    let watch = Watch::new(Some(temp_file("withdraw")));
    watch.shown(&[]);
    let outcome = watch.checked(&[item(5, "t", "question")], None);
    assert_eq!(outcome.show.len(), 1);
    let id = outcome.show[0].id;
    // Shown once only.
    assert!(
        watch
            .checked(&[item(5, "t", "question")], None)
            .show
            .is_empty()
    );
    // Answered on the computer: the notification is taken back.
    let outcome = watch.checked(&[], None);
    assert_eq!(outcome.withdraw, [id]);
    assert!(outcome.show.is_empty());
}

#[test]
fn what_the_page_showed_is_seen_and_survives_a_restart() {
    let path = temp_file("restart");
    let watch = Watch::new(Some(path.clone()));
    let outcome = {
        watch.shown(&[]);
        watch.checked(&[item(1, "t", "question")], None)
    };
    assert_eq!(outcome.show.len(), 1);
    // The page shows the list: its notifications go, and the items count as seen.
    let withdrawn = watch.shown(&[item(1, "t", "question"), item(2, "t", "question")]);
    assert_eq!(withdrawn, [outcome.show[0].id]);
    let again = Watch::new(Some(path));
    let outcome = again.checked(
        &[
            item(1, "t", "question"),
            item(2, "t", "question"),
            item(3, "t", "question"),
        ],
        None,
    );
    let numbers: Vec<u64> = outcome.show.iter().map(|f| f.target.number).collect();
    assert_eq!(numbers, [3]);
}

#[test]
fn a_tapped_notification_opens_its_item_once() {
    let watch = Watch::new(None);
    let target = Target {
        account: "acc".into(),
        repo: "o/r".into(),
        number: 9,
    };
    watch.request_open(target.clone());
    assert_eq!(watch.take_open(), Some(target));
    assert_eq!(watch.take_open(), None);
}

/// iOS hands `extra` back as text only; the page gets the number as a number (#1898).
#[test]
fn a_target_reads_its_number_as_text_or_number() {
    let want = Target {
        account: "a".into(),
        repo: "o/r".into(),
        number: 7,
    };
    let text: Target =
        serde_json::from_value(json!({ "account": "a", "repo": "o/r", "number": "7" })).unwrap();
    let number: Target =
        serde_json::from_value(json!({ "account": "a", "repo": "o/r", "number": 7 })).unwrap();
    assert_eq!(text, want);
    assert_eq!(number, want);
    assert_eq!(serde_json::to_value(&want).unwrap()["number"], json!(7));
    assert!(
        serde_json::from_value::<Target>(json!({ "account": "a", "repo": "o/r", "number": "x" }))
            .is_err()
    );
}

/// Android reports a tap on a local notification by its id only: the item stays known while it
/// is listed, also after the page showed the list (#1898).
#[test]
fn a_shown_notification_names_its_item_by_id() {
    let watch = Watch::new(None);
    watch.shown(&[]);
    let outcome = watch.checked(&[item(1, "t", "question")], None);
    let id = outcome.show[0].id;
    watch.shown(&[item(1, "t", "question")]);
    assert_eq!(watch.notified(id), Some(outcome.show[0].target.clone()));
    watch.checked(&[], None);
    assert_eq!(watch.notified(id), None);
}
