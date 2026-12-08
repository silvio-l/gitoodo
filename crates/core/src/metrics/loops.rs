//! Metrics of the social loops (#702) and the weekly review (#707), computed locally from issues,
//! pull requests and comments the user's own token reads from the forge. Nothing is sent
//! anywhere; there is no telemetry. Everything here is pure and time-free: the instants and the
//! windows come from the caller.
//!
//! - **Answer time**: a question block (body or comment) to the first comment that answers it:
//!   an answer marker with the block's id, a plain reply that fits the latest block asked before
//!   it, or any comment by the asked login (`mention`). The same rules the question snapshot uses
//!   to hide answered cards (`sync::questions`).
//! - **From the app**: answers that carry the `<!-- gitoodo:answer` marker.
//! - **Answerers**: distinct authors of those answer comments per repository.
//! - **First reaction**: on an issue opened by someone who is none of the user's logins, the
//!   first comment by anybody but the opener.
//! - **Waiting approvals**: open approval blocks without an answer, aged from their posting.
//! - **Lead time** (#1811): a merged pull request from the creation of the issue it closes
//!   (`Closes #12` in its description, same repository) to its merge; a pull request that closes
//!   no issue read here counts from its own creation.

use super::median;
use crate::answer::{marker_answer_id, parse_plain_answer};
use crate::forge::pulls::closing_refs;
use crate::model::Comment;
use crate::question::{BlockKind, QuestionBlock, parse_questions};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::{Duration, OffsetDateTime};

/// An issue or pull request as the forge listing reports it, before its comments are read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadHead {
    pub number: u64,
    pub pull: bool,
    pub author: String,
    pub body: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Last change of the thread or its comments; the listing's `since` filters by it.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub open: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    /// Set only for merged pull requests.
    #[serde(with = "time::serde::rfc3339::option")]
    pub merged_at: Option<OffsetDateTime>,
    /// Comment count of the listing; threads without comments need no further request.
    pub comments: u32,
}

/// One page of a forge listing, for the paged reads of [`super::threads`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingPage<T> {
    pub items: Vec<T>,
    /// Items of the whole listing when the forge says (`X-Total-Count`), so the remaining pages
    /// can be read in parallel.
    pub total: Option<u64>,
    /// Another page follows.
    pub has_next: bool,
}

/// One thread with all its comments, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    /// Repository key the metrics group by (`owner/name`).
    pub repo: String,
    pub head: ThreadHead,
    pub comments: Vec<Comment>,
    /// Some comments could not be read (beyond the per-run read limit): the thread still counts
    /// for closes, merges and the questions it shows, but not for the first reaction.
    #[serde(default)]
    pub unread: bool,
}

/// Answer time of one addressee.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddresseeTime {
    /// Login the block asked (`@login`), else the addressed name; `None` for unaddressed blocks.
    pub addressee: Option<String>,
    pub answered: u32,
    pub median_secs: Option<i64>,
}

/// Distinct answerers of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoAnswerers {
    pub repo: String,
    pub answerers: u32,
}

/// Everything that happened within one window `[end - days, end)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowMetrics {
    pub days: u32,
    /// Question blocks answered within the window.
    pub answered: u32,
    pub median_answer_secs: Option<i64>,
    /// Of `answered`: answers posted with the answer marker, i.e. from the app.
    pub from_app: u32,
    /// Busiest addressee first; ties by name.
    pub addressees: Vec<AddresseeTime>,
    /// Repositories with at least one answer, most answerers first; ties by name.
    pub answerers: Vec<RepoAnswerers>,
    /// Issues opened by others within the window.
    pub foreign_issues: u32,
    /// Of `foreign_issues`: those with a first reaction so far.
    pub foreign_reacted: u32,
    pub median_first_reaction_secs: Option<i64>,
    /// Pull requests merged within the window.
    pub merged_pulls: u32,
    /// Issues closed within the window (throughput).
    pub closed_issues: u32,
}

/// Approval blocks still waiting for an answer at `end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalAges {
    pub waiting: u32,
    pub median_age_secs: Option<i64>,
    pub oldest_age_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopMetrics {
    /// One entry per requested window, in the requested order.
    pub windows: Vec<WindowMetrics>,
    pub approvals: ApprovalAges,
}

/// One answered (or still open) block, the raw material of every answer metric.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    repo: String,
    kind: BlockKind,
    addressee: Option<String>,
    /// The asked login (`@login`), `None` for unaddressed blocks.
    mention: Option<String>,
    posted: OffsetDateTime,
    answer: Option<Answer>,
    open_thread: bool,
    /// When the thread was closed; `None` while it is open.
    closed_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    at: OffsetDateTime,
    author: String,
    from_app: bool,
}

