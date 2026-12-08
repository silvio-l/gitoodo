//! Against a real Forgejo (#2135): repository approval policy end to end with the product's own
//! code (`approvals::check::evaluate`, `merge_with_style`, `parse_questions`, `BlockKind::Approval`).
//!
//! 1. A documentation PR (`docs/...`) under a policy with `seats: 0` (and `override: review != pass
//!    -> seats: 1`) gets a green `gitoodo/approvals` check, a PR note, and is merged automatically
//!    into the temporary base branch after the review passes.
//! 2. A PR touching a protected file (`AGENTS.md`) waits visibly in "Fragen an mich" (an open
//!    `kind="approval"` question block on the linked issue with diff summary and review result,
//!    pending `gitoodo/approvals` check) until a human posts an approval answer, after which the
//!    check turns green and the PR merges automatically.
//!
//! Ignored by default; see `docs/e2e-forge.md`. Works in the test repo (`GITOODO_E2E_REPO`,
//! default `silvio/gitoodo-e2e`) on temporary branches of its own, never on `dev`;
//! branches are deleted and test issues/PRs closed at the end.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "ignored integration test against a real forge"
)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use gitoodo_core::approvals::check::{GateAction, Request, evaluate};
use gitoodo_core::approvals::{FILE_PATH, Found, NOTE_MARKER, STATUS_CONTEXT};
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::model::{
    ChecksState, IssueKind, MergeMethod, NewIssue, NewPull, PullState, Repo,
};
use gitoodo_core::orchestration::dispatch::merge::{
    HeadClock, MergeOutcome, Style, merge_with_style, resolve_style,
};
use gitoodo_core::question::{BlockKind, parse_questions};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{ASKPASS_TOKEN_ENV, ASKPASS_USER_ENV};

struct Env {
    url: String,
    token: Token,
    user: String,
    repo: Repo,
    askpass: PathBuf,
}

impl Env {
    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=e2e",
                "-c",
                "user.email=e2e@example.invalid",
                "-c",
                "credential.helper=",
            ])
            .args(args)
            .env("GIT_ASKPASS", &self.askpass)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env(ASKPASS_USER_ENV, &self.user)
            .env(ASKPASS_TOKEN_ENV, self.token.expose())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr).replace(self.token.expose(), "***");
        assert!(out.status.success(), "git {args:?}: {text}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(&self, dir: &Path, rel: &str, text: &str, message: &str) -> String {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&full, text).unwrap();
        self.git(dir, &["add", rel]);
        self.git(dir, &["commit", "-q", "-m", message]);
        self.git(dir, &["rev-parse", "HEAD"])
    }
}

async fn setup(tmp: &Path) -> Option<(Env, GiteaAdapter)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    let full =
        std::env::var("GITOODO_E2E_REPO").unwrap_or_else(|_| "silvio/gitoodo-e2e".to_owned());
    let url = url.trim_end_matches('/').to_owned();
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let user = forge.current_user().await.expect("login").login;
    let askpass = tmp.join("askpass.sh");
    std::fs::write(
        &askpass,
        format!(
            "#!/bin/sh\ncase \"$1\" in Username*) printf '%s' \"${ASKPASS_USER_ENV}\";; *) printf '%s' \"${ASKPASS_TOKEN_ENV}\";; esac\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&askpass, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let (owner, _) = full.rsplit_once('/').unwrap();
    let repo = Repo {
        full_name: full.clone(),
        owner: owner.to_owned(),
        forge_id: 0,
        html_url: format!("{url}/{full}"),
        size_kb: None,
    };
    Some((
        Env {
            url,
            token: Token::new(token),
            user,
            repo,
            askpass,
        },
        forge,
    ))
}

const POLICY_YAML: &str = "\
version: 1
mode: enforce
rules:
  - purpose: Doku darf nach Review automatisch rein
    paths: [\"docs/**\", \"*.md\"]
    seats: 0
    gitoodo: merges
    override:
      - if: review != pass
        seats: 1
";

#[derive(Default)]
struct Cleanup {
    branches: Vec<String>,
    pulls: Vec<u64>,
    issues: Vec<u64>,
}

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn docs_pr_auto_merges_and_protected_pr_waits_for_human_approval() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((env, forge)) = setup(tmp.path()).await else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let work = tmp.path().join("work");
    let mut cleanup = Cleanup::default();
    let failure = {
        use futures_util::FutureExt as _;
        std::panic::AssertUnwindSafe(run_scenario(&env, &forge, &work, run, &mut cleanup))
            .catch_unwind()
            .await
    };
    for number in cleanup.pulls {
        if forge.pull_state(&env.repo, number).await.ok() == Some(PullState::Open) {
            let _ = forge.close_issue(&env.repo, number, IssueKind::Pull).await;
        }
    }
    for number in cleanup.issues {
        let _ = forge.close_issue(&env.repo, number, IssueKind::Issue).await;
    }
    if work.exists() {
        for name in cleanup.branches {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&work)
                .args([
                    "-c",
                    "credential.helper=",
                    "push",
                    "-q",
                    "origin",
                    "--delete",
                ])
                .arg(&name)
                .env("GIT_ASKPASS", &env.askpass)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env(ASKPASS_USER_ENV, &env.user)
                .env(ASKPASS_TOKEN_ENV, env.token.expose())
                .output();
        }
    }
    if let Err(panic) = failure {
        std::panic::resume_unwind(panic);
    }
}

