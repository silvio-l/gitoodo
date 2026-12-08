//! "Solve with an agent" for an issue the autopilot gave up on: the opening message of the
//! person's own agent session in the issue's worktree, with what Gitoodo knows about the stall
//! (the issue, the recorded cause, the end of the last worker run's screen, the files that
//! conflict with the base). Built as data here and tested; the app gathers the facts and starts
//! the session (`src-tauri/src/stall_session.rs`).
//!
//! No secret reaches the message: the issue text and the worker's screen pass the log scrubber
//! ([`crate::logging::redact::scrub`]) and the primer's credential filter
//! ([`crate::agent_session::redact`]), and every part is capped.

use crate::stall::{NoResultReason, Stall, StallCause};
use std::path::Path;

/// Upper bound of the whole message in characters (about 2 500 tokens). The issue body and the
/// screen excerpt give way first.
pub const MAX_PROMPT_CHARS: usize = 10_000;
/// At most this much of the issue body.
const MAX_BODY_CHARS: usize = 4_000;
/// At most this many lines of the worker's last screen…
const TAIL_LINES: usize = 40;
/// …and at most this many characters of them.
const MAX_TAIL_CHARS: usize = 3_000;
/// At most this many conflicting files are named.
const MAX_CONFLICTS: usize = 30;
/// At most this much of the wait's description.
const MAX_WAIT_CHARS: usize = 2_000;

/// The last step for a stalled issue.
const STALL_DONE: &str = "When the problem is solved, tell the user to click \"Hand back to the \
     autopilot\" on the issue in Gitoodo: a worker then goes on from this branch, opens or \
     updates the pull request and merges as usual. If nothing is left to do, the user can close \
     the issue instead.";

/// The last step for an issue that waits for a machine.
const WAIT_DONE: &str = "When the cause is gone (the command installed or working on a machine \
     that takes the issue, or the labels changed as the user agreed, which the user does in \
     Gitoodo or on the forge), the wait ends by itself: once this session ends, a worker takes \
     the issue and goes on from this branch. If nothing is left to do, the user can close the \
     issue instead.";

/// What the opening message is built from. Deliberately without any token or URL credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SolveFacts {
    /// `owner/name`.
    pub repo: String,
    /// The forge kind and host, e.g. `GitHub at github.com`.
    pub forge: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    /// The recorded stall; `None` when the dispatcher left no record.
    pub stall: Option<Stall>,
    /// The base branch the issue's branch is cut from.
    pub base: String,
    /// The issue's branch, the one its workers use.
    pub branch: String,
    /// The folder the agent works in.
    pub folder: String,
    /// The end of the last worker run's screen, as plain text; empty when there is none.
    pub tail: String,
    /// Files of the branch that conflict with the base.
    pub conflicts: Vec<String>,
    /// The language the agent writes to the person in, by its English name (the app language).
    pub language: String,
    /// Why a ready issue waits for a machine only the person can provide ([`wait_text`]): the
    /// session is then about that wait, not a stall. `None` for a stalled issue.
    pub wait: Option<String>,
}

