//! Queue picture for `gitoodo status`: one line per open issue and pull request of the watched
//! repos, warnings and a summary line, in the format of the coordinator's former `lage` script.
//!
//! [`fetch_repo`] reads one repo from the forge into a [`RepoSnapshot`] (the daemon stores those);
//! [`picture`] turns snapshots into lines without any network, so all rules are tested here.
//!
//! Line: `"! " | "  "`, short repo name, `issue#N`/`pr#N`, status (catalog status label, `-`
//! without one), shown labels (`priority:`, `host:`, `stufe:`, `needs-human`),
//! extras, age bucket (`<1h`, `<3h`, `<24h`, `>24h`), ` | ` and the title.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ChecksState, IssueKind, IssueQuery, Mergeable, PullStatus, Repo};
use crate::orchestration::catalog::{self, NEEDS_HUMAN};
use crate::orchestration::read_model::RepoModel;
use crate::question::parse_questions;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

/// Extra of an open issue that has no catalog status label. Such lines
/// wake the coordinator in every cycle, whatever was acknowledged.
pub const UNSORTED: &str = "[ohne Einordnung]";
const SHOWN_PREFIXES: [&str; 3] = ["priority:", "host:", "stufe:"];

/// What the last comments of an `needs-human` issue say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanState {
    /// The newest comment is by the account's own login: the answer is there.
    Answered,
    /// The newest foreign comment is a question in the Gitoodo question format.
    Formatted,
    /// The newest foreign comment is no question in the Gitoodo question format (or missing).
    Unformatted,
}

/// One open issue as the queue needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueIssue {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub html_url: String,
    /// Set for issues labelled `needs-human` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human: Option<HumanState>,
}

/// Open issues and pull requests of one repo at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSnapshot {
    pub account_id: String,
    pub full_name: String,
    pub issues: Vec<QueueIssue>,
    pub pulls: Vec<PullStatus>,
}

/// Reads the open issues and pull requests of `repo`. `me` is the account's login; comments are
/// read only for `needs-human` issues. A repo without issue tracker or pull requests yields empty
/// lists instead of an error.
///
/// # Errors
/// The first other [`ForgeError`].
pub async fn fetch_repo(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    repo: &Repo,
    me: &str,
) -> Result<RepoSnapshot, ForgeError> {
    let query = IssueQuery {
        kind: Some(IssueKind::Issue),
        ..IssueQuery::default()
    };
    // The complete listing the reconcile pass and the read model read anyway (one request per
    // poll through the read cache); an adapter without it lists the open issues.
    let raw = match adapter.managed_issues(repo).await {
        Ok(managed) => managed.into_iter().map(|m| m.issue).collect(),
        Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
        Err(ForgeError::Rejected { status: 501, .. }) => {
            match adapter.list_issues(repo, &query).await {
                Ok(issues) => issues,
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
                Err(err) => return Err(err),
            }
        }
        Err(err) => return Err(err),
    };
    let mut issues = Vec::new();
    for issue in raw
        .into_iter()
        .filter(|i| i.open && i.kind == IssueKind::Issue)
    {
        let human = if issue.labels.iter().any(|l| is_human(l)) {
            let comments = crate::forge::comment_cache::comments_of(adapter, repo, &issue).await?;
            Some(human_state(
                comments
                    .iter()
                    .map(|c| (c.author.as_str(), c.body.as_str())),
                me,
            ))
        } else {
            None
        };
        issues.push(QueueIssue {
            number: issue.number,
            title: issue.title,
            labels: issue.labels,
            updated_at: issue.updated_at,
            html_url: issue.html_url,
            human,
        });
    }
    let pulls = match adapter.open_pulls(repo).await {
        Ok(pulls) => pulls,
        Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
        Err(err) => return Err(err),
    };
    Ok(RepoSnapshot {
        account_id: account_id.to_owned(),
        full_name: repo.full_name.clone(),
        issues,
        pulls,
    })
}

