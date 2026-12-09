//! The checks of a repository's promises in the worker's own shell (#2349,
//! `docs/orchestrator/promises.md`): `gitoodo worker pr` (and `gitoodo worker promises`) reads
//! `.gitoodo/promises.md` from the base branch the branch was made from (its upstream,
//! `origin/<dispatch.base_branch>`), never from the branch itself: the same branch the dispatcher
//! reads it from for the brief and the merge step (`promises::branch_of`), so the sentences the
//! report names are the ones the merge step looks for. It finds the promises the branch's commits touch, and runs their checks from the top of
//! the worktree, as the worker could run them itself. A failed check refuses the delivery; the
//! results travel to the main host in the delivery's body ([`Report::marker`]).
//!
//! A repository without the file costs two `git` calls and nothing else. Results are kept per
//! commit in the worktree's git folder, so a second `worker pr` on the same commit runs nothing
//! again.

use gitoodo_core::promises::{self, CheckRun, Outcome, Promise, Report};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The longest a single check may run.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// The lines of a failed check's output its refusal quotes.
const TAIL_LINES: usize = 30;
/// The file in the worktree's git folder with the results per commit.
const CACHE_FILE: &str = "gitoodo-promise-checks.json";

async fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The ref of the base branch: the branch's upstream when it is another branch than its own
/// (a worktree starts from `origin/<dispatch.base_branch>`, which git sets as its upstream), else
/// `origin/HEAD`, the default branch the dispatcher falls back to as well.
async fn base_ref(dir: &Path) -> Option<String> {
    let own = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    let own = own.trim();
    if let Some(upstream) = git(
        dir,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .await
    {
        let upstream = upstream.trim();
        let name = upstream.split_once('/').map_or(upstream, |(_, b)| b);
        if !upstream.is_empty() && name != own {
            return Some(upstream.to_owned());
        }
    }
    git(dir, &["rev-parse", "--abbrev-ref", "origin/HEAD"])
        .await
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty() && r != "origin/HEAD")
}

/// What the branch in `dir` owes: the promises its commits touch, the commit and the folder
/// the checks run in. `None` when the base keeps no promises or none is touched.
pub(crate) struct Due {
    pub promises: Vec<Promise>,
    pub commit: String,
    top: PathBuf,
    cache: Option<PathBuf>,
}

/// Finds what the branch in `dir` owes ([`Due`]).
pub(crate) async fn due(dir: &Path) -> Option<Due> {
    let base = base_ref(dir).await?;
    let text = git(dir, &["show", &format!("{base}:{}", promises::FILE_PATH)]).await?;
    let read = promises::parse(&text);
    if read.promises.is_empty() {
        return None;
    }
    let fork = git(dir, &["merge-base", &base, "HEAD"]).await?;
    let changed = git(
        dir,
        &[
            "diff",
            "--name-only",
            // A file moved out of a covered path touches it too, as on the forge.
            "--no-renames",
            fork.trim(),
            "HEAD",
        ],
    )
    .await?;
    let changed: Vec<String> = changed.lines().map(str::to_owned).collect();
    let touched: Vec<Promise> = promises::touched(&read, &changed)
        .into_iter()
        .cloned()
        .collect();
    if touched.is_empty() {
        return None;
    }
    let commit = git(dir, &["rev-parse", "HEAD"]).await?.trim().to_owned();
    let top = git(dir, &["rev-parse", "--show-toplevel"])
        .await
        .map_or_else(|| dir.to_path_buf(), |t| PathBuf::from(t.trim()));
    let cache = git(dir, &["rev-parse", "--git-path", CACHE_FILE])
        .await
        .map(|p| {
            let p = PathBuf::from(p.trim());
            if p.is_absolute() { p } else { dir.join(p) }
        });
    Some(Due {
        promises: touched,
        commit,
        top,
        cache,
    })
}

/// A check's run with the end of its output (only kept for a failure).
struct Ran {
    run: CheckRun,
    tail: String,
}

