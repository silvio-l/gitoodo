//! The one count rule behind every counter: tray title, tray tooltip and tab
//! badges all show values of the same [`Counts`].
//!
//! - Questions: open entries of the "waiting for me" views, minus the
//!   ones answered through the app whose `waiting_since` is not newer than the answer, minus
//!   the tasks and minus the approvals.
//! - Tasks: entries of the same rule without any open question block ("Aufgaben für dich"):
//!   something only a person can do, not a decision (see `human_task`).
//! - Approvals: open approval questions of the classifier on foreign contributions ("Freigaben",
//!   #705), counted by the same rule but apart, so a backlog of approvals never reads as
//!   questions. Only repos active for the orchestrator have them (see [`without_ungated`]).
//! - Total: questions, tasks and approvals; the tray and the tab badge of "Fragen an mich" show
//!   it.
//! - Quiet (#1376): items found only by views whose tray counter is off. Every view is polled
//!   and its items count in the window; the tray leaves the quiet ones out (see
//!   [`Counts::tray_total`], [`Counts::tray_unseen`]).
//! - Unseen: open questions not yet visible in the opened list, or active since they were
//!   (see `store::viewed`). One unseen item turns the tray check red; the tooltip names how
//!   many.
//!
//! - Scope (#897): in the orchestrator mode only repos with the autopilot on count; what waits in
//!   the other repos is left out of every counter and notification (see [`within_autopilot`]),
//!   unless the setting `asked_all_repos` counts every repo. The direct mode counts every repo.
//!
//! List filters of the popover (search, repo, kind) never change the counts: they narrow what
//! a list shows, not what waits (see `docs/counters.md`).

use super::questions::QuestionEntry;
use crate::store::{SeenMarks, SnoozeMarks};
use serde::Serialize;
use std::collections::HashMap;
use std::ops::Add;
use time::OffsetDateTime;

/// What waits, as shown by every counter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Open questions ("Fragen an mich"), without the tasks and the approvals.
    pub questions: u32,
    /// Open tasks for the human: waiting items without a question block ("Aufgaben").
    pub tasks: u32,
    /// Open approvals of foreign contributions ("Freigaben", #705).
    pub approvals: u32,
    /// `questions`, `tasks` and `approvals`: tray title and tooltip.
    pub total: u32,
    /// Counted items not seen yet: red tray check, named in the tooltip, dots in the lists.
    pub unseen: u32,
    /// Items of `total` found only by views without the tray counter (#1376): the window lists
    /// and counts them, the tray leaves them out.
    pub quiet: u32,
    /// Items of `unseen` among `quiet`: they never turn the tray check red.
    pub quiet_unseen: u32,
}

impl Counts {
    #[must_use]
    pub fn new(questions: usize) -> Self {
        Self::split(questions, 0)
    }

    /// Counts of `questions` questions and `approvals` approvals.
    #[must_use]
    pub fn split(questions: usize, approvals: usize) -> Self {
        Self::of(questions, 0, approvals)
    }

    /// Counts of `questions` questions, `tasks` tasks and `approvals` approvals.
    #[must_use]
    pub fn of(questions: usize, tasks: usize, approvals: usize) -> Self {
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        let (questions, tasks, approvals) = (n(questions), n(tasks), n(approvals));
        Self {
            questions,
            tasks,
            approvals,
            total: questions.saturating_add(tasks).saturating_add(approvals),
            unseen: 0,
            quiet: 0,
            quiet_unseen: 0,
        }
    }

    /// The same counts with `quiet` items of them (and `quiet_unseen` of the unseen ones) found
    /// only by views without the tray counter (#1376).
    #[must_use]
    pub fn with_quiet(self, quiet: usize, quiet_unseen: usize) -> Self {
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        Self {
            quiet: n(quiet).min(self.total),
            quiet_unseen: n(quiet_unseen).min(self.unseen),
            ..self
        }
    }

    /// The number the tray shows out of `shown` (the window's "needs you" or `total`):
    /// without the items of views whose tray counter is off (#1376).
    #[must_use]
    pub const fn tray_total(self, shown: u32) -> u32 {
        shown.saturating_sub(self.quiet)
    }

    /// Unseen items that turn the tray check red: without the ones of views whose tray counter
    /// is off (#1376).
    #[must_use]
    pub const fn tray_unseen(self) -> u32 {
        self.unseen.saturating_sub(self.quiet_unseen)
    }

    /// The same counts with `unseen` items of them not seen yet.
    #[must_use]
    pub fn with_unseen(self, unseen: usize) -> Self {
        Self {
            unseen: u32::try_from(unseen).unwrap_or(u32::MAX),
            ..self
        }
    }
}