/// Why a ready issue waits for a machine only the person can provide, for the agent (English):
/// the wait's reason and what it names, and for missing commands what the workers said about
/// them (`marks`: the hand-backs of `machine_tools`, with the machine and the worker's words).
#[must_use]
pub fn wait_text(
    wait: &crate::host_wait::HostWait,
    marks: &[crate::machine_tools::Mark],
) -> String {
    use crate::host_wait::WaitReason;
    let list = |items: &[String]| {
        items
            .iter()
            .map(|t| format!("`{t}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut text = match wait.reason {
        Some(WaitReason::UnknownHost) => format!(
            "Its `host:` label names `{}`, but no machine of the user has that name.",
            wait.host.as_deref().unwrap_or("")
        ),
        Some(WaitReason::OsMismatch | WaitReason::NoPlatform) => format!(
            "Its labels ask for {} but no machine that fits them runs that system.",
            wait.os
                .as_deref()
                .map_or_else(|| "a system".to_owned(), |os| format!("`os:{os}`"))
        ),
        Some(WaitReason::LoginExpired) => match &wait.login {
            Some(login) => format!(
                "The coding agent's sign-in on the machine `{}` no longer works.",
                login.host
            ),
            None => {
                "The coding agent's sign-in on the matching machine no longer works.".to_owned()
            }
        },
        Some(WaitReason::ToolMissing) => {
            let missing: Vec<String> = wait
                .tools
                .iter()
                .filter(|t| !wait.unusable.contains(t))
                .cloned()
                .collect();
            let mut parts = Vec::new();
            if !missing.is_empty() {
                parts.push(format!(
                    "No machine that would take it has {} (its `tool:` labels) on a worker's \
                     PATH.",
                    list(&missing)
                ));
            }
            if !wait.unusable.is_empty() {
                parts.push(format!(
                    "{} is installed, but a worker that was told where it is still could not use \
                     it: find out why it fails for a worker (its environment: PATH, locale, \
                     version), not how to install it.",
                    list(&wait.unusable)
                ));
            }
            parts.join(" ")
        }
        Some(WaitReason::Offline) => {
            let step = wait
                .cause
                .and_then(crate::ssh_failure::Cause::step)
                .map(|s| format!(": {s}"))
                .unwrap_or_default();
            match wait.held_by.as_slice() {
                [] => format!("The machine that would take it does not answer{step}."),
                held => format!(
                    "The machine {} that would take it does not answer{step}.",
                    list(held)
                ),
            }
        }
        Some(WaitReason::DiskLow) => match wait.held_by.as_slice() {
            [] => "The disk of the machine that would take it is nearly full.".to_owned(),
            held => format!(
                "The disk of the machine {} that would take it is nearly full.",
                list(held)
            ),
        },
        Some(WaitReason::BuildBudget) => match wait.held_by.as_slice() {
            [] => "The build a new worker of this repository would make does not fit on the \
                   machine that would take it without eating into what stays free for you."
                .to_owned(),
            held => format!(
                "The build a new worker of this repository would make does not fit on the \
                 machine {} that would take it without eating into what stays free for you.",
                list(held)
            ),
        },
        Some(WaitReason::AgentMissing) => {
            "The coding agent is not installed on the machine that would take it.".to_owned()
        }
        _ => "No machine takes it right now.".to_owned(),
    };
    if !wait.machines.is_empty() {
        text.push_str(&format!(
            " Machines that could take it instead: {}.",
            list(&wait.machines)
        ));
    }
    for mark in marks.iter().filter(|m| wait.tools.contains(&m.tool)) {
        if let Some(reason) = &mark.reason {
            text.push_str(&format!(
                "\nA worker on `{}` said about `{}`: {}",
                mark.host,
                mark.tool,
                reason.trim()
            ));
        }
    }
    text.push_str(
        "\nThe user may install or repair what is missing, change the issue's `host:`, `os:` or \
         `tool:` labels, or let it run without; check on this machine what you can (`command -v \
         NAME`, run it and read its error output) before you suggest a way.",
    );
    text
}

/// One sentence on why the autopilot gave up, for the agent (English, as every prompt).
#[must_use]
pub fn cause_text(stall: Option<&Stall>) -> String {
    let Some(stall) = stall else {
        return "The autopilot got no further; Gitoodo has no record of why. Look at the issue, \
                its branch and any open pull request to find out."
            .to_owned();
    };
    let text = match stall.cause {
        StallCause::Hung => {
            "The worker stopped giving signs of life, also after its restarts.".to_owned()
        }
        StallCause::NoResult => no_result_text(stall),
        StallCause::ChecksFailing => {
            "The checks of the pull request kept failing after the restarts.".to_owned()
        }
        StallCause::MergeFailed => {
            "The pull request could not be merged in all attempts (branch rules, required \
             reviews or a refused merge style are typical reasons)."
                .to_owned()
        }
        StallCause::LeaseRefused => {
            "The issue's working copy was held by another run, so no worker could start.".to_owned()
        }
        StallCause::TrustPrompt => {
            "The worker's agent sat at its folder trust confirmation and never began.".to_owned()
        }
        StallCause::LoginPrompt => {
            "The worker's agent sat at its sign-in instead of working.".to_owned()
        }
        StallCause::Conflict => {
            "The pull request conflicts with the base branch; the conflicts need resolving on \
             the branch."
                .to_owned()
        }
        StallCause::UpdateFailed => {
            "The branch could not be brought up to date with the base branch, also after a retry."
                .to_owned()
        }
        StallCause::BaseMoving => {
            "The base branch moved on every time the branch was updated, before the checks \
             finished."
                .to_owned()
        }
        StallCause::ChecksMissing => {
            let named = if stall.checks.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = stall
                    .checks
                    .iter()
                    .map(|c| format!("`{}`", c.replace('`', "")))
                    .collect();
                format!(" ({})", list.join(", "))
            };
            format!(
                "A check the branch rule requires{named} never reported anything for the pull \
                 request's head while nothing else ran; a new push of the branch starts CI again."
            )
        }
        StallCause::Unknown => {
            "The issue was stuck before Gitoodo recorded why the autopilot gives up, so the \
             cause is unknown."
                .to_owned()
        }
    };
    format!("{text} (cause `{}`)", stall.cause.as_str())
}

/// Runs without a result, for the agent: their real number and, when Gitoodo could tell, why
/// they ended that way ([`NoResultReason`]) with the line behind it.
fn no_result_text(stall: &Stall) -> String {
    let runs = match stall.runs {
        Some(1) => "The worker run ended without a pull request".to_owned(),
        Some(n) => format!("All {n} worker runs ended without a pull request"),
        None => "The last worker run ended without a pull request".to_owned(),
    };
    let why = match stall.reason {
        None => "the task may be unclear, too big, or blocked by something in the repository."
            .to_owned(),
        Some(reason) => {
            let words = match reason {
                NoResultReason::DeliveryRefused => {
                    "Gitoodo refused its delivery (`gitoodo worker pr` or `push`) for a reason the \
                     worker could fix, and it did not deliver again"
                }
                NoResultReason::StartFailed => {
                    "the agent exited right after its start or restart: the restart failed, not \
                     the work, so continue the work as it is"
                }
                NoResultReason::WaitKilled => {
                    "the worker was ended while it still waited for its own background work (a \
                     test, a busy machine, a desktop turn); wait for it in the foreground, bounded"
                }
                NoResultReason::AskedInText => {
                    "the worker asked a question in its text instead of with `gitoodo ask`, so \
                     nobody saw it; answer it yourself if you can, else ask with `gitoodo ask`"
                }
                NoResultReason::NoChange => {
                    "the run changed nothing against the base; if the issue needs no change, close \
                     it with `gitoodo worker close --summary`"
                }
                NoResultReason::Undelivered => {
                    "the run left changes on the branch without delivering them"
                }
                NoResultReason::WaitLimit => {
                    "the issue waited for a busy shared resource six times within a day and no \
                     longer waits by itself; finish without it if you can and say what stays \
                     unchecked, else ask with `gitoodo ask`"
                }
            };
            let detail = stall
                .detail
                .as_deref()
                .map(|d| format!(" Its last words or the refusal: \"{d}\"."))
                .unwrap_or_default();
            format!("{words} (reason `{}`).{detail}", reason.as_str())
        }
    };
    format!("{runs}; {why}")
}

/// `text` scrubbed of credentials (log scrubber and the primer's filter), without control
/// characters but line breaks and tabs.
pub(crate) fn clean(text: &str) -> String {
    crate::agent_session::redact(&crate::logging::redact::scrub(text))
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

/// The first `max` characters of `text`, with a note when something was left out.
pub(crate) fn head(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}\n[… shortened …]", cut.trim_end())
}

/// The last [`TAIL_LINES`] non-empty lines of `text`, at most [`MAX_TAIL_CHARS`] characters.
#[must_use]
pub fn tail_of(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let start = lines.len().saturating_sub(TAIL_LINES);
    let joined = lines[start..].join("\n");
    let count = joined.chars().count();
    if count <= MAX_TAIL_CHARS {
        return joined;
    }
    joined.chars().skip(count - MAX_TAIL_CHARS).collect()
}

/// The opening message of the session: who opened it and why, the issue, why the autopilot gave
/// up with what Gitoodo saw, and how to go on. Redacted and capped at [`MAX_PROMPT_CHARS`].
#[must_use]
pub fn prompt(facts: &SolveFacts) -> String {
    let mut out = format!(
        "You are in a coding session the user opened from Gitoodo to solve issue #{number} of \
         {repo} on {forge} by hand. Gitoodo's autopilot (which hands issues to coding-agent \
         workers) {situation}; it leaves the issue alone while this session runs.\n\
         Working folder: {folder}, on the issue's branch `{branch}` (cut from `{base}`). This is \
         the branch Gitoodo's workers use for the issue: what you commit here is what the \
         autopilot goes on from.\n",
        number = facts.number,
        repo = facts.repo,
        forge = facts.forge,
        folder = facts.folder,
        branch = facts.branch,
        base = facts.base,
        situation = if facts.wait.is_some() {
            "cannot start this issue: it waits for a machine only the user can provide"
        } else {
            "gave up on this issue"
        },
    );
    match &facts.wait {
        Some(wait) => out.push_str(&format!(
            "\n## Why the autopilot cannot start it\n{}\n",
            head(wait.trim(), MAX_WAIT_CHARS)
        )),
        None => out.push_str(&format!(
            "\n## Why the autopilot gave up\n{}\n",
            cause_text(facts.stall.as_ref())
        )),
    }
    if !facts.conflicts.is_empty() {
        let mut files: Vec<&str> = facts
            .conflicts
            .iter()
            .take(MAX_CONFLICTS)
            .map(String::as_str)
            .collect();
        if facts.conflicts.len() > MAX_CONFLICTS {
            files.push("…");
        }
        out.push_str(&format!(
            "Files that conflict with `{}`: {}\n",
            facts.base,
            files.join(", ")
        ));
    }
    let tail = tail_of(&facts.tail);
    if !tail.is_empty() {
        out.push_str(&format!(
            "\nThe end of the last worker run's screen:\n```\n{tail}\n```\n"
        ));
    }
    let closing = format!(
        "\n## How to go on\n\
         1. Start right away: read the issue and the situation above, look at the branch, its \
         commits against the base and any open pull request. Change nothing yet.\n\
         2. Then write to the user in {language}: in a few sentences what went wrong and where \
         the branch stands, and end with one concrete question: two or three ways to solve it, \
         each with its consequence, and which one you recommend. Wait for the answer.\n\
         3. Work on this branch as agreed and commit what you change. Do not change the issue's \
         labels.\n\
         4. {done}\n",
        language = if facts.language.is_empty() {
            "English"
        } else {
            facts.language.as_str()
        },
        done = if facts.wait.is_some() {
            WAIT_DONE
        } else {
            STALL_DONE
        }
    );
    let issue = format!(
        "\n## Issue #{} {}\n{}\n",
        facts.number,
        facts.title.trim(),
        head(facts.body.trim(), MAX_BODY_CHARS)
    );
    out.push_str(&issue);
    out.push_str(&closing);
    let clean = clean(&out);
    if clean.chars().count() <= MAX_PROMPT_CHARS {
        return clean.trim().to_owned();
    }
    // Too long only with an edited body or a wide screen: the closing steps stay.
    let closing = clean_closing(&closing);
    let room = MAX_PROMPT_CHARS.saturating_sub(closing.chars().count() + 1);
    let head: String = clean.chars().take(room).collect();
    format!("{}\n{closing}", head.trim_end())
}

fn clean_closing(closing: &str) -> String {
    clean(closing).trim().to_owned()
}

/// Reads the issue `full_name#number` fresh from the forge, for its title and body.
///
/// # Errors
/// [`crate::answer::AnswerError`] with the snapshot's categories when the forge refuses.
pub async fn read_issue(
    adapter: &dyn crate::forge::ForgeAdapter,
    full_name: &str,
    number: u64,
) -> Result<crate::model::Issue, crate::answer::AnswerError> {
    let repo = crate::answer::find_repo(adapter, full_name).await?;
    match adapter
        .get_issue(&repo, number, crate::model::IssueKind::Issue)
        .await
    {
        Ok(issue) => Ok(issue),
        Err(err) => Err(crate::sync::SnapshotError::from_forge(err, adapter)
            .await
            .into()),
    }
}

/// The run id of the newest run of issue `key` (`<account>/<owner/repo>#n`) in the dispatcher
/// log of `log_dir`; `None` without one.
#[must_use]
pub fn last_run(log_dir: &Path, key: &str) -> Option<String> {
    use crate::logging::timeline::{Line, log_files, read_files};
    let lines = read_files(&log_files(log_dir), |line: &Line| {
        line.run_id.as_deref().is_some_and(|r| !r.is_empty()) && line.issue.as_deref() == Some(key)
    });
    lines
        .iter()
        .max_by_key(|l| (l.at, l.seq))
        .and_then(|l| l.run_id.clone())
}

/// The end of the screen of issue `key`'s last worker run, from its newest transcript in
/// `log_dir` (already plain text and scrubbed when written); empty without one.
#[must_use]
pub fn last_screen(log_dir: &Path, key: &str) -> String {
    use crate::logging::transcript;
    let Some(run) = last_run(log_dir, key) else {
        return String::new();
    };
    let Some(file) = transcript::find(log_dir, &run).pop() else {
        return String::new();
    };
    transcript::read(&file, transcript::MAX_BYTES)
        .map(|text| tail_of(&text))
        .unwrap_or_default()
}

/// The files of `branch` that conflict with `base` in the checkout `dir` (`git merge-tree`,
/// nothing is checked out or written). Empty when they merge cleanly or git cannot tell.
#[must_use]
pub fn conflicts(dir: &Path, base: &str, branch: &str) -> Vec<String> {
    conflicts_at(dir, &format!("origin/{base}"), branch)
}

/// [`conflicts`] between two revisions (`base` and `branch` as git reads them, e.g. commit ids).
#[must_use]
pub fn conflicts_at(dir: &Path, base: &str, branch: &str) -> Vec<String> {
    let mut command = std::process::Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    let Ok(out) = command
        .arg("-C")
        .arg(dir)
        .args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            base,
            branch,
        ])
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    // Exit 1 means conflicts: the first line is the tree, the conflicting files follow.
    if out.status.code() != Some(1) {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// One conflicting file and what each side last did to it since they forked (#1575): the short
/// commit and subject of the last commit that touched it, on the base and on the branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictSide {
    pub file: String,
    pub base: String,
    pub branch: String,
}

