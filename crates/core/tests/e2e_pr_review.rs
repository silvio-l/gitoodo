//! Against a real Forgejo (#2134): Gitoodo's own pull request review with the product's code end to
//! end (`pr_review::job::run`: status check, checkout of the head, review, line comment, summary,
//! record), with a scripted reviewer in place of the agent that reads the review checkout like an
//! agent would. A pull request with a built-in defect gets an "important" finding on the right
//! line and a red `gitoodo/review`; the finding goes to the worker as a review feedback round; the
//! worker's fix is pushed, the review resolves the finding itself and the check turns green; a
//! push that leaves the diff's content as it is runs no review.
//!
//! Ignored by default; see `docs/e2e-forge.md`. Works in the test repo (`GITOODO_E2E_REPO`,
//! default `silvio/gitoodo-e2e`) on a base branch and a branch of its own, never on
//! `dev`; both branches are deleted and the pull request is closed at the end.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "ignored integration test against a real forge"
)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use async_trait::async_trait;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::review::ReviewKind;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::model::{ChecksState, IssueKind, NewPull, PullState, Repo};
use gitoodo_core::pr_review::job::{self, Done, Request};
use gitoodo_core::pr_review::run::Reviewer;
use gitoodo_core::pr_review::store::{self, Gate};
use gitoodo_core::pr_review::{Mode, STATUS_CONTEXT, Settings, Severity, publish};
use gitoodo_core::pr_review::{ledger, rerun};
use gitoodo_core::review_feedback::{self, Note, Step};
use gitoodo_core::secrets::Token;
use gitoodo_core::triage::agent::{CallError, Reply, Usage};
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

    fn commit(&self, dir: &Path, name: &str, text: &str, message: &str) -> String {
        std::fs::write(dir.join(name), text).unwrap();
        self.git(dir, &["add", name]);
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

/// The defect the pull request brings, on line 3 of the file.
const BUGGY: &str =
    "fn last(items: &[u8]) -> u8 {\n    // the last item\n    items[items.len() - 1]\n}\n";
const FIXED: &str =
    "fn last(items: &[u8]) -> Option<u8> {\n    // the last item\n    items.last().copied()\n}\n";

/// A reviewer that reads the review checkout: it reports the defect while the file has it, and
/// every check confirms what it is asked about.
struct Reading {
    file: String,
}

#[async_trait]
impl Reviewer for Reading {
    fn installed(&self, _kind: AgentKind) -> bool {
        true
    }

    async fn ask(
        &self,
        _kind: AgentKind,
        _model: &str,
        dir: &Path,
        (_system, user): (&str, &str),
        _wait: Duration,
    ) -> Result<Reply, CallError> {
        let text = if user.contains("Your task is to refute it") {
            r#"{"verdict":"confirmed","severity":"important","reason":"items.len() - 1 underflows on an empty slice"}"#.to_owned()
        } else {
            let code = std::fs::read_to_string(dir.join(&self.file)).unwrap_or_default();
            if code.contains("items.len() - 1") {
                format!(
                    r#"[{{"path":"{}","line":3,"severity":"important","title":"Leere Liste lässt den Index unterlaufen","detail":"An empty slice makes `items.len() - 1` underflow."}}]"#,
                    self.file
                )
            } else {
                "[]".to_owned()
            }
        };
        Ok(Reply {
            text,
            usage: Usage::default(),
        })
    }
}

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn a_defect_is_found_handed_over_fixed_and_resolved() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((env, forge)) = setup(tmp.path()).await else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let base = format!("e2e-pr-review-base-{run}");
    let branch = format!("e2e-pr-review-{run}");
    let work = tmp.path().join("work");
    let mut pull = None;
    let failure = {
        use futures_util::FutureExt as _;
        std::panic::AssertUnwindSafe(review(&env, &forge, &work, (&base, &branch), &mut pull))
            .catch_unwind()
            .await
    };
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

async fn review_state(forge: &GiteaAdapter, repo: &Repo, sha: &str) -> Option<ChecksState> {
    forge
        .commit_checks(repo, sha)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == STATUS_CONTEXT)
        .map(|c| c.state)
}

