//! Orphaned work (#337): an issue still labelled `in-progress` that no worker runs for. That
//! happens when the dispatcher stops or crashes while workers run (their leases stay until they
//! expire), or when an older workflow left the label behind without any lease. Such an issue is
//! no work in progress and is never dispatched again by itself, because only `ready` issues are.
//!
//! The classifier marks the leases this machine's dispatcher took ([`mark_ours`]); the board then
//! counts one as work only while the dispatcher runs its worker. Orphans go back into the queue
//! with [`reset`]: `in-progress` goes, `ready` comes. The dispatcher does that by itself (#868):
//! [`candidates`] finds them in the read model, [`Grace`] waits until one stayed orphaned for a
//! while (a worker that just started or just ended is never touched), then it asks the
//! classifier to requeue it. The user never has to clean them up.

use super::catalog::{self, IN_PROGRESS, READY};
use super::config::Profile;
use super::dispatch::lease::{LeaseStore, issue_key};
use super::read_model::{IssueModel, Readiness, RepoModel};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::labels::LabelChange;
use crate::model::{IssueKind, Repo};
use std::collections::HashMap;
use time::OffsetDateTime;

/// Marks the leases of `repos` that this machine's dispatcher took, for a worker here (`local`)
/// or on one of its satellites: either this machine's lease file still holds the issue on that
/// host, or the lease's origin is this machine's name (`local_name`). A lease of another install
/// (its own `local`, or its satellites) stays unmarked, and so does an older satellite lease
/// without an origin that the file no longer holds: nothing proves it is this install's.
pub fn mark_ours(repos: &mut [RepoModel], store: &LeaseStore, local_name: Option<&str>) {
    for repo in repos {
        for issue in &mut repo.issues {
            let Some(lease) = issue.lease.as_mut() else {
                continue;
            };
            let key = issue_key(&repo.account_id, &repo.full_name, issue.number);
            let in_file = store.get(&key).is_some_and(|l| l.host == lease.host);
            let named_here = local_name.is_some_and(|name| {
                lease
                    .origin
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(name))
            });
            lease.ours = in_file || named_here;
        }
    }
}

/// How long an issue must stay orphaned before the dispatcher requeues it by itself: longer than
/// the gap between a claim and its worker's start, and than the finish of an ended worker.
pub const GRACE_SECS: u64 = 300;

/// Whether `issue` of a writable repo is orphaned for the dispatcher at `now`: in progress, no
/// worker of this dispatcher runs for it (`running`), and no lease of another dispatcher is in
/// force. Stricter than the board: a foreign lease in force is left alone until it expires, even
/// when its machine is unknown.
#[must_use]
pub fn is_orphaned(issue: &IssueModel, running: bool, now: OffsetDateTime) -> bool {
    if issue.readiness != Readiness::InProgress || running {
        return false;
    }
    match &issue.lease {
        Some(lease) => lease.ours || !lease.active || now >= lease.expires_at,
        None => true,
    }
}

/// Orphaned issues of the writable repos in `repos` as issue keys; `running` says whether the
/// dispatcher runs a worker (here, waiting, or on a satellite) for a key.
pub fn candidates(
    repos: &[RepoModel],
    running: impl Fn(&str) -> bool,
    now: OffsetDateTime,
) -> Vec<String> {
    let mut out = Vec::new();
    for repo in repos.iter().filter(|r| r.state.writes()) {
        for issue in &repo.issues {
            let key = issue_key(&repo.account_id, &repo.full_name, issue.number);
            if is_orphaned(issue, running(&key), now) {
                out.push(key);
            }
        }
    }
    out
}

/// Issues of the writable repos in `repos` that wait in review under a lease of this machine
/// ([`mark_ours`]) while nothing here watches their pull request (`active`), as `(account, repo,
/// number)`. A dispatcher restart lost them when the worker had run on a satellite: its worktree
/// is there, and the start's recovery looked for one here, so the pull request was never merged.
#[must_use]
pub fn unwatched_reviews(
    repos: &[RepoModel],
    active: impl Fn(&str) -> bool,
) -> Vec<(String, String, u64)> {
    let mut out = Vec::new();
    for repo in repos.iter().filter(|r| r.state.writes()) {
        for issue in &repo.issues {
            let key = issue_key(&repo.account_id, &repo.full_name, issue.number);
            if issue.readiness == Readiness::InReview
                && issue.lease.as_ref().is_some_and(|l| l.ours)
                && !active(&key)
            {
                out.push((
                    repo.account_id.clone(),
                    repo.full_name.clone(),
                    issue.number,
                ));
            }
        }
    }
    out
}