/// [`conflicts`] with what each side did to each file (#1575), at most `limit` files read (the
/// rest named without sides). The sides are `git log -1` of the file from the fork point to
/// `origin/<base>` and to `branch`, each "<short sha> <subject>" cut to a line; "?" where git
/// cannot tell.
#[must_use]
pub fn conflict_sides(dir: &Path, base: &str, branch: &str, limit: usize) -> Vec<ConflictSide> {
    conflict_sides_at(dir, &format!("origin/{base}"), branch, limit)
}

/// [`conflict_sides`] between two revisions (`base` and `branch` as git reads them, e.g. the
/// commit ids a fresh fetch returned).
#[must_use]
pub fn conflict_sides_at(
    dir: &Path,
    base_ref: &str,
    branch: &str,
    limit: usize,
) -> Vec<ConflictSide> {
    let files = conflicts_at(dir, base_ref, branch);
    if files.is_empty() {
        return Vec::new();
    }
    let fork = git_out(dir, &["merge-base", base_ref, branch]);
    let side = |tip: &str, file: &str| -> String {
        let Some(fork) = fork.as_deref() else {
            return "?".to_owned();
        };
        let range = format!("{fork}..{tip}");
        git_out(dir, &["log", "-1", "--format=%h %s", &range, "--", file])
            .map(|line| {
                let line = clean(&line);
                if line.chars().count() > 100 {
                    format!("{}…", line.chars().take(99).collect::<String>().trim_end())
                } else {
                    line
                }
            })
            .unwrap_or_else(|| "?".to_owned())
    };
    files
        .into_iter()
        .enumerate()
        .map(|(i, file)| {
            let (b, h) = if i < limit {
                (side(base_ref, &file), side(branch, &file))
            } else {
                (String::new(), String::new())
            };
            ConflictSide {
                file,
                base: b,
                branch: h,
            }
        })
        .collect()
}

