//! The reconcile decision (#771), pure: what happens with one of Gitoodo's worktrees or branches
//! that the scan found. A worktree without a lease and a live worker is treated like one of an
//! abandoned lease (spec 9): removed when nothing would be lost, reported otherwise, never
//! deleted silently with unsaved work.

use super::scan::Facts;

/// What the forge says about the worktree's issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueState {
    /// Offline, unknown repo or no issue: nothing is removed on a guess (unless merged in content).
    Unknown,
    Closed,
    /// Open and waiting for a human (`needs-human`): the worktree is where the answer continues.
    Waiting,
    /// Open otherwise (ready, stalled, …).
    Open,
    /// Open and taken (#1813): `in-progress` or assigned to someone. Its worktree and branch
    /// are in use even without a lease or a worker here (a restart may be due), so nothing of
    /// it is removed.
    Active,
}

/// The facts of one found item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub id: String,
    /// `false`: a branch without a worktree.
    pub worktree: bool,
    /// Registered worktree whose folder is gone.
    pub missing: bool,
    /// Folder below the root that no checkout knows.
    pub orphan: bool,
    /// Files of such a folder saved nowhere ([`super::orphan::Contents::unsaved`]); `None`
    /// while unknown.
    pub orphan_unsaved: Option<u32>,
    /// A live lease, or an expired one still inside its grace period.
    pub lease_held: bool,
    pub worker_running: bool,
    pub issue: IssueState,
    pub facts: Facts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Keep,
    /// `git worktree remove --force`, then the branch when `delete_branch`.
    Remove {
        delete_branch: bool,
    },
    /// `git worktree prune` (the folder is gone already), then the branch when `delete_branch`.
    Prune {
        delete_branch: bool,
    },
    /// `git branch -D` of a branch without worktree.
    DeleteBranch,
    /// Holds work that would be lost: shown as a leftover for the user to decide.
    Report,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// In use (lease or worker), waiting for an answer, or nothing known.
    InUse,
    /// The branch's content is in the base branch.
    Merged,
    IssueClosed,
    /// No lease, no worker, issue still open.
    Abandoned,
    /// The worktree folder is gone.
    Missing,
    /// A folder below the root without a working git link: removed when it holds only build
    /// output and files on the remote, reported when it holds files saved nowhere.
    Orphan,
    /// Uncommitted files or commits that are neither pushed nor merged.
    Unsaved,
}

/// The decision for one item.
#[must_use]
pub fn decide(input: &Input) -> (Action, Why) {
    if input.worker_running || input.lease_held || input.issue == IssueState::Active {
        return (Action::Keep, Why::InUse);
    }
    if input.orphan {
        return if input.orphan_unsaved == Some(0) {
            (
                Action::Remove {
                    delete_branch: false,
                },
                Why::Orphan,
            )
        } else {
            (Action::Report, Why::Orphan)
        };
    }
    let facts = &input.facts;
    let merged = facts.merged();
    let lose = facts.would_lose_work();
    // Whether the branch itself may go once its worktree is gone.
    let branch_goes = merged || (input.issue == IssueState::Closed && !lose_commits(facts));
    if input.missing {
        return (
            Action::Prune {
                delete_branch: branch_goes,
            },
            Why::Missing,
        );
    }
    if !input.worktree {
        return match input.issue {
            _ if merged => (Action::DeleteBranch, Why::Merged),
            IssueState::Closed if branch_goes => (Action::DeleteBranch, Why::IssueClosed),
            IssueState::Closed => (Action::Report, Why::Unsaved),
            _ => (Action::Keep, Why::InUse),
        };
    }
    match input.issue {
        IssueState::Unknown | IssueState::Waiting if !(merged && !lose) => {
            (Action::Keep, Why::InUse)
        }
        _ if lose => (Action::Report, Why::Unsaved),
        _ if merged => (
            Action::Remove {
                delete_branch: true,
            },
            Why::Merged,
        ),
        IssueState::Closed => (
            Action::Remove {
                delete_branch: true,
            },
            Why::IssueClosed,
        ),
        _ => (
            Action::Remove {
                delete_branch: false,
            },
            Why::Abandoned,
        ),
    }
}

