//! Real temp git repositories and worktrees in every state, and the age and activity
//! classification of agent history.

use super::*;
use crate::autoclean::system::{Cmd, Proc, Ran, System};
use std::process::Command;
use std::time::SystemTime;

#[derive(Default)]
struct Fake {
    procs: Vec<Proc>,
    open: Vec<PathBuf>,
    cwds: Vec<(String, PathBuf)>,
}

impl System for Fake {
    fn which(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn run(&self, _: &Cmd) -> Ran {
        Ran::Failed("not in tests".into())
    }
    fn processes(&self) -> Option<Vec<Proc>> {
        Some(self.procs.clone())
    }
    fn open_paths(&self) -> Option<Vec<PathBuf>> {
        Some(self.open.clone())
    }
    fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
        Some(self.cwds.clone())
    }
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        None
    }
}

fn now() -> i64 {
    crate::hygiene::now_secs()
}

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

/// `\\?\C:\…` → `C:\…` on Windows: git reads the verbatim prefix as a host name and
/// `git worktree add` refuses it.
fn plain(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"))
}

/// A repository with a bare remote, `dev` pushed and `origin/HEAD` set.
fn repo(base: &Path) -> PathBuf {
    repo_on(base, "dev", "origin", true)
}

/// Like [`repo`] with `branch` as the branch pushed, `name` as the remote's name and, when
/// `head` is false, no remote `HEAD`: the target branch is then the only hint.
fn repo_on(base: &Path, branch: &str, name: &str, head: bool) -> PathBuf {
    let remote = base.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    sh(&remote, &["init", "--bare", "-q", "-b", branch]);
    let main = base.join("main");
    std::fs::create_dir_all(&main).unwrap();
    sh(&main, &["init", "-q", "-b", branch]);
    std::fs::write(main.join("README"), "x").unwrap();
    std::fs::write(main.join(".gitignore"), "target/\nnode_modules/\n").unwrap();
    sh(&main, &["add", "."]);
    sh(&main, &["commit", "-qm", "init"]);
    sh(
        &main,
        &["remote", "add", name, plain(&remote).to_str().unwrap()],
    );
    sh(&main, &["push", "-q", name, branch]);
    sh(&main, &["fetch", "-q", name]);
    if head {
        sh(&main, &["remote", "set-head", name, branch]);
    }
    std::fs::canonicalize(main).unwrap()
}

fn worktree(main: &Path, name: &str) -> PathBuf {
    let p = main.parent().unwrap().join(name);
    sh(
        main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            name,
            plain(&p).to_str().unwrap(),
        ],
    );
    std::fs::canonicalize(p).unwrap()
}

fn build_output(tree: &Path) {
    std::fs::create_dir_all(tree.join("target/debug")).unwrap();
    std::fs::write(tree.join("target/debug/app"), vec![1_u8; 40_000]).unwrap();
}

fn commit(tree: &Path, file: &str) {
    std::fs::write(tree.join(file), "y").unwrap();
    sh(tree, &["add", file]);
    sh(tree, &["commit", "-qm", file]);
}

fn facts(tree: &Path, home: &Path, sys: &Fake) -> TreeFacts {
    let mut guards = Guards::new(sys);
    tree_facts(tree, home, &mut guards, &Pulls::default())
}

fn rules(home: &Path) -> remove::Rules {
    remove::Rules {
        home: home.to_path_buf(),
        exclude: Vec::new(),
    }
}

const LATER: i64 = (WORKTREE_IDLE_DAYS + 1) * DAY;