/// State of an `needs-human` issue from its comments `(author, body)`, oldest first.
pub fn human_state<'a>(
    comments: impl DoubleEndedIterator<Item = (&'a str, &'a str)> + Clone,
    me: &str,
) -> HumanState {
    // Gitoodo may write with my account (#764): its comments carry a marker and are not mine.
    let mine = |author: &str, body: &str| crate::authorship::by_person(author, body, me);
    if comments
        .clone()
        .next_back()
        .is_some_and(|(author, body)| mine(author, body))
    {
        return HumanState::Answered;
    }
    // The question is the newest comment that is not mine; Gitoodo's status notes without a card
    // are skipped, so a note after a worker's question does not hide its format.
    let question = comments.rev().find(|(author, body)| {
        !mine(author, body)
            && !(crate::authorship::is_automated(body) && parse_questions(body).is_empty())
    });
    match question {
        Some((_, body)) if !parse_questions(body).is_empty() => HumanState::Formatted,
        _ => HumanState::Unformatted,
    }
}

/// Issue or pull request line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowKind {
    Issue,
    Pr,
}

/// One line of the picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub repo: String,
    pub kind: RowKind,
    pub number: u64,
    pub title: String,
    pub html_url: String,
    /// `status:` label without the prefix, `-` without one.
    pub status: String,
    pub labels: Vec<String>,
    pub extras: Vec<String>,
    /// Age bucket of the last update.
    pub age: String,
    pub warning: bool,
    /// A pull request line the merge automation handles alone (CI running or absent, or
    /// `stufe:leicht` neither red nor conflicting); it never wakes the coordinator.
    pub automated: bool,
    /// Formatted line as `lage` printed it.
    pub line: String,
}

/// Counts of the summary line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub issues: usize,
    pub prs: usize,
    pub human: usize,
    pub warnings: usize,
    pub repos: usize,
    /// Accounts the last poll could not read (forge unreachable, token missing, …): their
    /// repositories are missing from the counts above (#1381). Set by the status reply.
    #[serde(default)]
    pub not_read: usize,
}

impl Summary {
    /// `= X issues, Y PRs, Z an:mensch, W warnings, N repos`, followed by
    /// `, K accounts not read` when an account could not be read, so an unreachable forge never
    /// looks like the empty state (#1381).
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = format!(
            "= {} issues, {} PRs, {} an:mensch, {} warnings, {} repos",
            self.issues, self.prs, self.human, self.warnings, self.repos
        );
        match self.not_read {
            0 => {}
            1 => line.push_str(", 1 account not read"),
            n => line.push_str(&format!(", {n} accounts not read")),
        }
        line
    }
}

/// The whole picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub rows: Vec<Row>,
    pub summary: Summary,
}

/// Age bucket and its rank in hours (`<1h` 0, `<3h` 3, `<24h` 24, `>24h` 99).
#[must_use]
pub fn age_bucket(updated: OffsetDateTime, now: OffsetDateTime) -> (&'static str, u8) {
    let hours = (now - updated).as_seconds_f64() / 3600.0;
    if hours < 1.0 {
        ("<1h", 0)
    } else if hours < 3.0 {
        ("<3h", 3)
    } else if hours < 24.0 {
        ("<24h", 24)
    } else {
        (">24h", 99)
    }
}

fn short(full_name: &str) -> &str {
    full_name.rsplit('/').next().unwrap_or(full_name)
}

/// Label asks a human (`needs-human`, or a legacy alias such as `an:mensch`).
fn is_human(label: &str) -> bool {
    catalog::alias(label) == NEEDS_HUMAN
}

/// Status of an issue: the catalog name (`in-progress`; a legacy alias such as `status:bereit`
/// counts as its catalog name), `-` without one.
fn status_of(labels: &[String]) -> String {
    labels
        .iter()
        .map(|l| catalog::alias(l))
        .find(|l| catalog::is_status(l))
        .unwrap_or("-")
        .to_owned()
}

fn shown(labels: &[String]) -> Vec<String> {
    labels
        .iter()
        .filter(|l| SHOWN_PREFIXES.iter().any(|p| l.starts_with(p)) || is_human(l))
        .cloned()
        .collect()
}