impl Add for Counts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let questions = self.questions.saturating_add(other.questions);
        let tasks = self.tasks.saturating_add(other.tasks);
        let approvals = self.approvals.saturating_add(other.approvals);
        Self {
            questions,
            tasks,
            approvals,
            total: questions.saturating_add(tasks).saturating_add(approvals),
            unseen: self.unseen.saturating_add(other.unseen),
            quiet: self.quiet.saturating_add(other.quiet),
            quiet_unseen: self.quiet_unseen.saturating_add(other.quiet_unseen),
        }
    }
}

impl std::iter::Sum for Counts {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), Add::add)
    }
}

/// Questions of one account answered through the app: `(repo, number)` → time of the posted
/// comment. Kept until the next poll shows the question gone or waiting again.
pub type LocalAnswers = HashMap<(String, u64), OffsetDateTime>;

/// Whether `entry` was answered through the app and nothing newer arrived since.
#[must_use]
pub fn is_locally_answered(answers: &LocalAnswers, entry: &QuestionEntry) -> bool {
    answers
        .get(&(entry.repo.clone(), entry.number))
        .is_some_and(|at| entry.waiting_since <= *at)
}

/// Whether `entry` waits for an approval of a foreign contribution (#705): its newest card is
/// the classifier's approval question. The app shows these apart from the questions.
#[must_use]
pub fn is_approval(entry: &QuestionEntry) -> bool {
    entry
        .blocks
        .last()
        .is_some_and(crate::orchestration::intake::is_intake_approval)
}

/// `entries` without the approvals of the repos in `ungated`: repos the orchestrator does not
/// work in (observed or paused), where a contribution needs no approval (#705). Ordinary
/// questions stay.
#[must_use]
pub fn without_ungated(entries: Vec<QuestionEntry>, ungated: &[&str]) -> Vec<QuestionEntry> {
    if ungated.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter(|e| !(is_approval(e) && ungated.contains(&e.repo.as_str())))
        .collect()
}

/// `entries` of the repos in `scope` (#897): the repos with the autopilot on; `None` keeps all.
#[must_use]
pub fn within_autopilot(
    entries: Vec<QuestionEntry>,
    scope: Option<&[String]>,
) -> Vec<QuestionEntry> {
    match scope {
        None => entries,
        Some(repos) => entries
            .into_iter()
            .filter(|e| repos.contains(&e.repo))
            .collect(),
    }
}

/// Where "Fragen an mich" lists a waiting item (#1839): the same split the desktop list and the
/// counters make, so a paired phone shows exactly what the computer shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListPlace {
    /// A question or task of a repo with the autopilot on: the list itself.
    Question,
    /// An approval of a foreign contribution in such a repo: its own bundle (#705).
    Approval,
    /// Anything of a repo without the autopilot: the quiet "N more" at the end (#897).
    Other,
}

/// The [`ListPlace`] of `entry`; `scope` as in [`within_autopilot`] (`None` = every repo).
#[must_use]
pub fn list_place(entry: &QuestionEntry, scope: Option<&[String]>) -> ListPlace {
    if scope.is_some_and(|repos| !repos.contains(&entry.repo)) {
        ListPlace::Other
    } else if is_approval(entry) {
        ListPlace::Approval
    } else {
        ListPlace::Question
    }
}

/// Counts of one account from its last good entries.
#[must_use]
pub fn account_counts(entries: &[QuestionEntry], answers: &LocalAnswers) -> Counts {
    let open = entries.iter().filter(|e| !is_locally_answered(answers, e));
    let (mut questions, mut tasks, mut approvals) = (0, 0, 0);
    for entry in open {
        if is_approval(entry) {
            approvals += 1;
        } else if crate::human_task::is_task(entry) {
            tasks += 1;
        } else {
            questions += 1;
        }
    }
    Counts::of(questions, tasks, approvals)
}

/// Seen-mark key of a question.
#[must_use]
pub fn question_key(entry: &QuestionEntry) -> String {
    format!("q:{}#{}", entry.repo, entry.number)
}

/// `entries` without the questions snoozed at `now`; they return once their time has passed.
#[must_use]
pub fn without_snoozed(
    entries: Vec<QuestionEntry>,
    snoozed: &SnoozeMarks,
    now: OffsetDateTime,
) -> Vec<QuestionEntry> {
    if snoozed.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter(|e| !snoozed.is_snoozed(&question_key(e), now))
        .collect()
}

