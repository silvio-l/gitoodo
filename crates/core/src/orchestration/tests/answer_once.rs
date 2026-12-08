//! The whispaste#1422 loop: an answer ended a worker's question, the dispatcher later flagged
//! `needs-human` (a merge conflict), and every poll put the issue back to `ready` on the same old
//! answer. Gitoodo's lease after the answer was even logged as the answer.

use super::*;

const LEASE: &str = "<!-- gitoodo:lease v1\n{}\n-->\nWorker: w\nIssue assigned to worker.";

/// A worker takes the issue: `in-progress` and its lease comment, as the dispatcher writes it
/// (with the human's own account, #764).
fn dispatched(forge: &Arc<Forge>, number: u64) {
    reply(forge, number, "human", LEASE);
    set_labels(forge, number, &["in-progress"]);
}

fn set_labels(forge: &Arc<Forge>, number: u64, labels: &[&str]) {
    let mut s = forge.0.lock().unwrap();
    let item = s
        .issues
        .iter_mut()
        .find(|i| i.issue.number == number)
        .unwrap();
    item.issue.labels = labels.iter().map(|l| (*l).to_owned()).collect();
}

/// What the dispatcher's `Request::Flag` does in the classifier.
async fn flag(writer: &Writer, forge: &Arc<Forge>, number: u64) {
    writer
        .flag(
            &target(forge),
            &Config::default(),
            number,
            catalog::NEEDS_HUMAN,
        )
        .await
        .unwrap();
}

async fn poll(writer: &Writer, forge: &Arc<Forge>) {
    writer
        .reconcile(&target(forge), &Config::default())
        .await
        .unwrap();
}

fn waits(forge: &Arc<Forge>, number: u64) -> bool {
    let labels = labels_of(forge, number);
    labels.iter().any(|l| l == catalog::NEEDS_HUMAN) && !labels.iter().any(|l| l == catalog::READY)
}

fn writer_on(state: &tempfile::TempDir) -> Writer {
    Writer::for_state_dir(state.path().to_owned())
}

#[tokio::test]
async fn a_new_needs_human_is_not_ended_by_the_old_answer_even_after_restarts() {
    let state = tempfile::tempdir().unwrap();
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = vec![item(1, &["needs-human"])];
    reply(&forge, 1, "human", &worker_card("q", "human"));
    reply(&forge, 1, "human", "1 yes");
    let writer = writer_on(&state);
    poll(&writer, &forge).await;
    assert!(!waits(&forge, 1), "the answer ends the worker's question");

    dispatched(&forge, 1);
    for _ in 0..3 {
        // The dispatcher flags the conflict again after each of its restarts: the classifier
        // never takes the old answer for a new one.
        flag(&writer, &forge, 1).await;
        poll(&writer, &forge).await;
        assert!(waits(&forge, 1), "{:?}", labels_of(&forge, 1));
    }
    // The classifier restarts: a new writer on the same state folder.
    let restarted = writer_on(&state);
    poll(&restarted, &forge).await;
    assert!(waits(&forge, 1));

    // A newer reply of the human ends the new wait, once.
    reply(&forge, 1, "human", "Resolved the conflict, go on.");
    poll(&restarted, &forge).await;
    assert!(!waits(&forge, 1));
    assert!(labels_of(&forge, 1).iter().any(|l| l == catalog::READY));
    dispatched(&forge, 1);
    flag(&restarted, &forge, 1).await;
    poll(&restarted, &forge).await;
    assert!(waits(&forge, 1), "that reply acted once");
}

/// Answers given before the marks existed (an update while an issue is in the loop): the
/// dispatcher's flag alone makes them old, a remark to the running worker included.
#[tokio::test]
async fn the_flag_makes_earlier_answers_old_without_any_memory() {
    let state = tempfile::tempdir().unwrap();
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = vec![item(1, &["in-progress"])];
    reply(&forge, 1, "human", &worker_card("q", "human"));
    reply(&forge, 1, "human", "1 yes");
    dispatched(&forge, 1);
    reply(&forge, 1, "human", "One more hint for the worker.");
    let writer = writer_on(&state);
    flag(&writer, &forge, 1).await;
    poll(&writer, &forge).await;
    assert!(waits(&forge, 1), "{:?}", labels_of(&forge, 1));
}

/// A worker asks and then flags; the flag may arrive late (retries while the classifier
/// restarts), after the human already answered the card. That answer still counts.
#[tokio::test]
async fn an_answer_to_the_card_before_the_late_flag_still_counts() {
    let state = tempfile::tempdir().unwrap();
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = vec![item(1, &["in-progress"])];
    reply(&forge, 1, "human", "Earlier remark.");
    reply(&forge, 1, "human", &worker_card("q", "human"));
    reply(&forge, 1, "human", "1 yes");
    let writer = writer_on(&state);
    flag(&writer, &forge, 1).await;
    poll(&writer, &forge).await;
    assert!(!waits(&forge, 1), "{:?}", labels_of(&forge, 1));
}

/// The intake's approval (whispaste#645 to #653): the yes made the issue ready once; a later
/// `needs-human` of the dispatcher waits for a person again, without asking for approval again.
#[tokio::test]
async fn an_intake_approval_ends_one_wait_only() {
    let state = tempfile::tempdir().unwrap();
    let mut issue = item(1, &[]);
    issue.issue.body = LONG_BODY.into();
    let forge = forge_with(issue, &[("user", trust::Permission::Read)]);
    let writer = writer_on(&state);
    poll(&writer, &forge).await;
    assert_eq!(blocks_with(&forge, 1, "approval"), 1);
    reply(
        &forge,
        1,
        "human",
        &approval_answer("intake-approval-1", "1 yes"),
    );
    poll(&writer, &forge).await;
    assert!(labels_of(&forge, 1).iter().any(|l| l == catalog::READY));

    dispatched(&forge, 1);
    flag(&writer, &forge, 1).await;
    poll(&writer, &forge).await;
    assert!(waits(&forge, 1), "{:?}", labels_of(&forge, 1));
    poll(&writer_on(&state), &forge).await;
    assert!(waits(&forge, 1), "also after a restart");
    assert_eq!(blocks_with(&forge, 1, "approval"), 1, "not asked again");

    reply(&forge, 1, "human", "Merged dev into the branch by hand.");
    poll(&writer, &forge).await;
    assert!(!waits(&forge, 1), "{:?}", labels_of(&forge, 1));
}

/// The answer the log names is the person's comment, never Gitoodo's lease after it. After the
/// flag, the human's remark to the worker is logged once as used, not applied on every poll.
#[test]
fn the_log_names_the_persons_answer_and_a_used_one_once() {
    let state = tempfile::tempdir().unwrap();
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = vec![item(1, &["needs-human"])];
    reply(&forge, 1, "human", &worker_card("q", "human"));
    reply(&forge, 1, "human", "1 yes");
    reply(&forge, 1, "human", LEASE);
    let writer = writer_on(&state);
    let lines = question_lines(poll(&writer, &forge));
    let events: Vec<&str> = lines.iter().map(|(e, _, _)| e.as_str()).collect();
    assert_eq!(events, ["question.answer_seen", "question.answer_applied"]);
    assert_eq!(lines[0].2["comment_id"], 2, "the answer, not the lease");

    dispatched(&forge, 1);
    reply(
        &forge,
        1,
        "human",
        "Run the tests on the other machine, please.",
    );
    let lines = question_lines(async {
        flag(&writer, &forge, 1).await;
        poll(&writer, &forge).await;
        poll(&writer, &forge).await;
    });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, "question.answer_pending");
    assert_eq!(lines[0].2["reason"], "answer_used");
}
