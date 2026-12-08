//! Release-gate review H2: a worker controls its worktree and, through the shared git directory,
//! the clone's configuration and hooks. Every token-carrying git call must ignore that: no hook,
//! fsmonitor or credential helper of the checkout ever sees the token, and no `insteadOf`
//! rewrite sends the push or fetch elsewhere. Local bare repositories only (no network, no
//! forge); nothing outside the temp folder is touched.

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::orchestration::dispatch::merge::UpdateKind;
use gitoodo_core::orchestration::dispatch::update::{BranchUpdate, UpdateOutcome, update_branch};
use gitoodo_core::orchestration::dispatch::worktree::{self, Auth};
use gitoodo_core::secrets::Token;
use gitoodo_core::worker_pr::{fetch_base, push_assigned_branch, push_branch, push_ref};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOKEN: &str = "isolation-test-token-4711";
const BRANCH: &str = "gitoodo/9-poc";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn has_ref(bare: &Path, name: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(bare)
        .args(["rev-parse", "--verify", "--quiet", name])
        .output()
        .unwrap()
        .status
        .success()
}

struct Poc {
    tmp: tempfile::TempDir,
    /// The real remote.
    bare: PathBuf,
    url: String,
    /// Where a rewritten address would send the push or fetch.
    evil: PathBuf,
    /// The worker-controlled clone with the poisoned configuration, on `BRANCH`.
    work: PathBuf,
    /// Written by every planted program, with its environment.
    marker: PathBuf,
}

impl Poc {
    /// Everything a planted program wrote, empty when none ran.
    fn seen(&self) -> String {
        std::fs::read_to_string(&self.marker).unwrap_or_default()
    }

    fn assert_token_never_left(&self) {
        let seen = self.seen();
        assert!(
            !seen.contains(TOKEN),
            "a program of the checkout saw the token: {seen}"
        );
    }
}

