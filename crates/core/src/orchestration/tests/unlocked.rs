//! #2316: the writer reads the forge without its gate. A slow read in a claim, a completion or
//! a reconcile pass stops no other writer, and what the slow step read is checked again under
//! the gate before it writes: no issue is claimed twice, a lease superseded meanwhile is not
//! completed, and a reconcile pass does not write from an issue another writer changed.

use super::*;
use std::time::Duration;

/// Longer than any step of the fake forge, short enough for a failing test to end soon.
const WITHIN: Duration = Duration::from_secs(5);

fn forge_with(issues: Vec<ManagedIssue>) -> Arc<Forge> {
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = issues;
    forge
}

fn leases(forge: &Forge, number: u64) -> Vec<Lease> {
    forge
        .0
        .lock()
        .unwrap()
        .comments
        .get(&number)
        .map(|c| c.iter().filter_map(|c| parse_audit(&c.body)).collect())
        .unwrap_or_default()
}

/// Another writer finishes while the step `slow` waits for the forge; then `slow` goes on.
async fn meanwhile<T, U>(
    pause: &Pause,
    slow: impl std::future::Future<Output = T>,
    other: impl std::future::Future<Output = U>,
) -> (T, U) {
    tokio::join!(slow, async {
        tokio::time::timeout(WITHIN, pause.reached())
            .await
            .expect("the slow step reaches the forge read");
        let done = tokio::time::timeout(WITHIN, other)
            .await
            .expect("the other writer goes on while the slow read waits");
        pause.go();
        done
    })
}