#[test]
fn a_merged_clean_pushed_resting_worktree_goes_as_a_whole_and_its_branch_stays() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "done");
    build_output(&tree);
    let sys = Fake::default();
    let f = facts(&tree, &home, &sys);
    assert_eq!(f.state, Branch::Merged);
    assert_eq!(f.base.as_deref(), Some("origin/dev"));
    assert_eq!(f.branch.as_deref(), Some("done"));
    assert!(!f.dirty && f.unpushed == 0 && f.registered && f.in_use.is_none());
    assert_eq!(f.build, [tree.join("target")]);
    assert!(f.build_bytes >= 40_000);
    // Changed just now: only the build output.
    assert_eq!(tree_advice(&f, now()), (Advice::BuildOnly, "recent"));
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Safe, "safe"));

    let mut guards = Guards::new(&sys);
    let freed = remove_tree(
        &tree,
        &rules(&home),
        &mut guards,
        &Pulls::default(),
        now() + LATER,
    )
    .unwrap();
    assert!(freed >= 40_000, "{freed}");
    assert!(!tree.exists());
    assert!(!sh(&main, &["worktree", "list"]).contains("done"));
    assert!(sh(&main, &["branch", "--list", "done"]).contains("done"));
}

#[test]
fn an_unmerged_or_changed_worktree_only_loses_its_build_output() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let pushed = worktree(&main, "open");
    commit(&pushed, "feature");
    sh(&pushed, &["push", "-q", "-u", "origin", "open"]);
    build_output(&pushed);
    let dirty = worktree(&main, "dirty");
    std::fs::write(dirty.join("README"), "changed").unwrap();
    let sys = Fake::default();

    let f = facts(&pushed, &home, &sys);
    assert_eq!((f.state, f.unpushed), (Branch::Pushed, 0));
    assert_eq!(
        tree_advice(&f, now() + LATER),
        (Advice::BuildOnly, "not_merged")
    );
    let mut guards = Guards::new(&sys);
    assert!(
        remove_tree(
            &pushed,
            &rules(&home),
            &mut guards,
            &Pulls::default(),
            now() + LATER
        )
        .unwrap_err()
        .starts_with("state-changed:not_merged")
    );
    let freed = remove_build(&pushed, &rules(&home), &mut guards).unwrap();
    assert!(freed >= 40_000);
    assert!(!pushed.join("target").exists());
    assert!(pushed.join("feature").exists() && pushed.join("README").exists());

    let f = facts(&dirty, &home, &sys);
    assert!(f.dirty);
    // Nothing to rebuild there: it stays as it is.
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Keep, "dirty"));
}

#[test]
fn unpushed_work_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "local");
    commit(&tree, "a");
    commit(&tree, "b");
    build_output(&tree);
    let f = facts(&tree, &home, &Fake::default());
    assert_eq!((f.state, f.unpushed), (Branch::Local, 2));
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Keep, "unpushed"));
}

#[test]
fn a_worktree_in_use_is_kept_and_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "busy");
    build_output(&tree);
    let sys = Fake {
        open: vec![tree.join("README")],
        ..Fake::default()
    };
    // Windows lists no open files: the facts cannot see the open file, the removal's rename
    // probe does (#1682).
    #[cfg(windows)]
    let _held = std::fs::File::open(tree.join("README")).unwrap();
    let f = facts(&tree, &home, &sys);
    if cfg!(windows) {
        assert_eq!(f.in_use, None);
    } else {
        assert_eq!(f.in_use.as_deref(), Some("open-files"));
        assert_eq!(tree_advice(&f, now() + LATER), (Advice::Keep, "in_use"));
    }
    let mut guards = Guards::new(&sys);
    assert!(
        remove_tree(
            &tree,
            &rules(&home),
            &mut guards,
            &Pulls::default(),
            now() + LATER
        )
        .is_err()
    );
    assert!(remove_build(&tree, &rules(&home), &mut guards).is_err());
    assert!(tree.join("target").exists());
    // An agent working there: the same.
    let sys = Fake {
        procs: vec![Proc {
            pid: 1,
            command: format!("agent --cwd {}", tree.display()),
        }],
        ..Fake::default()
    };
    assert!(facts(&tree, &home, &sys).in_use.is_some());
}

