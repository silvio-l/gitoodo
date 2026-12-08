//! Each adapter against a fake home folder (#971): only Gitoodo's entries go, the user's
//! sessions next to them stay, and so does the data of a run that may still resume.

use super::*;
use crate::hygiene::marker::{self, Marker};
use std::fs;

const PREFIX: &str = "gitoodo";

/// A temp home with a worktree root `<home>/gitoodo/worktrees`.
struct Fake {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    state: PathBuf,
}

impl Fake {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        // Resolved, so the test compares what agents would record.
        let base = fs::canonicalize(tmp.path()).unwrap();
        let home = base.join("home");
        let root = home.join("gitoodo").join("worktrees");
        let state = base.join("state");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&state).unwrap();
        Self {
            _tmp: tmp,
            home,
            root,
            state,
        }
    }

    fn homes(&self) -> Homes {
        Homes::in_home(&self.home)
    }

    fn tree(&self, repo: &str, n: u64) -> PathBuf {
        self.root.join(repo).join(n.to_string())
    }

    fn scope(&self) -> Scope {
        Scope::new(&self.root, PREFIX, Some(&self.home)).unwrap()
    }

    /// A present Gitoodo worktree with its ownership marker.
    fn present(&self, repo: &str, n: u64) -> PathBuf {
        let tree = self.tree(repo, n);
        let admin = self.home.join("admin").join(format!("{repo}-{n}"));
        fs::create_dir_all(&tree).unwrap();
        fs::create_dir_all(&admin).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        marker::write(
            &tree,
            &Marker {
                issue: format!("a/o/{repo}#{n}"),
                branch: format!("gitoodo/{n}-x"),
                created_at: 1,
                host: "local".into(),
            },
        )
        .unwrap();
        tree
    }

    /// A Claude Code session that ran in `cwd` on `branch`.
    fn claude(&self, cwd: &Path, id: &str, branch: Option<&str>) -> PathBuf {
        let name = claude::project_name(&cwd.to_string_lossy()).unwrap();
        let dir = self.home.join(".claude").join("projects").join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut lines = vec![
            serde_json::json!({"type": "mode", "sessionId": id}).to_string(),
            serde_json::json!({"type": "user", "cwd": cwd, "sessionId": id}).to_string(),
        ];
        if let Some(branch) = branch {
            lines.push(
                serde_json::json!({"type": "assistant", "cwd": cwd, "gitBranch": branch})
                    .to_string(),
            );
        }
        fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        let claude = self.home.join(".claude");
        fs::create_dir_all(claude.join("file-history").join(id)).unwrap();
        fs::write(claude.join("file-history").join(id).join("v1"), "x").unwrap();
        fs::create_dir_all(claude.join("session-env").join(id)).unwrap();
        fs::create_dir_all(claude.join("todos")).unwrap();
        fs::write(
            claude.join("todos").join(format!("{id}-agent-{id}.json")),
            "[]",
        )
        .unwrap();
        dir
    }

    /// A Codex session log that ran in `cwd` on `branch`.
    fn codex(&self, cwd: &Path, id: &str, branch: Option<&str>) -> PathBuf {
        let day = self.home.join(".codex").join("sessions/2026/11/18");
        fs::create_dir_all(&day).unwrap();
        let log = day.join(format!("rollout-2026-11-18T09-12-20-{id}.jsonl"));
        let git = branch.map(|b| serde_json::json!({"branch": b, "commit_hash": "abc"}));
        let first = serde_json::json!({
            "type": "session_meta",
            "payload": {"id": id, "cwd": cwd, "git": git, "base_instructions": "x".repeat(30_000)},
        });
        fs::write(&log, format!("{first}\n{{\"type\":\"event_msg\"}}\n")).unwrap();
        let snaps = self.home.join(".codex").join("shell_snapshots");
        fs::create_dir_all(&snaps).unwrap();
        fs::write(snaps.join(format!("{id}.1794922847415931000.sh")), "x").unwrap();
        log
    }
}

const ID1: &str = "db1c2453-555c-402c-9ad0-44479234ad91";
const ID2: &str = "f19d564e-d8da-41d8-9aff-7e510bce3165";
const ID3: &str = "01a1edb6-c2aa-7950-a266-6987d7599b6c";
const ID4: &str = "01a1edbb-d09b-7f83-ac81-014ae5fdd7f0";