fn sorted(labels: &[String]) -> Vec<String> {
    let mut labels = labels.to_vec();
    labels.sort();
    labels
}

struct Line<'a> {
    repo: &'a str,
    kind: RowKind,
    number: u64,
    title: &'a str,
    status: String,
    shown: Vec<String>,
    extras: Vec<String>,
    age: &'static str,
    warning: bool,
}

fn format_line(l: &Line<'_>) -> String {
    let kind = match l.kind {
        RowKind::Issue => "issue",
        RowKind::Pr => "pr",
    };
    let mut parts = vec![
        short(l.repo).to_owned(),
        format!("{kind}#{}", l.number),
        l.status.clone(),
    ];
    parts.extend(l.shown.iter().cloned());
    parts.extend(l.extras.iter().cloned());
    parts.push(l.age.to_owned());
    format!(
        "{}{} | {}",
        if l.warning { "! " } else { "  " },
        parts.join(" "),
        l.title.trim()
    )
}

fn issue_row(
    repo: &str,
    issue: &QueueIssue,
    outside_focus: Option<&str>,
    now: OffsetDateTime,
) -> Row {
    let labels = sorted(&issue.labels);
    let status = status_of(&labels);
    let mut extras = Vec::new();
    let mut flagged = false;
    match issue.human {
        Some(HumanState::Answered) => extras.push("[Antwort von dir liegt vor]".to_owned()),
        Some(HumanState::Unformatted) => {
            extras.push("[Frage ohne Format]".to_owned());
            flagged = true;
        }
        Some(HumanState::Formatted) | None => {}
    }
    if status == "-" {
        extras.push(UNSORTED.to_owned());
        flagged = true;
    }
    if let Some(release) = outside_focus {
        extras.push(format!("outside focus ({release})"));
    }
    let (age, rank) = age_bucket(issue.updated_at, now);
    let warning =
        flagged || (status == "in-progress" && rank > 3) || (status == "in-review" && rank > 24);
    let line = Line {
        repo,
        kind: RowKind::Issue,
        number: issue.number,
        title: &issue.title,
        status,
        shown: shown(&labels),
        extras,
        age,
        warning,
    };
    Row {
        repo: repo.to_owned(),
        kind: RowKind::Issue,
        number: issue.number,
        title: issue.title.trim().to_owned(),
        html_url: issue.html_url.clone(),
        line: format_line(&line),
        status: line.status,
        labels,
        extras: line.extras,
        age: age.to_owned(),
        warning,
        automated: false,
    }
}

const fn ci(checks: ChecksState) -> &'static str {
    match checks {
        ChecksState::Success => "green",
        ChecksState::Failure => "red",
        ChecksState::Pending => "running",
        ChecksState::None => "none",
    }
}

fn pull_row(snapshot: &RepoSnapshot, pull: &PullStatus, now: OffsetDateTime) -> Row {
    let repo = snapshot.full_name.as_str();
    let linked = pull.linked_issues.first().copied();
    let held: &[String] = linked
        .and_then(|n| snapshot.issues.iter().find(|i| i.number == n))
        .map_or(&[], |i| i.labels.as_slice());
    let ci = ci(pull.checks);
    let mergeable = !matches!(pull.mergeable, Mergeable::Conflict | Mergeable::Unknown);
    let leicht = held.iter().any(|l| l == "stufe:leicht");
    let mut extras = Vec::new();
    if leicht {
        extras.push("stufe:leicht".to_owned());
    }
    extras.push(linked.map_or_else(|| "issue=-".to_owned(), |n| format!("issue=#{n}")));
    extras.push(format!("ci={ci}"));
    extras.push(
        if mergeable {
            "mergeable"
        } else {
            "not-mergeable"
        }
        .to_owned(),
    );
    let (age, rank) = age_bucket(pull.updated_at.unwrap_or(now), now);
    let held_by_worker = held
        .iter()
        .any(|l| matches!(l.as_str(), catalog::IN_PROGRESS | catalog::IN_REVIEW));
    let orphan = linked.is_some() && !held_by_worker && rank > 3;
    if orphan {
        extras.push("[verwaist]".to_owned());
    }
    let warning = orphan;
    let automated =
        !warning && (ci == "running" || ci == "none" || (leicht && ci != "red" && mergeable));
    let line = Line {
        repo,
        kind: RowKind::Pr,
        number: pull.number,
        title: &pull.title,
        status: "-".to_owned(),
        shown: Vec::new(),
        extras,
        age,
        warning,
    };
    Row {
        repo: repo.to_owned(),
        kind: RowKind::Pr,
        number: pull.number,
        title: pull.title.trim().to_owned(),
        html_url: pull.html_url.clone(),
        line: format_line(&line),
        status: line.status,
        labels: Vec::new(),
        extras: line.extras,
        age: age.to_owned(),
        warning,
        automated,
    }
}