fn pr(branch: &str, number: u64, state: PullOpen, head: Option<&str>) -> BranchPull {
    BranchPull {
        branch: branch.into(),
        number,
        url: format!("https://forge.test/acme/app/pulls/{number}"),
        state,
        head: head.map(str::to_owned),
        base: Some("dev".into()),
    }
}

/// The repository's pull requests as one forge listing: `main`'s repository answered `list`.
fn pulls_of(main: &Path, list: Option<Vec<BranchPull>>) -> Pulls {
    let mut pulls = Pulls::asked();
    pulls.add(main, list);
    pulls
}

fn head(tree: &Path) -> String {
    sh(tree, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[test]
fn the_pull_of_a_branch_is_found_by_branch_or_merged_head() {
    let list = [
        pr("feature", 4, PullOpen::Open, Some("aaa")),
        pr("old", 2, PullOpen::Merged, Some("bbb")),
    ];
    let open = Pull::Open {
        number: 4,
        url: "https://forge.test/acme/app/pulls/4".into(),
    };
    assert_eq!(pull_of(&list, Some("feature"), Some("zzz")), open);
    // Merged at this head: found even after the branch was deleted or the head is detached.
    let merged = Pull::Merged {
        number: 2,
        url: "https://forge.test/acme/app/pulls/2".into(),
        base: Some("dev".into()),
    };
    assert_eq!(pull_of(&list, Some("renamed"), Some("bbb")), merged);
    assert_eq!(pull_of(&list, None, Some("bbb")), merged);
    // A merged pull of the same branch at another head: work after the merge is not merged.
    assert_eq!(pull_of(&list, Some("old"), Some("ccc")), Pull::None);
    assert_eq!(pull_of(&[], Some("feature"), Some("aaa")), Pull::None);
}

#[test]
fn an_open_pull_request_keeps_the_worktree_and_offers_only_its_build_output() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    // Merged by git (nothing new on the branch yet) and resting: without the forge it would go.
    let tree = worktree(&main, "gitoodo/7-x");
    sh(&tree, &["push", "-q", "-u", "origin", "gitoodo/7-x"]);
    build_output(&tree);
    let sys = Fake::default();
    let pulls = pulls_of(
        &main,
        Some(vec![pr("gitoodo/7-x", 7, PullOpen::Open, None)]),
    );
    let mut guards = Guards::new(&sys);
    let f = tree_facts(&tree, &home, &mut guards, &pulls);
    assert_eq!(
        f.pull,
        Some(Pull::Open {
            number: 7,
            url: "https://forge.test/acme/app/pulls/7".into()
        })
    );
    assert_eq!(
        tree_advice(&f, now() + LATER),
        (Advice::BuildOnly, "pr_open")
    );
    assert!(
        remove_tree(&tree, &rules(&home), &mut guards, &pulls, now() + LATER)
            .unwrap_err()
            .starts_with("state-changed:pr_open")
    );
    assert!(tree.exists());
    // Without build output there is nothing to offer: it stays.
    std::fs::remove_dir_all(tree.join("target")).unwrap();
    let f = tree_facts(&tree, &home, &mut guards, &pulls);
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Keep, "pr_open"));
}

