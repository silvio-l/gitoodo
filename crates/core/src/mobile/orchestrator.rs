//! The orchestrator on the phone (#1895): the repositories with their autopilot switch, the
//! sessions of one repository and the step a switch from the phone takes. Everything here is
//! built from what the desktop already reads (the classifier's read model, the stored states of
//! `orchestration.json`, the dispatcher's running workers), so the phone sees what the window
//! sees. The views carry numbers, titles, states and short codes only: no transcript, no token,
//! no forge text. The app side is `src-tauri/src/mobile.rs`.

use super::CallError;
use crate::dispatcher_rpc::WorkerInfo;
use crate::orchestration::config::RepoState;
use crate::orchestration::read_model::{IssueModel, ReadModel, Readiness};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many finished or waiting sessions a repository lists besides the running ones.
pub const RECENT_LIMIT: usize = 10;

/// `repos`: what the phone shows of the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrchestratorView {
    /// `false` in direct mode: no autopilot works, the phone shows no switch.
    pub orchestrator: bool,
    /// The dispatcher answered; without it no worker runs and none is listed.
    pub dispatcher: bool,
    pub repos: Vec<RepoView>,
}

/// One repository with its autopilot switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoView {
    pub account: String,
    pub repo: String,
    /// `active`, `paused` or `observed` (a repo switched off in the settings is not listed).
    pub state: RepoState,
    /// The switch: on only while `active`.
    pub autopilot: bool,
    /// Workers running now.
    pub running: usize,
    /// Issues that wait for a person (`needs-human`).
    pub waiting: usize,
    /// Issues the autopilot gave up on (`stalled`).
    pub stalled: usize,
    /// The repository's last poll failed; the desktop names why.
    pub poll_failed: bool,
}

/// `sessions`: the running and the latest sessions of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionsView {
    pub account: String,
    pub repo: String,
    pub state: RepoState,
    pub running: Vec<SessionView>,
    /// Issues whose last session ended in a state worth a look, at most [`RECENT_LIMIT`].
    pub recent: Vec<SessionView>,
}

/// One session (worker) as the phone lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionView {
    pub number: u64,
    /// The issue's title; empty when the read model does not list the issue (yet).
    pub title: String,
    pub state: SessionState,
    /// Unix seconds since when it is in this state: the worker's start, the stall's time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Seconds a running worker runs so far.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secs: Option<i64>,
    /// The machine the worker runs on (its name in the dispatcher's list).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The last hint, as a code the phone words itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<Hint>,
}

/// What a session is doing, or how the last one ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Running; the agent works on its turn (or gave no signal yet).
    Working,
    /// Running; the agent waits for a person in its session.
    NeedsYou,
    /// Running; its turn ended and it waits at its prompt.
    AtPrompt,
    /// Paused softly by a person.
    Held,
    /// Waiting for its login's usage limit to reset.
    Limited,
    /// Paused because the disk is almost full.
    DiskPaused,
    /// Ended with a pull request that waits for its checks or a merge.
    InReview,
    /// Ended with a question to a person.
    NeedsHuman,
    /// The autopilot gave up on the issue.
    Stalled,
}

/// The last hint of a session, without any forge or agent text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hint {
    /// Why the autopilot gave up, and after how many runs.
    Stall {
        cause: crate::stall::StallCause,
        #[serde(skip_serializing_if = "Option::is_none")]
        runs: Option<u32>,
    },
    /// The pull request the session opened.
    Pull { number: u64 },
    /// When the usage limit is expected to reset (unix seconds), when known.
    Limit {
        #[serde(skip_serializing_if = "Option::is_none")]
        until: Option<i64>,
    },
}