async fn approval_status(forge: &GiteaAdapter, repo: &Repo, sha: &str) -> Option<ChecksState> {
    forge
        .commit_checks(repo, sha)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == STATUS_CONTEXT)
        .map(|c| c.state)
}

#[expect(
    clippy::too_many_arguments,
    reason = "integration test scenario helper"
)]
async fn eval_pr(
    env: &Env,
    forge: &GiteaAdapter,
    key: &str,
    pull: u64,
    issue: u64,
    found: &Found,
    state_dir: &Path,
    trusted: &HashSet<String>,
    comments: &[gitoodo_core::model::Comment],
    at: i64,
) -> GateAction {
    evaluate(
        forge,
        &Request {
            key,
            repo: &env.repo,
            pull,
            issue,
            policy_file: Some(found),
            review: Some(true),
            review_pending: false,
            human_to: &env.user,
            locale: Locale::De,
            state_dir,
            trusted,
            issue_comments: comments,
            pull_facts: None,
            forge_approvals: None,
        },
        at,
    )
    .await
    .unwrap()
}

async fn merge_approved_pr(forge: &GiteaAdapter, repo: &Repo, pull: u64, issue: u64, head: String) {
    let mut style: Style = resolve_style(forge, repo, MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = std::time::Duration::ZERO;
    style.own_checks.push(STATUS_CONTEXT.to_owned());
    style.approved_head = Some(head);
    let mut clock = HeadClock::default();
    let merged = merge_with_style(
        forge,
        repo,
        pull,
        gitoodo_core::work_key::WorkItem::Issue(issue),
        &style,
        &mut clock,
    )
    .await
    .unwrap();
    assert!(
        matches!(merged, MergeOutcome::Merged { .. }),
        "expected PR #{pull} to merge, got {merged:?}"
    );
}

async fn run_scenario(
    env: &Env,
    forge: &GiteaAdapter,
    work: &Path,
    run: u64,
    cleanup: &mut Cleanup,
) {
    let base = format!("e2e-approvals-base-{run}");
    cleanup.branches.push(base.clone());

    let remote = format!("{}/{}.git", env.url, env.repo.full_name);
    env.git(
        work.parent().unwrap(),
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            &remote,
            work.to_str().unwrap(),
        ],
    );
    env.git(work, &["checkout", "-q", "-b", &base, "origin/dev"]);
    env.commit(work, FILE_PATH, POLICY_YAML, "e2e: add approval policy");
    env.git(work, &["push", "-q", "origin", &base]);

    let policy_file = forge
        .file_at(&env.repo, FILE_PATH, &base)
        .await
        .unwrap()
        .expect("policy file committed on base branch");
    let found = Found {
        branch: base.clone(),
        path: FILE_PATH.to_owned(),
        text: policy_file.content,
        sha: Some(policy_file.sha),
    };

    let state = tempfile::tempdir().unwrap();
    let trusted: HashSet<String> = [env.user.to_ascii_lowercase()].into_iter().collect();

    run_docs_auto_merge(
        env,
        forge,
        work,
        &base,
        &found,
        state.path(),
        &trusted,
        run,
        cleanup,
    )
    .await;
    run_protected_path_approval(
        env,
        forge,
        work,
        &base,
        &found,
        state.path(),
        &trusted,
        run,
        cleanup,
    )
    .await;
}