#[test]
fn a_merged_pull_request_with_its_branch_deleted_counts_as_merged() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "gitoodo/8-y");
    commit(&tree, "feature");
    sh(&tree, &["push", "-q", "-u", "origin", "gitoodo/8-y"]);
    // Squash-merged on the forge, the branch deleted there and pruned here.
    sh(&main, &["push", "-q", "origin", "--delete", "gitoodo/8-y"]);
    sh(&main, &["fetch", "-q", "--prune", "origin"]);
    build_output(&tree);
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    let git_only = tree_facts(&tree, &home, &mut guards, &Pulls::default());
    assert_eq!((git_only.state, git_only.unpushed), (Branch::Local, 1));

    let at = head(&tree);
    let pulls = pulls_of(
        &main,
        Some(vec![pr("gitoodo/8-y", 8, PullOpen::Merged, Some(&at))]),
    );
    let f = tree_facts(&tree, &home, &mut guards, &pulls);
    assert_eq!((f.state, f.unpushed), (Branch::Merged, 0));
    assert_eq!(f.base.as_deref(), Some("origin/dev"));
    assert!(matches!(f.pull, Some(Pull::Merged { number: 8, .. })));
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Safe, "safe"));
    remove_tree(&tree, &rules(&home), &mut guards, &pulls, now() + LATER).unwrap();
    assert!(!tree.exists());

    // A commit after the merge is not in the pull request: it stays.
    let later = worktree(&main, "gitoodo/9-z");
    let merged_at = head(&later);
    commit(&later, "after");
    let pulls = pulls_of(
        &main,
        Some(vec![pr(
            "gitoodo/9-z",
            9,
            PullOpen::Merged,
            Some(&merged_at),
        )]),
    );
    let f = tree_facts(&later, &home, &mut guards, &pulls);
    assert_eq!(f.pull, Some(Pull::None));
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Keep, "unpushed"));
}

#[test]
fn no_pull_request_follows_git() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "done");
    let pulls = pulls_of(&main, Some(Vec::new()));
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    let f = tree_facts(&tree, &home, &mut guards, &pulls);
    assert_eq!(f.pull, Some(Pull::None));
    assert_eq!(tree_advice(&f, now() + LATER), (Advice::Safe, "safe"));
}

#[test]
fn a_forge_that_could_not_be_asked_never_lets_a_worktree_go() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let main = repo(&home);
    let tree = worktree(&main, "done");
    build_output(&tree);
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    // The forge failed for this repository, or the repository is not among those asked.
    for pulls in [pulls_of(&main, None), Pulls::asked()] {
        let f = tree_facts(&tree, &home, &mut guards, &pulls);
        assert_eq!(f.pull, Some(Pull::Unknown));
        assert_eq!(f.state, Branch::Merged);
        assert_eq!(
            tree_advice(&f, now() + LATER),
            (Advice::BuildOnly, "pr_unknown")
        );
        assert!(
            remove_tree(&tree, &rules(&home), &mut guards, &pulls, now() + LATER)
                .unwrap_err()
                .starts_with("state-changed:pr_unknown")
        );
    }
    assert!(tree.exists());
}

#[test]
fn history_is_classified_by_age_and_activity() {
    // Age in days, an agent at work in the project, the piece itself in use.
    for (age, active, busy, want) in [
        (400, false, false, Advice::Likely),
        (30, false, false, Advice::Likely),
        (29, false, false, Advice::Check),
        (7, false, false, Advice::Check),
        (6, false, false, Advice::Keep),
        (0, false, false, Advice::Keep),
        (400, true, false, Advice::Check),
        (400, false, true, Advice::Keep),
    ] {
        assert_eq!(
            history_advice(age, active, busy),
            want,
            "{age} {active} {busy}"
        );
    }
    assert_eq!(band_of(120, false), 0);
    assert_eq!(band_of(90, false), 0);
    assert_eq!(band_of(45, false), 1);
    assert_eq!(band_of(10, false), 2);
    assert_eq!(band_of(3, false), 3);
    assert_eq!(band_of(500, true), 3);
    assert_eq!(
        project_slug(Path::new("/Users/a/dev/my.app")),
        "-Users-a-dev-my-app"
    );
}

fn aged(path: &Path, days: i64) {
    let when =
        SystemTime::now() - std::time::Duration::from_secs(u64::try_from(days * DAY).unwrap());
    if path.is_dir() {
        for e in std::fs::read_dir(path).unwrap().flatten() {
            aged(&e.path(), days);
        }
    }
    let f = if path.is_dir() {
        // Windows opens a folder only with write access and the backup flag.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            std::fs::File::options()
                .write(true)
                .custom_flags(0x0200_0000)
                .open(path)
        }
        #[cfg(not(windows))]
        std::fs::File::open(path)
    } else {
        std::fs::File::options().write(true).open(path)
    };
    f.unwrap().set_modified(when).unwrap();
}

