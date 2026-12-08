//! Against a real Forgejo (#1565, #1574): the leased replace of a rebased branch and the close of
//! an issue the base already does, with the product's own push and close code. Ignored by
//! default; see `docs/e2e-forge.md`. Works in the test repo (`GITOODO_E2E_REPO`, default
//! `silvio/gitoodo-e2e`) on its own branches, issue and pull requests named after the
//! run, never on the base; everything it made is closed or deleted at the end.
//!
//! - Lease: a pushed branch, rebased (rewritten) here, replaces the forge's under the lease of the
//!   head it last saw; once someone else pushed on top, the next leased replace is refused, the
//!   forge keeps their commit, and `may_replace_rebased` no longer allows a replace.
//! - Obsolete: a commit that is not on the base leaves the issue open and writes nothing; the
//!   base's head closes it with the note, closes the pull request from Gitoodo's branch for it
//!   and leaves a person's pull request for the same issue open.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::{IssueKind, NewIssue, NewPull, Repo};
use gitoodo_core::resolver_close::{NotClosed, Obsolete, close_obsolete};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{
    ASKPASS_TOKEN_ENV, ASKPASS_USER_ENV, forge_branch_head, may_replace_rebased,
    push_assigned_branch, push_branch_leased,
};

const PREFIX: &str = "e2e-obsolete";

struct Env {
    url: String,
    token: Token,
    user: String,
    repo: Repo,
    askpass: PathBuf,
}

impl Env {
    fn remote(&self) -> String {
        format!("{}/{}.git", self.url, self.repo.full_name)
    }

    fn creds(&self) -> (&str, &Token, &Path) {
        (&self.user, &self.token, &self.askpass)
    }

    /// Plain git for the test's own setup, authenticated like the product (askpass, token in
    /// the environment only).
    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=e2e",
                "-c",
                "user.email=e2e@example.invalid",
            ])
            .args(["-c", "credential.helper="])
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

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn a_rebased_branch_replaces_under_a_lease_and_an_obsolete_issue_closes() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((env, forge)) = setup(tmp.path()).await else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut branches: Vec<String> = Vec::new();
    let mut opened: Vec<(u64, IssueKind)> = Vec::new();
    let failure = {
        use futures_util::FutureExt as _;
        std::panic::AssertUnwindSafe(async {
            lease(&env, tmp.path(), run, &mut branches).await;
            obsolete(&env, &forge, tmp.path(), run, &mut branches, &mut opened).await;
        })
        .catch_unwind()
        .await
    };
    // Cleanup, also after a failed check.
    let work = tmp.path().join("work");
    for (number, kind) in &opened {
        let _ = forge.close_issue(&env.repo, *number, *kind).await;
    }
    for branch in &branches {
        if work.exists() {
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
                .arg(branch)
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

async fn lease(env: &Env, tmp: &Path, run: u64, branches: &mut Vec<String>) {
    let work = tmp.join("work");
    env.git(
        tmp,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            &env.remote(),
            work.to_str().unwrap(),
        ],
    );
    let branch = format!("e2e-lease-{run}");
    env.git(&work, &["checkout", "-q", "-b", &branch, "origin/dev"]);
    let first = env.commit(
        &work,
        &format!("e2e-lease-{run}.txt"),
        "one\n",
        "e2e: first",
    );
    push_assigned_branch(
        &work,
        &env.remote(),
        &branch,
        &env.user,
        &env.token,
        &env.askpass,
    )
    .await
    .expect("first push");
    branches.push(branch.clone());
    env.git(&work, &["fetch", "-q", "origin", &branch]);
    let known = env.git(&work, &["rev-parse", "FETCH_HEAD"]);
    assert_eq!(known, first);
    // Rebased here: a rewritten commit that lacks the forge's head.
    env.git(
        &work,
        &["commit", "-q", "--amend", "-m", "e2e: first, rebased"],
    );
    let rebased = env.git(&work, &["rev-parse", "HEAD"]);
    let forge_head = forge_branch_head(&env.remote(), &branch, env.creds())
        .await
        .unwrap()
        .unwrap();
    let base_head = env.git(&work, &["rev-parse", "origin/dev"]);
    assert!(may_replace_rebased(&work, &rebased, &forge_head, Some(&known), &base_head).await);
    push_branch_leased(&work, &env.remote(), &branch, &forge_head, env.creds())
        .await
        .expect("leased replace of an unchanged forge head");
    let now = forge_branch_head(&env.remote(), &branch, env.creds())
        .await
        .unwrap();
    assert_eq!(
        now.as_deref(),
        Some(rebased.as_str()),
        "the rebased branch replaced it"
    );
    eprintln!("lease: {first} replaced by {rebased}");
    // Someone else pushes on top from another clone.
    let other = tmp.join("other");
    env.git(
        tmp,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "-b",
            &branch,
            &env.remote(),
            other.to_str().unwrap(),
        ],
    );
    let theirs = env.commit(
        &other,
        &format!("e2e-other-{run}.txt"),
        "x\n",
        "e2e: someone else",
    );
    env.git(&other, &["push", "-q", "origin", &branch]);
    // Rebased again here, still leasing the head seen before: refused, theirs stays.
    env.git(
        &work,
        &["commit", "-q", "--amend", "-m", "e2e: rebased again"],
    );
    let again = push_branch_leased(&work, &env.remote(), &branch, &rebased, env.creds()).await;
    assert!(again.is_err(), "a moved forge head refuses the lease");
    let now = forge_branch_head(&env.remote(), &branch, env.creds())
        .await
        .unwrap();
    assert_eq!(
        now.as_deref(),
        Some(theirs.as_str()),
        "their commit is kept"
    );
    let head = env.git(&work, &["rev-parse", "HEAD"]);
    assert!(!may_replace_rebased(&work, &head, &theirs, Some(&rebased), &base_head).await);
    eprintln!("lease: refused over {theirs}, kept");
}