/// The branch's commits would be lost without the worktree (dirty files do not count here).
const fn lose_commits(facts: &Facts) -> bool {
    !facts.known || (facts.unique_commits > 0 && !facts.content_merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean() -> Facts {
        Facts {
            known: true,
            ..Facts::default()
        }
    }

    fn input() -> Input {
        Input {
            id: "/w/app/7".into(),
            worktree: true,
            missing: false,
            orphan: false,
            orphan_unsaved: None,
            lease_held: false,
            worker_running: false,
            issue: IssueState::Open,
            facts: clean(),
        }
    }

    type Edit = fn(&mut Input);

    #[test]
    fn reconcile_table() {
        let cases: Vec<(&str, Edit, (Action, Why))> = vec![
            (
                "abandoned, clean and pushed: worktree goes, branch stays for a new attempt",
                |_| {},
                (
                    Action::Remove {
                        delete_branch: false,
                    },
                    Why::Abandoned,
                ),
            ),
            (
                "worker running: keep",
                |i| {
                    i.worker_running = true;
                    i.issue = IssueState::Closed;
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "lease held: keep",
                |i| i.lease_held = true,
                (Action::Keep, Why::InUse),
            ),
            (
                "abandoned with unpushed commits: report",
                |i| {
                    i.facts = Facts {
                        unique_commits: 3,
                        ..clean()
                    }
                },
                (Action::Report, Why::Unsaved),
            ),
            (
                "abandoned with uncommitted files: report",
                |i| {
                    i.facts = Facts {
                        dirty: true,
                        ..clean()
                    }
                },
                (Action::Report, Why::Unsaved),
            ),
            (
                "issue closed, clean: worktree and branch go",
                |i| i.issue = IssueState::Closed,
                (
                    Action::Remove {
                        delete_branch: true,
                    },
                    Why::IssueClosed,
                ),
            ),
            (
                "squash-merged (unique commits, merged content): all goes",
                |i| {
                    i.issue = IssueState::Closed;
                    i.facts = Facts {
                        unique_commits: 3,
                        content_merged: true,
                        own_commits: true,
                        ..clean()
                    };
                },
                (
                    Action::Remove {
                        delete_branch: true,
                    },
                    Why::Merged,
                ),
            ),
            (
                "issue closed with unpushed commits: report",
                |i| {
                    i.issue = IssueState::Closed;
                    i.facts = Facts {
                        unique_commits: 1,
                        ..clean()
                    };
                },
                (Action::Report, Why::Unsaved),
            ),
            (
                "waiting for an answer: keep",
                |i| i.issue = IssueState::Waiting,
                (Action::Keep, Why::InUse),
            ),
            (
                "waiting but merged in content and clean: goes",
                |i| {
                    i.issue = IssueState::Waiting;
                    i.facts = Facts {
                        content_merged: true,
                        own_commits: true,
                        ..clean()
                    };
                },
                (
                    Action::Remove {
                        delete_branch: true,
                    },
                    Why::Merged,
                ),
            ),
        ];
        check(cases);
    }

    #[test]
    fn reconcile_table_unknown_missing_and_branches() {
        let cases: Vec<(&str, Edit, (Action, Why))> = vec![
            (
                "forge unknown: keep",
                |i| i.issue = IssueState::Unknown,
                (Action::Keep, Why::InUse),
            ),
            (
                "forge unknown but merged and clean: goes",
                |i| {
                    i.issue = IssueState::Unknown;
                    i.facts = Facts {
                        content_merged: true,
                        own_commits: true,
                        ..clean()
                    };
                },
                (
                    Action::Remove {
                        delete_branch: true,
                    },
                    Why::Merged,
                ),
            ),
            (
                "forge unknown, merged but dirty: keep",
                |i| {
                    i.issue = IssueState::Unknown;
                    i.facts = Facts {
                        content_merged: true,
                        own_commits: true,
                        dirty: true,
                        ..clean()
                    };
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "unknown facts: report, never remove",
                |i| i.facts = Facts::default(),
                (Action::Report, Why::Unsaved),
            ),
            (
                "orphan folder of unknown contents: report",
                |i| {
                    i.orphan = true;
                    i.issue = IssueState::Unknown;
                },
                (Action::Report, Why::Orphan),
            ),
            (
                "orphan folder with files saved nowhere: report",
                |i| {
                    i.orphan = true;
                    i.orphan_unsaved = Some(2);
                    i.issue = IssueState::Unknown;
                },
                (Action::Report, Why::Orphan),
            ),
            (
                "orphan folder of build output and pushed files only: remove",
                |i| {
                    i.orphan = true;
                    i.orphan_unsaved = Some(0);
                    i.issue = IssueState::Unknown;
                },
                (
                    Action::Remove {
                        delete_branch: false,
                    },
                    Why::Orphan,
                ),
            ),
            (
                "orphan folder in use: keep",
                |i| {
                    i.orphan = true;
                    i.orphan_unsaved = Some(0);
                    i.lease_held = true;
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "missing folder, closed issue: prune and drop the branch",
                |i| {
                    i.missing = true;
                    i.issue = IssueState::Closed;
                },
                (
                    Action::Prune {
                        delete_branch: true,
                    },
                    Why::Missing,
                ),
            ),
            (
                "missing folder, open issue with commits: prune, keep the branch",
                |i| {
                    i.missing = true;
                    i.facts = Facts {
                        unique_commits: 2,
                        ..clean()
                    };
                },
                (
                    Action::Prune {
                        delete_branch: false,
                    },
                    Why::Missing,
                ),
            ),
            (
                "branch only, merged: delete",
                |i| {
                    i.worktree = false;
                    i.facts = Facts {
                        content_merged: true,
                        own_commits: true,
                        unique_commits: 1,
                        ..clean()
                    };
                },
                (Action::DeleteBranch, Why::Merged),
            ),
            (
                "branch only, issue closed, pushed: delete",
                |i| {
                    i.worktree = false;
                    i.issue = IssueState::Closed;
                },
                (Action::DeleteBranch, Why::IssueClosed),
            ),
            (
                "branch only, issue closed, unpushed: report",
                |i| {
                    i.worktree = false;
                    i.issue = IssueState::Closed;
                    i.facts = Facts {
                        unique_commits: 1,
                        ..clean()
                    };
                },
                (Action::Report, Why::Unsaved),
            ),
            (
                "branch only, issue open: keep for the next attempt",
                |i| i.worktree = false,
                (Action::Keep, Why::InUse),
            ),
        ];
        check(cases);
    }

    /// #1813: a branch cut from the base without a commit of its own is an ancestor of the base,
    /// yet it is fresh: its worktree stays while the issue is open, and a taken issue keeps
    /// everything.
    #[test]
    fn a_fresh_branch_is_not_merged_and_a_taken_issue_keeps_its_worktree() {
        let cases: Vec<(&str, Edit, (Action, Why))> = vec![
            (
                "fresh branch, forge unknown (the satellite's own round): keep",
                |i| {
                    i.issue = IssueState::Unknown;
                    i.facts = Facts {
                        content_merged: true,
                        ..clean()
                    };
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "fresh branch, issue in progress: keep",
                |i| {
                    i.issue = IssueState::Active;
                    i.facts = Facts {
                        content_merged: true,
                        ..clean()
                    };
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "taken issue, own work merged: keep all the same",
                |i| {
                    i.issue = IssueState::Active;
                    i.facts = Facts {
                        content_merged: true,
                        own_commits: true,
                        ..clean()
                    };
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "fresh branch without worktree: not deleted as merged",
                |i| {
                    i.worktree = false;
                    i.facts = Facts {
                        content_merged: true,
                        ..clean()
                    };
                },
                (Action::Keep, Why::InUse),
            ),
            (
                "missing folder of a taken issue: nothing pruned",
                |i| {
                    i.missing = true;
                    i.issue = IssueState::Active;
                },
                (Action::Keep, Why::InUse),
            ),
        ];
        check(cases);
    }

    fn check(cases: Vec<(&str, Edit, (Action, Why))>) {
        for (name, edit, want) in cases {
            let mut i = input();
            edit(&mut i);
            assert_eq!(decide(&i), want, "{name}");
        }
    }
}