/// What the app knows when the phone asks: one consistent reading of every source.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// App mode is the orchestrator.
    pub orchestrator: bool,
    /// The connected accounts' ids.
    pub accounts: Vec<String>,
    /// The classifier's read model; empty when the classifier did not answer.
    pub model: ReadModel,
    /// The stored states of `orchestration.json` per account (`account` → `owner/name` → state).
    pub stored: BTreeMap<String, BTreeMap<String, RepoState>>,
    /// Repositories switched off in the settings (`account`, `owner/name`).
    pub disabled: Vec<(String, String)>,
    /// What the window's sidebar lists besides the read model and the stored states (#2286): per
    /// account (`account` → `owner/name`) its last listing and its dashboard rows, switched-off
    /// ones included. A repository known only from here was never switched on: `observed`.
    pub listed: BTreeMap<String, Vec<String>>,
    /// The dispatcher's running workers; `None` when it did not answer.
    pub workers: Option<Vec<WorkerInfo>>,
}

/// `autopilot`: what a switch from the phone does, through the desktop's own paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutopilotStep {
    /// Already as asked; nothing is written.
    Unchanged,
    /// `active` → `paused` (`set_repo_state`).
    Pause,
    /// `paused` → `active` (`set_repo_state`).
    Resume,
    /// `observed` → `active` with backlog `ask` (`adopt_repo`), as the desktop's switch does.
    Adopt,
}

impl AutopilotStep {
    /// The state the repository has after the step.
    #[must_use]
    pub const fn target(self, current: RepoState) -> RepoState {
        match self {
            Self::Unchanged => current,
            Self::Pause => RepoState::Paused,
            Self::Resume | Self::Adopt => RepoState::Active,
        }
    }

    /// `pause` or `activate` for the window's note; `None` when nothing changed.
    #[must_use]
    pub const fn action(self) -> Option<&'static str> {
        match self {
            Self::Unchanged => None,
            Self::Pause => Some("pause"),
            Self::Resume | Self::Adopt => Some("activate"),
        }
    }
}

fn refuse(category: &str) -> CallError {
    CallError::from(category.to_owned())
}

impl Sources {
    pub(super) fn disabled(&self, account: &str, repo: &str) -> bool {
        self.disabled.iter().any(|(a, r)| a == account && r == repo)
    }

    /// The state of `account`/`repo` the window's switch shows: the stored one first (the read
    /// model learns a switch only at its next poll), then the read model's, then `observed` for
    /// a repo only the sidebar's listing knows (its autopilot was never switched on); `None` for
    /// a repo none of them lists or an account that is not connected.
    #[must_use]
    pub fn state_of(&self, account: &str, repo: &str) -> Option<RepoState> {
        if !self.accounts.iter().any(|a| a == account) {
            return None;
        }
        let known = self
            .stored
            .get(account)
            .and_then(|states| states.get(repo))
            .copied()
            .or_else(|| {
                self.model
                    .repos
                    .iter()
                    .find(|r| r.account_id == account && r.full_name == repo)
                    .map(|r| r.state)
            })
            .or_else(|| self.is_listed(account, repo).then_some(RepoState::Observed))?;
        Some(if self.disabled(account, repo) {
            RepoState::Off
        } else {
            known
        })
    }

    fn is_listed(&self, account: &str, repo: &str) -> bool {
        self.listed
            .get(account)
            .is_some_and(|names| names.iter().any(|n| n == repo))
    }

    fn workers_of(&self, account: &str, repo: &str) -> Vec<(u64, &WorkerInfo)> {
        let prefix = format!("{account}/{repo}#");
        let mut found: Vec<(u64, &WorkerInfo)> = self
            .workers
            .iter()
            .flatten()
            .filter_map(|w| {
                let number = w.issue.strip_prefix(&prefix)?.parse().ok()?;
                Some((number, w))
            })
            .collect();
        found.sort_by_key(|(number, _)| *number);
        found
    }

    pub(super) fn issues_of(&self, account: &str, repo: &str) -> &[IssueModel] {
        self.model
            .repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .map_or(&[][..], |r| r.issues.as_slice())
    }

