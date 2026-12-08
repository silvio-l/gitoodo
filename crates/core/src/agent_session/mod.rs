//! Agent session per repository (#433): the user's own coding agent (Claude Code, Gemini CLI or
//! Codex, as picked for the chat step) in the system terminal, in the repo's working copy or a
//! fresh worktree, primed with a short Gitoodo context and then waiting for the user.
//!
//! Everything that decides what runs is pure data here ([`primer`], [`launch`]) so it can be
//! tested without starting an agent or opening a window; `src-tauri` only writes the script and
//! spawns the terminal command. Documented in `docs/agent-session.md`.

pub mod launch;
pub mod primer;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use launch::{
    Access, AgentCommand, Shell, Terminal, agent_command, interactive_program, pick_linux,
    pick_mac, script, script_file_name, script_with_git, task_command, terminal_command,
};
pub use primer::{DEFAULT_TEMPLATE, MAX_PRIMER_CHARS, PrimerFacts, redact, render, with_focus};

/// Where the session runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Workspace {
    /// The repository's own local working copy (#427).
    #[default]
    LocalCopy,
    /// A fresh worktree on its own new branch.
    Worktree,
    /// The worktree of one issue, the folder and branch its workers use: "Solve with an agent"
    /// for an issue the autopilot gave up on (`crate::stall_solve`). Never offered in the start
    /// dialog; closing the session leaves the worktree to the next worker and the hygiene.
    Issue,
}

/// Stored in `ai.session` of the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    /// The primer template; empty = [`DEFAULT_TEMPLATE`].
    pub primer: String,
    /// The last workspace chosen per `<account>/<owner>/<repo>`, preselected next time.
    pub workspaces: BTreeMap<String, Workspace>,
    /// The last coding agent chosen per `<account>/<owner>/<repo>`, preselected next time.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, crate::agent::AgentKind>,
}

impl SessionConfig {
    /// The template in use.
    #[must_use]
    pub fn template(&self) -> &str {
        if self.primer.trim().is_empty() {
            DEFAULT_TEMPLATE
        } else {
            &self.primer
        }
    }
}

/// The key of a repo in [`SessionConfig::workspaces`].
#[must_use]
pub fn repo_key(account: &str, repo: &str) -> String {
    format!("{account}/{repo}")
}

/// `agent-session/<stamp>`: the new branch of a session worktree.
#[must_use]
pub fn session_branch(stamp: &str) -> String {
    format!("agent-session/{stamp}")
}

/// `<root>/<short repo name>/session-<stamp>`.
#[must_use]
pub fn session_worktree_path(root: &Path, repo: &str, stamp: &str) -> PathBuf {
    let short = repo.rsplit('/').next().unwrap_or(repo);
    root.join(short).join(format!("session-{stamp}"))
}

/// The default branch from `git symbolic-ref` output (`origin/main` → `main`).
#[must_use]
pub fn branch_from_symbolic_ref(output: &str) -> Option<String> {
    let name = output.trim();
    let name = name.strip_prefix("refs/remotes/").unwrap_or(name);
    let name = name.strip_prefix("origin/").unwrap_or(name);
    (!name.is_empty() && name != "HEAD").then(|| name.to_owned())
}

/// The default branch of the working copy at `dir` (blocking: runs `git`, no network); `None`
/// when git cannot tell. No name is guessed (#2711).
#[must_use]
pub fn default_branch(dir: &Path) -> Option<String> {
    crate::hygiene::scan::local_default(dir)
}

/// What the dispatcher does in `account`/`repo`, from its worker list (`None` = not running).
/// Worker issues are keyed `<account>/<owner>/<repo>#<n>`.
#[must_use]
pub fn dispatcher_activity(
    workers: Option<&[crate::dispatcher_rpc::WorkerInfo]>,
    account: &str,
    repo: &str,
) -> String {
    let Some(workers) = workers else {
        return "the dispatcher is not running".to_owned();
    };
    let prefix = format!("{}#", repo_key(account, repo));
    let issues: Vec<String> = workers
        .iter()
        .filter_map(|w| w.issue.strip_prefix(&prefix))
        .map(|n| format!("#{n}"))
        .collect();
    match issues.len() {
        0 => "no worker is running in this repository".to_owned(),
        1 => format!("one worker is working on issue {}", issues[0]),
        n => format!("{n} workers are working on issues {}", issues.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher_rpc::WorkerInfo;

    fn worker(issue: &str) -> WorkerInfo {
        WorkerInfo {
            model_choice: None,
            issue: issue.into(),
            worker: "w".into(),
            host: "mac".into(),
            restarts: 0,
            agent: None,
            started_at: None,
            held: false,
            disk_paused: false,
            limited: false,
            limited_until: None,
            idle: false,
            live: None,
            network_lost: false,
        }
    }

    #[test]
    fn activity_counts_only_this_repos_workers() {
        let workers = [worker("a/o/r#7"), worker("a/o/other#1"), worker("a/o/r#9")];
        assert_eq!(
            dispatcher_activity(Some(&workers), "a", "o/r"),
            "2 workers are working on issues #7, #9"
        );
        assert_eq!(
            dispatcher_activity(Some(&workers[1..2]), "a", "o/r"),
            "no worker is running in this repository"
        );
        assert_eq!(
            dispatcher_activity(None, "a", "o/r"),
            "the dispatcher is not running"
        );
    }

    #[test]
    fn default_branch_comes_from_the_origin_head() {
        assert_eq!(
            branch_from_symbolic_ref("origin/dev\n").as_deref(),
            Some("dev")
        );
        assert_eq!(
            branch_from_symbolic_ref("refs/remotes/origin/main").as_deref(),
            Some("main")
        );
        assert_eq!(branch_from_symbolic_ref(""), None);
    }

    #[test]
    fn a_worktree_session_gets_its_own_branch_and_folder() {
        assert_eq!(
            session_branch("20261112-101500"),
            "agent-session/20261112-101500"
        );
        assert_eq!(
            session_worktree_path(Path::new("/w"), "o/r", "20261112-101500"),
            PathBuf::from("/w/r/session-20261112-101500")
        );
    }

    #[test]
    fn an_empty_template_falls_back_to_the_default_and_choices_round_trip() {
        let config: SessionConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.template(), DEFAULT_TEMPLATE);
        let json = r#"{"primer":"x","workspaces":{"a/o/r":"worktree"}}"#;
        let config: SessionConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.template(), "x");
        assert_eq!(config.workspaces["a/o/r"], Workspace::Worktree);
    }
}
