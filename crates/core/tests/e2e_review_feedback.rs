//! Against a real Forgejo (#1567): a review with two line comments on a pull request is read as
//! review feedback, starts one round, a new push follows, the answers land on the pull request,
//! Gitoodo's own answers start no further round, and the pull request merges after the approval.
//! Ignored by default; see `docs/e2e-forge.md`. Works in the test repo (`GITOODO_E2E_REPO`,
//! default `silvio/gitoodo-e2e`) on a base branch and a branch of its own, never on
//! `dev`; both branches are deleted at the end.
//!
//! The pull request's author cannot ask for changes on it or approve it. With a second account's
//! token in `GITOODO_E2E_REVIEWER_TOKEN` (write access on the test repo) that account asks for
//! changes and approves; without it the run's own account reviews with comments only and the
//! merge follows without an approval.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "ignored integration test against a real forge"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::review::ReviewKind;
use gitoodo_core::model::{IssueKind, MergeMethod, NewPull, PullState, Repo};
use gitoodo_core::orchestration::intake::trusted_on_forge;
use gitoodo_core::review_feedback::{self, Note, Step};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{ASKPASS_TOKEN_ENV, ASKPASS_USER_ENV};

struct Env {
    url: String,
    token: Token,
    reviewer: Option<Token>,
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

    fn commit(&self, dir: &Path, name: &str, text: &str, message: &str) -> String {
        std::fs::write(dir.join(name), text).unwrap();
        self.git(dir, &["add", name]);
        self.git(dir, &["commit", "-q", "-m", message]);
        self.git(dir, &["rev-parse", "HEAD"])
    }