/// One pull request under review: what `job::run` needs for it.
struct Case<'a> {
    env: &'a Env,
    forge: &'a GiteaAdapter,
    work: &'a Path,
    remote: String,
    branch: &'a str,
    file: String,
    number: u64,
    key: String,
    state: tempfile::TempDir,
    settings: Settings,
}

impl Case<'_> {
    /// The review of `head`, as the dispatcher runs it.
    async fn run(&self, head: &str) -> (store::Record, Done) {
        let reviewer = Reading {
            file: self.file.clone(),
        };
        let req = Request {
            key: &self.key,
            repo: &self.env.repo,
            pull: self.number,
            title: "Letztes Element lesen",
            body: "",
            clone: self.work,
            url: &self.remote,
            branch: self.branch,
            head,
            credentials: (&self.env.user, &self.env.token, &self.env.askpass),
            settings: &self.settings,
            kind: AgentKind::ClaudeCode,
            model: "",
            locale: Locale::De,
            state_dir: self.state.path(),
            max_parallel: 2,
        };
        job::run(self.forge, &reviewer, &req, 100).await
    }

    async fn conversation(&self) -> Vec<gitoodo_core::model::Comment> {
        self.forge
            .list_comments(&self.env.repo, self.number, IssueKind::Pull)
            .await
            .unwrap()
    }
}

async fn review(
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
    let file = format!("e2e-pr-review-{branch}.rs");
    let head = env.commit(work, &file, BUGGY, "e2e: last item");
    env.git(work, &["push", "-q", "origin", branch]);
    let opened = forge
        .open_pull(
            &env.repo,
            &NewPull {
                title: format!("e2e: pull request review {branch}"),
                body: "Gitoodo's own review before the merge (#2134).".into(),
                head: branch.to_owned(),
                base: base.to_owned(),
            },
        )
        .await
        .unwrap();
    *pull = Some(opened.number);
    let case = Case {
        env,
        forge,
        work,
        remote,
        branch,
        key: format!("e2e/{}#{}", env.repo.full_name, opened.number),
        file,
        number: opened.number,
        state: tempfile::tempdir().unwrap(),
        settings: Settings {
            mode: Mode::Require,
            ..Settings::default()
        },
    };
    found_and_handed_over(&case, &head).await;
    fixed_and_resolved(&case).await;
}

/// The defect: one important finding on line 3, a line comment there, a red check, one summary;
/// it goes to the worker as a review feedback round through the line comment's thread.
async fn found_and_handed_over(case: &Case<'_>, head: &str) {
    let (env, forge, number) = (case.env, case.forge, case.number);
    let (record, done) = case.run(head).await;
    assert_eq!(done, Done::Reviewed);
    assert_eq!(record.findings.len(), 1, "{:?}", record.findings);
    let finding = &record.findings[0];
    assert_eq!(finding.severity, Severity::Important);
    assert_eq!(
        (finding.path.as_str(), finding.line),
        (case.file.as_str(), Some(3))
    );
    assert!(finding.inline, "the finding sits on its line");
    assert_eq!(
        review_state(forge, &env.repo, head).await,
        Some(ChecksState::Failure)
    );
    let items = forge.review_feedback(&env.repo, number).await.unwrap();
    let line = items
        .iter()
        .find(|i| i.kind == ReviewKind::Line && i.body.contains(&finding.id))
        .expect("the line comment is on the forge");
    assert_eq!(
        (line.path.as_deref(), line.line),
        (Some(case.file.as_str()), Some(3))
    );
    assert!(line.body.contains("**Wichtig**"));
    assert!(
        case.conversation()
            .await
            .iter()
            .any(|c| c.body.contains("Gitoodo-Prüfung") && c.body.contains("1 Befund(e)")),
        "the summary is on the conversation"
    );
    assert_eq!(
        store::gate(
            Some(&record),
            (number, head),
            Mode::Require,
            store::Now::default(),
            (100, 0)
        ),
        Gate::HandOver
    );
    let handed = publish::worker_items(
        &record.to_hand_over(),
        &items,
        (&env.user, &record.summary_url),
        Locale::De,
        time::OffsetDateTime::now_utc(),
    );
    assert_eq!(handed.len(), 1);
    assert_eq!(
        handed[0].id, line.id,
        "the worker answers in the comment's thread"
    );
    let note = Note {
        pull: number,
        at: 1,
        ..Note::default()
    };
    assert_eq!(
        review_feedback::hand_over(note, handed, 2).1,
        Step::Round { round: 1 }
    );
}

