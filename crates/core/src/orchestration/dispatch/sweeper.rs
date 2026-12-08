//! Sweeper selection (spec 9): which worktrees to remove. Pure; the caller gathers the facts
//! and performs the removal.

use super::lease::LeaseState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepInput {
    /// Work key of the worktree (`account/owner/name#N` or `account/owner/name!N`).
    pub work: String,
    pub path: String,
    pub branch: String,
    /// `None` when the forge could not tell (offline): nothing is removed on a guess.
    pub item_open: Option<bool>,
    pub pr_merged: bool,
    /// `None`: no lease recorded.
    pub lease: Option<LeaseState>,
    /// A worker of this work item is running right now.
    pub worker_running: bool,
    /// The branch has commits that are neither on the base branch nor pushed to a merged PR.
    pub unmerged_commits: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    PrMerged,
    IssueClosed,
    LeaseExpired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub work: String,
    pub path: String,
    pub branch: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub remove: Vec<Removal>,
    /// Would be removed but holds unmerged commits: report with a comment and `needs-human`.
    pub report: Vec<Removal>,
}

fn reason(input: &SweepInput) -> Option<Reason> {
    if input.worker_running {
        return None;
    }
    if input.pr_merged {
        Some(Reason::PrMerged)
    } else if input.item_open == Some(false) {
        Some(Reason::IssueClosed)
    } else if input.lease == Some(LeaseState::Abandoned) && input.item_open.is_some() {
        Some(Reason::LeaseExpired)
    } else {
        None
    }
}

/// Selects worktrees to remove: PR merged, item closed, or lease abandoned, never while a worker
/// runs. A merged PR is trusted over git's own merge check (squash merges look unmerged);
/// otherwise unmerged commits keep the worktree and put it on the report list.
#[must_use]
pub fn plan(inputs: &[SweepInput]) -> Plan {
    let mut plan = Plan::default();
    for input in inputs {
        let Some(reason) = reason(input) else {
            continue;
        };
        let removal = Removal {
            work: input.work.clone(),
            path: input.path.clone(),
            branch: input.branch.clone(),
            reason,
        };
        if input.unmerged_commits && reason != Reason::PrMerged {
            plan.report.push(removal);
        } else {
            plan.remove.push(removal);
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> SweepInput {
        SweepInput {
            work: "a/o/r#1".to_owned(),
            path: "/w/1".to_owned(),
            branch: "gitoodo/1-x".to_owned(),
            item_open: Some(true),
            pr_merged: false,
            lease: Some(LeaseState::Live),
            worker_running: false,
            unmerged_commits: false,
        }
    }

    fn outcome(i: &SweepInput) -> (Option<Reason>, Option<Reason>) {
        let p = plan(std::slice::from_ref(i));
        (
            p.remove.first().map(|r| r.reason),
            p.report.first().map(|r| r.reason),
        )
    }

    type Edit = fn(&mut SweepInput);
    type Want = (Option<Reason>, Option<Reason>);

    #[test]
    fn table() {
        let cases: [(&str, Edit, Want); 13] = [
            ("open and live: keep", |_| {}, (None, None)),
            (
                "pr merged",
                |i| i.pr_merged = true,
                (Some(Reason::PrMerged), None),
            ),
            (
                "pr merged with unmerged-looking commits (squash)",
                |i| {
                    i.pr_merged = true;
                    i.unmerged_commits = true;
                },
                (Some(Reason::PrMerged), None),
            ),
            (
                "issue closed",
                |i| i.item_open = Some(false),
                (Some(Reason::IssueClosed), None),
            ),
            (
                "issue closed with unmerged commits: report",
                |i| {
                    i.item_open = Some(false);
                    i.unmerged_commits = true;
                },
                (None, Some(Reason::IssueClosed)),
            ),
            (
                "lease expired inside grace: keep",
                |i| i.lease = Some(LeaseState::Expired),
                (None, None),
            ),
            (
                "lease abandoned",
                |i| i.lease = Some(LeaseState::Abandoned),
                (Some(Reason::LeaseExpired), None),
            ),
            (
                "lease abandoned with unmerged commits: report",
                |i| {
                    i.lease = Some(LeaseState::Abandoned);
                    i.unmerged_commits = true;
                },
                (None, Some(Reason::LeaseExpired)),
            ),
            (
                "lease abandoned but forge state unknown: keep",
                |i| {
                    i.lease = Some(LeaseState::Abandoned);
                    i.item_open = None;
                },
                (None, None),
            ),
            (
                "running worker blocks everything",
                |i| {
                    i.worker_running = true;
                    i.pr_merged = true;
                    i.item_open = Some(false);
                },
                (None, None),
            ),
            (
                "no lease, open issue: keep",
                |i| i.lease = None,
                (None, None),
            ),
            (
                "no lease, closed issue",
                |i| {
                    i.lease = None;
                    i.item_open = Some(false);
                },
                (Some(Reason::IssueClosed), None),
            ),
            (
                "unknown issue state, nothing else: keep",
                |i| i.item_open = None,
                (None, None),
            ),
        ];
        for (name, edit, want) in cases {
            let mut i = input();
            edit(&mut i);
            assert_eq!(outcome(&i), want, "{name}");
        }
    }
}
