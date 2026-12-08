//! Repositories read for the release view only ([`ReadModel::release_only`]): every repository
//! the app lists (switched on, in the sidebar) belongs in the release tab, also one without
//! autopilot, but the poll reads only those Gitoodo works on and those of the agent dashboard
//! view (#337: reading every visible repository each poll took minutes). The others are read
//! here, read-only and at a slower pace: a few per poll, each again after [`EVERY`], the ones
//! never read in this run first. The first poll after a start reads none of them, so the board's
//! repositories come first; the next polls bring them in. A failed read keeps the last model,
//! marked with its failure, and is tried again in a later poll.
//!
//! [`ReadModel::release_only`]: gitoodo_core::orchestration::read_model::ReadModel::release_only

use super::{Inner, RepoScope, collect_models, problem_of};
use gitoodo_core::forge::ForgeError;
use gitoodo_core::model::Repo;
use gitoodo_core::orchestration::config::RepoState;
use gitoodo_core::orchestration::read_model::{PollProblem, RepoModel};
use gitoodo_core::store::settings::AccountConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use time::OffsetDateTime;

/// How long a repository read for the release view only goes before it is read again.
pub(super) const EVERY: Duration = Duration::from_secs(10 * 60);
/// Repositories read for the release view only in one poll at most, over all accounts.
pub(super) const PER_POLL: usize = 10;

/// `account/owner/name`.
fn key(account_id: &str, full_name: &str) -> String {
    format!("{account_id}/{full_name}")
}

/// Which of the repositories left out of the last poll (`left_out`: account id to full names)
/// this poll reads for the release view (keys `account/owner/name`): those never read in this run
/// first, then the longest unread; one read less than [`EVERY`] ago waits; at most `limit`.
pub(super) fn due(
    left_out: &BTreeMap<String, Vec<String>>,
    known: &[RepoModel],
    now: OffsetDateTime,
    limit: usize,
) -> BTreeSet<String> {
    let read_at: BTreeMap<String, Option<OffsetDateTime>> =
        known.iter().map(|m| (m.key(), m.polled_at)).collect();
    let every = time::Duration::try_from(EVERY).unwrap_or(time::Duration::MINUTE);
    let mut waiting: Vec<(Option<OffsetDateTime>, String)> = left_out
        .iter()
        .flat_map(|(account, names)| names.iter().map(move |name| key(account, name)))
        .filter_map(|key| {
            let at = read_at.get(&key).copied().flatten();
            match at {
                Some(at) if now - at < every => None,
                at => Some((at, key)),
            }
        })
        .collect();
    // `None` (never read) sorts before every time: those come first, then the oldest.
    waiting.sort();
    waiting
        .into_iter()
        .take(limit)
        .map(|(_, key)| key)
        .collect()
}

/// [`due`] for the poll that starts now, from the lists and models of the last one.
pub(super) fn due_in(inner: &Inner) -> BTreeSet<String> {
    due(
        &inner.left_out,
        &inner.model.release_only,
        OffsetDateTime::now_utc(),
        PER_POLL,
    )
}

/// The release view's part of one poll: per account that listed its repositories, those left
/// out of the poll, and what was read of them.
pub(super) struct Round {
    polled: Vec<String>,
    left_out: BTreeMap<String, Vec<String>>,
    reads: Reads,
}

impl Round {
    /// A round over the accounts the poll reads (`polled`).
    pub(super) fn new(polled: &[&AccountConfig]) -> Self {
        Self {
            polled: polled.iter().map(|a| a.id.clone()).collect(),
            left_out: BTreeMap::new(),
            reads: Reads::default(),
        }
    }

    /// What the poll of `account` left out and read for the release view.
    pub(super) fn add(&mut self, account: &str, left_out: Vec<String>, reads: Reads) {
        self.left_out.insert(account.to_owned(), left_out);
        self.reads.models.extend(reads.models);
        self.reads.failed.extend(reads.failed);
    }

    /// After the poll, before its board models replace the last ones: keeps the new left-out
    /// lists in `inner` and returns the release-only models ([`merge`]).
    pub(super) fn finish(self, inner: &mut Inner) -> Vec<RepoModel> {
        inner.left_out = left_out_after(&inner.left_out, self.left_out, &self.polled);
        merge(
            std::mem::take(&mut inner.model.release_only),
            &inner.model.repos,
            self.reads,
            &inner.left_out,
        )
    }
}