    /// Every repository of a connected account the window's sidebar lists, by account and name:
    /// the stored states, the read model's and the sidebar's listing (#2286), each with its
    /// switch. A repo switched off in the settings is left out, as the sidebar hides it.
    #[must_use]
    pub fn view(&self) -> OrchestratorView {
        let mut names: Vec<(String, String)> = Vec::new();
        for (account, states) in &self.stored {
            names.extend(states.keys().map(|repo| (account.clone(), repo.clone())));
        }
        names.extend(
            self.model
                .repos
                .iter()
                .map(|r| (r.account_id.clone(), r.full_name.clone())),
        );
        for (account, listed) in &self.listed {
            names.extend(listed.iter().map(|repo| (account.clone(), repo.clone())));
        }
        names.sort();
        names.dedup();
        let repos = if self.orchestrator {
            names
                .into_iter()
                .filter_map(|(account, repo)| self.repo_view(account, repo))
                .collect()
        } else {
            Vec::new()
        };
        OrchestratorView {
            orchestrator: self.orchestrator,
            dispatcher: self.workers.is_some(),
            repos,
        }
    }

    fn repo_view(&self, account: String, repo: String) -> Option<RepoView> {
        let state = self.state_of(&account, &repo)?;
        if state == RepoState::Off {
            return None;
        }
        let issues = self.issues_of(&account, &repo);
        let count =
            |readiness: Readiness| issues.iter().filter(|i| i.readiness == readiness).count();
        let poll_failed = self
            .model
            .repos
            .iter()
            .any(|r| r.account_id == account && r.full_name == repo && r.poll_error.is_some());
        Some(RepoView {
            running: self.workers_of(&account, &repo).len(),
            waiting: count(Readiness::NeedsHuman),
            stalled: count(Readiness::Stalled),
            autopilot: state == RepoState::Active,
            poll_failed,
            state,
            account,
            repo,
        })
    }

    /// The sessions of `account`/`repo` at `now` (unix seconds).
    ///
    /// # Errors
    /// `direct_mode` without the orchestrator, `unknown_repo` for a repository the desktop does
    /// not list (or of an account that is not connected), `no_right` for one switched off in the
    /// settings, which the phone may not see or change.
    pub fn sessions(&self, account: &str, repo: &str, now: i64) -> Result<SessionsView, CallError> {
        let state = self.steerable(account, repo)?;
        let issues = self.issues_of(account, repo);
        let title = |number: u64| {
            issues
                .iter()
                .find(|i| i.number == number)
                .map(|i| i.title.clone())
                .unwrap_or_default()
        };
        let workers = self.workers_of(account, repo);
        let running: Vec<SessionView> = workers
            .iter()
            .map(|(number, w)| running_session(*number, title(*number), w, now))
            .collect();
        let mut recent: Vec<SessionView> = issues
            .iter()
            .filter(|i| !workers.iter().any(|(n, _)| *n == i.number))
            .filter_map(recent_session)
            .collect();
        // The latest first where a time is known (a stall), then by number, newest first.
        recent.sort_by(|a, b| b.since.cmp(&a.since).then(b.number.cmp(&a.number)));
        recent.truncate(RECENT_LIMIT);
        Ok(SessionsView {
            account: account.to_owned(),
            repo: repo.to_owned(),
            state,
            running,
            recent,
        })
    }

    /// The state of a repository the phone may look at and switch.
    ///
    /// # Errors
    /// See [`Self::sessions`].
    pub fn steerable(&self, account: &str, repo: &str) -> Result<RepoState, CallError> {
        if !self.orchestrator {
            return Err(refuse("direct_mode"));
        }
        match self.state_of(account, repo) {
            None => Err(refuse("unknown_repo")),
            Some(RepoState::Off) => Err(refuse("no_right")),
            Some(state) => Ok(state),
        }
    }