    /// A review on pull request `pull` by the reviewer (or the run's account).
    async fn review(&self, pull: u64, payload: serde_json::Value) -> String {
        let token = self.reviewer.as_ref().unwrap_or(&self.token);
        let reply = reqwest::Client::new()
            .post(format!(
                "{}/api/v1/repos/{}/pulls/{pull}/reviews",
                self.url, self.repo.full_name
            ))
            .header("Authorization", format!("token {}", token.expose()))
            .json(&payload)
            .send()
            .await
            .unwrap();
        let status = reply.status();
        let body: serde_json::Value = reply.json().await.unwrap_or_default();
        assert!(status.is_success(), "review refused: {status}");
        body["user"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

async fn setup(tmp: &Path) -> Option<(Env, GiteaAdapter)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    let reviewer = std::env::var("GITOODO_E2E_REVIEWER_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .map(Token::new);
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
            reviewer,
            user,
            repo,
            askpass,
        },
        forge,
    ))
}

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn a_review_with_two_line_comments_goes_round_and_merges() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((env, forge)) = setup(tmp.path()).await else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let base = format!("e2e-review-base-{run}");
    let branch = format!("e2e-review-{run}");
    let work = tmp.path().join("work");
    let mut pull = None;
    let failure = {
        use futures_util::FutureExt as _;
        std::panic::AssertUnwindSafe(rounds(&env, &forge, &work, (&base, &branch), &mut pull))
            .catch_unwind()
            .await
    };
    // Cleanup, also after a failed check.
    if let Some(number) = pull
        && forge.pull_state(&env.repo, number).await.ok() == Some(PullState::Open)
    {
        let _ = forge.close_issue(&env.repo, number, IssueKind::Pull).await;
    }
    if work.exists() {
        for name in [&branch, &base] {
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
                .arg(name)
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

async fn rounds(
    env: &Env,
    forge: &GiteaAdapter,
    work: &Path,
    (base, branch): (&str, &str),
    pull: &mut Option<u64>,
) {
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
    env.git(work, &["checkout", "-q", "-b", base, "origin/dev"]);
    env.git(work, &["push", "-q", "origin", base]);
    env.git(work, &["checkout", "-q", "-b", branch]);
    let file = format!("e2e-review-{branch}.txt");
    env.commit(work, &file, "one\ntwo\nthree\n", "e2e: first");
    env.git(work, &["push", "-q", "origin", branch]);
    let opened = forge
        .open_pull(
            &env.repo,
            &NewPull {
                title: format!("e2e: review feedback {branch}"),
                body: "Review feedback round trip (#1567).".into(),
                head: branch.to_owned(),
                base: base.to_owned(),
            },
        )
        .await
        .unwrap();
    let number = opened.number;
    *pull = Some(number);

    // The review: changes requested (or comments only) with two line comments.
    let event = if env.reviewer.is_some() {
        "REQUEST_CHANGES"
    } else {
        "COMMENT"
    };
    let reviewer = env
        .review(
            number,
            serde_json::json!({
                "event": event,
                "body": "Two things, please.",
                "comments": [
                    {"path": file, "body": "Write `one` in capitals.", "new_position": 1},
                    {"path": file, "body": "End with a fourth line.", "new_position": 3}
                ]
            }),
        )
        .await;

    // The dispatcher's look: trusted line comments start round 1.
    let items = forge.review_feedback(&env.repo, number).await.unwrap();
    let mut trusted = std::collections::BTreeSet::new();
    for item in &items {
        if trusted_on_forge(forge, &env.repo, &item.author).await {
            trusted.insert(item.author.clone());
        }
    }
    assert!(trusted.contains(&reviewer), "the reviewer has write access");
    let sorted = review_feedback::sort(&items, None, 0, &|login| trusted.contains(login));
    let note = Note {
        pull: number,
        at: 1,
        ..Note::default()
    };
    let (note, step) = review_feedback::advance(note, sorted, 2);
    assert_eq!(step, Step::Round { round: 1 });
    let lines: Vec<_> = note
        .open
        .iter()
        .filter(|i| i.kind == ReviewKind::Line)
        .collect();
    assert_eq!(lines.len(), 2, "both line comments: {:?}", note.open);
    assert!(
        lines
            .iter()
            .all(|i| i.path.as_deref() == Some(file.as_str()))
    );
    let mut at: Vec<u64> = lines.iter().filter_map(|i| i.line).collect();
    at.sort_unstable();
    assert_eq!(at, [1, 3]);
    let state = tempfile::tempdir().unwrap();
    let key = format!("e2e/{}#{number}", env.repo.full_name);
    review_feedback::put(state.path(), &key, note.clone()).unwrap();

    // The worker's next push and its answers.
    let head = env.commit(work, &file, "ONE\ntwo\nthree\nfour\n", "e2e: review");
    env.git(work, &["push", "-q", "origin", branch]);
    let replies: Vec<review_feedback::Reply> = note
        .open
        .iter()
        .map(|i| review_feedback::Reply {
            id: i.id.clone(),
            text: format!("Done in {}.", &head[..7]),
            done: true,
        })
        .collect();
    let posted = review_feedback::post(forge, &env.repo, number, (state.path(), &key), &replies, 3)
        .await
        .unwrap();
    assert_eq!(posted.answered, note.open.len());
    assert!(posted.failed.is_empty() && posted.unknown.is_empty());
    let conversation = forge
        .list_comments(&env.repo, number, IssueKind::Pull)
        .await
        .unwrap();
    let answers = conversation
        .iter()
        .filter(|c| c.body.contains(&format!("Done in {}", &head[..7])))
        .count();
    assert_eq!(answers, note.open.len(), "one answer per point");

    // Gitoodo's own answers start no further round.
    let items = forge.review_feedback(&env.repo, number).await.unwrap();
    let stored = review_feedback::get(state.path(), &key).unwrap();
    let again = review_feedback::sort(&items, Some(&stored), 0, &|login| trusted.contains(login));
    assert!(again.fresh.is_empty(), "no new round: {:?}", again.fresh);

    // Merge after the approval.
    if env.reviewer.is_some() {
        env.review(
            number,
            serde_json::json!({"event": "APPROVED", "body": "Thanks."}),
        )
        .await;
    }
    let mut merged = false;
    for _ in 0..10 {
        if forge
            .merge_pull(&env.repo, number, MergeMethod::FastForward, Some(&head))
            .await
            .is_ok()
        {
            merged = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
    assert!(merged, "the pull request merges after the review");
    assert_eq!(
        forge.pull_state(&env.repo, number).await.unwrap(),
        PullState::Merged
    );
}