/// Comment `c` sits at position `c + 1`, the body at 0.
fn asked_in(thread: &Thread) -> Vec<Asked> {
    let head = &thread.head;
    let mut blocks: Vec<(usize, OffsetDateTime, QuestionBlock)> = Vec::new();
    let texts = std::iter::once((head.body.as_str(), head.created_at)).chain(
        thread
            .comments
            .iter()
            .map(|c| (c.body.as_str(), c.created_at)),
    );
    for (position, (text, at)) in texts.enumerate() {
        for block in parse_questions(text) {
            if !blocks.iter().any(|(_, _, b)| b.id == block.id) {
                blocks.push((position, at, block));
            }
        }
    }
    let answer_of = |position: usize, block: &QuestionBlock| {
        thread
            .comments
            .iter()
            .enumerate()
            .skip(position)
            .find(|&(c, comment)| {
                let marker = marker_answer_id(&comment.body);
                if marker.as_deref() == Some(block.id.as_str()) {
                    return true;
                }
                if marker.is_some() {
                    return false;
                }
                let latest = blocks.iter().rfind(|(p, _, _)| *p < c + 1);
                let plain = latest.is_some_and(|(_, _, b)| b.id == block.id)
                    && parse_plain_answer(&comment.body, block).is_some();
                // A comment by the asked human counts, unless it asks a question itself.
                let by_asked = block
                    .mention
                    .as_deref()
                    .is_some_and(|login| comment.author.eq_ignore_ascii_case(login))
                    && parse_questions(&comment.body).is_empty();
                plain || by_asked
            })
            .map(|(_, comment)| Answer {
                at: comment.created_at,
                author: comment.author.clone(),
                from_app: comment.body.contains("gitoodo:answer"),
            })
    };
    blocks
        .iter()
        .map(|(position, posted, block)| Asked {
            repo: thread.repo.clone(),
            kind: block.kind,
            addressee: block.mention.clone().or_else(|| block.addressee.clone()),
            mention: block.mention.clone(),
            posted: *posted,
            answer: answer_of(*position, block),
            open_thread: head.open,
            closed_at: if head.open { None } else { head.closed_at },
        })
        .collect()
}

fn secs(span: Duration) -> i64 {
    span.whole_seconds().max(0)
}

fn inside(at: OffsetDateTime, since: OffsetDateTime, end: OffsetDateTime) -> bool {
    since <= at && at < end
}