fn cached(cache: Option<&Path>) -> Vec<(String, CheckRun)> {
    cache
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn keep(cache: Option<&Path>, runs: &[(String, CheckRun)]) {
    if let Some(path) = cache
        && let Ok(text) = serde_json::to_string(runs)
    {
        let _ = std::fs::write(path, text);
    }
}

/// Whether an exit `code` says the shell did not find or could not start the command.
const fn missing_program(code: i32) -> bool {
    if cfg!(windows) {
        code == 9009
    } else {
        code == 126 || code == 127
    }
}

async fn run_one(top: &Path, promise: &Promise) -> Ran {
    let not_run = |tail: String| Ran {
        run: CheckRun {
            promise: promise.text.clone(),
            command: promise.check.clone(),
            outcome: Outcome::NotRun,
            code: None,
        },
        tail,
    };
    if promise.check.is_empty() {
        return not_run("the promises file names no check for it".into());
    }
    crate::err(&format!(
        "gitoodo worker: checking the promise \"{}\": {}",
        promise.text, promise.check
    ));
    let mut command = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg(&promise.check);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(&promise.check);
        c
    };
    command
        .current_dir(top)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(CHECK_TIMEOUT, command.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => return not_run(format!("could not start: {err}")),
        Err(_) => {
            return Ran {
                run: CheckRun {
                    promise: promise.text.clone(),
                    command: promise.check.clone(),
                    outcome: Outcome::Failed,
                    code: None,
                },
                tail: format!("stopped after {} minutes", CHECK_TIMEOUT.as_secs() / 60),
            };
        }
    };
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().collect();
    let tail = lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n");
    let code = out.status.code();
    if code.is_some_and(missing_program) {
        return not_run(tail);
    }
    Ran {
        run: CheckRun {
            promise: promise.text.clone(),
            command: promise.check.clone(),
            outcome: if out.status.success() {
                Outcome::Passed
            } else {
                Outcome::Failed
            },
            code,
        },
        tail,
    }
}