/// A question hidden by a snooze, with its wake-up time (unix seconds), so the app can list it
/// under "Zurückgestellt" and bring it back early (#1065).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SnoozedQuestion {
    #[serde(flatten)]
    pub entry: QuestionEntry,
    pub until: i64,
}

/// The questions of `entries` snoozed at `now`, earliest wake-up first: the counterpart of
/// [`without_snoozed`].
#[must_use]
pub fn only_snoozed(
    entries: &[QuestionEntry],
    snoozed: &SnoozeMarks,
    now: OffsetDateTime,
) -> Vec<SnoozedQuestion> {
    if snoozed.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<SnoozedQuestion> = entries
        .iter()
        .filter_map(|e| {
            snoozed
                .until(&question_key(e), now)
                .map(|until| SnoozedQuestion {
                    entry: e.clone(),
                    until,
                })
        })
        .collect();
    out.sort_by_key(|s| s.until);
    out
}

/// Keys of the unseen items of one account; only counted items can be unseen.
#[must_use]
pub fn unseen_keys(
    entries: &[QuestionEntry],
    answers: &LocalAnswers,
    seen: &SeenMarks,
) -> Vec<String> {
    entries
        .iter()
        .filter(|e| !is_locally_answered(answers, e))
        .filter(|e| seen.is_unseen(&question_key(e), e.waiting_since))
        .map(question_key)
        .collect()
}

/// Activity time of the question with `key` (`waiting_since`), if it still exists.
#[must_use]
pub fn item_activity(entries: &[QuestionEntry], key: &str) -> Option<OffsetDateTime> {
    entries
        .iter()
        .find(|e| question_key(e) == key)
        .map(|e| e.waiting_since)
}