/// A transcript folder with an old session (file and folder), a young one and memory.
fn transcripts(home: &Path, project: &str) -> PathBuf {
    let dir = home
        .join(".claude/projects")
        .join(project_slug(Path::new(project)));
    std::fs::create_dir_all(dir.join("old-1/tool-results")).unwrap();
    std::fs::create_dir_all(dir.join("memory")).unwrap();
    let line = format!("{{\"type\":\"user\",\"cwd\":\"{project}\"}}\n");
    std::fs::write(dir.join("old-1.jsonl"), line.repeat(200)).unwrap();
    std::fs::write(dir.join("old-1/tool-results/r.txt"), "r").unwrap();
    std::fs::write(dir.join("mid-2.jsonl"), line.repeat(100)).unwrap();
    std::fs::write(dir.join("new-3.jsonl"), line.repeat(50)).unwrap();
    std::fs::write(dir.join("memory/MEMORY.md"), "keep").unwrap();
    aged(&dir.join("old-1.jsonl"), 120);
    aged(&dir.join("old-1"), 120);
    aged(&dir.join("mid-2.jsonl"), 12);
    dir
}

#[test]
fn transcripts_are_grouped_per_project_with_bands_and_only_picked_bands_go() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let folder = transcripts(&home, "/w/proj");
    let groups = claude_groups(&home);
    assert_eq!(groups.len(), 1);
    let g = &groups[0];
    assert_eq!(g.project.as_deref(), Some("/w/proj"));
    assert_eq!(g.pieces.len(), 3, "memory is no session");
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    let f = history_facts(g, &mut guards, now());
    let bands: Vec<(i64, u32, Advice)> = f
        .bands
        .iter()
        .map(|b| (b.days, b.count, b.advice))
        .collect();
    assert_eq!(
        bands,
        [
            (90, 1, Advice::Likely),
            (7, 1, Advice::Check),
            (0, 1, Advice::Keep)
        ]
    );
    assert!(f.changed.is_some_and(|t| now() - t < 60));
    assert!(f.active.is_none() && f.in_use == 0);

    // The newest band can never go, even when asked.
    assert!(remove_history(g, &[0], &mut guards, now()).is_err());
    let freed = remove_history(g, &[90], &mut guards, now()).unwrap();
    assert!(freed > 0);
    assert!(!folder.join("old-1.jsonl").exists() && !folder.join("old-1").exists());
    assert!(folder.join("mid-2.jsonl").exists() && folder.join("new-3.jsonl").exists());
    assert!(folder.join("memory/MEMORY.md").exists());
}

#[test]
fn a_session_a_running_agent_names_or_a_project_at_work_is_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let folder = transcripts(&home, "/w/proj");
    let g = claude_groups(&home).remove(0);
    // A running CLI resumes the old session: it counts as in use and stays.
    let sys = Fake {
        procs: vec![Proc {
            pid: 1,
            command: "agent --resume old-1".into(),
        }],
        ..Fake::default()
    };
    let mut guards = Guards::new(&sys);
    let f = history_facts(&g, &mut guards, now());
    assert_eq!(f.in_use, 1);
    assert!(f.bands.iter().all(|b| b.days != 90));
    assert!(remove_history(&g, &[90, 0], &mut guards, now()).is_err());
    assert!(folder.join("old-1.jsonl").exists());
    // An agent working in the project: old sessions are only "check", not pre-selected.
    let sys = Fake {
        cwds: vec![("agent".into(), PathBuf::from("/w/proj/sub"))],
        ..Fake::default()
    };
    let mut guards = Guards::new(&sys);
    let f = history_facts(&g, &mut guards, now());
    assert_eq!(f.active.as_deref(), Some("agent"));
    assert_eq!(f.bands[0].advice, Advice::Check);
}