/// Remembers since when each issue is orphaned; an issue that is no longer a candidate starts
/// over.
#[derive(Debug, Default)]
pub struct Grace {
    since: HashMap<String, u64>,
}

impl Grace {
    /// Takes the candidates of one look at `now_secs` and returns those orphaned for at least
    /// [`GRACE_SECS`]. A returned key starts over, so a requeue that failed is tried again later.
    pub fn due(&mut self, candidates: Vec<String>, now_secs: u64) -> Vec<String> {
        let mut next = HashMap::with_capacity(candidates.len());
        let mut due = Vec::new();
        for key in candidates {
            let since = self.since.get(&key).copied().unwrap_or(now_secs);
            if now_secs.saturating_sub(since) >= GRACE_SECS {
                due.push(key.clone());
                next.insert(key, now_secs);
            } else {
                next.insert(key, since);
            }
        }
        self.since = next;
        due
    }
}

/// The label change that puts an orphaned issue back into the queue: every `in-progress` label
/// (by its actual name) goes and `ready` comes, under the name the profile gives it. `None` when
/// the issue carries no `in-progress` label (someone else already moved it on).
#[must_use]
pub fn reset_change(labels: &[String], profile: &Profile) -> Option<LabelChange> {
    let remove: Vec<String> = labels
        .iter()
        .filter(|l| profile.canonical(l) == IN_PROGRESS)
        .cloned()
        .collect();
    if remove.is_empty() {
        return None;
    }
    let has_ready = labels.iter().any(|l| profile.canonical(l) == READY);
    let add = if has_ready {
        Vec::new()
    } else {
        vec![profile.name(READY).to_owned()]
    };
    // Other statuses are exclusive with `ready`; they would make the issue ambiguous.
    let others = labels.iter().filter(|l| {
        let canonical = profile.canonical(l);
        catalog::is_status(canonical) && canonical != IN_PROGRESS && canonical != READY
    });
    let mut remove = remove;
    remove.extend(others.cloned());
    Some(LabelChange { add, remove })
}

/// What [`reset`] did with one issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reset {
    /// `in-progress` removed, `ready` set.
    Done,
    /// Nothing to do: the issue is closed or no longer in progress.
    Unchanged,
}