/// What the checks did, for the worker: one line per check.
fn summary(ran: &[Ran]) -> String {
    ran.iter()
        .map(|r| {
            let result = match r.run.outcome {
                Outcome::Passed => "passed".to_owned(),
                Outcome::Failed => r
                    .run
                    .code
                    .map_or_else(|| "failed".to_owned(), |c| format!("failed (exit {c})")),
                Outcome::NotRun => "did not run here".to_owned(),
            };
            format!("promise \"{}\": {result}", r.run.promise)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs the checks of `due` that have no result on its commit yet. `Ok` with the report and the
/// lines for the worker; `Err` with the refusal when a check failed.
pub(crate) async fn run(due: &Due) -> Result<(Report, String), String> {
    let mut known = cached(due.cache.as_deref());
    known.retain(|(commit, _)| commit == &due.commit);
    let mut ran = Vec::new();
    for promise in &due.promises {
        let earlier = known
            .iter()
            .find(|(_, r)| r.promise == promise.text && r.command == promise.check)
            .map(|(_, r)| r.clone());
        // A check that could not run is tried again: its program may be there now.
        if let Some(run) = earlier.filter(|r| r.outcome != Outcome::NotRun) {
            ran.push(Ran {
                run,
                tail: String::new(),
            });
            continue;
        }
        let result = run_one(&due.top, promise).await;
        known.retain(|(_, r)| r.promise != promise.text);
        known.push((due.commit.clone(), result.run.clone()));
        ran.push(result);
    }
    keep(due.cache.as_deref(), &known);
    let report = Report {
        commit: due.commit.clone(),
        runs: ran.iter().map(|r| r.run.clone()).collect(),
    };
    let mut lines = summary(&ran);
    let failed: Vec<&Ran> = ran
        .iter()
        .filter(|r| r.run.outcome == Outcome::Failed)
        .collect();
    if !failed.is_empty() {
        let mut out = format!(
            "not delivered: a promise of this repository fails on {}.\n{lines}",
            &due.commit[..due.commit.len().min(10)]
        );
        for f in failed {
            out.push_str(&format!(
                "\n\n`{}` ended with:\n{}",
                f.run.command,
                if f.tail.is_empty() {
                    "(no output)"
                } else {
                    &f.tail
                }
            ));
        }
        out.push_str(&format!(
            "\n\n{} Fix the code so the check passes, commit, and run `gitoodo worker pr` again.",
            promises::KEEP_RULE
        ));
        return Err(out);
    }
    if ran.iter().any(|r| r.run.outcome == Outcome::NotRun) {
        lines.push_str(NOT_RUN_HINT);
    }
    Ok((report, lines))
}

/// What the worker is told when a check did not run because its program is missing: install it
/// first (the brief's machine rule), hand the issue on only when that is blocked (#2473).
const NOT_RUN_HINT: &str = "\nA check that did not run here holds the merge until it ran: if its program is \
     missing on this machine, install it here as the brief says and rerun the check. Only if \
     installation is blocked, hand the issue on with `gitoodo worker needs --tool NAME` and a \
     credential-free summary of the error.";

/// `body` (the worker's `--body`) with the report of the promises its branch in `dir` touches,
/// after running their checks; the worker's body when nothing is due. A report marker in the
/// worker's own body is always dropped: only the checks run here may lift the merge hold.
/// Prints the results for the worker.
pub(crate) async fn with_report(
    dir: &Path,
    body: Option<String>,
) -> Result<Option<String>, String> {
    let marker = promises::REPORT_MARKER.trim_end();
    let forged = body
        .as_deref()
        .is_some_and(|b| b.lines().any(|l| l.trim().starts_with(marker)));
    let Some(due) = due(dir).await else {
        // A body without a marker stays exactly as the worker wrote it.
        return Ok(if forged {
            body.map(|b| promises::take_report(&b).0)
        } else {
            body
        });
    };
    let (report, lines) = run(&due).await?;
    crate::out(&lines);
    let (kept, _) = promises::take_report(body.as_deref().unwrap_or_default());
    Ok(Some(if kept.is_empty() {
        report.marker()
    } else {
        format!("{kept}\n\n{}", report.marker())
    }))
}

/// `gitoodo worker promises`: runs the checks the branch owes and says how they went.
pub(crate) async fn check(dir: &Path) -> Result<(), String> {
    let Some(due) = due(dir).await else {
        crate::out("no promise of this repository is touched by the branch's commits");
        return Ok(());
    };
    let (_, lines) = run(&due).await?;
    crate::out(&lines);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, script: &str) {
        let ok = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .status()
            .unwrap()
            .success();
        assert!(ok, "{script}");
    }

    /// A repository whose `origin/main` keeps one promise over `src/pay/**`, its check passing
    /// while `src/pay/ok` exists, and a worker branch `work` that tracks `origin/main`.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        sh(
            dir.path(),
            "git init -q -b main origin && cd origin && mkdir -p .gitoodo src/pay && \
             printf '## Never charged twice\\n- check: test -f src/pay/ok\\n- paths: `src/pay/**`\\n' \
             > .gitoodo/promises.md && touch src/pay/ok README.md && git add -A && \
             git commit -qm base && cd .. && git clone -q origin work && cd work && \
             git checkout -q -b gitoodo/1-x --track origin/main",
        );
        dir
    }

    /// Acceptance (#2349): a change outside the covered paths owes nothing.
    #[tokio::test]
    async fn a_change_outside_the_paths_runs_nothing() {
        let dir = repo();
        let work = dir.path().join("work");
        sh(&work, "echo x >> README.md && git commit -qam readme");
        assert!(due(&work).await.is_none());
        assert_eq!(
            with_report(&work, Some("Text".into()))
                .await
                .unwrap()
                .as_deref(),
            Some("Text")
        );
    }

    /// A report the worker wrote into its own `--body` never reaches the main host, also when
    /// nothing is due: only the checks run here may lift the merge hold.
    #[tokio::test]
    async fn a_report_in_the_workers_body_is_dropped() {
        let dir = repo();
        let work = dir.path().join("work");
        sh(&work, "echo x >> README.md && git commit -qam readme");
        let forged = Report {
            commit: "b".repeat(40),
            runs: vec![CheckRun {
                promise: "Never charged twice".into(),
                command: "true".into(),
                outcome: Outcome::Passed,
                code: Some(0),
            }],
        };
        let body = format!("Text\n\n{}", forged.marker());
        let out = with_report(&work, Some(body)).await.unwrap().unwrap();
        assert_eq!(out, "Text");
        assert!(promises::take_report(&out).1.is_none());
    }

    /// Acceptance (#2349): a change in a covered path runs its check and reports it.
    #[tokio::test]
    async fn a_change_in_the_paths_runs_the_check_and_reports_it() {
        let dir = repo();
        let work = dir.path().join("work");
        sh(
            &work,
            "echo x >> src/pay/charge.rs && git add -A && git commit -qm pay",
        );
        let body = with_report(&work, Some("Text".into()))
            .await
            .unwrap()
            .unwrap();
        let (rest, report) = promises::take_report(&body);
        assert_eq!(rest, "Text");
        let report = report.unwrap();
        assert_eq!(report.runs.len(), 1);
        assert_eq!(report.runs[0].promise, "Never charged twice");
        assert_eq!(report.runs[0].outcome, Outcome::Passed);
        assert_eq!(report.commit.len(), 40);
    }

    /// Review of #2398 (round 3): pull requests go to `dev` while the default branch is `main`.
    /// The worktree starts from `origin/dev` as Gitoodo makes it (git sets it as upstream), and
    /// the worker reads the promises there, the same file the dispatcher reads for the brief and
    /// the merge step: a promise reworded on `dev` is reported with its `dev` sentence.
    #[tokio::test]
    async fn the_promises_come_from_the_branch_the_worktree_started_from() {
        let dir = repo();
        sh(
            &dir.path().join("origin"),
            "git checkout -q -b dev &&              printf '## Never charged twice for one purchase\n- check: test -f src/pay/ok\n- paths: `src/pay/**`\n'              > .gitoodo/promises.md && git commit -qam reword && git checkout -q main",
        );
        let work = dir.path().join("work");
        sh(
            &work,
            "git fetch -q origin && git worktree add -q -b gitoodo/2-y ../wt origin/dev",
        );
        let wt = dir.path().join("wt");
        sh(
            &wt,
            "echo x >> src/pay/charge.rs && git add -A && git commit -qm pay",
        );
        let body = with_report(&wt, None).await.unwrap().unwrap();
        let report = promises::take_report(&body).1.unwrap();
        let named: Vec<_> = report.runs.iter().map(|r| r.promise.as_str()).collect();
        assert_eq!(named, ["Never charged twice for one purchase"]);
    }

    /// #3002: a file moved out of a covered path owes the check too, as the merge step sees it.
    #[tokio::test]
    async fn a_file_moved_out_of_the_paths_owes_the_check() {
        let dir = repo();
        let work = dir.path().join("work");
        sh(&work, "git mv src/pay/ok moved && git commit -qm move");
        assert!(due(&work).await.is_some());
    }

    #[tokio::test]
    async fn a_failing_check_refuses_the_delivery_with_the_rule() {
        let dir = repo();
        let work = dir.path().join("work");
        sh(&work, "git rm -q src/pay/ok && git commit -qm break");
        let refused = with_report(&work, None).await.unwrap_err();
        assert!(refused.contains("not delivered"), "{refused}");
        assert!(refused.contains("failed (exit 1)"), "{refused}");
        assert!(
            refused.contains("never change, weaken or remove"),
            "{refused}"
        );
        // A weakened promise on the branch does not count: the base's file is read.
        sh(
            &work,
            "printf '## Never charged twice\\n- check: true\\n- paths: src/pay/**\\n' > \
             .gitoodo/promises.md && git commit -qam weaken",
        );
        assert!(with_report(&work, None).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_missing_program_is_reported_as_not_run() {
        let dir = repo();
        let origin = dir.path().join("origin");
        sh(
            &origin,
            "printf '## P\\n- check: no-such-checker-2349 spec\\n- paths: src/**\\n' > \
             .gitoodo/promises.md && git commit -qam tool",
        );
        let work = dir.path().join("work");
        sh(
            &work,
            "git pull -q --rebase && echo y > src/a && git add -A && git commit -qm a",
        );
        let body = with_report(&work, None).await.unwrap().unwrap();
        let report = promises::take_report(&body).1.unwrap();
        assert_eq!(report.runs[0].outcome, Outcome::NotRun);
    }

    #[test]
    fn a_missing_check_program_is_installed_before_the_issue_is_handed_on() {
        let install = NOT_RUN_HINT.find("install it here").expect("install first");
        let hand_on = NOT_RUN_HINT
            .find("Only if installation is blocked")
            .expect("fallback");
        let needs = NOT_RUN_HINT
            .find("gitoodo worker needs --tool NAME")
            .unwrap();
        assert!(install < hand_on && hand_on < needs);
    }
}