#[test]
fn handoff_folders_age_by_their_newest_file() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let root = home.join(".claude/handoffs");
    for name in ["old", "touched"] {
        std::fs::create_dir_all(root.join(name).join("artifacts")).unwrap();
        std::fs::write(root.join(name).join("artifacts/a.bin"), vec![0_u8; 5_000]).unwrap();
        std::fs::write(root.join(name).join("NOTES.md"), "n").unwrap();
        aged(&root.join(name), 60);
    }
    // One file changed today keeps its whole folder young.
    std::fs::write(root.join("touched/artifacts/new.bin"), "n").unwrap();
    let g = handoff_groups(&home).remove(0);
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    let f = history_facts(&g, &mut guards, now());
    let bands: Vec<(i64, u32)> = f.bands.iter().map(|b| (b.days, b.count)).collect();
    assert_eq!(bands, [(30, 1), (0, 1)]);
    remove_history(&g, &[30], &mut guards, now()).unwrap();
    assert!(!root.join("old").exists());
    assert!(root.join("touched/NOTES.md").exists());
}

#[test]
fn merged_is_measured_against_the_target_branch_of_the_repository() {
    // (branch pushed, remote name, remote HEAD set)
    for (branch, remote, head) in [
        ("main", "origin", false),
        ("master", "origin", false),
        ("trunk", "origin", false),
        ("develop", "origin", false),
        ("dev", "origin", false),
        ("main", "upstream", false),
        ("trunk", "forge", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let main = repo_on(&home, branch, remote, head);
        // A second branch the repository does not target, ahead of the target.
        sh(&main, &["branch", "release-x"]);
        let done = worktree(&main, "done");
        let open = worktree(&main, "open");
        commit(&open, "more");
        let sys = Fake::default();
        let mut pulls = Pulls::asked();
        pulls.add(&main, Some(Vec::new()));
        pulls.add_target(&main, branch);
        let mut guards = Guards::new(&sys);
        let f = tree_facts(&done, &home, &mut guards, &pulls);
        assert_eq!(f.state, Branch::Merged, "{branch} on {remote}");
        assert_eq!(f.base, Some(format!("{remote}/{branch}")));
        let f = tree_facts(&open, &home, &mut guards, &pulls);
        assert_ne!(
            f.state,
            Branch::Merged,
            "{branch} on {remote}: unmerged work stays"
        );
    }
}

#[test]
fn without_a_target_branch_nothing_is_guessed_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    // `main` is pushed, no remote HEAD, no target: the old list of names would have found it.
    let main = repo_on(&home, "main", "origin", false);
    // Newer git sets the remote HEAD itself on fetch; the case is a clone that has none.
    let _ = std::process::Command::new("git")
        .current_dir(&main)
        .args(["remote", "set-head", "origin", "-d"])
        .output();
    let done = worktree(&main, "done");
    let sys = Fake::default();
    let f = facts(&done, &home, &sys);
    assert_eq!(f.base, None);
    assert_ne!(f.state, Branch::Merged);
}

#[test]
fn the_target_branch_of_each_repository_counts_in_a_shared_listing() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let a = repo_on(&home.join("a"), "main", "origin", false);
    let b = repo_on(&home.join("b"), "trunk", "origin", false);
    let (ta, tb) = (worktree(&a, "done"), worktree(&b, "done"));
    let mut pulls = Pulls::asked();
    pulls.add(&a, Some(Vec::new()));
    pulls.add(&b, Some(Vec::new()));
    pulls.add_target(&a, "main");
    pulls.add_target(&b, "trunk");
    let sys = Fake::default();
    let mut guards = Guards::new(&sys);
    assert_eq!(
        tree_facts(&ta, &home, &mut guards, &pulls).base.as_deref(),
        Some("origin/main")
    );
    assert_eq!(
        tree_facts(&tb, &home, &mut guards, &pulls).base.as_deref(),
        Some("origin/trunk")
    );
}