fn window(
    threads: &[Thread],
    asked: &[Asked],
    me: &[String],
    days: u32,
    end: OffsetDateTime,
) -> WindowMetrics {
    let since = end - Duration::days(i64::from(days));
    let mut times = Vec::new();
    let mut from_app = 0;
    let mut by_addressee: BTreeMap<Option<String>, Vec<i64>> = BTreeMap::new();
    let mut by_repo: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for a in asked {
        let Some(answer) = a.answer.as_ref().filter(|x| inside(x.at, since, end)) else {
            continue;
        };
        let span = secs(answer.at - a.posted);
        times.push(span);
        if answer.from_app {
            from_app += 1;
        }
        by_addressee
            .entry(a.addressee.as_ref().map(|s| s.to_lowercase()))
            .or_default()
            .push(span);
        by_repo
            .entry(a.repo.as_str())
            .or_default()
            .insert(answer.author.to_lowercase());
    }
    let mut addressees: Vec<AddresseeTime> = by_addressee
        .into_iter()
        .map(|(addressee, mut spans)| AddresseeTime {
            addressee,
            answered: count(spans.len()),
            median_secs: median(&mut spans),
        })
        .collect();
    addressees.sort_by(|a, b| {
        b.answered
            .cmp(&a.answered)
            .then(a.addressee.cmp(&b.addressee))
    });
    let mut answerers: Vec<RepoAnswerers> = by_repo
        .into_iter()
        .map(|(repo, people)| RepoAnswerers {
            repo: repo.to_owned(),
            answerers: count(people.len()),
        })
        .collect();
    answerers.sort_by(|a, b| b.answerers.cmp(&a.answerers).then(a.repo.cmp(&b.repo)));

    let mut foreign_issues = 0;
    let mut reactions = Vec::new();
    let mut merged_pulls = 0;
    let mut closed_issues = 0;
    for thread in threads {
        let head = &thread.head;
        if head.pull {
            if head.merged_at.is_some_and(|at| inside(at, since, end)) {
                merged_pulls += 1;
            }
            continue;
        }
        if !head.open && head.closed_at.is_some_and(|at| inside(at, since, end)) {
            closed_issues += 1;
        }
        let foreign = !me.iter().any(|m| m.eq_ignore_ascii_case(&head.author));
        if thread.unread || !foreign || !inside(head.created_at, since, end) {
            continue;
        }
        foreign_issues += 1;
        let first = thread
            .comments
            .iter()
            .filter(|c| c.created_at < end)
            .find(|c| !c.author.eq_ignore_ascii_case(&head.author));
        if let Some(comment) = first {
            reactions.push(secs(comment.created_at - head.created_at));
        }
    }

    WindowMetrics {
        days,
        answered: count(times.len()),
        median_answer_secs: median(&mut times),
        from_app,
        addressees,
        answerers,
        foreign_issues,
        foreign_reacted: count(reactions.len()),
        median_first_reaction_secs: median(&mut reactions),
        merged_pulls,
        closed_issues,
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Derives the metrics of each window in `days` (e.g. `[7, 30]`) ending at `end`, plus the
/// approvals still waiting at `end`. `me` are the user's own logins: issues they opened are not
/// foreign. Answers and comments after `end` are ignored.
#[must_use]
pub fn derive(threads: &[Thread], me: &[String], days: &[u32], end: OffsetDateTime) -> LoopMetrics {
    let asked: Vec<Asked> = threads
        .iter()
        .flat_map(asked_in)
        .filter(|a| a.posted < end)
        .map(|mut a| {
            a.answer = a.answer.filter(|x| x.at < end);
            a
        })
        .collect();
    let mut ages: Vec<i64> = asked
        .iter()
        .filter(|a| a.kind == BlockKind::Approval && a.open_thread && a.answer.is_none())
        .map(|a| secs(end - a.posted))
        .collect();
    LoopMetrics {
        windows: days
            .iter()
            .map(|&d| window(threads, &asked, me, d, end))
            .collect(),
        approvals: ApprovalAges {
            waiting: count(ages.len()),
            oldest_age_secs: ages.iter().copied().max(),
            median_age_secs: median(&mut ages),
        },
    }
}

/// What happened on one local day of the dashboard's activity (#736, #485).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayActivity {
    pub closed_issues: u32,
    pub merged_pulls: u32,
    /// The user's questions answered that day.
    pub answered: u32,
    /// The user's questions that, at the day's end (for the running day: at `end`), had waited
    /// longer than [`LEFT_AFTER`] without an answer in an open thread.
    pub left_waiting: u32,
    /// Median lead time of the pull requests merged that day (#1811, see the module docs);
    /// absent on a day without a merge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_lead_secs: Option<i64>,
    /// Seconds from posting to answer of each of the day's `answered` questions (#1388), so the
    /// answer time of any week of days can be taken from the same numbers as its counts; absent
    /// on a day without an answer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answer_secs: Vec<i64>,
}

/// The dashboard's daily activity across the requested days, plus the user's answer time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyActivity {
    /// One entry per requested day start, in the requested order.
    pub days: Vec<DayActivity>,
    /// The user's questions answered from `facts_from` on (see [`daily`]).
    pub answered: u32,
    /// Median time from asking to answering of those.
    pub median_answer_secs: Option<i64>,
    /// Median lead time of all pull requests merged in the [`LEAD_WEEK_DAYS`] days before the
    /// last one (#1811): the yardstick of the running day, pooled rather than an average of
    /// daily medians; `None` without a merge in them or with fewer days requested.
    pub median_lead_week_secs: Option<i64>,
}

/// Full days before the running one whose merges make up the lead time's yardstick, as the
/// today strip's daily average (`AVERAGE_DAYS` in src/views/overview/dashboardModel.ts).
pub const LEAD_WEEK_DAYS: usize = 7;

/// A question unanswered for longer than this is "left waiting" (the streak rule's threshold).
pub const LEFT_AFTER: Duration = Duration::hours(24);

/// Whether a block asks the user: unaddressed blocks and blocks to one of `me`, as the question
/// snapshot keeps them (`sync::questions::addressed_to_others`).
fn for_me(a: &Asked, me: &[String]) -> bool {
    a.mention
        .as_deref()
        .is_none_or(|m| me.iter().any(|login| login.eq_ignore_ascii_case(m)))
}