/// Lines of all snapshots, sorted by repo, issues before pull requests, then number.
#[must_use]
pub fn picture(snapshots: &[RepoSnapshot], now: OffsetDateTime) -> Picture {
    picture_with_focus(snapshots, &[], now)
}

/// [`picture`], with the `ready` issues that the release focus of their repository in `models`
/// (the classifier's read model) holds back marked `outside focus (<release>)`.
#[must_use]
pub fn picture_with_focus(
    snapshots: &[RepoSnapshot],
    models: &[RepoModel],
    now: OffsetDateTime,
) -> Picture {
    let mut rows: Vec<Row> = snapshots
        .iter()
        .flat_map(|s| {
            let held = models
                .iter()
                .find(|m| m.account_id == s.account_id && m.full_name == s.full_name)
                .and_then(RepoModel::focus_held);
            let issues = s.issues.iter().map(move |i| {
                let outside = held
                    .as_ref()
                    .filter(|(_, numbers)| numbers.contains(&i.number))
                    .map(|(release, _)| *release);
                issue_row(&s.full_name, i, outside, now)
            });
            let pulls = s.pulls.iter().map(|p| pull_row(s, p, now));
            issues.chain(pulls).collect::<Vec<_>>()
        })
        .collect();
    rows.sort_by(|a, b| (&a.repo, a.kind, a.number).cmp(&(&b.repo, b.kind, b.number)));
    let summary = Summary {
        issues: rows.iter().filter(|r| r.kind == RowKind::Issue).count(),
        prs: rows.iter().filter(|r| r.kind == RowKind::Pr).count(),
        human: rows
            .iter()
            .filter(|r| r.labels.iter().any(|l| is_human(l)))
            .count(),
        warnings: rows.iter().filter(|r| r.warning).count(),
        repos: snapshots.len(),
        not_read: 0,
    };
    Picture { rows, summary }
}