fn paths(entries: &[Entry]) -> Vec<&Path> {
    entries.iter().map(|e| e.path.as_path()).collect()
}

#[test]
fn claude_code_loses_only_the_data_of_gitoodos_removed_worktrees() {
    let fake = Fake::new();
    let claude = fake.home.join(".claude");
    // Gitoodo's run in a removed worktree: goes, with its per-session files.
    let gone = fake.claude(&fake.tree("app", 7), ID1, Some("gitoodo/7-fix-login"));
    // The user's own session in their checkout: stays.
    let checkout = fake.home.join("code").join("app");
    fs::create_dir_all(&checkout).unwrap();
    let mine = fake.claude(&checkout, ID2, Some("gitoodo/7-fix-login"));
    // A user folder whose encoded name looks like a Gitoodo worktree: stays.
    let lookalike = fake.home.join("gitoodo-worktrees").join("app").join("8");
    let alike = fake.claude(&lookalike, ID3, Some("gitoodo/8-x"));
    // Gitoodo's present worktree (the run may resume): stays.
    let present = fake.present("app", 9);
    let resume = fake.claude(&present, ID4, Some("gitoodo/9-x"));

    let scope = fake.scope();
    let found = find(&fake.homes(), &scope);
    let due = removable(found.clone(), &scope);
    assert!(
        paths(&found).contains(&resume.as_path()),
        "measured, not removed"
    );
    assert_eq!(
        paths(&due),
        vec![
            gone.as_path(),
            &claude.join("file-history").join(ID1),
            &claude.join("session-env").join(ID1),
            &claude.join("todos").join(format!("{ID1}-agent-{ID1}.json")),
        ]
    );
    let out = remove(due, &fake.homes(), &scope);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!gone.exists());
    assert!(!claude.join("file-history").join(ID1).exists());
    for kept in [
        mine,
        alike,
        resume,
        claude.join("file-history").join(ID2),
        claude.join("file-history").join(ID3),
        claude.join("file-history").join(ID4),
        claude.join("session-env").join(ID2),
    ] {
        assert!(kept.exists(), "{} must stay", kept.display());
    }
}

#[test]
fn claude_code_folders_without_proof_stay() {
    let fake = Fake::new();
    // No branch recorded and the worktree is not in the ledger.
    let silent = fake.claude(&fake.tree("app", 1), ID1, None);
    // A foreign branch in a Gitoodo-shaped folder.
    let foreign = fake.claude(&fake.tree("app", 2), ID2, Some("feature/login"));
    // A user session in the same project folder as a Gitoodo run.
    let mixed = fake.claude(&fake.tree("app", 3), ID3, Some("gitoodo/3-x"));
    fs::write(
        mixed.join(format!("{ID4}.jsonl")),
        serde_json::json!({"cwd": fake.home.join("elsewhere"), "gitBranch": "main"}).to_string()
            + "\n",
    )
    .unwrap();
    // A transcript that never says where it ran.
    let quiet = fake.claude(&fake.tree("app", 4), ID4, Some("gitoodo/4-x"));
    fs::write(
        quiet.join("ffffffff-0000-0000-0000-000000000000.jsonl"),
        "{}\n",
    )
    .unwrap();
    // An agent session of the user below the worktree root.
    let session = fake.claude(
        &fake.root.join("app").join("session-20261112-101500"),
        "aaaaaaaa-0000-0000-0000-000000000000",
        Some("agent-session/20261112-101500"),
    );
    let scope = fake.scope();
    assert!(removable(find(&fake.homes(), &scope), &scope).is_empty());
    for kept in [silent, foreign, mixed, quiet, session] {
        assert!(kept.exists());
    }
    // Recorded by Gitoodo: the silent one is provably Gitoodo's.
    let scope = fake.scope().knowing([fake.tree("app", 1)]);
    let due = removable(find(&fake.homes(), &scope), &scope);
    assert_eq!(
        due.first().map(|e| e.path.clone()),
        Some(silent_dir(&fake, 1))
    );
}