/// Buckets closed issues, merged pulls and answered questions into local days and counts the
/// questions left waiting at each day's end. `day_starts` are the local midnights as instants,
/// oldest first; day `i` spans `[day_starts[i], day_starts[i + 1])`, the last `[last, end)`, so
/// time zone and daylight saving are settled by the caller. Only blocks for `me` count as the
/// user's questions. Everything at or after `end` is ignored.
///
/// `answered` and `median_answer_secs` cover only the answers at or after `facts_from`, so a
/// year of days for the heat map can come with the answer time of the last weeks (#485).
#[must_use]
pub fn daily(
    threads: &[Thread],
    me: &[String],
    day_starts: &[OffsetDateTime],
    facts_from: OffsetDateTime,
    end: OffsetDateTime,
) -> DailyActivity {
    let bounds: Vec<(OffsetDateTime, OffsetDateTime)> = day_starts
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let stop = day_starts.get(i + 1).copied().unwrap_or(end).min(end);
            (start, stop)
        })
        .collect();
    let slot = |at: OffsetDateTime| bounds.iter().position(|&(s, e)| s <= at && at < e);
    let mut days = vec![DayActivity::default(); bounds.len()];
    let opened: BTreeMap<(&str, u64), OffsetDateTime> = threads
        .iter()
        .filter(|t| !t.head.pull)
        .map(|t| ((t.repo.as_str(), t.head.number), t.head.created_at))
        .collect();
    let mut leads: Vec<Vec<i64>> = vec![Vec::new(); bounds.len()];
    for thread in threads {
        let head = &thread.head;
        if head.pull {
            if let Some((merged, i)) = head.merged_at.and_then(|at| Some((at, slot(at)?))) {
                days[i].merged_pulls += 1;
                leads[i].push(secs(merged - lead_start(thread, &opened)));
            }
        } else if !head.open
            && let Some(i) = head.closed_at.and_then(slot)
        {
            days[i].closed_issues += 1;
        }
    }
    let asked: Vec<Asked> = threads
        .iter()
        .flat_map(asked_in)
        .filter(|a| a.posted < end && for_me(a, me))
        .map(|mut a| {
            a.answer = a.answer.filter(|x| x.at < end);
            a
        })
        .collect();
    let mut times = Vec::new();
    for a in &asked {
        let Some(answer) = &a.answer else { continue };
        if let Some(i) = slot(answer.at) {
            let span = secs(answer.at - a.posted);
            days[i].answered += 1;
            days[i].answer_secs.push(span);
            if answer.at >= facts_from {
                times.push(span);
            }
        }
    }
    for (day, &(_, stop)) in days.iter_mut().zip(&bounds) {
        let left = asked
            .iter()
            .filter(|a| {
                a.posted + LEFT_AFTER <= stop
                    && a.answer.as_ref().is_none_or(|x| x.at >= stop)
                    && a.closed_at.is_none_or(|c| c >= stop)
            })
            .count();
        day.left_waiting = count(left);
    }
    for (day, spans) in days.iter_mut().zip(leads.iter_mut()) {
        day.median_lead_secs = median(spans);
    }
    let last = leads.len().saturating_sub(1);
    let mut week: Vec<i64> = if last >= LEAD_WEEK_DAYS {
        leads[last - LEAD_WEEK_DAYS..last].concat()
    } else {
        Vec::new()
    };
    DailyActivity {
        days,
        answered: count(times.len()),
        median_answer_secs: median(&mut times),
        median_lead_week_secs: median(&mut week),
    }
}