impl Picture {
    /// Lines and the summary line, each ending with a newline.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            out.push_str(&row.line);
            out.push('\n');
        }
        out.push_str(&self.summary.line());
        out.push('\n');
        out
    }

    /// Rows that wake the coordinator: all but the automated pull request lines.
    pub fn waking(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| !r.automated)
    }

    /// SHA-256 (hex) of the waking lines, each ending with a newline; what `--ack` stores.
    #[must_use]
    pub fn wake_digest(&self) -> String {
        let mut hasher = Sha256::new();
        for row in self.waking() {
            hasher.update(row.line.as_bytes());
            hasher.update(b"\n");
        }
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// `--changed`: the waking lines differ from the acknowledged digest, or an unsorted issue
    /// is open (those wake every cycle).
    #[must_use]
    pub fn changed_since(&self, ack: Option<&str>) -> bool {
        self.waking()
            .any(|r| r.extras.iter().any(|e| e == UNSORTED))
            || ack != Some(self.wake_digest().as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    // 2026-11-10 12:00 UTC.
    const NOW_UNIX: i64 = 1_794_312_000;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(NOW_UNIX).unwrap()
    }

    fn issue(number: u64, labels: &[&str], hours: i64) -> QueueIssue {
        QueueIssue {
            number,
            title: format!(" Issue {number} "),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            updated_at: now() - Duration::hours(hours),
            html_url: format!("https://forge/o/r/issues/{number}"),
            human: None,
        }
    }

    fn pull(number: u64, linked: &[u64], checks: ChecksState, hours: i64) -> PullStatus {
        PullStatus {
            head_branch: String::new(),
            body: String::new(),
            labels: Vec::new(),
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            number,
            title: format!("PR {number}"),
            html_url: String::new(),
            linked_issues: linked.to_vec(),
            checks,
            failed_checks: Vec::new(),
            mergeable: Mergeable::Yes,
            updated_at: Some(now() - Duration::hours(hours)),
            draft: false,
            fork: false,
        }
    }

    fn snapshot(name: &str, issues: Vec<QueueIssue>, pulls: Vec<PullStatus>) -> RepoSnapshot {
        RepoSnapshot {
            account_id: "a".into(),
            full_name: name.into(),
            issues,
            pulls,
        }
    }

    #[test]
    fn age_buckets_follow_lage() {
        assert_eq!(age_bucket(now() - Duration::minutes(59), now()), ("<1h", 0));
        assert_eq!(age_bucket(now() - Duration::hours(1), now()), ("<3h", 3));
        assert_eq!(age_bucket(now() - Duration::hours(3), now()), ("<24h", 24));
        assert_eq!(age_bucket(now() - Duration::hours(24), now()), (">24h", 99));
    }

    #[test]
    fn issue_lines_show_status_shown_labels_and_warnings() {
        let p = picture(
            &[snapshot(
                "o/gitoodo",
                vec![
                    issue(2, &["in-progress", "priority:p1", "typ:feature"], 4),
                    issue(1, &["ready", "stufe:leicht"], 0),
                    issue(3, &["in-review"], 5),
                ],
                vec![],
            )],
            now(),
        );
        let lines: Vec<&str> = p.rows.iter().map(|r| r.line.as_str()).collect();
        assert_eq!(
            lines,
            [
                "  gitoodo issue#1 ready stufe:leicht <1h | Issue 1",
                "! gitoodo issue#2 in-progress priority:p1 <24h | Issue 2",
                "  gitoodo issue#3 in-review <24h | Issue 3",
            ]
        );
        assert_eq!(
            p.summary.line(),
            "= 3 issues, 0 PRs, 0 an:mensch, 1 warnings, 1 repos"
        );
    }

    #[test]
    fn legacy_label_names_are_read_as_their_catalog_names() {
        let asking = issue(2, &["an:mensch", "prio:1"], 0);
        let p = picture(
            &[snapshot(
                "o/r",
                vec![issue(1, &["status:bereit"], 0), asking],
                vec![],
            )],
            now(),
        );
        // `status:bereit` is ready, not "[ohne Einordnung]"; `an:mensch` asks a human.
        assert_eq!(p.rows[0].line, "  r issue#1 ready <1h | Issue 1");
        assert!(p.rows[1].line.contains("an:mensch"), "{}", p.rows[1].line);
        assert!(is_human("an:mensch") && is_human(NEEDS_HUMAN));
        assert_eq!(status_of(&["status:in-arbeit".to_owned()]), "in-progress");
    }

    #[test]
    fn unsorted_issues_warn_and_always_count_as_changed() {
        let p = picture(
            &[snapshot(
                "o/r",
                vec![issue(1, &[], 0), issue(2, &["priority:p1"], 0)],
                vec![],
            )],
            now(),
        );
        assert!(
            p.rows
                .iter()
                .all(|r| r.warning && r.line.contains(UNSORTED))
        );
        let digest = p.wake_digest();
        assert!(p.changed_since(Some(&digest)));
    }

    #[test]
    fn human_state_reads_the_newest_comments() {
        let question = "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n@me **Me**\nDeadline: 2026-11-12\n\n1. Continue? (yes/no)\n   Recommendation: yes\n<!-- /gitoodo:questions -->";
        assert_eq!(
            human_state([("bot", question), ("Me", "yes")].into_iter(), "me"),
            HumanState::Answered
        );
        assert_eq!(
            human_state([("bot", "free text?")].into_iter(), "me"),
            HumanState::Unformatted
        );
        assert_eq!(
            human_state(std::iter::empty(), "me"),
            HumanState::Unformatted
        );
        // Same account for the orchestrator (#764): its question and status note are not answers.
        let note = crate::authorship::mark("Status changed.");
        assert_eq!(
            human_state([("me", question), ("me", note.as_str())].into_iter(), "me"),
            HumanState::Formatted
        );
        assert_eq!(
            human_state([("me", question), ("me", "1 yes")].into_iter(), "me"),
            HumanState::Answered
        );
        let mut answered = issue(1, &["blocked", "needs-human"], 0);
        answered.human = Some(HumanState::Answered);
        let mut unformatted = issue(2, &["blocked", "needs-human"], 0);
        unformatted.human = Some(HumanState::Unformatted);
        let p = picture(
            &[snapshot("o/r", vec![answered, unformatted], vec![])],
            now(),
        );
        assert_eq!(
            p.rows[0].line,
            "  r issue#1 blocked needs-human [Antwort von dir liegt vor] <1h | Issue 1"
        );
        assert!(p.rows[1].warning && p.rows[1].line.contains("[Frage ohne Format]"));
        assert_eq!(p.summary.human, 2);
    }

    #[test]
    fn pull_lines_show_link_ci_merge_state_and_orphans() {
        let mut conflict = pull(11, &[], ChecksState::Failure, 0);
        conflict.mergeable = Mergeable::Conflict;
        let p = picture(
            &[snapshot(
                "o/r",
                vec![
                    issue(1, &["in-review", "stufe:leicht"], 0),
                    issue(2, &["ready"], 0),
                ],
                vec![
                    pull(10, &[1], ChecksState::Success, 0),
                    conflict,
                    pull(12, &[2], ChecksState::Success, 4),
                    pull(13, &[], ChecksState::Pending, 0),
                ],
            )],
            now(),
        );
        let prs: Vec<(&str, bool)> = p
            .rows
            .iter()
            .filter(|r| r.kind == RowKind::Pr)
            .map(|r| (r.line.as_str(), r.automated))
            .collect();
        assert_eq!(
            prs,
            [
                (
                    "  r pr#10 - stufe:leicht issue=#1 ci=green mergeable <1h | PR 10",
                    true
                ),
                (
                    "  r pr#11 - issue=- ci=red not-mergeable <1h | PR 11",
                    false
                ),
                (
                    "! r pr#12 - issue=#2 ci=green mergeable [verwaist] <24h | PR 12",
                    false
                ),
                ("  r pr#13 - issue=- ci=running mergeable <1h | PR 13", true),
            ]
        );
    }

    #[test]
    fn digest_ignores_automated_lines_and_matches_the_ack() {
        let base = snapshot("o/r", vec![issue(1, &["ready"], 0)], vec![]);
        let before = picture(std::slice::from_ref(&base), now());
        let ack = before.wake_digest();
        assert_eq!(ack.len(), 64);
        assert!(!before.changed_since(Some(&ack)));
        assert!(before.changed_since(None));
        let mut with_running_ci = base.clone();
        with_running_ci
            .pulls
            .push(pull(5, &[], ChecksState::Pending, 0));
        assert!(!picture(&[with_running_ci], now()).changed_since(Some(&ack)));
        let mut with_red_ci = base;
        with_red_ci
            .pulls
            .push(pull(5, &[], ChecksState::Failure, 0));
        assert!(picture(&[with_red_ci], now()).changed_since(Some(&ack)));
    }

    #[test]
    fn text_ends_with_the_summary_line() {
        let p = picture(
            &[
                snapshot("o/r", vec![], vec![]),
                snapshot("o/s", vec![], vec![]),
            ],
            now(),
        );
        assert_eq!(
            p.text(),
            "= 0 issues, 0 PRs, 0 an:mensch, 0 warnings, 2 repos\n"
        );
    }
}