/// The first line of `git <args>` in `dir`, trimmed; `None` on failure or empty output.
fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    let out = command
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> SolveFacts {
        SolveFacts {
            repo: "owner/app".into(),
            forge: "Forgejo/Gitea at git.example.org".into(),
            number: 42,
            title: "Export fails on large files".into(),
            body: "Exporting a 2 GB file crashes.\n\n## Acceptance\n- [ ] export works".into(),
            stall: Some(Stall::new(
                StallCause::ChecksFailing,
                Some(3),
                1_794_900_000,
            )),
            base: "dev".into(),
            branch: "gitoodo/42-export-fails-on-large-files".into(),
            folder: "/home/u/worktrees/app/42".into(),
            tail: "running tests\nerror[E0308]: mismatched types\n  --> src/export.rs:12:5\n"
                .into(),
            conflicts: Vec::new(),
            language: "German".into(),
            wait: None,
        }
    }

    /// "Solve with an agent" on an issue that waits for a machine: the session is about the wait,
    /// names what is missing apart from what is there but fails, and quotes the worker.
    #[test]
    fn a_waiting_issue_opens_with_why_it_cannot_start() {
        use crate::host_wait::{HostWait, WaitReason};
        use crate::machine_tools::Mark;
        let wait = HostWait {
            os: None,
            host: None,
            since: 1,
            reason: Some(WaitReason::ToolMissing),
            limit: None,
            login: None,
            machines: Vec::new(),
            tools: vec!["labctl".into(), "pod".into()],
            unusable: vec!["pod".into()],
            held_by: Vec::new(),
            cause: None,
            release: None,
            favored: None,
            escalated: false,
        };
        let disk = HostWait {
            reason: Some(WaitReason::DiskLow),
            held_by: vec!["hpbox".into()],
            tools: Vec::new(),
            unusable: Vec::new(),
            ..wait.clone()
        };
        assert!(wait_text(&disk, &[]).contains("machine `hpbox`"));
        let marks = [Mark {
            host: "studio".into(),
            tool: "pod".into(),
            until: 9,
            settled: true,
            confirmed: true,
            reason: Some("pod: bad interpreter".into()),
        }];
        let why = wait_text(&wait, &marks);
        assert!(why.contains("No machine that would take it has `labctl`"));
        assert!(!why.contains("has `labctl`, `pod`"));
        assert!(why.contains("`pod` is installed, but a worker"));
        assert!(why.contains("A worker on `studio` said about `pod`: pod: bad interpreter"));
        let mut f = facts();
        f.stall = None;
        f.wait = Some(why);
        let text = prompt(&f);
        assert!(text.contains("cannot start this issue: it waits for a machine"));
        assert!(text.contains("## Why the autopilot cannot start it"));
        assert!(!text.contains("gave up"));
        assert!(!text.contains("Hand back to the autopilot"));
        assert!(text.ends_with("close the issue instead."));
    }

    #[test]
    fn the_prompt_names_the_issue_the_cause_the_screen_and_the_way_back() {
        let text = prompt(&facts());
        for part in [
            "issue #42 of owner/app",
            "git.example.org",
            "Export fails on large files",
            "Exporting a 2 GB file crashes.",
            "- [ ] export works",
            "checks of the pull request kept failing",
            "`checks_failing`",
            "error[E0308]: mismatched types",
            "src/export.rs:12:5",
            "/home/u/worktrees/app/42",
            "`gitoodo/42-export-fails-on-large-files`",
            "Hand back to the autopilot",
            "Do not change the issue's labels",
            "write to the user in German",
            "end with one concrete question",
            "Start right away",
        ] {
            assert!(text.contains(part), "missing {part:?} in\n{text}");
        }
        assert!(text.chars().count() <= MAX_PROMPT_CHARS);
    }

    /// #2064: the missing checks are named where the record has them.
    #[test]
    fn a_missing_check_is_named_in_the_cause() {
        let stall = Stall::new(StallCause::ChecksMissing, None, 1);
        let plain = cause_text(Some(&stall));
        assert!(
            plain.contains("A check the branch rule requires never reported"),
            "{plain}"
        );
        let named = cause_text(Some(
            &stall.with_checks(vec!["gate/nas".into(), "c`i".into()]),
        ));
        assert!(
            named.contains("requires (`gate/nas`, `ci`) never reported"),
            "{named}"
        );
        assert!(named.ends_with("(cause `checks_missing`)"));
    }

    #[test]
    fn a_conflict_names_its_files_and_no_record_says_so() {
        let mut f = facts();
        f.stall = Some(Stall::new(StallCause::Conflict, None, 1));
        f.conflicts = vec!["src/a.rs".into(), "README.md".into()];
        let text = prompt(&f);
        assert!(text.contains("Files that conflict with `dev`: src/a.rs, README.md"));
        f.stall = None;
        f.conflicts.clear();
        let text = prompt(&f);
        assert!(text.contains("no record of why"));
        assert!(!text.contains("Files that conflict"));
    }

    #[test]
    fn no_secret_reaches_the_prompt() {
        let mut f = facts();
        f.body = concat!(
            "token ghp_abcdefghijklmnopqrstuvwxyz0123 in the body and ",
            "https://user:secret@git.example.org/o/r as remote"
        )
        .into();
        // The fake tokens are split so secret scanners do not take them for real ones.
        let hex = concat!("0123456789abcdef", "0123456789abcdef", "01234567");
        let gitlab = concat!("glpat", "-abcdefghijklmnopqrst");
        f.tail = format!(
            "export FORGE_{}={hex}\nAuthorization: Bearer {gitlab}\nsk-ant-api03-abcdefghijklmnop\n",
            "TOKEN"
        );
        let text = prompt(&f);
        for secret in [
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "user:secret",
            hex,
            gitlab,
            "sk-ant-api03",
        ] {
            assert!(!text.contains(secret), "{secret} leaked:\n{text}");
        }
    }

    #[test]
    fn a_long_body_and_screen_are_cut_and_the_way_back_stays() {
        let mut f = facts();
        f.body = "word ".repeat(5_000);
        f.tail = (0..500).map(|i| format!("line {i}\n")).collect();
        let text = prompt(&f);
        assert!(text.chars().count() <= MAX_PROMPT_CHARS);
        assert!(text.contains("[… shortened …]"));
        assert!(text.contains("line 499"));
        assert!(!text.contains("line 400\n"));
        assert!(text.contains("Hand back to the autopilot"));
        f.title = "x".repeat(20_000);
        let text = prompt(&f);
        assert!(text.chars().count() <= MAX_PROMPT_CHARS);
        assert!(text.ends_with("close the issue instead."));
    }

    #[test]
    fn the_autopilot_skips_the_issue_during_a_solve_session_and_takes_it_back_on_hand_back() {
        use crate::orchestration::config::Profile;
        use crate::orchestration::dependencies::Resolution;
        use crate::orchestration::needs::{Action, change};
        use crate::orchestration::read_model::{Readiness, readiness};
        // The session changes no label: the issue stays `stalled`, which the queue never takes,
        // even when someone adds `ready` beside it meanwhile.
        for labels in [&["stalled"][..], &["stalled", "ready"][..]] {
            let canonical = labels.iter().map(|l| (*l).to_owned()).collect();
            assert_eq!(
                readiness(&canonical, Resolution::Clear, true),
                Readiness::Stalled
            );
        }
        // "Hand back to the autopilot": `stalled` goes, `ready` comes, a worker goes on.
        let labels = vec!["stalled".to_owned(), "kind/bug".to_owned()];
        let back = change(&labels, &Profile::default(), &Action::Retry).unwrap();
        assert_eq!(back.add, ["ready"]);
        assert_eq!(back.remove, ["stalled"]);
        let canonical = ["ready", "kind/bug"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        assert_eq!(
            readiness(&canonical, Resolution::Clear, true),
            Readiness::Ready
        );
    }

    #[test]
    fn conflicting_files_are_named_without_touching_the_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        git(&["init", "-q", "-b", "dev"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::write(dir.join("b.txt"), "same\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "start"]);
        git(&["checkout", "-q", "-b", "gitoodo/1-x"]);
        std::fs::write(dir.join("a.txt"), "branch\n").unwrap();
        git(&["commit", "-q", "-am", "branch"]);
        git(&["checkout", "-q", "dev"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        git(&["commit", "-q", "-am", "base"]);
        git(&["update-ref", "refs/remotes/origin/dev", "dev"]);
        assert_eq!(conflicts(dir, "dev", "gitoodo/1-x"), ["a.txt"]);
        assert!(conflicts(dir, "dev", "dev").is_empty());
        assert!(conflicts(&dir.join("missing"), "dev", "gitoodo/1-x").is_empty());
    }

    #[test]
    fn the_last_screen_comes_from_the_newest_run_of_the_issue() {
        let dir = tempfile::tempdir().unwrap();
        let line = |ts: &str, run: &str, issue: &str| {
            format!(
                r#"{{"v":2,"ts":"{ts}","seq":1,"level":"info","proc":"dispatcher","pid":1,"event":"span.end","run_id":"{run}","issue":"{issue}","span":"worker.run","ctx":{{"result":"ok"}}}}"#
            )
        };
        let text = [
            line("2026-11-17T07:00:00Z", "r-aaaaaaaaaa", "a/o/r#1"),
            line("2026-11-17T08:00:00Z", "r-bbbbbbbbbb", "a/o/r#1"),
            line("2026-11-17T09:00:00Z", "r-cccccccccc", "a/o/r#2"),
        ]
        .join("\n");
        std::fs::write(dir.path().join("dispatcher.jsonl"), text).unwrap();
        let runs = dir.path().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::write(runs.join("r-aaaaaaaaaa.log"), "old run\n").unwrap();
        std::fs::write(runs.join("r-bbbbbbbbbb.log"), "new run\nlast words\n").unwrap();
        assert_eq!(
            last_run(dir.path(), "a/o/r#1").as_deref(),
            Some("r-bbbbbbbbbb")
        );
        assert_eq!(last_screen(dir.path(), "a/o/r#1"), "new run\nlast words");
        assert_eq!(last_screen(dir.path(), "a/o/r#2"), "");
        assert_eq!(last_screen(dir.path(), "a/o/r#3"), "");
    }

    /// #1575: each conflicting file with the last commit on each side since the fork.
    #[test]
    fn the_conflicting_files_come_with_what_each_side_did() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@e",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "dev"]);
        std::fs::write(d.join("a.txt"), "one\n").unwrap();
        std::fs::write(d.join("b.txt"), "same\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "start"]);
        git(&["checkout", "-qb", "gitoodo/9-x"]);
        std::fs::write(d.join("a.txt"), "branch\n").unwrap();
        git(&["commit", "-qam", "branch wants this"]);
        git(&["checkout", "-q", "dev"]);
        std::fs::write(d.join("a.txt"), "base\n").unwrap();
        git(&["commit", "-qam", "base wants that"]);
        git(&["update-ref", "refs/remotes/origin/dev", "dev"]);
        let sides = conflict_sides(d, "dev", "gitoodo/9-x", 8);
        assert_eq!(sides.len(), 1, "{sides:?}");
        assert_eq!(sides[0].file, "a.txt");
        assert!(
            sides[0].base.ends_with(" base wants that"),
            "{:?}",
            sides[0]
        );
        assert!(
            sides[0].branch.ends_with(" branch wants this"),
            "{:?}",
            sides[0]
        );
        assert!(conflict_sides(d, "dev", "dev", 8).is_empty());
        assert_eq!(conflict_sides(d, "dev", "gitoodo/9-x", 0)[0].base, "");
    }
}