/// The worker's fix: the review resolves its finding, the check turns green and must-pass merges;
/// a push that leaves the diff's content as it is runs no review.
async fn fixed_and_resolved(case: &Case<'_>) {
    let (env, forge, number, work) = (case.env, case.forge, case.number, case.work);
    let fixed = env.commit(work, &case.file, FIXED, "e2e: no underflow");
    env.git(work, &["push", "-q", "origin", case.branch]);
    let (record, done) = case.run(&fixed).await;
    assert_eq!(done, Done::Reviewed);
    assert!(record.findings.is_empty(), "{:?}", record.findings);
    assert_eq!(
        review_state(forge, &env.repo, &fixed).await,
        Some(ChecksState::Success)
    );
    assert!(record.passed(&fixed));
    assert_eq!(
        store::gate(
            Some(&record),
            (number, &fixed),
            Mode::Require,
            store::Now::default(),
            (100, 0)
        ),
        Gate::Pass
    );
    let conversation = case.conversation().await;
    let summaries: Vec<_> = conversation
        .iter()
        .filter(|c| c.body.contains("Gitoodo-Prüfung ·"))
        .collect();
    assert_eq!(
        summaries.len(),
        1,
        "one summary, edited by the second review"
    );
    assert!(summaries[0].body.contains("Keine Befunde"));
    assert!(summaries[0].body.contains("Im neuen Stand behoben"));
    env.git(
        work,
        &[
            "commit",
            "-q",
            "--amend",
            "-m",
            "e2e: no underflow (reworded)",
        ],
    );
    let reworded = env.git(work, &["rev-parse", "HEAD"]);
    env.git(work, &["push", "-q", "-f", "origin", case.branch]);
    let (record, done) = case.run(&reworded).await;
    assert_eq!(done, Done::Unchanged);
    assert!(record.passed(&reworded));
    assert_eq!(
        review_state(forge, &env.repo, &reworded).await,
        Some(ChecksState::Success)
    );
    // #2386: a forced run reviews the unchanged diff again, once per head, and the summary names
    // what it used.
    let state = case.state.path();
    assert_eq!(
        rerun::grant(state, &case.key, (number, &reworded), 100).unwrap(),
        rerun::Grant::Granted
    );
    let (record, done) = case.run(&reworded).await;
    assert_eq!(done, Done::Reviewed);
    assert!(record.last.as_ref().is_some_and(|u| u.forced));
    assert_eq!(
        rerun::grant(state, &case.key, (number, &reworded), 101).unwrap(),
        rerun::Grant::Used
    );
    let (_, done) = case.run(&reworded).await;
    assert_eq!(done, Done::Unchanged, "the forced run was used");
    assert_eq!(
        ledger::load(state).len(),
        3,
        "every run that called the agent"
    );
    let summary = case
        .conversation()
        .await
        .into_iter()
        .find(|c| c.body.contains("Gitoodo-Prüfung"))
        .unwrap();
    assert!(summary.body.contains("Diese Prüfung:"));
    assert!(summary.body.contains("Auf Wunsch erneut gestartet."));
}