fn silent_dir(fake: &Fake, n: u64) -> PathBuf {
    let name = claude::project_name(&fake.tree("app", n).to_string_lossy()).unwrap();
    fake.home.join(".claude").join("projects").join(name)
}

#[test]
fn a_lease_keeps_the_data_of_a_run_that_may_resume() {
    let fake = Fake::new();
    let dir = fake.claude(&fake.tree("app", 5), ID1, Some("gitoodo/5-x"));
    let log = fake.codex(&fake.tree("app", 5), ID3, Some("gitoodo/5-x"));
    let scope = fake.scope().keeping([fake.tree("app", 5)]);
    assert!(removable(find(&fake.homes(), &scope), &scope).is_empty());
    assert!(dir.exists() && log.exists());
}

#[test]
fn codex_loses_only_the_logs_of_gitoodos_removed_worktrees() {
    let fake = Fake::new();
    let snaps = fake.home.join(".codex").join("shell_snapshots");
    let gone = fake.codex(&fake.tree("app", 7), ID1, Some("gitoodo/7-x"));
    let checkout = fake.home.join("code").join("app");
    let mine = fake.codex(&checkout, ID2, Some("main"));
    let no_branch = fake.codex(&fake.tree("app", 8), ID3, None);
    let present = fake.present("app", 9);
    let resume = fake.codex(&present, ID4, Some("gitoodo/9-x"));
    let scope = fake.scope();
    let due = removable(find(&fake.homes(), &scope), &scope);
    let snap = snaps.join(format!("{ID1}.1794922847415931000.sh"));
    assert_eq!(paths(&due), vec![gone.as_path(), snap.as_path()]);
    let out = remove(due, &fake.homes(), &scope);
    assert!(out.errors.is_empty());
    assert!(!gone.exists() && !snap.exists());
    for kept in [
        mine,
        no_branch.clone(),
        resume,
        snaps.join(format!("{ID2}.1794922847415931000.sh")),
    ] {
        assert!(kept.exists(), "{}", kept.display());
    }
    // A recorded worktree needs no branch.
    let scope = fake.scope().knowing([fake.tree("app", 8)]);
    let due = removable(find(&fake.homes(), &scope), &scope);
    assert_eq!(due.first().map(|e| e.path.clone()), Some(no_branch));
}