async fn obsolete(
    env: &Env,
    forge: &GiteaAdapter,
    tmp: &Path,
    run: u64,
    branches: &mut Vec<String>,
    opened: &mut Vec<(u64, IssueKind)>,
) {
    let work = tmp.join("work");
    let issue = forge
        .create_issue(
            &env.repo,
            &NewIssue {
                title: format!("e2e obsolete close {run}"),
                body: "Throwaway issue of e2e_obsolete_lease; closed by the test.".into(),
                labels: Vec::new(),
                assignees: Vec::new(),
            },
        )
        .await
        .expect("create issue");
    let number = issue.number;
    opened.push((number, IssueKind::Issue));
    // Gitoodo's branch for it and a person's (the lease branch), each with a pull request.
    let own = format!("{PREFIX}/{number}-e2e");
    env.git(&work, &["checkout", "-q", "-b", &own, "origin/dev"]);
    env.commit(&work, &format!("e2e-own-{run}.txt"), "own\n", "e2e: own");
    env.git(&work, &["push", "-q", "origin", &own]);
    branches.push(own.clone());
    let person = branches[0].clone();
    let mut pulls = Vec::new();
    for head in [&own, &person] {
        let pull = forge
            .open_pull(
                &env.repo,
                &NewPull {
                    title: format!("e2e {head}"),
                    body: format!("Closes #{number}"),
                    head: head.clone(),
                    base: "dev".into(),
                },
            )
            .await
            .expect("open pull");
        opened.push((pull.number, IssueKind::Pull));
        pulls.push(pull.number);
    }
    let marker = format!("<!-- e2e-obsolete {run} -->");
    let note = format!("e2e: the base already does this. {marker}");
    // A commit that is not on the base: nothing written, the issue stays open.
    let elsewhere = env.git(&work, &["rev-parse", "HEAD"]);
    let got = close_obsolete(
        forge,
        &env.repo,
        &Obsolete {
            number,
            branch_prefix: PREFIX,
            base: "dev",
            commit: &elsewhere,
            note: &note,
            marker: &marker,
        },
    )
    .await;
    assert!(matches!(got, Err(NotClosed::Unconfirmed(_))), "{got:?}");
    assert!(
        forge
            .get_issue(&env.repo, number, IssueKind::Issue)
            .await
            .unwrap()
            .open
    );
    let comments = forge
        .list_comments(&env.repo, number, IssueKind::Issue)
        .await
        .unwrap();
    assert!(!comments.iter().any(|c| c.body.contains(&marker)));
    // The base's own head: closed with the note, Gitoodo's pull closed, the person's kept.
    let base_head = forge.branch_head(&env.repo, "dev").await.unwrap().unwrap();
    let closed = close_obsolete(
        forge,
        &env.repo,
        &Obsolete {
            number,
            branch_prefix: PREFIX,
            base: "dev",
            commit: &base_head,
            note: &note,
            marker: &marker,
        },
    )
    .await
    .expect("close an obsolete issue");
    assert_eq!(closed, vec![pulls[0]]);
    assert!(
        !forge
            .get_issue(&env.repo, number, IssueKind::Issue)
            .await
            .unwrap()
            .open
    );
    let comments = forge
        .list_comments(&env.repo, number, IssueKind::Issue)
        .await
        .unwrap();
    assert_eq!(
        comments.iter().filter(|c| c.body.contains(&marker)).count(),
        1
    );
    assert!(
        !forge
            .get_issue(&env.repo, pulls[0], IssueKind::Pull)
            .await
            .unwrap()
            .open
    );
    assert!(
        forge
            .get_issue(&env.repo, pulls[1], IssueKind::Pull)
            .await
            .unwrap()
            .open
    );
    eprintln!(
        "obsolete: #{number} closed by {base_head}, pull #{} closed, #{} kept",
        pulls[0], pulls[1]
    );
}