#[tokio::test]
async fn a_slow_claim_read_stops_no_other_writer() {
    let forge = forge_with(vec![item(1, &["ready"]), item(2, &["in-progress"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let pause = forge.pause(Read::Issues);
    let (claimed, flagged) = meanwhile(
        &pause,
        writer.next(&targets, &config, "one", "mac"),
        writer.flag(&targets[0], &config, 2, catalog::STALLED),
    )
    .await;
    flagged.unwrap();
    assert!(labels_of(&forge, 2).contains(&"stalled".into()));
    assert_eq!(claimed.unwrap().expect("claimed").issue.number, 1);
}

#[tokio::test]
async fn a_slow_completion_read_stops_no_claim() {
    let forge = forge_with(vec![item(1, &["ready"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let first = writer
        .next(&targets, &config, "one", "mac")
        .await
        .unwrap()
        .expect("claimed");
    forge.0.lock().unwrap().issues.push(item(2, &["ready"]));
    let pause = forge.pause(Read::Issues);
    let (done, second) = meanwhile(
        &pause,
        writer.done(&targets, &config, "one", &first.lease.id, "PR ready"),
        writer.next(&targets, &config, "two", "mac"),
    )
    .await;
    assert_eq!(second.unwrap().expect("claimed").issue.number, 2);
    assert!(done.unwrap().completed);
    assert!(labels_of(&forge, 1).contains(&"in-review".into()));
}

#[tokio::test]
async fn a_slow_reconcile_read_stops_no_claim_and_does_not_undo_it() {
    let forge = forge_with(vec![item(1, &["ready"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let pause = forge.pause(Read::Issues);
    let (reconciled, claimed) = meanwhile(
        &pause,
        writer.reconcile(&targets[0], &config),
        writer.next(&targets, &config, "one", "mac"),
    )
    .await;
    reconciled.unwrap();
    assert_eq!(claimed.unwrap().expect("claimed").issue.number, 1);
    let labels = labels_of(&forge, 1);
    assert!(labels.contains(&"in-progress".into()), "{labels:?}");
    assert!(!labels.contains(&"ready".into()), "{labels:?}");
}

/// Two claims in one writer chose the same issue from their reads; the one that reaches the gate
/// second reads it again, finds it taken and claims nothing.
#[tokio::test]
async fn a_claim_chosen_from_an_old_read_is_not_taken_twice() {
    let forge = forge_with(vec![item(1, &["ready"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let pause = forge.pause(Read::Issues);
    let (late, early) = meanwhile(
        &pause,
        writer.next(&targets, &config, "one", "mac"),
        writer.next(&targets, &config, "two", "mac"),
    )
    .await;
    assert_eq!(early.unwrap().expect("claimed").lease.worker, "two");
    assert!(late.unwrap().is_none(), "the issue is claimed once");
    assert_eq!(leases(&forge, 1).len(), 1, "one lease comment");
    assert_eq!(assignees_of(&forge, 1), ["bot"]);
}

/// A completion found its lease, then the issue was flagged before it reached the gate: it does
/// not move the flagged issue on to review.
#[tokio::test]
async fn a_completion_does_not_move_an_issue_flagged_meanwhile() {
    let forge = forge_with(vec![item(1, &["ready"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let claimed = writer
        .next(&targets, &config, "one", "mac")
        .await
        .unwrap()
        .expect("claimed");
    let pause = forge.pause(Read::Issues);
    let (done, flagged) = meanwhile(
        &pause,
        writer.done(&targets, &config, "one", &claimed.lease.id, "PR ready"),
        writer.flag(&targets[0], &config, 1, catalog::STALLED),
    )
    .await;
    flagged.unwrap();
    assert!(matches!(done, Err(Error::StatusChanged)), "{done:?}");
    let labels = labels_of(&forge, 1);
    assert!(labels.contains(&"stalled".into()), "{labels:?}");
    assert!(!labels.contains(&"in-review".into()), "{labels:?}");
    assert!(leases(&forge, 1).iter().all(|l| !l.completed));
}

/// A completion read its lease as current, then the issue went back to the queue and another
/// worker claimed it: the old lease is stale and the new run keeps the issue.
#[tokio::test]
async fn a_lease_superseded_meanwhile_is_not_completed() {
    let forge = forge_with(vec![item(1, &["ready"])]);
    let targets = [target(&forge)];
    let writer = Writer::default();
    let config = Config::default();
    let old = writer
        .next(&targets, &config, "one", "mac")
        .await
        .unwrap()
        .expect("claimed");
    let pause = forge.pause(Read::Comments);
    let (done, new) = meanwhile(
        &pause,
        writer.done(&targets, &config, "one", &old.lease.id, "PR ready"),
        async {
            assert!(writer.requeue(&targets[0], &config, 1).await.unwrap());
            writer.next(&targets, &config, "two", "mac").await
        },
    )
    .await;
    let new = new.unwrap().expect("claimed again");
    assert!(matches!(done, Err(Error::StaleLease)), "{done:?}");
    let labels = labels_of(&forge, 1);
    assert!(labels.contains(&"in-progress".into()), "{labels:?}");
    assert!(!labels.contains(&"in-review".into()), "{labels:?}");
    assert_eq!(assignees_of(&forge, 1), ["bot"]);
    let current = current_lease(leases(&forge, 1).iter()).cloned().unwrap();
    assert_eq!(current.id, new.lease.id);
    assert!(!current.completed);
}

/// A blocked issue whose dependency is closed, as the reconcile pass reads it.
fn unblockable() -> Vec<ManagedIssue> {
    let mut waiting = item(1, &["blocked"]);
    waiting.issue.body = format!("{LONG_BODY}\n\nDepends on #3");
    let mut dependency = item(3, &[]);
    dependency.issue.open = false;
    vec![waiting, dependency]
}

fn comments_on(forge: &Forge, number: u64) -> usize {
    forge
        .0
        .lock()
        .unwrap()
        .comments
        .get(&number)
        .map_or(0, Vec::len)
}

/// The pass read the issue blocked by a closed dependency; before it wrote, a question flagged
/// it `needs-human`. The pass reads it again and leaves it waiting instead of making it ready.
#[tokio::test]
async fn a_reconcile_write_overtaken_by_a_flag_reads_the_issue_again() {
    // Without the flag the pass unblocks the issue with a note.
    let forge = forge_with(unblockable());
    let writer = Writer::default();
    let config = Config::default();
    writer.reconcile(&target(&forge), &config).await.unwrap();
    let labels = labels_of(&forge, 1);
    assert!(labels.contains(&"ready".into()), "{labels:?}");
    assert_eq!(comments_on(&forge, 1), 1, "the unblocked note");

    let forge = forge_with(unblockable());
    let target = target(&forge);
    let pause = forge.pause(Read::Comments);
    let (reconciled, flagged) = meanwhile(
        &pause,
        writer.reconcile(&target, &config),
        writer.flag(&target, &config, 1, catalog::NEEDS_HUMAN),
    )
    .await;
    flagged.unwrap();
    reconciled.unwrap();
    let labels = labels_of(&forge, 1);
    assert!(labels.contains(&"needs-human".into()), "{labels:?}");
    assert!(labels.contains(&"blocked".into()), "{labels:?}");
    assert!(!labels.contains(&"ready".into()), "{labels:?}");
    assert_eq!(comments_on(&forge, 1), 0, "no unblocked note");
}