#[test]
fn gemini_loses_only_the_folders_of_recorded_removed_worktrees() {
    let fake = Fake::new();
    let gemini = fake.home.join(".gemini");
    let mk = |base: &str, id: &str| {
        let dir = gemini.join(base).join(id);
        fs::create_dir_all(dir.join("chats")).unwrap();
        fs::write(dir.join("chats").join("session-1.json"), "{}").unwrap();
        dir
    };
    let recorded = fake.tree("app", 7);
    let tmp = mk("tmp", &gemini::project_hash(&recorded));
    let history = mk("history", &gemini::project_hash(&recorded));
    // Not recorded: no branch to prove it, so it stays.
    let unrecorded = mk("tmp", &gemini::project_hash(&fake.tree("app", 8)));
    let mine = mk("tmp", &gemini::project_hash(&fake.home.join("code")));
    // Newer layout: a short name with `.project_root`.
    let short = mk("tmp", "app-7");
    fs::write(
        short.join(".project_root"),
        recorded.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let other = mk("tmp", "code");
    fs::write(
        other.join(".project_root"),
        fake.home.join("code").to_string_lossy().as_bytes(),
    )
    .unwrap();
    let scope = fake.scope().knowing([recorded.clone()]);
    let due = removable(find(&fake.homes(), &scope), &scope);
    let mut got = paths(&due);
    got.sort();
    let mut want = vec![tmp.as_path(), history.as_path(), short.as_path()];
    want.sort();
    assert_eq!(got, want);
    remove(due, &fake.homes(), &scope);
    assert!(!tmp.exists() && !history.exists() && !short.exists());
    assert!(unrecorded.exists() && mine.exists() && other.exists());
}

/// #2251: Antigravity's conversations of a recorded, removed worktree go with their notes; the
/// person's own conversations, the index and other caches stay.
#[test]
fn antigravity_loses_only_the_conversations_of_recorded_removed_worktrees() {
    let fake = Fake::new();
    let home = fake.home.join(".gemini").join("antigravity-cli");
    let hooks = fake.home.join("hooks");
    let uri = |p: &Path| format!("file://{}", p.display()).replace(' ', "%20");
    let recorded = fake.tree("app", 7);
    let conversations = serde_json::json!({ "conversations": {
        ID1: { "summary": { "WorkspaceURIs": [uri(&hooks), uri(&recorded)] } },
        // Not recorded: no proof, so it stays.
        ID2: { "summary": { "WorkspaceURIs": [uri(&fake.tree("app", 8))] } },
        ID3: { "summary": { "WorkspaceURIs": [uri(&fake.home.join("code"))] } },
        "../brain": { "summary": { "WorkspaceURIs": [uri(&recorded)] } },
    }});
    fs::create_dir_all(home.join("cache")).unwrap();
    fs::write(home.join(antigravity::INDEX), conversations.to_string()).unwrap();
    let mut mine = Vec::new();
    let mut theirs = Vec::new();
    for id in [ID1, ID2, ID3] {
        let list = if id == ID1 { &mut mine } else { &mut theirs };
        let db = home.join("conversations").join(format!("{id}.db"));
        let wal = home.join("conversations").join(format!("{id}.db-wal"));
        let brain = home.join("brain").join(id);
        let notes = home.join("annotations").join(format!("{id}.pbtxt"));
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        fs::create_dir_all(brain.join(".system_generated")).unwrap();
        fs::create_dir_all(notes.parent().unwrap()).unwrap();
        for file in [&db, &wal, &notes, &brain.join("task.md")] {
            fs::write(file, "x").unwrap();
        }
        list.extend([db, wal, brain, notes]);
    }
    let scope = fake.scope().knowing([recorded.clone()]);
    let due = removable(find(&fake.homes(), &scope), &scope);
    let mut got = paths(&due);
    got.sort();
    let mut want: Vec<&Path> = mine.iter().map(PathBuf::as_path).collect();
    want.sort();
    assert_eq!(got, want);
    remove(due, &fake.homes(), &scope);
    assert!(mine.iter().all(|p| !p.exists()));
    assert!(theirs.iter().all(|p| p.exists()));
    assert!(home.join(antigravity::INDEX).exists());
}

#[cfg(unix)]
#[test]
fn links_are_never_followed_out_of_the_agents_folder() {
    let fake = Fake::new();
    let outside = fake.home.join("precious");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "x").unwrap();
    let dir = fake.claude(&fake.tree("app", 7), ID1, Some("gitoodo/7-x"));
    std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
    // A linked session-env folder of the session: never removed through the link.
    let env = fake.home.join(".claude").join("session-env").join(ID1);
    fs::remove_dir_all(&env).unwrap();
    std::os::unix::fs::symlink(&outside, &env).unwrap();
    // A whole project folder that is a link.
    let name = claude::project_name(&fake.tree("app", 8).to_string_lossy()).unwrap();
    let elsewhere = fake.home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(
        elsewhere.join(format!("{ID2}.jsonl")),
        serde_json::json!({"cwd": fake.tree("app", 8), "gitBranch": "gitoodo/8-x"}).to_string()
            + "\n",
    )
    .unwrap();
    let linked = fake.home.join(".claude").join("projects").join(name);
    std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
    let scope = fake.scope();
    let due = removable(find(&fake.homes(), &scope), &scope);
    assert!(!paths(&due).contains(&env.as_path()));
    assert!(!paths(&due).contains(&linked.as_path()));
    let out = remove(due, &fake.homes(), &scope);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!dir.exists());
    assert!(outside.join("keep.txt").exists());
    assert!(elsewhere.join(format!("{ID2}.jsonl")).exists());
}