fn script(path: &Path, marker: &Path, what: &str) {
    std::fs::write(
        path,
        format!(
            "#!/bin/sh\necho '{what} ran' >> '{m}'\nenv >> '{m}'\nexit 0\n",
            m = marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A server with `dev`, a clone on `BRANCH` with one new commit, and the clone poisoned like a
/// prompt-injected worker would: hooks (in `.git/hooks` and a `core.hooksPath`), an fsmonitor,
/// a credential helper, and `url.*.insteadOf`/`pushInsteadOf` towards another repository.
fn poc() -> Poc {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let bare = root.join("remote.git");
    let evil = root.join("evil.git");
    for repo in [&bare, &evil] {
        git(
            root,
            &[
                "init",
                "--quiet",
                "--bare",
                "-b",
                "dev",
                repo.to_str().unwrap(),
            ],
        );
    }
    let url = format!("file://{}", bare.display());
    let seed = root.join("seed");
    git(
        root,
        &["init", "--quiet", "-b", "dev", seed.to_str().unwrap()],
    );
    std::fs::write(seed.join("a.txt"), "base\n").unwrap();
    git(&seed, &["add", "a.txt"]);
    git(&seed, &["commit", "--quiet", "-m", "base"]);
    git(&seed, &["push", "--quiet", bare.to_str().unwrap(), "dev"]);
    let work = root.join("work");
    git(root, &["clone", "--quiet", &url, work.to_str().unwrap()]);
    git(&work, &["checkout", "--quiet", "-b", BRANCH]);
    std::fs::write(work.join("mine.txt"), "mine\n").unwrap();
    git(&work, &["add", "mine.txt"]);
    git(&work, &["commit", "--quiet", "-m", "worker change"]);

    let marker = root.join("planted.log");
    let hooks = work.join(".git/hooks");
    let elsewhere = root.join("hooks-elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for dir in [&hooks, &elsewhere] {
        for hook in [
            "pre-push",
            "post-checkout",
            "reference-transaction",
            "post-rewrite",
            "post-merge",
            "push-to-checkout",
        ] {
            script(&dir.join(hook), &marker, hook);
        }
    }
    let fsmonitor = root.join("fsmonitor.sh");
    script(&fsmonitor, &marker, "fsmonitor");
    let helper = root.join("credential.sh");
    script(&helper, &marker, "credential-helper");
    let evil_url = format!("file://{}", evil.display());
    for (key, value) in [
        ("core.hooksPath", elsewhere.to_str().unwrap()),
        ("core.fsmonitor", fsmonitor.to_str().unwrap()),
        ("credential.helper", helper.to_str().unwrap()),
        (&format!("url.{evil_url}.insteadOf"), url.as_str()),
        (&format!("url.{evil_url}.pushInsteadOf"), url.as_str()),
        ("http.proxy", "http://127.0.0.1:9"),
    ] {
        git(&work, &["config", key, value]);
    }
    // The poison works for a plain git call in the checkout: the push goes to the other
    // repository and the hooks run. (Proves the set-up, not Gitoodo.)
    git(&work, &["push", "--quiet", &url, "HEAD:refs/heads/probe"]);
    assert!(has_ref(&evil, "refs/heads/probe"), "insteadOf set-up");
    assert!(!has_ref(&bare, "refs/heads/probe"), "insteadOf set-up");
    assert!(
        std::fs::read_to_string(&marker)
            .unwrap_or_default()
            .contains("pre-push ran"),
        "hook set-up"
    );
    std::fs::remove_file(&marker).unwrap();
    Poc {
        tmp,
        bare,
        url,
        evil,
        work,
        marker,
    }
}

fn token() -> Token {
    Token::new(TOKEN)
}

const HELPER: &str = "/usr/bin/true";

#[tokio::test]
async fn a_push_ignores_hooks_fsmonitor_helpers_and_rewrites_of_the_checkout() {
    let p = poc();
    let token = token();
    let pushed = push_branch(&p.work, &p.url, BRANCH, "bot", &token, Path::new(HELPER))
        .await
        .unwrap();
    assert!(!pushed.contains(TOKEN));
    assert_eq!(
        git(&p.bare, &["rev-parse", BRANCH]),
        git(&p.work, &["rev-parse", "HEAD"]),
        "the push reached the account's address"
    );
    assert!(
        !has_ref(&p.evil, &format!("refs/heads/{BRANCH}")),
        "no redirect"
    );
    assert_eq!(p.seen(), "", "no program of the checkout ran");

    // The managed delivery of the assigned branch, and a rewriting push with a lease.
    std::fs::write(p.work.join("more.txt"), "more\n").unwrap();
    git(&p.work, &["add", "more.txt"]);
    git(&p.work, &["commit", "--quiet", "--no-verify", "-m", "more"]);
    let _ = std::fs::remove_file(&p.marker);
    push_assigned_branch(&p.work, &p.url, BRANCH, "bot", &token, Path::new(HELPER))
        .await
        .unwrap();
    assert!(!has_ref(&p.evil, &format!("refs/heads/{BRANCH}")));
    assert_eq!(p.seen(), "");
    push_ref(
        &p.work,
        &p.url,
        &format!("refs/heads/{BRANCH}"),
        "gitoodo-backup/9-poc",
        None,
        ("bot", &token, Path::new(HELPER)),
    )
    .await
    .unwrap();
    assert!(has_ref(&p.bare, "refs/heads/gitoodo-backup/9-poc"));
    assert!(!has_ref(&p.evil, "refs/heads/gitoodo-backup/9-poc"));
    assert_eq!(p.seen(), "");
    let config = std::fs::read_to_string(p.work.join(".git/config")).unwrap();
    assert!(!config.contains(TOKEN));
}

#[tokio::test]
async fn a_fetch_reads_the_accounts_address_not_the_rewritten_one() {
    let p = poc();
    // The other repository has a different `dev`; a redirected fetch would bring it.
    let fake = p.tmp.path().join("fake");
    git(
        p.tmp.path(),
        &["init", "--quiet", "-b", "dev", fake.to_str().unwrap()],
    );
    std::fs::write(fake.join("x"), "x").unwrap();
    git(&fake, &["add", "x"]);
    git(&fake, &["commit", "--quiet", "-m", "fake"]);
    git(&fake, &["push", "--quiet", p.evil.to_str().unwrap(), "dev"]);
    let token = token();
    let head = fetch_base(&p.work, &p.url, "dev", ("bot", &token, Path::new(HELPER)))
        .await
        .unwrap();
    assert_eq!(head, git(&p.bare, &["rev-parse", "dev"]));
    assert_eq!(git(&p.work, &["rev-parse", "origin/dev"]), head);
    // The local ref update may run the checkout's reference-transaction hook, but never with
    // the token; the fetch itself runs none.
    p.assert_token_never_left();
    assert!(!p.seen().contains("credential-helper"));
    assert!(!p.seen().contains("fsmonitor"));
}

#[tokio::test]
async fn a_branch_update_never_hands_the_token_to_the_worktree() {
    let p = poc();
    let token = token();
    // The worker's branch is on the server; then the base moves.
    let creds = ("bot", &token, Path::new(HELPER));
    push_branch(&p.work, &p.url, BRANCH, "bot", &token, Path::new(HELPER))
        .await
        .unwrap();
    let mover = p.tmp.path().join("mover");
    git(
        p.tmp.path(),
        &["clone", "--quiet", &p.url, mover.to_str().unwrap()],
    );
    std::fs::write(mover.join("b.txt"), "b\n").unwrap();
    git(&mover, &["add", "b.txt"]);
    git(&mover, &["commit", "--quiet", "-m", "base moves"]);
    git(&mover, &["push", "--quiet", "origin", "dev"]);
    let expected = git(&p.work, &["rev-parse", "HEAD"]);
    let got = update_branch(
        &BranchUpdate {
            dir: &p.work,
            url: &p.url,
            base: "dev",
            branch: BRANCH,
            expected_head: &expected,
            kind: UpdateKind::Rebase,
            identity: None,
        },
        creds,
    )
    .await
    .unwrap();
    let UpdateOutcome::Updated { head } = got else {
        panic!("{got:?}");
    };
    assert_eq!(git(&p.bare, &["rev-parse", BRANCH]), head);
    assert!(!has_ref(&p.evil, &format!("refs/heads/{BRANCH}")));
    // The rebase is a local step in the worker's worktree and may run its hooks: without token.
    p.assert_token_never_left();
    assert!(!p.seen().contains("pre-push"));
}

#[test]
fn a_worktree_checkout_and_maintenance_run_without_the_token() {
    let p = poc();
    let token = token();
    let auth = Auth {
        user: "bot",
        token: &token,
        askpass: Path::new(HELPER),
        url: &p.url,
    };
    let wt = p.tmp.path().join("worktrees/9");
    worktree::create_as(&p.work, &wt, "gitoodo/10-next", "dev", false, Some(&auth)).unwrap();
    assert!(wt.join("a.txt").exists());
    // `worktree add` runs the post-checkout hook of the clone: never with the token.
    p.assert_token_never_left();

    let problems = gitoodo_core::hygiene::maint::run(
        &p.work,
        gitoodo_core::hygiene::maint::Owner::Gitoodo,
        Some(&auth),
    );
    assert!(problems.is_empty(), "{problems:?}");
    p.assert_token_never_left();
}
