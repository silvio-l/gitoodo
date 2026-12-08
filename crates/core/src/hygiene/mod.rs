//! Repo hygiene (#771): Gitoodo leaves repositories clean, also after crashes, resets and
//! uninstalls, and above all in the user's own checkouts (#755).
//!
//! * [`marker`]: every worktree Gitoodo creates carries an ownership file in its git folder.
//! * [`orphan`]: what an orphan folder holds (build output, files on the remote, work).
//! * [`scan`]: finds Gitoodo's worktrees and `<prefix>/*` branches in a checkout and below the
//!   worktree root, with the facts the plan needs (dirty, unique commits, merged content).
//! * [`engine`]: one reconcile round (collect, decide, remove).
//! * [`plan`]: pure reconcile decision per worktree and branch (remove, prune, report, keep).
//! * [`release`]: ends programs a worker left running in a worktree before it goes (Windows).
//! * [`apply`]: the only code that removes issue worktrees; it refuses anything not Gitoodo's own.
//! * [`sessions`]: worktrees of the user's own sessions (#991), removed only when nothing is lost.
//! * [`remote`]: pure selection of stale remote `<prefix>/*` branches (grace, rate limit).
//! * [`status`]: the state the app shows (cleanup state, leftovers) and the user's requests.
//! * [`disk`], [`temp`], [`maint`]: disk guard, temp root with RAII and sweep, git maintenance.
//! * [`nudge`]: when a running worker is reminded to remove its build output, and when it goes
//!   without asking (its agent idle, the disk short).
//! * [`priority`]: which of Gitoodo's own build output goes and in which order (ended runs,
//!   waiting or paused workers, running workers' incremental caches), and the budget for it;
//!   [`own_build`] carries that out on a machine, the main host's or a satellite's.
//! * [`low`]: when a machine's pass for a low disk is due and how long it waits for the next.
//!
//! Safety rule: in a user checkout only `git worktree remove` of worktrees below the worktree
//! root, `git worktree prune`, `git branch -D <prefix>/*` and, for session worktrees,
//! `git branch -D agent-session/*` run. User branches, stashes, the index and working-tree
//! changes of the checkout are never touched.

pub mod apply;
pub mod disk;
pub mod engine;
pub mod idle_build;
pub mod low;
pub mod maint;
pub mod marker;
pub mod nudge;
pub mod orphan;
pub mod own_build;
pub mod plan;
pub mod priority;
pub mod release;
pub mod remote;
pub mod scan;
pub mod sessions;
pub mod status;
pub mod storage;
pub mod temp;

use std::path::Path;
use std::process::Command;

/// One local `git` call: no prompts, no optional locks (a status never rewrites an index), no
/// discovery above `dir`. Output on success, git's first error line otherwise.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    // Hooks of a worker's checkout may run here: they never see a service token.
    crate::token_git::drop_tokens(&mut command);
    let out = command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let text = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or_default(),
            text.lines().next().unwrap_or_default().trim()
        ))
    }
}

/// Whether `branch` is one of Gitoodo's issue branches: `<prefix>/<digits>-…` or
/// `<prefix>/<digits>`. Session branches (`agent-session/…`) and user branches never match.
#[must_use]
pub fn is_issue_branch(branch: &str, prefix: &str) -> bool {
    issue_number(branch, prefix).is_some()
}

/// The issue number of a Gitoodo branch (`gitoodo/42-login-fix` → 42).
#[must_use]
pub fn issue_number(branch: &str, prefix: &str) -> Option<u64> {
    let rest = branch.strip_prefix(prefix)?.strip_prefix('/')?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    match rest[digits.len()..].chars().next() {
        None | Some('-') => digits.parse().ok(),
        Some(_) => None,
    }
}

/// Unix seconds now.
#[must_use]
pub fn now_secs() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_branches_are_told_from_user_branches() {
        assert_eq!(issue_number("gitoodo/42-login-fix", "gitoodo"), Some(42));
        assert_eq!(issue_number("gitoodo/7", "gitoodo"), Some(7));
        assert_eq!(issue_number("gitoodo/x-7", "gitoodo"), None);
        assert_eq!(issue_number("gitoodo/7x", "gitoodo"), None);
        assert_eq!(issue_number("gitoodo-backup/7-x", "gitoodo"), None);
        assert_eq!(issue_number("feature/7-x", "gitoodo"), None);
        assert_eq!(issue_number("agent-session/20261116", "gitoodo"), None);
        assert!(is_issue_branch("bot/3-a", "bot"));
        assert!(!is_issue_branch("gitoodo/3-a", "bot"));
    }
}