#[test]
fn removal_checks_the_entry_again() {
    let fake = Fake::new();
    let scope = fake.scope();
    let stray = Entry {
        agent: AgentKind::ClaudeCode,
        path: fake.home.join("code"),
        worktree: fake.tree("app", 7),
        bytes: 0,
    };
    fs::create_dir_all(&stray.path).unwrap();
    let out = remove(vec![stray.clone()], &fake.homes(), &scope);
    assert_eq!(out.errors.len(), 1);
    assert!(stray.path.exists());
    // The worktree came back meanwhile (a new run): its data stays.
    let dir = fake.claude(&fake.tree("app", 7), ID1, Some("gitoodo/7-x"));
    let due = removable(find(&fake.homes(), &scope), &scope);
    fs::create_dir_all(fake.tree("app", 7)).unwrap();
    let out = remove(due, &fake.homes(), &scope);
    assert!(out.removed.is_empty());
    assert!(dir.exists());
}

#[test]
fn a_sweep_records_present_worktrees_and_forgets_them_after_their_data_went() {
    let fake = Fake::new();
    let tree = fake.present("app", 7);
    // Gemini data only: no branch, so only the ledger proves it.
    let tmp = fake
        .home
        .join(".gemini")
        .join("tmp")
        .join(gemini::project_hash(&tree));
    fs::create_dir_all(&tmp).unwrap();
    let out = sweep(
        &fake.state,
        &fake.root,
        PREFIX,
        Vec::new(),
        &fake.homes(),
        false,
    );
    assert!(out.removed.is_empty());
    assert_eq!(ledger::load(&fake.state), vec![tree.clone()]);
    fs::remove_dir_all(&tree).unwrap();
    let listed = sweep(
        &fake.state,
        &fake.root,
        PREFIX,
        Vec::new(),
        &fake.homes(),
        true,
    );
    assert_eq!(paths(&listed.removed), vec![tmp.as_path()]);
    assert!(tmp.exists(), "a dry run removes nothing");
    let out = sweep(
        &fake.state,
        &fake.root,
        PREFIX,
        Vec::new(),
        &fake.homes(),
        false,
    );
    assert_eq!(paths(&out.removed), vec![tmp.as_path()]);
    assert!(!tmp.exists());
    assert!(ledger::load(&fake.state).is_empty());
    // A root that is not there: nothing at all.
    let none = sweep(
        &fake.state,
        &fake.home.join("unmounted"),
        PREFIX,
        Vec::new(),
        &fake.homes(),
        false,
    );
    assert!(none.removed.is_empty());
}

#[test]
fn usage_counts_runs_and_bytes_per_agent() {
    let fake = Fake::new();
    fake.claude(&fake.tree("app", 7), ID1, Some("gitoodo/7-x"));
    fake.codex(&fake.tree("app", 7), ID3, Some("gitoodo/7-x"));
    fake.codex(&fake.tree("app", 8), ID4, Some("gitoodo/8-x"));
    let usage = usage(&find(&fake.homes(), &fake.scope()));
    assert_eq!(usage.len(), 4);
    assert_eq!(usage[0].agent, AgentKind::ClaudeCode);
    assert_eq!(usage[0].runs, 1);
    assert!(usage[0].bytes > 0);
    assert_eq!(usage[1].runs, 2);
    assert_eq!((usage[2].runs, usage[2].bytes), (0, 0));
}

/// A build folder whose program is linked under two names (Cargo's `target/debug/x` and
/// `deps/x-hash`) counts the file once, by the blocks it holds: a removal reports what it frees.
#[cfg(unix)]
#[test]
fn size_counts_a_linked_file_once_and_by_its_blocks() {
    use std::os::unix::fs::MetadataExt as _;
    let dir = tempfile::tempdir().unwrap();
    let deps = dir.path().join("target/debug/deps");
    fs::create_dir_all(&deps).unwrap();
    let program = deps.join("tool-0123abcd");
    fs::write(&program, vec![7_u8; 300_000]).unwrap();
    fs::hard_link(&program, dir.path().join("target/debug/tool")).unwrap();
    fs::write(dir.path().join("target/small"), b"x").unwrap();
    let held = |p: &Path| fs::metadata(p).unwrap().blocks() * 512;
    let expected = held(&program) + held(&dir.path().join("target/small"));
    assert_eq!(size_of(&dir.path().join("target")), expected);
    // A single file is its blocks, too.
    assert_eq!(size_of(&program), held(&program));
    assert_eq!(size_of(&dir.path().join("missing")), 0);
}