#[expect(
    clippy::too_many_arguments,
    reason = "integration test scenario helper"
)]
async fn run_docs_auto_merge(
    env: &Env,
    forge: &GiteaAdapter,
    work: &Path,
    base: &str,
    found: &Found,
    state_dir: &Path,
    trusted: &HashSet<String>,
    run: u64,
    cleanup: &mut Cleanup,
) {
    let docs_branch = format!("e2e-approvals-docs-{run}");
    cleanup.branches.push(docs_branch.clone());

    env.git(work, &["checkout", "-q", "-b", &docs_branch, base]);
    let docs_head = env.commit(
        work,
        &format!("docs/e2e-approvals-{run}.md"),
        "# E2E docs change\n",
        "docs: e2e approval test",
    );
    env.git(work, &["push", "-q", "origin", &docs_branch]);
    let docs_pr = forge
        .open_pull(
            &env.repo,
            &NewPull {
                title: format!("e2e: docs auto-merge ({run})"),
                body: "Testing approval policy seats: 0 (#2135).".into(),
                head: docs_branch,
                base: base.to_owned(),
            },
        )
        .await
        .unwrap();
    cleanup.pulls.push(docs_pr.number);

    let docs_action = evaluate(
        forge,
        &Request {
            key: &format!("e2e/{}#docs-{run}", env.repo.full_name),
            repo: &env.repo,
            pull: docs_pr.number,
            issue: 0,
            policy_file: Some(found),
            review: Some(true),
            review_pending: false,
            human_to: &env.user,
            locale: Locale::De,
            state_dir,
            trusted,
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        100,
    )
    .await
    .unwrap();
    assert_eq!(
        docs_action,
        GateAction::Proceed {
            pin_head: Some(docs_head.clone())
        }
    );
    assert_eq!(
        approval_status(forge, &env.repo, &docs_head).await,
        Some(ChecksState::Success)
    );
    let pr_comments = forge
        .list_comments(&env.repo, docs_pr.number, IssueKind::Pull)
        .await
        .unwrap();
    assert!(
        pr_comments.iter().any(|c| c.body.contains(NOTE_MARKER)),
        "expected policy explanation note on docs PR"
    );

    merge_approved_pr(forge, &env.repo, docs_pr.number, 0, docs_head).await;
    assert_eq!(
        forge.pull_state(&env.repo, docs_pr.number).await.unwrap(),
        PullState::Merged
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "integration test scenario helper"
)]
async fn run_protected_path_approval(
    env: &Env,
    forge: &GiteaAdapter,
    work: &Path,
    base: &str,
    found: &Found,
    state_dir: &Path,
    trusted: &HashSet<String>,
    run: u64,
    cleanup: &mut Cleanup,
) {
    let guarded_branch = format!("e2e-approvals-guarded-{run}");
    cleanup.branches.push(guarded_branch.clone());

    let issue = forge
        .create_issue(
            &env.repo,
            &NewIssue {
                title: format!("e2e: protected path approval ({run})"),
                body: "Linked issue for approval policy e2e (#2135).".into(),
                labels: Vec::new(),
                assignees: Vec::new(),
            },
        )
        .await
        .unwrap();
    cleanup.issues.push(issue.number);

    // Rebase base so fast-forward works cleanly after docs PR merged.
    env.git(work, &["fetch", "-q", "origin", base]);
    env.git(
        work,
        &[
            "checkout",
            "-q",
            "-b",
            &guarded_branch,
            &format!("origin/{base}"),
        ],
    );
    let guarded_head = env.commit(
        work,
        "AGENTS.md",
        &format!("# E2E protected change {run}\n"),
        "chore: touch protected AGENTS.md",
    );
    env.git(work, &["push", "-q", "origin", &guarded_branch]);
    let guarded_pr = forge
        .open_pull(
            &env.repo,
            &NewPull {
                title: format!("e2e: protected path ({run})"),
                body: format!("Closes #{} (#2135).", issue.number),
                head: guarded_branch,
                base: base.to_owned(),
            },
        )
        .await
        .unwrap();
    cleanup.pulls.push(guarded_pr.number);

    let key = format!("e2e/{}#guarded-{run}", env.repo.full_name);
    let wait_action = eval_pr(
        env,
        forge,
        &key,
        guarded_pr.number,
        issue.number,
        found,
        state_dir,
        trusted,
        &[],
        200,
    )
    .await;
    let ask = match wait_action {
        GateAction::Wait { ask: Some(ask) } => Some(ask),
        other => {
            assert!(
                matches!(other, GateAction::Wait { ask: Some(_) }),
                "expected Wait with approval question on protected path, got {other:?}"
            );
            None
        }
    }
    .expect("approval question");
    assert_eq!(
        approval_status(forge, &env.repo, &guarded_head).await,
        Some(ChecksState::Pending)
    );

    // Post the question block on the issue (as the dispatcher does) and verify it parses as an
    // open `kind="approval"` card for "Fragen an mich".
    forge
        .post_comment(&env.repo, issue.number, IssueKind::Issue, &ask.body)
        .await
        .unwrap();
    let before_answer = forge
        .list_comments(&env.repo, issue.number, IssueKind::Issue)
        .await
        .unwrap();
    let open_blocks: Vec<_> = before_answer
        .iter()
        .flat_map(|c| parse_questions(&c.body))
        .filter(|b| b.kind == BlockKind::Approval && b.id == ask.id)
        .collect();
    assert_eq!(
        open_blocks.len(),
        1,
        "protected PR must show an open approval question block on the issue"
    );

    // Human answers "1 yes" through "Fragen an mich".
    let answer = format!("<!-- gitoodo:answer v2 id=\"{}\" -->\n1 yes", ask.id);
    forge
        .post_comment(&env.repo, issue.number, IssueKind::Issue, &answer)
        .await
        .unwrap();
    let after_answer = forge
        .list_comments(&env.repo, issue.number, IssueKind::Issue)
        .await
        .unwrap();

    let approved_action = eval_pr(
        env,
        forge,
        &key,
        guarded_pr.number,
        issue.number,
        found,
        state_dir,
        trusted,
        &after_answer,
        230,
    )
    .await;
    assert_eq!(
        approved_action,
        GateAction::Proceed {
            pin_head: Some(guarded_head.clone())
        }
    );
    assert_eq!(
        approval_status(forge, &env.repo, &guarded_head).await,
        Some(ChecksState::Success)
    );

    merge_approved_pr(
        forge,
        &env.repo,
        guarded_pr.number,
        issue.number,
        guarded_head,
    )
    .await;
}