/// Reads `repo#number` fresh and, if it is still open and in progress, puts it back into the
/// queue ([`reset_change`]). The caller makes sure no worker runs for it.
///
/// # Errors
/// The first [`ForgeError`] of the read or a label write.
pub async fn reset(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    profile: &Profile,
) -> Result<Reset, ForgeError> {
    let issue = adapter.get_issue(repo, number, IssueKind::Issue).await?;
    if !issue.open {
        return Ok(Reset::Unchanged);
    }
    let Some(change) = reset_change(&issue.labels, profile) else {
        return Ok(Reset::Unchanged);
    };
    // `ready` first, then the old status goes: a failure in between leaves the issue queued,
    // never without any status.
    if !change.add.is_empty() {
        adapter
            .add_labels(repo, number, IssueKind::Issue, &change.add)
            .await?;
    }
    for label in &change.remove {
        adapter
            .remove_label(repo, number, IssueKind::Issue, label)
            .await?;
    }
    Ok(Reset::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::RepoState;
    use crate::orchestration::dispatch::lease::WorktreeLease;
    use crate::orchestration::read_model::LeaseHolder;
    use std::collections::BTreeMap;

    fn issue(number: u64, lease: Option<(&str, Option<&str>)>) -> IssueModel {
        IssueModel {
            number,
            title: format!("Issue {number}"),
            html_url: String::new(),
            labels: vec!["in-progress".into()],
            readiness: Readiness::InProgress,
            dependencies: Vec::new(),
            cycle: false,
            cycle_parts: Vec::new(),
            score: 0,
            milestone: None,
            boosted: false,
            reason: None,
            author: None,
            lease: lease.map(|(host, origin)| LeaseHolder {
                worker: format!("gitoodo-{number}"),
                host: host.into(),
                expires_at: OffsetDateTime::now_utc(),
                active: true,
                origin: origin.map(str::to_owned),
                ours: false,
                id: String::new(),
            }),
            host_wait: None,
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            stall: None,
            resolver: None,
            passing: false,
            resolved_by: None,
            triage_waiting: None,
            desktop_moved: None,
            emergency_stop: None,
            ready: None,
            release: None,
            next_release: false,
            release_title: None,
            created_at: None,
            outside_focus: false,
            pull: None,
        }
    }

    fn store(keys: &[(&str, &str)]) -> LeaseStore {
        let leases: BTreeMap<String, WorktreeLease> = keys
            .iter()
            .map(|(key, host)| {
                (
                    (*key).to_owned(),
                    WorktreeLease {
                        work: (*key).to_owned(),
                        host: (*host).to_owned(),
                        worker: "w".into(),
                        branch: String::new(),
                        worktree: String::new(),
                        acquired_at: 0,
                        renewed_at: 0,
                        expires_at: 0,
                        run_id: String::new(),
                        owner: None,
                    },
                )
            })
            .collect();
        serde_json::from_value(serde_json::json!({ "leases": leases })).unwrap()
    }

    #[test]
    fn only_leases_this_machine_took_are_ours_here_and_on_its_satellites() {
        let mut repos = vec![RepoModel {
            account_id: "acc".into(),
            full_name: "o/r".into(),
            state: RepoState::Active,
            issues: vec![
                // In this machine's lease file.
                issue(1, Some(("local", None))),
                // Written here before a restart dropped it from the file: the origin tells.
                issue(2, Some(("local", Some("studio")))),
                // Another install's own `local`.
                issue(3, Some(("local", Some("laptop")))),
                // An older lease of unknown origin, not in the file.
                issue(4, Some(("local", None))),
                // On a satellite of this machine's dispatcher, still in its lease file.
                issue(5, Some(("pc840", None))),
                issue(6, None),
                // On a satellite, taken here: the dispatcher dropped the ended run from the file,
                // the origin still tells (the worker-slot tile counted these as "elsewhere").
                issue(7, Some(("pc840", Some("studio")))),
                // Another install's satellite.
                issue(8, Some(("pc840", Some("laptop")))),
                // An older satellite lease without an origin, not in the file: unknown.
                issue(9, Some(("pc840", None))),
            ],
            release: Default::default(),
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        }];
        let file = store(&[("acc/o/r#1", "local"), ("acc/o/r#5", "pc840")]);
        mark_ours(&mut repos, &file, Some("Studio"));
        let ours: Vec<(u64, bool)> = repos[0]
            .issues
            .iter()
            .map(|i| (i.number, i.lease.as_ref().is_some_and(|l| l.ours)))
            .collect();
        assert_eq!(
            ours,
            vec![
                (1, true),
                (2, true),
                (3, false),
                (4, false),
                (5, true),
                (6, false),
                (7, true),
                (8, false),
                (9, false)
            ]
        );
        // Without a known machine name only the lease file counts.
        mark_ours(&mut repos, &store(&[]), None);
        assert!(
            repos[0]
                .issues
                .iter()
                .all(|i| i.lease.as_ref().is_none_or(|l| !l.ours))
        );
    }

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn a_reset_swaps_in_progress_for_ready_and_keeps_the_rest() {
        let profile = Profile::default();
        let change = reset_change(
            &labels(&["in-progress", "host:mac", "priority:p1"]),
            &profile,
        )
        .expect("in progress");
        assert_eq!(change.add, labels(&["ready"]));
        assert_eq!(change.remove, labels(&["in-progress"]));
        // Already ready as well (a half-finished earlier reset): only the old status goes.
        let change = reset_change(&labels(&["in-progress", "ready"]), &profile).unwrap();
        assert!(change.add.is_empty());
        assert_eq!(change.remove, labels(&["in-progress"]));
        // A second status would leave the issue ambiguous; it goes too.
        let change = reset_change(&labels(&["in-progress", "in-review"]), &profile).unwrap();
        assert_eq!(change.remove, labels(&["in-progress", "in-review"]));
        // Nothing in progress any more: nothing to do.
        assert_eq!(reset_change(&labels(&["ready"]), &profile), None);
        assert_eq!(reset_change(&[], &profile), None);
    }

    #[test]
    fn a_reset_uses_the_label_names_of_the_profile() {
        let mut profile = Profile::default();
        profile
            .names
            .insert("in-progress".into(), "status:in-arbeit".into());
        profile.names.insert("ready".into(), "status:bereit".into());
        let change = reset_change(&labels(&["status:in-arbeit", "typ:bug"]), &profile).unwrap();
        assert_eq!(change.add, labels(&["status:bereit"]));
        assert_eq!(change.remove, labels(&["status:in-arbeit"]));
    }

    #[test]
    fn the_dispatcher_finds_orphans_but_leaves_running_and_foreign_work() {
        let now = OffsetDateTime::now_utc();
        let later = now + time::Duration::minutes(10);
        let held = |n: u64, ours: bool, active: bool, expires: OffsetDateTime| {
            let mut i = issue(n, Some(("local", Some("laptop"))));
            let lease = i.lease.as_mut().unwrap();
            lease.ours = ours;
            lease.active = active;
            lease.expires_at = expires;
            i
        };
        let mut ready = issue(7, None);
        ready.readiness = Readiness::Ready;
        let repo = |state: RepoState, issues: Vec<IssueModel>| RepoModel {
            account_id: "acc".into(),
            full_name: "o/r".into(),
            state,
            issues,
            release: Default::default(),
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        };
        let repos = vec![
            repo(
                RepoState::Paused,
                vec![
                    // The label alone: orphaned.
                    issue(1, None),
                    // Our own lease, but our dispatcher runs no worker: orphaned.
                    held(2, true, true, later),
                    // Another dispatcher's lease in force: left alone.
                    held(3, false, true, later),
                    // Another dispatcher's lease that ran out: orphaned.
                    held(4, false, true, now),
                    // A worker of ours runs for it: not orphaned.
                    issue(5, None),
                    ready,
                ],
            ),
            // Read-only repos are never written.
            repo(RepoState::Observed, vec![issue(9, None)]),
        ];
        let found = candidates(&repos, |key| key.ends_with("#5"), now);
        assert_eq!(found, ["acc/o/r#1", "acc/o/r#2", "acc/o/r#4"]);
    }

    #[test]
    fn a_review_under_our_lease_nothing_watches_is_taken_up() {
        let review = |n: u64, ours: bool| {
            let mut i = issue(n, Some(("sat", Some("studio"))));
            i.readiness = Readiness::InReview;
            i.lease.as_mut().unwrap().ours = ours;
            i
        };
        let repo = |state: RepoState, issues: Vec<IssueModel>| RepoModel {
            account_id: "acc".into(),
            full_name: "o/r".into(),
            state,
            issues,
            release: Default::default(),
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        };
        let repos = vec![
            repo(
                RepoState::Paused,
                vec![
                    // Ours and unwatched: taken up.
                    review(1, true),
                    // Another machine's: left alone.
                    review(2, false),
                    // Ours, but its pull request is watched here.
                    review(3, true),
                    // In progress, not in review: the orphan sweep's.
                    issue(4, Some(("sat", Some("studio")))),
                    // In review without a lease.
                    {
                        let mut i = issue(5, None);
                        i.readiness = Readiness::InReview;
                        i
                    },
                ],
            ),
            repo(RepoState::Observed, vec![review(9, true)]),
        ];
        assert_eq!(
            unwatched_reviews(&repos, |key| key.ends_with("#3")),
            [("acc".to_owned(), "o/r".to_owned(), 1)]
        );
    }

    #[test]
    fn an_orphan_is_due_only_after_the_grace_and_again_after_another() {
        let mut grace = Grace::default();
        let key = || vec!["k#1".to_owned()];
        assert!(grace.due(key(), 1_000).is_empty());
        assert!(grace.due(key(), 1_000 + GRACE_SECS - 1).is_empty());
        assert_eq!(grace.due(key(), 1_000 + GRACE_SECS), ["k#1"]);
        // Requeued but still orphaned (the write failed): one more grace before the next try.
        assert!(grace.due(key(), 1_000 + GRACE_SECS + 1).is_empty());
        assert_eq!(grace.due(key(), 1_000 + 2 * GRACE_SECS), ["k#1"]);
        // Gone in between (a worker took it): starts over.
        assert!(grace.due(Vec::new(), 5_000).is_empty());
        assert!(grace.due(key(), 5_001).is_empty());
    }
}