/// What one poll read for the release view only.
#[derive(Debug, Default)]
pub(super) struct Reads {
    pub models: Vec<RepoModel>,
    /// Keys (`account/owner/name`) that could not be read, with the reason and its meaning.
    pub failed: Vec<(String, String, PollProblem)>,
}

/// Reads `repos` of the scope's account for the release view, read-only (no triage, no write
/// pass), a few at once like the poll.
pub(super) async fn read(scope: &RepoScope<'_>, repos: &[Repo], all: &[Repo]) -> Reads {
    use futures_util::StreamExt;
    let account = &scope.account.id;
    let mut reads = Reads::default();
    // By index: a closure over `&Repo` does not satisfy the spawned poll's lifetimes.
    let mut running = futures_util::stream::iter(
        (0..repos.len()).map(|index| read_one(scope, &repos[index], all)),
    )
    .buffer_unordered(scope.parallel.max(1));
    while let Some((repo, read)) = running.next().await {
        match read {
            Ok(model) => reads.models.push(model),
            Err(err) => {
                tracing::warn!(event = "classifier.release_only_failed", account = %account, repo = %repo.full_name, error = %err, "repo not read for the release view");
                reads.failed.push((
                    key(account, &repo.full_name),
                    err.to_string(),
                    problem_of(&err),
                ));
            }
        }
    }
    reads
}

/// One repository's model for the release view, stamped with the start of its read.
async fn read_one<'r>(
    scope: &RepoScope<'_>,
    repo: &'r Repo,
    all: &[Repo],
) -> (&'r Repo, Result<RepoModel, ForgeError>) {
    let read_from = OffsetDateTime::now_utc();
    let read = collect_models(scope, &[(repo.clone(), RepoState::Observed)], all)
        .await
        .and_then(|models| models.into_iter().next().ok_or(ForgeError::NotFound))
        .map(|mut model| {
            model.polled_at = Some(read_from);
            model
        });
    (repo, read)
}

/// The release-only models after a poll: per repository still left out (`left_out`), the one
/// just read, else the one from before (marked with this poll's failure, if any), else its model
/// from the board's part of the last poll (`worked`: its autopilot was just switched off), so it
/// does not vanish from the release tab until it is read here. Repositories no longer left out
/// (autopilot on, switched off, gone from the forge) drop out.
pub(super) fn merge(
    before: Vec<RepoModel>,
    worked: &[RepoModel],
    reads: Reads,
    left_out: &BTreeMap<String, Vec<String>>,
) -> Vec<RepoModel> {
    let mut fresh: BTreeMap<String, RepoModel> =
        reads.models.into_iter().map(|m| (m.key(), m)).collect();
    let mut before: BTreeMap<String, RepoModel> =
        before.into_iter().map(|m| (m.key(), m)).collect();
    let failed: BTreeMap<String, (String, PollProblem)> = reads
        .failed
        .into_iter()
        .map(|(key, reason, problem)| (key, (reason, problem)))
        .collect();
    let mut out = Vec::new();
    for (account, names) in left_out {
        for name in names {
            let key = key(account, name);
            if let Some(model) = fresh.remove(&key) {
                out.push(model);
                continue;
            }
            let earlier = before.remove(&key).or_else(|| {
                worked
                    .iter()
                    .find(|m| m.account_id == *account && m.full_name == *name)
                    .cloned()
            });
            let Some(mut model) = earlier else { continue };
            model.state = RepoState::Observed;
            if let Some((reason, problem)) = failed.get(&key) {
                model.poll_error = Some(reason.clone());
                model.poll_problem = Some(problem.clone());
            }
            out.push(model);
        }
    }
    out
}