/// Where a merged pull request's lead time starts: the earliest creation among the issues of its
/// repository it closes and that were read, else its own creation; never after its creation
/// would make it negative, so the earlier of both counts.
fn lead_start(pull: &Thread, opened: &BTreeMap<(&str, u64), OffsetDateTime>) -> OffsetDateTime {
    closing_refs(&pull.head.body)
        .into_iter()
        .filter_map(|n| opened.get(&(pull.repo.as_str(), n)).copied())
        .min()
        .map_or(pull.head.created_at, |at| at.min(pull.head.created_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    const END: OffsetDateTime = datetime!(2026-11-16 12:00 UTC);

    fn head(number: u64, author: &str, body: &str, created: OffsetDateTime) -> ThreadHead {
        ThreadHead {
            number,
            pull: false,
            author: author.into(),
            body: body.into(),
            created_at: created,
            updated_at: created,
            open: true,
            closed_at: None,
            merged_at: None,
            comments: 0,
        }
    }

    fn comment(id: u64, author: &str, body: &str, at: OffsetDateTime) -> Comment {
        Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: at,
            html_url: String::new(),
        }
    }

    fn thread(repo: &str, head: ThreadHead, comments: Vec<Comment>) -> Thread {
        Thread {
            repo: repo.into(),
            head,
            comments,
            unread: false,
        }
    }

    fn block(id: &str, kind: &str, login: &str) -> String {
        format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"{kind}\" -->\n@{login} **Frage an {login}**\n1. Go on? (yes/no)\n   Recommendation: yes\n<!-- /gitoodo:questions -->"
        )
    }

    fn marker(id: &str) -> String {
        format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n1 yes")
    }

    fn me() -> Vec<String> {
        vec!["silvio".into()]
    }

    #[test]
    fn answer_time_per_addressee_and_share_from_the_app() {
        let asked = datetime!(2026-11-14 10:00 UTC);
        let threads = [
            // Body block to silvio, answered from the app two hours later.
            thread(
                "o/a",
                head(1, "agent", &block("q1", "worker", "silvio"), asked),
                vec![comment(
                    1,
                    "silvio",
                    &marker("q1"),
                    asked + Duration::hours(2),
                )],
            ),
            // Comment block to maik, answered with a plain reply four hours later.
            thread(
                "o/a",
                head(2, "silvio", "Plan", asked - Duration::days(1)),
                vec![
                    comment(2, "agent", &block("q2", "worker", "maik"), asked),
                    comment(3, "maik", "1 ja", asked + Duration::hours(4)),
                ],
            ),
            // Another to silvio, answered six hours later on the forge by plain text.
            thread(
                "o/b",
                head(3, "agent", &block("q3", "worker", "Silvio"), asked),
                vec![comment(4, "silvio", "1 no", asked + Duration::hours(6))],
            ),
        ];
        let m = derive(&threads, &me(), &[7], END);
        let w = &m.windows[0];
        assert_eq!(w.answered, 3);
        assert_eq!(w.from_app, 1);
        assert_eq!(w.median_answer_secs, Some(4 * 3600));
        assert_eq!(
            w.addressees,
            vec![
                AddresseeTime {
                    addressee: Some("silvio".into()),
                    answered: 2,
                    median_secs: Some(4 * 3600),
                },
                AddresseeTime {
                    addressee: Some("maik".into()),
                    answered: 1,
                    median_secs: Some(4 * 3600),
                },
            ]
        );
        assert_eq!(
            w.answerers,
            vec![
                RepoAnswerers {
                    repo: "o/a".into(),
                    answerers: 2,
                },
                RepoAnswerers {
                    repo: "o/b".into(),
                    answerers: 1,
                },
            ]
        );
    }

    #[test]
    fn windows_split_by_the_answer_time() {
        let old = END - Duration::days(20);
        let recent = END - Duration::days(2);
        let threads = [
            thread(
                "o/a",
                head(1, "agent", &block("q", "worker", "silvio"), old),
                vec![comment(1, "silvio", &marker("q"), old + Duration::hours(1))],
            ),
            thread(
                "o/a",
                head(2, "agent", &block("q", "worker", "silvio"), recent),
                vec![comment(
                    2,
                    "silvio",
                    &marker("q"),
                    recent + Duration::hours(3),
                )],
            ),
            // Answered after `end`: not yet answered as far as this run knows.
            thread(
                "o/a",
                head(3, "agent", &block("q", "worker", "silvio"), recent),
                vec![comment(3, "silvio", &marker("q"), END + Duration::hours(1))],
            ),
        ];
        let m = derive(&threads, &me(), &[7, 30], END);
        assert_eq!(m.windows[0].days, 7);
        assert_eq!(m.windows[0].answered, 1);
        assert_eq!(m.windows[0].median_answer_secs, Some(3 * 3600));
        assert_eq!(m.windows[1].answered, 2);
        assert_eq!(m.windows[1].median_answer_secs, Some(2 * 3600));
    }

    #[test]
    fn unrelated_comments_and_other_markers_do_not_answer() {
        let asked = END - Duration::days(1);
        let threads = [thread(
            "o/a",
            head(1, "agent", &block("q", "worker", "silvio"), asked),
            vec![
                comment(1, "maik", "Looks good to me", asked + Duration::hours(1)),
                comment(2, "maik", &marker("other"), asked + Duration::hours(2)),
                // The asked human asking back is no answer either.
                comment(
                    3,
                    "silvio",
                    &block("back", "worker", "agent"),
                    asked + Duration::hours(3),
                ),
            ],
        )];
        let m = derive(&threads, &me(), &[7], END);
        assert_eq!(m.windows[0].answered, 0);
        assert_eq!(m.windows[0].median_answer_secs, None);
        assert!(m.windows[0].addressees.is_empty());
    }

    #[test]
    fn first_reaction_on_foreign_issues_only() {
        let opened = END - Duration::days(3);
        let threads = [
            // Foreign, first reaction by the user after 90 minutes; the opener's own follow-up
            // before it does not count.
            thread(
                "o/a",
                head(1, "stranger", "Bug", opened),
                vec![
                    comment(1, "stranger", "More info", opened + Duration::minutes(10)),
                    comment(2, "silvio", "Thanks", opened + Duration::minutes(90)),
                ],
            ),
            // Foreign, no reaction yet.
            thread("o/a", head(2, "someone", "Idea", opened), vec![]),
            // Own issue: not foreign, whatever happens on it.
            thread(
                "o/a",
                head(3, "SILVIO", "Mine", opened),
                vec![comment(3, "maik", "ok", opened + Duration::minutes(1))],
            ),
            // Foreign but opened before the 7-day window.
            thread(
                "o/a",
                head(4, "stranger", "Old", END - Duration::days(10)),
                vec![comment(4, "silvio", "ok", END - Duration::days(9))],
            ),
        ];
        let m = derive(&threads, &me(), &[7, 30], END);
        let week = &m.windows[0];
        assert_eq!(week.foreign_issues, 2);
        assert_eq!(week.foreign_reacted, 1);
        assert_eq!(week.median_first_reaction_secs, Some(90 * 60));
        let month = &m.windows[1];
        assert_eq!(month.foreign_issues, 3);
        assert_eq!(month.foreign_reacted, 2);
        assert_eq!(month.median_first_reaction_secs, Some(45 * 60 + 12 * 3600));
    }

    #[test]
    fn waiting_approvals_are_aged_from_their_posting() {
        let threads = [
            // Approval in the body, waiting two days.
            thread(
                "o/a",
                head(
                    1,
                    "classifier",
                    &block("ok", "approval", "silvio"),
                    END - Duration::days(2),
                ),
                vec![],
            ),
            // Approval in a comment, waiting six hours.
            thread(
                "o/a",
                head(2, "stranger", "PR", END - Duration::days(5)),
                vec![comment(
                    1,
                    "classifier",
                    &block("ok", "approval", "silvio"),
                    END - Duration::hours(6),
                )],
            ),
            // Answered approval: not waiting.
            thread(
                "o/a",
                head(
                    3,
                    "classifier",
                    &block("ok", "approval", "silvio"),
                    END - Duration::days(4),
                ),
                vec![comment(1, "silvio", &marker("ok"), END - Duration::days(3))],
            ),
            // Unanswered, but the thread is closed: nothing waits any more.
            thread(
                "o/a",
                ThreadHead {
                    open: false,
                    closed_at: Some(END - Duration::days(1)),
                    ..head(
                        4,
                        "classifier",
                        &block("ok", "approval", "silvio"),
                        END - Duration::days(9),
                    )
                },
                vec![],
            ),
            // An open worker question is no approval.
            thread(
                "o/a",
                head(
                    5,
                    "agent",
                    &block("w", "worker", "silvio"),
                    END - Duration::days(8),
                ),
                vec![],
            ),
        ];
        let m = derive(&threads, &me(), &[7], END);
        assert_eq!(m.approvals.waiting, 2);
        assert_eq!(m.approvals.oldest_age_secs, Some(2 * 86_400));
        assert_eq!(m.approvals.median_age_secs, Some(86_400 + 3 * 3600));
        assert_eq!(m.windows[0].closed_issues, 1);
    }

    #[test]
    fn merged_pulls_and_closed_issues_count_per_window() {
        let pull = |number, merged: Option<OffsetDateTime>| ThreadHead {
            pull: true,
            open: false,
            closed_at: merged.or(Some(END - Duration::days(1))),
            merged_at: merged,
            ..head(number, "agent", "", END - Duration::days(40))
        };
        let closed = |number, at| ThreadHead {
            open: false,
            closed_at: Some(at),
            ..head(number, "silvio", "", END - Duration::days(40))
        };
        let threads = [
            thread("o/a", pull(1, Some(END - Duration::days(1))), vec![]),
            thread("o/a", pull(2, Some(END - Duration::days(12))), vec![]),
            // Closed without a merge.
            thread("o/a", pull(3, None), vec![]),
            thread("o/a", closed(4, END - Duration::days(6)), vec![]),
            thread("o/a", closed(5, END - Duration::days(29)), vec![]),
            thread("o/a", closed(6, END - Duration::days(31)), vec![]),
            // Reopened after a close: not closed now.
            thread(
                "o/a",
                ThreadHead {
                    open: true,
                    ..closed(7, END - Duration::days(2))
                },
                vec![],
            ),
        ];
        let m = derive(&threads, &me(), &[7, 30], END);
        assert_eq!(
            (m.windows[0].merged_pulls, m.windows[0].closed_issues),
            (1, 1)
        );
        assert_eq!(
            (m.windows[1].merged_pulls, m.windows[1].closed_issues),
            (2, 2)
        );
    }

    #[test]
    fn empty_input_yields_zeros_and_no_medians() {
        let m = derive(&[], &me(), &[7, 30], END);
        assert_eq!(m.windows.len(), 2);
        assert!(m.windows.iter().all(|w| w.answered == 0
            && w.median_answer_secs.is_none()
            && w.median_first_reaction_secs.is_none()));
        assert_eq!(
            m.approvals,
            ApprovalAges {
                waiting: 0,
                median_age_secs: None,
                oldest_age_secs: None,
            }
        );
    }

    #[test]
    fn clock_skew_never_gives_negative_times() {
        let asked = END - Duration::days(1);
        let threads = [thread(
            "o/a",
            head(1, "agent", &block("q", "worker", "silvio"), asked),
            vec![comment(
                1,
                "silvio",
                &marker("q"),
                asked - Duration::minutes(2),
            )],
        )];
        let m = derive(&threads, &me(), &[7], END);
        assert_eq!(m.windows[0].median_answer_secs, Some(0));
    }

    /// Local midnights of Berlin (UTC+1 in November) for the three days up to `END`.
    fn berlin_days() -> Vec<OffsetDateTime> {
        vec![
            datetime!(2026-11-13 23:00 UTC),
            datetime!(2026-11-14 23:00 UTC),
            datetime!(2026-11-15 23:00 UTC),
        ]
    }

    #[test]
    fn daily_buckets_by_the_callers_local_midnights() {
        let days = berlin_days();
        let pull = |number, merged: OffsetDateTime| ThreadHead {
            pull: true,
            open: false,
            closed_at: Some(merged),
            merged_at: Some(merged),
            ..head(number, "agent", "", END - Duration::days(40))
        };
        let closed = |number, at| ThreadHead {
            open: false,
            closed_at: Some(at),
            ..head(number, "silvio", "", END - Duration::days(40))
        };
        let threads = [
            // 23:30 UTC on the 14th is already the 15th in Berlin: day 1, not day 0.
            thread("o/a", pull(1, datetime!(2026-11-14 23:30 UTC)), vec![]),
            // 22:59 UTC on the 14th is still the 14th in Berlin: day 0.
            thread("o/a", closed(2, datetime!(2026-11-14 22:59 UTC)), vec![]),
            // Before the first day and at `end`: outside.
            thread("o/a", closed(3, datetime!(2026-11-13 22:00 UTC)), vec![]),
            thread("o/a", closed(4, END), vec![]),
            // Running day.
            thread("o/a", closed(5, END - Duration::hours(1)), vec![]),
        ];
        let d = daily(&threads, &me(), &days, days[0], END);
        let closed: Vec<u32> = d.days.iter().map(|x| x.closed_issues).collect();
        let merged: Vec<u32> = d.days.iter().map(|x| x.merged_pulls).collect();
        assert_eq!(closed, vec![1, 0, 1]);
        assert_eq!(merged, vec![0, 1, 0]);
    }

    #[test]
    fn daily_counts_only_my_answers_and_their_median() {
        let days = berlin_days();
        let asked = datetime!(2026-11-14 08:00 UTC);
        let threads = [
            thread(
                "o/a",
                head(1, "agent", &block("q1", "worker", "silvio"), asked),
                vec![comment(
                    1,
                    "silvio",
                    &marker("q1"),
                    asked + Duration::hours(2),
                )],
            ),
            // Addressed to maik: not mine.
            thread(
                "o/a",
                head(2, "agent", &block("q2", "worker", "maik"), asked),
                vec![comment(
                    2,
                    "maik",
                    &marker("q2"),
                    asked + Duration::hours(1),
                )],
            ),
            thread(
                "o/a",
                head(3, "agent", &block("q3", "worker", "silvio"), asked),
                vec![comment(
                    3,
                    "silvio",
                    &marker("q3"),
                    asked + Duration::hours(30),
                )],
            ),
        ];
        let d = daily(&threads, &me(), &days, days[0], END);
        let answered: Vec<u32> = d.days.iter().map(|x| x.answered).collect();
        assert_eq!(answered, vec![1, 1, 0]);
        assert_eq!(d.answered, 2);
        assert_eq!(d.median_answer_secs, Some(16 * 3600));
    }

    #[test]
    fn daily_answer_time_covers_only_the_answers_from_facts_from() {
        let days = berlin_days();
        let asked = datetime!(2026-11-14 08:00 UTC);
        let answer = |number: u64, id: &str, after: i64| {
            thread(
                "o/a",
                head(number, "agent", &block(id, "worker", "silvio"), asked),
                vec![comment(
                    number,
                    "silvio",
                    &marker(id),
                    asked + Duration::hours(after),
                )],
            )
        };
        // Day 0 (Berlin) answers after 2 h, day 1 after 30 h.
        let threads = [answer(1, "q1", 2), answer(2, "q2", 30)];
        let d = daily(&threads, &me(), &days, days[1], END);
        // The days still count every answer; the facts only those from day 1 on.
        let answered: Vec<u32> = d.days.iter().map(|x| x.answered).collect();
        assert_eq!(answered, vec![1, 1, 0]);
        assert_eq!(d.answered, 1);
        assert_eq!(d.median_answer_secs, Some(30 * 3600));
        // Every day keeps its own answer spans, from before `facts_from` too (#1388).
        let spans: Vec<Vec<i64>> = d.days.iter().map(|x| x.answer_secs.clone()).collect();
        assert_eq!(spans, vec![vec![2 * 3600], vec![30 * 3600], vec![]]);
    }

    #[test]
    fn left_waiting_counts_questions_older_than_a_day_at_each_days_end() {
        let days = berlin_days();
        let asked = datetime!(2026-11-13 23:30 UTC);
        let closed_head = |number, body: &str, at| ThreadHead {
            open: false,
            closed_at: Some(at),
            ..head(number, "agent", body, asked)
        };
        let threads = [
            // Answered on day 2 (Berlin): left waiting at the end of day 1 only.
            thread(
                "o/a",
                head(1, "agent", &block("q1", "worker", "silvio"), asked),
                vec![comment(
                    1,
                    "silvio",
                    &marker("q1"),
                    datetime!(2026-11-16 08:00 UTC),
                )],
            ),
            // Never answered, but the thread closed on day 2: left at the end of day 1 only.
            thread(
                "o/a",
                closed_head(
                    2,
                    &block("q2", "worker", "silvio"),
                    datetime!(2026-11-16 09:00 UTC),
                ),
                vec![],
            ),
            // Asked for maik: never mine.
            thread(
                "o/a",
                head(3, "agent", &block("q3", "worker", "maik"), asked),
                vec![],
            ),
        ];
        let d = daily(&threads, &me(), &days, days[0], END);
        let left: Vec<u32> = d.days.iter().map(|x| x.left_waiting).collect();
        // Day 0 ends 2026-11-14 23:00 (23.5 h after asking): not yet a day.
        assert_eq!(left, vec![0, 2, 0]);
    }

    #[test]
    fn daily_without_days_is_empty() {
        let d = daily(&[], &me(), &[], END, END);
        assert!(d.days.is_empty());
        assert_eq!(d.median_answer_secs, None);
        assert_eq!(d.median_lead_week_secs, None);
    }

    /// A merged pull request of `repo` opened `opened` hours before its merge `merged`.
    fn merged(repo: &str, number: u64, body: &str, merged: OffsetDateTime, opened: i64) -> Thread {
        thread(
            repo,
            ThreadHead {
                pull: true,
                open: false,
                closed_at: Some(merged),
                merged_at: Some(merged),
                ..head(number, "agent", body, merged - Duration::hours(opened))
            },
            vec![],
        )
    }

    #[test]
    fn lead_time_runs_from_the_closed_issue_else_from_the_pull_request() {
        let days = berlin_days();
        let merge = END - Duration::hours(1);
        let issue = |repo: &str, number, hours| {
            thread(
                repo,
                head(number, "silvio", "", merge - Duration::hours(hours)),
                vec![],
            )
        };
        let threads = [
            // Issue 7 was opened 30 h before the merge; its pull request only 2 h.
            issue("o/a", 7, 30),
            merged("o/a", 8, "Closes #7", merge, 2),
            // Closes an issue of another repository's number: its own creation counts (4 h).
            issue("o/b", 9, 100),
            merged("o/a", 10, "Fixes #9", merge, 4),
            // Closes nothing: its own creation (10 h).
            merged("o/a", 11, "No link", merge, 10),
        ];
        let d = daily(&threads, &me(), &days, days[0], END);
        assert_eq!(d.days[2].median_lead_secs, Some(10 * 3600));
        assert_eq!(d.days[0].median_lead_secs, None);
        // Fewer days than the yardstick needs: no week figure.
        assert_eq!(d.median_lead_week_secs, None);
    }

    #[test]
    fn the_lead_time_yardstick_pools_the_seven_days_before_today() {
        let starts: Vec<OffsetDateTime> = (0..9)
            .map(|i| datetime!(2026-11-07 23:00 UTC) + Duration::days(i))
            .collect();
        let end = starts[8] + Duration::hours(12);
        let threads = [
            // Day 0 lies before the seven days: left out.
            merged("o/a", 1, "", starts[0] + Duration::hours(1), 500),
            merged("o/a", 2, "", starts[1] + Duration::hours(1), 1),
            merged("o/a", 3, "", starts[4] + Duration::hours(1), 3),
            merged("o/a", 4, "", starts[7] + Duration::hours(1), 5),
            // Today: not part of its own yardstick.
            merged("o/a", 5, "", starts[8] + Duration::hours(1), 400),
        ];
        let d = daily(&threads, &me(), &starts, starts[0], end);
        assert_eq!(d.median_lead_week_secs, Some(3 * 3600));
        assert_eq!(d.days[8].median_lead_secs, Some(400 * 3600));
    }
}
