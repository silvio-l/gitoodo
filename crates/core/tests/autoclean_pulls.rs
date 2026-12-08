//! The Storage page's worktree advice with the forge's pull requests (#1543): a Forgejo/Gitea
//! listing served by a mock, real git worktrees, and the four answers: an open pull request, a
//! merged one, none, and a forge that fails.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers build fixture repositories"
)]

use gitoodo_core::autoclean::decide::{self, Advice, Branch, Pull, Pulls};
use gitoodo_core::autoclean::items::Guards;
use gitoodo_core::autoclean::system::{Cmd, Proc, Ran, System};
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::Repo;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Nothing runs, nothing is open.
struct Idle;

impl System for Idle {
    fn which(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn run(&self, _: &Cmd) -> Ran {
        Ran::Failed("not in tests".into())
    }
    fn processes(&self) -> Option<Vec<Proc>> {
        Some(Vec::new())
    }
    fn open_paths(&self) -> Option<Vec<PathBuf>> {
        Some(Vec::new())
    }
    fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
        Some(Vec::new())
    }
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        None
    }
}

const LATER: i64 = 30 * 86_400;

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn plain(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned()
}

/// A checkout with a bare remote and four worktrees, one per answer: `open` (branch pushed, a
/// pull request open), `merged` (squash-merged, its branch deleted on the server), `plain` (no
/// pull request), each with build output.
fn checkout(base: &Path) -> PathBuf {
    let remote = base.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    sh(&remote, &["init", "--bare", "-q", "-b", "dev"]);
    let main = base.join("main");
    std::fs::create_dir_all(&main).unwrap();
    sh(&main, &["init", "-q", "-b", "dev"]);
    std::fs::write(main.join(".gitignore"), "target/\n").unwrap();
    sh(&main, &["add", "."]);
    sh(&main, &["commit", "-qm", "init"]);
    sh(&main, &["remote", "add", "origin", &plain(&remote)]);
    sh(&main, &["push", "-q", "origin", "dev"]);
    sh(&main, &["fetch", "-q", "origin"]);
    sh(&main, &["remote", "set-head", "origin", "dev"]);
    std::fs::canonicalize(main).unwrap()
}

fn worktree(main: &Path, name: &str) -> PathBuf {
    let p = main.parent().unwrap().join(name.replace('/', "-"));
    sh(main, &["worktree", "add", "-q", "-b", name, &plain(&p)]);
    let p = std::fs::canonicalize(p).unwrap();
    std::fs::create_dir_all(p.join("target")).unwrap();
    std::fs::write(p.join("target/app"), vec![1_u8; 4096]).unwrap();
    p
}

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn gitea_pull(number: u64, state: &str, merged: bool, branch: &str, sha: &str) -> Value {
    json!({
        "number": number, "state": state, "merged": merged,
        "html_url": format!("http://internal/acme/app/pulls/{number}"),
        "head": {"ref": branch, "sha": sha, "repo": {"full_name": "acme/app"}},
        "base": {"ref": "dev"},
    })
}

/// The pull requests as the dispatcher reads them: one listing per repository, `None` when the
/// forge failed.
async fn read(server: &MockServer, main: &Path) -> Pulls {
    let forge = GiteaAdapter::new(&server.uri(), "token").unwrap();
    let mut pulls = Pulls::asked();
    pulls.add(main, forge.branch_pulls(&repo()).await.ok());
    pulls
}

fn advice(tree: &Path, home: &Path, pulls: &Pulls) -> (decide::TreeFacts, (Advice, &'static str)) {
    let mut guards = Guards::new(&Idle);
    let f = decide::tree_facts(tree, home, &mut guards, pulls);
    let now = gitoodo_core::hygiene::now_secs() + LATER;
    let a = decide::tree_advice(&f, now);
    (f, a)
}

#[tokio::test]
async fn open_merged_none_and_a_failing_forge() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = checkout(&home);
    let open = worktree(&main, "gitoodo/4-open");
    sh(&open, &["push", "-q", "-u", "origin", "gitoodo/4-open"]);
    let merged = worktree(&main, "gitoodo/3-merged");
    std::fs::write(merged.join("feature"), "y").unwrap();
    sh(&merged, &["add", "feature"]);
    sh(&merged, &["commit", "-qm", "feature"]);
    sh(&merged, &["push", "-q", "-u", "origin", "gitoodo/3-merged"]);
    sh(
        &main,
        &["push", "-q", "origin", "--delete", "gitoodo/3-merged"],
    );
    sh(&main, &["fetch", "-q", "--prune", "origin"]);
    let merged_head = sh(&merged, &["rev-parse", "HEAD"]).trim().to_owned();
    let none = worktree(&main, "gitoodo/5-none");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([gitea_pull(
            4,
            "open",
            false,
            "gitoodo/4-open",
            "aaa"
        )])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "closed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([gitea_pull(
            3,
            "closed",
            true,
            "gitoodo/3-merged",
            &merged_head
        )])))
        .mount(&server)
        .await;
    let pulls = read(&server, &main).await;

    let (f, a) = advice(&open, &home, &pulls);
    assert_eq!(
        f.pull,
        Some(Pull::Open {
            number: 4,
            url: "http://internal/acme/app/pulls/4".into()
        })
    );
    assert_eq!(a, (Advice::BuildOnly, "pr_open"));

    let (f, a) = advice(&merged, &home, &pulls);
    assert!(matches!(f.pull, Some(Pull::Merged { number: 3, .. })));
    assert_eq!((f.state, f.unpushed), (Branch::Merged, 0));
    assert_eq!(a, (Advice::Safe, "safe"));

    let (f, a) = advice(&none, &home, &pulls);
    assert_eq!(f.pull, Some(Pull::None));
    assert_eq!(a, (Advice::Safe, "safe"));

    // The forge fails: no worktree is advised to go, the facts say "unknown".
    let failing = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&failing)
        .await;
    let pulls = read(&failing, &main).await;
    for tree in [&open, &none] {
        let (f, a) = advice(tree, &home, &pulls);
        assert_eq!(f.pull, Some(Pull::Unknown));
        assert_eq!(a, (Advice::BuildOnly, "pr_unknown"));
    }
    // Squash-merged and the branch gone: git alone sees unpushed commits, so it stays.
    let (f, a) = advice(&merged, &home, &pulls);
    assert_eq!(f.state, Branch::Local);
    assert_eq!(a, (Advice::Keep, "unpushed"));
}