/// The left-out lists after a poll: `listed` holds the accounts that listed their repositories
/// in it (their new lists); an account that could not list keeps its list from before, one
/// that is no longer polled (`polled`) drops out.
pub(super) fn left_out_after(
    before: &BTreeMap<String, Vec<String>>,
    listed: BTreeMap<String, Vec<String>>,
    polled: &[String],
) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = before
        .iter()
        .filter(|(account, _)| polled.contains(account))
        .map(|(account, names)| (account.clone(), names.clone()))
        .collect();
    out.extend(listed);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::orchestration::release::ReleaseModel;

    fn model(account: &str, name: &str, polled_at: Option<OffsetDateTime>) -> RepoModel {
        RepoModel {
            account_id: account.into(),
            full_name: name.into(),
            state: RepoState::Observed,
            issues: Vec::new(),
            release: ReleaseModel {
                enabled: true,
                ..ReleaseModel::default()
            },
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at,
        }
    }

    fn lists(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(account, names)| {
                (
                    (*account).to_owned(),
                    names.iter().map(|n| (*n).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn never_read_ones_come_first_then_the_oldest_and_fresh_ones_wait() {
        let now = OffsetDateTime::now_utc();
        let left_out = lists(&[("a", &["o/new", "o/old", "o/older", "o/fresh"])]);
        let known = [
            model("a", "o/old", Some(now - time::Duration::minutes(11))),
            model("a", "o/older", Some(now - time::Duration::minutes(30))),
            model("a", "o/fresh", Some(now - time::Duration::minutes(2))),
        ];
        let all = due(&left_out, &known, now, 10);
        assert_eq!(
            all.iter().map(String::as_str).collect::<Vec<_>>(),
            ["a/o/new", "a/o/old", "a/o/older"]
        );
        // At most `limit`: the never read one, then the oldest.
        let two = due(&left_out, &known, now, 2);
        assert!(
            two.contains("a/o/new") && two.contains("a/o/older"),
            "{two:?}"
        );
        assert!(due(&BTreeMap::new(), &known, now, 10).is_empty());
    }

    #[test]
    fn a_kept_model_without_read_time_counts_as_never_read() {
        let now = OffsetDateTime::now_utc();
        let left_out = lists(&[("a", &["o/r"])]);
        assert_eq!(due(&left_out, &[model("a", "o/r", None)], now, 1).len(), 1);
    }

    #[test]
    fn merge_takes_fresh_reads_keeps_earlier_ones_and_drops_repos_no_longer_left_out() {
        let now = OffsetDateTime::now_utc();
        let left_out = lists(&[(
            "a",
            &["o/fresh", "o/kept", "o/failed", "o/switched", "o/new"],
        )]);
        let before = vec![
            model("a", "o/fresh", Some(now - time::Duration::hours(1))),
            model("a", "o/kept", Some(now)),
            model("a", "o/failed", Some(now - time::Duration::hours(1))),
            // Autopilot switched on since: the board has it now.
            model("a", "o/gone", Some(now)),
        ];
        // Its autopilot was switched off: the board read it last.
        let mut worked = model("a", "o/switched", Some(now));
        worked.state = RepoState::Paused;
        let reads = Reads {
            models: vec![model("a", "o/fresh", Some(now))],
            failed: vec![
                (
                    "a/o/failed".into(),
                    "server error".into(),
                    PollProblem::ForgeServer,
                ),
                ("a/o/new".into(), "unreachable".into(), PollProblem::Network),
            ],
        };
        let out = merge(before, &[worked], reads, &left_out);
        let names: Vec<&str> = out.iter().map(|m| m.full_name.as_str()).collect();
        // Never read and failing: not listed until a read works.
        assert_eq!(names, ["o/fresh", "o/kept", "o/failed", "o/switched"]);
        assert_eq!(out[0].polled_at, Some(now));
        assert_eq!(out[2].poll_problem, Some(PollProblem::ForgeServer));
        assert_eq!(out[2].poll_error.as_deref(), Some("server error"));
        assert_eq!(out[3].state, RepoState::Observed, "no autopilot any more");
    }

    #[test]
    fn an_account_that_could_not_list_keeps_its_list_and_a_removed_one_drops_out() {
        let before = lists(&[("a", &["o/1"]), ("b", &["o/2"]), ("gone", &["o/3"])]);
        let after = left_out_after(
            &before,
            lists(&[("a", &["o/1", "o/4"])]),
            &["a".to_owned(), "b".to_owned()],
        );
        assert_eq!(after, lists(&[("a", &["o/1", "o/4"]), ("b", &["o/2"])]));
    }
}