/// Drops local answers that no longer matter: the question left the list or waits again.
pub fn prune_answers(answers: &mut LocalAnswers, entries: &[QuestionEntry]) {
    answers.retain(|(repo, number), at| {
        entries
            .iter()
            .any(|e| e.repo == *repo && e.number == *number && e.waiting_since <= *at)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IssueKind;
    use crate::question::{BlockKind, Origin, Question, QuestionBlock, QuestionKind};

    fn at(day: u8, hour: u8) -> OffsetDateTime {
        let secs = 1_793_750_400 + i64::from(day) * 86_400 + i64::from(hour) * 3_600;
        OffsetDateTime::from_unix_timestamp(secs).expect("valid time")
    }

    fn question(number: u64, waiting_since: OffsetDateTime) -> QuestionEntry {
        QuestionEntry {
            repo: "o/r".into(),
            number,
            title: "q".into(),
            author: "a".into(),
            url: String::new(),
            last_commenter: "x".into(),
            waiting_since,
            blocks: vec![block("q", BlockKind::Worker, QuestionKind::Yesno)],
            kind: IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    #[test]
    fn only_repos_with_the_autopilot_on_count() {
        let mut other = question(2, at(5, 12));
        other.repo = "o/idle".into();
        let entries = vec![question(1, at(5, 12)), other];
        assert_eq!(within_autopilot(entries.clone(), None).len(), 2);
        let scope = ["o/r".to_owned()];
        let kept = within_autopilot(entries.clone(), Some(&scope));
        assert_eq!(kept.iter().map(|e| e.number).collect::<Vec<_>>(), [1]);
        assert!(within_autopilot(entries, Some(&[])).is_empty());
    }

    #[test]
    fn empty_counts_zero() {
        assert_eq!(account_counts(&[], &LocalAnswers::new()), Counts::default());
    }

    #[test]
    fn questions_only() {
        let c = account_counts(
            &[question(1, at(5, 12)), question(2, at(5, 12))],
            &LocalAnswers::new(),
        );
        assert_eq!(c, Counts::new(2));
        assert_eq!(c.total, 2);
    }

    #[test]
    fn locally_answered_question_is_not_counted_until_a_newer_one_arrives() {
        let mut answers = LocalAnswers::new();
        answers.insert(("o/r".into(), 1), at(5, 12));
        let entries = [question(1, at(5, 12)), question(2, at(5, 12))];
        assert_eq!(account_counts(&entries, &answers).questions, 1);
        let newer = [question(1, at(5, 13)), question(2, at(5, 12))];
        assert_eq!(account_counts(&newer, &answers).questions, 2);
    }

    #[test]
    fn prune_keeps_only_answers_still_hiding_a_question() {
        let mut answers = LocalAnswers::new();
        answers.insert(("o/r".into(), 1), at(5, 12));
        answers.insert(("o/r".into(), 2), at(5, 12));
        answers.insert(("o/r".into(), 3), at(5, 12));
        let entries = [question(1, at(5, 12)), question(2, at(6, 0))];
        prune_answers(&mut answers, &entries);
        assert_eq!(answers.len(), 1);
        assert!(answers.contains_key(&("o/r".to_owned(), 1)));
    }

    #[test]
    fn accounts_sum_up() {
        let sum: Counts = [Counts::new(50), Counts::new(1)].into_iter().sum();
        assert_eq!(sum, Counts::new(51));
        assert_eq!(sum.total, 51);
    }

    #[test]
    fn seen_transitions_follow_activity() {
        let none = LocalAnswers::new();
        let mut seen = SeenMarks::default();
        let q = [question(1, at(5, 12)), question(2, at(5, 12))];
        assert_eq!(unseen_keys(&q, &none, &seen), ["q:o/r#1", "q:o/r#2"]);

        seen.mark_seen(
            "q:o/r#1",
            item_activity(&q, "q:o/r#1").expect("item exists"),
        );
        assert_eq!(unseen_keys(&q, &none, &seen), ["q:o/r#2"]);
        assert_eq!(item_activity(&q, "q:o/r#9"), None);

        // A new comment on #1 makes it unseen again.
        let newer = [question(1, at(6, 8)), question(2, at(5, 12))];
        assert_eq!(unseen_keys(&newer, &none, &seen), ["q:o/r#1", "q:o/r#2"]);
    }

    #[test]
    fn snoozed_questions_drop_out_until_their_time_passes() {
        let mut snoozed = SnoozeMarks::default();
        let q = vec![question(1, at(5, 12)), question(2, at(5, 12))];
        snoozed.snooze("q:o/r#1", at(5, 14), at(5, 12));
        let shown = |now| -> Vec<u64> {
            without_snoozed(q.clone(), &snoozed, now)
                .iter()
                .map(|e| e.number)
                .collect()
        };
        assert_eq!(shown(at(5, 13)), [2]);
        assert_eq!(shown(at(5, 14)), [1, 2]);
        // New activity on the issue does not wake it early.
        let newer = vec![question(1, at(5, 13))];
        assert!(without_snoozed(newer, &snoozed, at(5, 13)).is_empty());
    }

    #[test]
    fn only_snoozed_lists_the_hidden_questions_with_their_wake_up_time() {
        let mut snoozed = SnoozeMarks::default();
        let q = vec![
            question(1, at(5, 12)),
            question(2, at(5, 12)),
            question(3, at(5, 12)),
        ];
        snoozed.snooze("q:o/r#3", at(5, 15), at(5, 12));
        snoozed.snooze("q:o/r#1", at(5, 14), at(5, 12));
        let listed = |now| -> Vec<(u64, i64)> {
            only_snoozed(&q, &snoozed, now)
                .iter()
                .map(|s| (s.entry.number, s.until))
                .collect()
        };
        assert_eq!(
            listed(at(5, 13)),
            [
                (1, at(5, 14).unix_timestamp()),
                (3, at(5, 15).unix_timestamp())
            ]
        );
        // Once its time has passed it is back in the list, not under "Zurückgestellt".
        assert_eq!(listed(at(5, 14)), [(3, at(5, 15).unix_timestamp())]);
        assert!(only_snoozed(&q, &SnoozeMarks::new(), at(5, 13)).is_empty());
    }

    #[test]
    fn locally_answered_question_is_never_unseen() {
        let mut answers = LocalAnswers::new();
        answers.insert(("o/r".into(), 1), at(5, 12));
        let q = [question(1, at(5, 12))];
        assert!(unseen_keys(&q, &answers, &SeenMarks::default()).is_empty());
    }

    fn block(id: &str, kind: BlockKind, question: QuestionKind) -> QuestionBlock {
        QuestionBlock {
            version: 2,
            id: id.into(),
            kind,
            origin: Origin::Strict,
            mention: None,
            addressee: None,
            context: Vec::new(),
            deadline: None,
            questions: vec![Question {
                number: 1,
                kind: question,
                text: "Should Gitoodo work on it?".into(),
                recommended: Vec::new(),
                options: None,
            }],
        }
    }

    fn approval(repo: &str, number: u64) -> QuestionEntry {
        let mut entry = question(number, at(5, 12));
        entry.repo = repo.into();
        entry.blocks = vec![block(
            "intake-approval-1",
            BlockKind::Approval,
            QuestionKind::Yesno,
        )];
        entry
    }

    #[test]
    fn list_place_splits_like_the_desktop_list() {
        let scope = ["o/r".to_owned()];
        let mut idle = question(2, at(5, 12));
        idle.repo = "o/idle".into();
        assert_eq!(
            list_place(&question(1, at(5, 12)), Some(&scope)),
            ListPlace::Question
        );
        assert_eq!(
            list_place(&approval("o/r", 3), Some(&scope)),
            ListPlace::Approval
        );
        assert_eq!(list_place(&idle, Some(&scope)), ListPlace::Other);
        assert_eq!(
            list_place(&approval("o/idle", 4), Some(&scope)),
            ListPlace::Other
        );
        assert_eq!(list_place(&idle, None), ListPlace::Question);
    }

    #[test]
    fn approvals_count_apart_from_questions() {
        let mut worker = question(3, at(5, 12));
        worker.blocks = vec![block("q-1", BlockKind::Worker, QuestionKind::Yesno)];
        // The milestone question is an approval card too, but not a foreign contribution.
        let mut milestone = question(4, at(5, 12));
        milestone.blocks = vec![block(
            "intake-milestone-1",
            BlockKind::Approval,
            QuestionKind::Yesno,
        )];
        // An answered approval followed by a worker's question is a question again.
        let mut later = approval("o/r", 5);
        later
            .blocks
            .push(block("q-2", BlockKind::Worker, QuestionKind::Text));
        let entries = [
            approval("o/r", 1),
            approval("o/r", 2),
            worker,
            milestone,
            later,
        ];
        let counts = account_counts(&entries, &LocalAnswers::new());
        assert_eq!(
            (counts.questions, counts.approvals, counts.total),
            (3, 2, 5)
        );
        let mut answers = LocalAnswers::new();
        answers.insert(("o/r".into(), 1), at(5, 12));
        assert_eq!(account_counts(&entries, &answers).approvals, 1);
        let sum: Counts = [counts, Counts::split(1, 4)].into_iter().sum();
        assert_eq!((sum.questions, sum.approvals, sum.total), (4, 6, 10));
    }

    #[test]
    fn tasks_count_apart_from_questions_and_approvals() {
        let mut task = question(6, at(5, 12));
        task.blocks.clear();
        let mut done = question(7, at(5, 12));
        done.blocks.clear();
        let entries = [question(1, at(5, 12)), approval("o/r", 2), task, done];
        let mut answers = LocalAnswers::new();
        answers.insert(("o/r".into(), 7), at(5, 12));
        let counts = account_counts(&entries, &answers);
        assert_eq!(
            (
                counts.questions,
                counts.tasks,
                counts.approvals,
                counts.total
            ),
            (1, 1, 1, 3)
        );
        let sum: Counts = [counts, Counts::of(2, 3, 4)].into_iter().sum();
        assert_eq!(
            (sum.questions, sum.tasks, sum.approvals, sum.total),
            (3, 4, 5, 12)
        );
    }

    #[test]
    fn repos_without_orchestrator_drop_their_approvals_only() {
        let mut worker = question(3, at(5, 12));
        worker.repo = "o/paused".into();
        let entries = vec![approval("o/active", 1), approval("o/paused", 2), worker];
        let kept: Vec<(String, u64)> = without_ungated(entries.clone(), &["o/paused"])
            .into_iter()
            .map(|e| (e.repo, e.number))
            .collect();
        assert_eq!(
            kept,
            [("o/active".to_owned(), 1), ("o/paused".to_owned(), 3)]
        );
        assert_eq!(without_ungated(entries, &[]).len(), 3);
    }

    #[test]
    fn quiet_items_stay_out_of_the_tray_only() {
        let counts = Counts::new(3).with_unseen(2).with_quiet(2, 1);
        assert_eq!(counts.total, 3);
        assert_eq!(counts.unseen, 2);
        assert_eq!(counts.tray_total(counts.total), 1);
        assert_eq!(counts.tray_unseen(), 1);
        // The window's "needs you" may hold more than the core's total.
        assert_eq!(counts.tray_total(5), 3);
        let sum = counts + Counts::new(1).with_quiet(1, 0);
        assert_eq!((sum.quiet, sum.quiet_unseen), (3, 1));
        assert_eq!(sum.tray_total(sum.total), 1);
        // Never more quiet than counted.
        assert_eq!(Counts::new(1).with_quiet(4, 4).quiet, 1);
        assert_eq!(Counts::new(1).with_quiet(4, 4).quiet_unseen, 0);
    }

    #[test]
    fn unseen_adds_up_over_accounts() {
        let sum: Counts = [Counts::new(2).with_unseen(1), Counts::new(1).with_unseen(1)]
            .into_iter()
            .sum();
        assert_eq!((sum.total, sum.unseen), (3, 2));
    }
}