    /// What switching the autopilot of `account`/`repo` on (`on`) or to paused does.
    ///
    /// # Errors
    /// See [`Self::sessions`].
    pub fn autopilot_step(
        &self,
        account: &str,
        repo: &str,
        on: bool,
    ) -> Result<AutopilotStep, CallError> {
        Ok(step(self.steerable(account, repo)?, on))
    }
}

/// The step from `current` for a switch to on (`on`) or paused. Pausing a repo the autopilot
/// does not work in (`paused`, `observed`) changes nothing, as the window's switch offers none.
#[must_use]
pub const fn step(current: RepoState, on: bool) -> AutopilotStep {
    match (current, on) {
        (RepoState::Active, false) => AutopilotStep::Pause,
        (RepoState::Paused, true) => AutopilotStep::Resume,
        (RepoState::Observed, true) => AutopilotStep::Adopt,
        _ => AutopilotStep::Unchanged,
    }
}

pub(super) fn running_session(
    number: u64,
    title: String,
    worker: &WorkerInfo,
    now: i64,
) -> SessionView {
    use crate::agent::live::LiveState;
    let (state, hint) = if worker.limited {
        (
            SessionState::Limited,
            Some(Hint::Limit {
                until: worker.limited_until,
            }),
        )
    } else if worker.disk_paused {
        (SessionState::DiskPaused, None)
    } else if worker.held {
        (SessionState::Held, None)
    } else if worker.idle {
        (SessionState::AtPrompt, None)
    } else {
        let state = match worker.live.map(|l| l.state) {
            Some(LiveState::NeedsYou | LiveState::Dialog) => SessionState::NeedsYou,
            Some(LiveState::Done) => SessionState::AtPrompt,
            Some(LiveState::Working) | None => SessionState::Working,
        };
        (state, None)
    };
    SessionView {
        number,
        title,
        state,
        since: worker.started_at,
        secs: worker.started_at.map(|at| (now - at).max(0)),
        host: (!worker.host.is_empty()).then(|| worker.host.clone()),
        hint,
    }
}

fn recent_session(issue: &IssueModel) -> Option<SessionView> {
    let (state, since, hint) = match issue.readiness {
        Readiness::InReview => (
            SessionState::InReview,
            None,
            issue.pull.as_ref().map(|p| Hint::Pull { number: p.number }),
        ),
        Readiness::NeedsHuman => (SessionState::NeedsHuman, None, None),
        Readiness::Stalled => (
            SessionState::Stalled,
            issue.stall.as_ref().map(|s| s.at),
            issue.stall.as_ref().map(|s| Hint::Stall {
                cause: s.cause,
                runs: s.runs,
            }),
        ),
        _ => return None,
    };
    Some(SessionView {
        number: issue.number,
        title: issue.title.clone(),
        state,
        since,
        secs: None,
        host: None,
        hint,
    })
}

/// The version of what the orchestrator part of the phone shows (#1895), for `sync`: a
/// fingerprint of the repositories with their switches and counts and of every session's state,
/// so a switch from any client, a new or ended worker or a stall counts. Running times are left
/// out: they change every second without anything to fetch.
#[must_use]
pub fn orchestrator_version(sources: &Sources) -> String {
    let view = sources.view();
    let sessions: Vec<serde_json::Value> = view
        .repos
        .iter()
        .filter_map(|r| sources.sessions(&r.account, &r.repo, 0).ok())
        .map(|s| {
            let states = |list: &[SessionView]| -> Vec<serde_json::Value> {
                list.iter()
                    .map(|v| serde_json::json!([v.number, v.state, v.hint, v.host, v.title]))
                    .collect()
            };
            serde_json::json!([s.account, s.repo, states(&s.running), states(&s.recent)])
        })
        .collect();
    let value = serde_json::json!({ "view": view, "sessions": sessions });
    super::list_version(&value)
}

#[cfg(test)]
pub(super) mod tests;
