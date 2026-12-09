//! The engine against a scripted machine and temporary folders only: no real tool, no real
//! home folder is ever touched.

use super::system::{Cmd, Host, Owner, Proc, Ran, System};
use super::*;
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Default)]
struct Fake {
    procs: Option<Vec<Proc>>,
    open: Option<Vec<PathBuf>>,
    tools: Vec<(String, PathBuf)>,
    answers: Vec<(String, Ran)>,
    ran: Mutex<Vec<String>>,
    cwds: Option<Vec<(String, PathBuf)>>,
    /// Answers of the free-space reading, one per call; then unknown.
    free: Mutex<Vec<u64>>,
    /// `cargo metadata` names `<cwd>/target`, or the folder given for a cwd.
    cargo_in_place: bool,
    cargo_elsewhere: Vec<(PathBuf, PathBuf)>,
}

impl Fake {
    fn quiet() -> Self {
        Self {
            procs: Some(vec![Proc {
                pid: 1,
                command: "/sbin/launchd".into(),
            }]),
            open: Some(Vec::new()),
            cwds: Some(Vec::new()),
            ..Self::default()
        }
    }
}

impl System for Fake {
    fn which(&self, name: &str) -> Option<PathBuf> {
        self.tools
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p.clone())
    }

    fn run(&self, cmd: &Cmd) -> Ran {
        let line = cmd.line();
        if let Ok(mut ran) = self.ran.lock() {
            ran.push(line.clone());
        }
        if self.cargo_in_place && line.starts_with("cargo metadata") {
            let target = self
                .cargo_elsewhere
                .iter()
                .find(|(cwd, _)| *cwd == cmd.cwd)
                .map_or_else(|| cmd.cwd.join("target"), |(_, t)| t.clone());
            return Ran::Exited {
                code: 0,
                stdout: serde_json::json!({ "target_directory": target }).to_string(),
            };
        }
        self.answers
            .iter()
            .find(|(prefix, _)| line.starts_with(prefix.as_str()))
            .map_or_else(|| Ran::Failed("not scripted".into()), |(_, r)| r.clone())
    }

    fn processes(&self) -> Option<Vec<Proc>> {
        self.procs.clone()
    }

    fn open_paths(&self) -> Option<Vec<PathBuf>> {
        self.open.clone()
    }

    fn working_dirs(&self) -> Option<Vec<(String, PathBuf)>> {
        self.cwds.clone()
    }

    fn free_bytes(&self, _path: &Path) -> Option<u64> {
        let mut free = self.free.lock().ok()?;
        (!free.is_empty()).then(|| free.remove(0))
    }
}

struct Sandbox {
    _dir: tempfile::TempDir,
    home: PathBuf,
    temp: PathBuf,
}

fn sandbox() -> Sandbox {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let home = root.join("home");
    let temp = root.join("tmp");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&temp).unwrap();
    Sandbox {
        _dir: dir,
        home,
        temp,
    }
}

/// `\\?\C:\…` → `C:\…` on Windows, for `git worktree add` and `cmd`, which refuse the
/// verbatim prefix the canonical paths of the sandbox carry.
fn plain(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"))
}

fn ctx<'a>(s: &Sandbox, sys: &'a dyn System) -> Context<'a> {
    Context {
        home: s.home.clone(),
        temp: s.temp.clone(),
        shared_temp: None,
        run_temp: s.temp.join("gitoodo/runs"),
        managed: Vec::new(),
        elsewhere: Vec::new(),
        exclude: Vec::new(),
        off: Vec::new(),
        last: BTreeMap::new(),
        active_runs: Vec::new(),
        now: time::OffsetDateTime::now_utc().unix_timestamp(),
        sys,
        cancel: Cancel::new(),
        progress: None,
    }
}

/// Sets every entry below and including `path` to `days` ago.
fn age(path: &Path, days: u64) {
    age_secs(path, days * 86_400);
}

/// Sets every entry below and including `path` to `secs` ago.
fn age_secs(path: &Path, secs: u64) {
    let when = SystemTime::now() - Duration::from_secs(secs);
    if let Ok(list) = std::fs::read_dir(path) {
        for e in list.flatten() {
            if e.file_type().unwrap().is_dir() {
                age_secs(&e.path(), secs);
            } else if e.file_type().unwrap().is_file() {
                set_modified(&e.path(), when);
            }
        }
    }
    set_modified(path, when);
}

/// Sets the modification time of the file or folder `path`.
fn set_modified(path: &Path, when: SystemTime) {
    // Files are opened for writing; folders: Unix opens them for reading, Windows needs write
    // access and the backup flag.
    #[cfg(windows)]
    let handle = {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::File::options()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(path)
    };
    #[cfg(not(windows))]
    let handle = if path.is_dir() {
        std::fs::File::open(path)
    } else {
        std::fs::File::options().write(true).open(path)
    };
    handle.unwrap().set_modified(when).unwrap();
}

/// Makes `link` point to the folder `target`: a symlink, on Windows a directory junction (no
/// admin rights needed; `cmd` takes no `\\?\` path, see [`plain`]).
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(plain(link))
            .arg(plain(target))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Writes `bytes` bytes through to the disk: sizes count blocks, and a file just written may
/// have none yet under load (delayed allocation; on APFS its private size reads 0 until then).
pub(super) fn write_synced(path: &Path, byte: u8, bytes: usize) {
    use std::io::Write as _;
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(&vec![byte; bytes]).unwrap();
    f.sync_all().unwrap();
}

fn leftover(temp: &Path, name: &str, bytes: usize) -> PathBuf {
    let dir = temp.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    write_synced(&dir.join("data"), 7, bytes);
    age(&dir, 10);
    dir
}

fn only(ctx: &mut Context<'_>, items: &[Item]) {
    ctx.off = Item::ALL
        .iter()
        .copied()
        .filter(|i| !items.contains(i))
        .collect();
}

#[test]
fn a_plan_removes_nothing_and_says_what_would_go() {
    let s = sandbox();
    let a = leftover(&s.temp, "old-build", 300_000);
    let young = s.temp.join("young");
    std::fs::create_dir_all(&young).unwrap();
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Plan);
    assert!(a.exists());
    assert!(report.would_free >= 300_000);
    assert_eq!(report.freed, 0);
    assert_eq!(report.entries.len(), 1, "{:?}", report.entries);
    assert!(report.entries[0].target.ends_with("old-build"));
}

#[test]
fn disk_low_goes_largest_first_and_stops_at_the_target() {
    let s = sandbox();
    let small = leftover(&s.temp, "small", 100_000);
    let big = leftover(&s.temp, "big", 600_000);
    let mid = leftover(&s.temp, "mid", 300_000);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(
        &c,
        Reason::DiskLow {
            need_bytes: 700_000,
            goal_free: 0,
        },
        Mode::Real,
    );
    assert!(!big.exists() && !mid.exists(), "{:?}", report.entries);
    assert!(small.exists(), "stops once enough went");
    assert!(report.target_reached);
    assert!(report.freed >= 900_000);
}

#[test]
fn a_running_owner_an_open_file_or_an_unknown_answer_skips() {
    let s = sandbox();
    let dir = leftover(&s.temp, "cache", 10_000);
    let step = Step::remove(Item::TempLeftovers, dir.clone(), s.temp.clone(), 10_000)
        .owned_by(&[Owner::exe("npm")]);
    let run = |sys: &Fake| {
        let c = ctx(&s, sys);
        let mut guards = items::Guards::new(sys);
        items::execute(&step, &c, Mode::Real, &mut guards)
    };
    let mut sys = Fake::quiet();
    sys.procs = Some(vec![Proc {
        pid: 9,
        command: "/opt/homebrew/bin/npm install".into(),
    }]);
    assert_eq!(
        run(&sys),
        Outcome::Skipped {
            reason: "owner-running:npm".into()
        }
    );
    sys.procs = Some(vec![Proc {
        pid: 9,
        command: format!("/usr/bin/python3 {}/x.py", dir.display()),
    }]);
    assert_eq!(
        run(&sys),
        Outcome::Skipped {
            reason: "in-use-by:python3".into()
        }
    );
    sys.procs = None;
    assert_eq!(
        run(&sys),
        Outcome::Skipped {
            reason: "process-table-unknown".into()
        }
    );
    let mut sys = Fake::quiet();
    if !cfg!(windows) {
        sys.open = Some(vec![dir.join("data")]);
        assert_eq!(
            run(&sys),
            Outcome::Skipped {
                reason: "open-files".into()
            }
        );
        sys.open = None;
        assert_eq!(
            run(&sys),
            Outcome::Skipped {
                reason: "open-files-unknown".into()
            }
        );
    }
    assert!(dir.exists());
    let sys = Fake::quiet();
    assert!(matches!(run(&sys), Outcome::Freed { bytes } if bytes >= 10_000));
    assert!(!dir.exists());
}

#[test]
fn a_held_build_lock_skips() {
    let s = sandbox();
    let dir = leftover(&s.temp, "target", 1_000);
    let lock = dir.join(".cargo-lock");
    std::fs::write(&lock, "").unwrap();
    let held = std::fs::File::open(&lock).unwrap();
    held.try_lock().unwrap();
    let mut step = Step::remove(Item::RustTarget, dir.clone(), s.temp.clone(), 1_000);
    step.locks.push(lock);
    let sys = Fake::quiet();
    let c = ctx(&s, &sys);
    let mut guards = items::Guards::new(&sys);
    // Windows cannot rename a folder with an open file inside, so its open-file probe skips
    // the step before the lock is tried; either way the build output stays.
    let reason = if cfg!(windows) {
        "open-files"
    } else {
        "build-lock-held"
    };
    assert_eq!(
        items::execute(&step, &c, Mode::Real, &mut guards),
        Outcome::Skipped {
            reason: reason.into()
        }
    );
    held.unlock().unwrap();
    drop(held);
    // A child that other tests fork shares the open file until it starts its program: the
    // lock may outlive `drop` by a moment.
    let mut outcome = items::execute(&step, &c, Mode::Real, &mut guards);
    for _ in 0..50 {
        if !matches!(&outcome, Outcome::Skipped { reason } if reason == "build-lock-held") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        outcome = items::execute(&step, &c, Mode::Real, &mut guards);
    }
    assert!(matches!(outcome, Outcome::Freed { .. }), "{outcome:?}");
}

#[test]
fn a_failed_tool_is_never_followed_by_a_removal() {
    let s = sandbox();
    let cache = s.home.join(".npm");
    std::fs::create_dir_all(cache.join("_cacache")).unwrap();
    std::fs::write(cache.join("_cacache/x"), vec![1_u8; 5_000]).unwrap();
    let mut sys = Fake::quiet();
    sys.tools.push(("npm".into(), PathBuf::from("/bin/npm")));
    sys.answers.push((
        "npm config get cache".into(),
        Ran::Exited {
            code: 0,
            stdout: format!("{}\n", cache.display()),
        },
    ));
    sys.answers.push(("npm cache verify".into(), Ran::TimedOut));
    {
        let mut c = ctx(&s, &sys);
        only(&mut c, &[Item::NpmCache]);
        let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
        assert!(
            matches!(report.entries[0].outcome, Outcome::Failed { .. }),
            "{:?}",
            report.entries
        );
        assert!(cache.join("_cacache/x").exists());
    }
    // A root the tool names in the home folder itself or above is refused (G2).
    sys.answers[0].1 = Ran::Exited {
        code: 0,
        stdout: s.home.display().to_string(),
    };
    let mut c2 = ctx(&s, &sys);
    only(&mut c2, &[Item::NpmCache]);
    let report = run_automatic_cleanup(&c2, Reason::Scheduled, Mode::Real);
    assert_eq!(
        report.entries[0].outcome,
        Outcome::Skipped {
            reason: "root-is-home-or-above".into()
        }
    );
}

#[test]
fn intervals_switches_and_cancel_are_honoured() {
    let s = sandbox();
    leftover(&s.temp, "old", 1_000);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    c.last.insert(Item::TempLeftovers, c.now - 60);
    assert_eq!(
        due(Item::TempLeftovers, &c, Reason::Scheduled),
        Err("interval-not-passed")
    );
    assert_eq!(
        due(
            Item::TempLeftovers,
            &c,
            Reason::DiskLow {
                need_bytes: 1,
                goal_free: 0
            }
        ),
        Ok(())
    );
    assert_eq!(
        due(Item::NpmCache, &c, Reason::Scheduled),
        Err("switched-off-by-user")
    );
    c.off.clear();
    assert_eq!(
        due(Item::GoCache, &c, Reason::Scheduled),
        Err("only-when-disk-low")
    );
    assert_eq!(
        due(
            Item::NpmCache,
            &c,
            Reason::DiskLow {
                need_bytes: 1,
                goal_free: 0
            }
        ),
        Err("tier-a-on-interval-only")
    );
    let cancel = Cancel::new();
    let deadline = cancel.until(Instant::now());
    assert!(deadline.is_cancelled() && deadline.timed_out() && !cancel.is_cancelled());
    cancel.cancel();
    assert!(cancel.is_cancelled() && !deadline.timed_out());
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    c.cancel = cancel;
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(report.cancelled && report.entries.is_empty());
    assert!(s.temp.join("old").exists());
}

#[test]
fn exclusions_and_keep_markers_win() {
    let s = sandbox();
    let excluded = leftover(&s.temp, "mine", 1_000);
    let kept = leftover(&s.temp, "kept", 1_000);
    std::fs::write(kept.join(guard::KEEP_MARKER), "").unwrap();
    age(&kept, 10);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    c.exclude.push(excluded.clone());
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(excluded.exists() && kept.exists(), "{:?}", report.entries);
    assert_eq!(report.freed, 0);
}

#[test]
fn orphaned_run_folders_go_active_ones_stay() {
    let s = sandbox();
    let runs = s.temp.join("gitoodo/runs");
    let active = leftover(&runs, &run_tmp::name("a/b#1"), 1_000);
    let orphan = leftover(&runs, &run_tmp::name("a/b#2"), 1_000);
    std::fs::create_dir_all(orphan.join("clone/.git")).unwrap();
    age(&orphan, 1);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::RunTemp]);
    c.active_runs.push("a/b#1".into());
    run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(active.exists());
    assert!(
        !orphan.exists(),
        "its own folder goes whole, clones in it included"
    );
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(ok, "git {args:?}");
}

#[test]
fn tracked_build_folders_stay_and_a_confirmed_removal_takes_ignored_ones() {
    let s = sandbox();
    let repo = s.home.join("dev/repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("pyproject.toml"), "").unwrap();
    std::fs::write(repo.join("Cargo.toml"), "[package]").unwrap();
    std::fs::write(
        repo.join(".gitignore"),
        ".ruff_cache/\n.mypy_cache/\ntarget/\n",
    )
    .unwrap();
    for cache in [".ruff_cache", ".mypy_cache"] {
        std::fs::create_dir_all(repo.join(cache)).unwrap();
        std::fs::write(repo.join(cache).join("f"), "x").unwrap();
    }
    git(&repo, &["add", "-f", ".mypy_cache/f", ".gitignore"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "x",
        ],
    );
    let target = repo.join("target");
    std::fs::create_dir_all(target.join("debug/incremental/s1")).unwrap();
    std::fs::write(target.join("debug/incremental/s1/a"), vec![1_u8; 20_000]).unwrap();
    std::fs::write(target.join("debug/.cargo-lock"), "").unwrap();
    std::fs::write(target.join("CACHEDIR.TAG"), guard::CACHEDIR_SIGNATURE).unwrap();
    age(&repo.join(".ruff_cache"), 20);
    age(&repo.join(".mypy_cache"), 20);
    age(&target, 5);
    let mut sys = Fake::quiet();
    sys.tools
        .push(("cargo".into(), PathBuf::from("/bin/cargo")));
    sys.answers.push((
        "cargo metadata".into(),
        Ran::Exited {
            code: 0,
            stdout: serde_json::json!({ "target_directory": target }).to_string(),
        },
    ));
    let mut c = ctx(&s, &sys);
    c.managed.push(repo.clone());
    only(&mut c, &[Item::FrameworkCaches, Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(!repo.join(".ruff_cache").exists(), "{:?}", report.entries);
    assert!(repo.join(".mypy_cache/f").exists(), "tracked: stays");
    assert!(!target.exists(), "{:?}", report.entries);
    assert!(repo.join("Cargo.toml").exists(), "sources stay");
    // While a build works in the worktree, nothing of its output goes.
    std::fs::create_dir_all(target.join("debug/incremental/s2")).unwrap();
    std::fs::write(target.join("debug/.cargo-lock"), "").unwrap();
    std::fs::write(target.join("CACHEDIR.TAG"), guard::CACHEDIR_SIGNATURE).unwrap();
    std::fs::write(target.join("debug/incremental/s2/b"), "x").unwrap();
    age(&target, 5);
    let mut sys2 = Fake::quiet();
    sys2.tools = sys.tools.clone();
    sys2.answers = sys.answers.clone();
    sys2.cwds = Some(vec![("cargo".into(), repo.join("src"))]);
    // Windows lists no working folders; there the build shows by the lock file cargo keeps open.
    #[cfg(windows)]
    let building = {
        let lock = std::fs::File::open(target.join("debug/.cargo-lock")).unwrap();
        lock.try_lock().unwrap();
        lock
    };
    let mut c = ctx(&s, &sys2);
    c.managed.push(repo.clone());
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    #[cfg(windows)]
    drop(building);
    assert!(
        target.join("debug/incremental/s2").exists(),
        "{:?}",
        report.entries
    );
}

const HOUR: u64 = 3600;

/// A checkout with `Cargo.toml` that ignores `target/` and the in-repo worktree folders.
fn cargo_repo(s: &Sandbox) -> PathBuf {
    let repo = s.home.join("dev/crate");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("Cargo.toml"), "[package]").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n.agent/\n").unwrap();
    git(&repo, &["add", "Cargo.toml", ".gitignore"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "x",
        ],
    );
    repo
}

/// A cargo profile `target/<name>` with an `incremental/` and `deps/` of the given sizes.
fn profile(target: &Path, name: &str, incremental: usize, deps: usize) -> PathBuf {
    let p = target.join(name);
    std::fs::create_dir_all(p.join("deps")).unwrap();
    std::fs::write(p.join(".cargo-lock"), "").unwrap();
    write_synced(&p.join("deps/lib.rlib"), 3, deps);
    if incremental > 0 {
        std::fs::create_dir_all(p.join("incremental/s")).unwrap();
        write_synced(&p.join("incremental/s/q.bin"), 4, incremental);
    }
    std::fs::write(target.join("CACHEDIR.TAG"), guard::CACHEDIR_SIGNATURE).unwrap();
    p
}

fn cargo_sys() -> Fake {
    let mut sys = Fake::quiet();
    sys.tools
        .push(("cargo".into(), PathBuf::from("/bin/cargo")));
    sys.cargo_in_place = true;
    sys
}

fn low(goal_free: u64) -> Reason {
    Reason::DiskLow {
        need_bytes: u64::MAX,
        goal_free,
    }
}

fn targets(report: &Report) -> Vec<String> {
    report
        .entries
        .iter()
        .filter(|e| e.item == Item::RustTarget && !e.target.is_empty())
        .map(|e| e.target.clone())
        .collect()
}

/// The main checkout (debug built two hours ago, release three days ago) and an agent
/// worktree inside it (debug built five days ago, with a clone a build script made).
struct Trees {
    main: PathBuf,
    wt: PathBuf,
}

fn two_trees(s: &Sandbox) -> Trees {
    let main = cargo_repo(s);
    let wt = main.join(".agent/worktrees/a");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "a",
            plain(&wt).to_str().unwrap(),
        ],
    );
    let mt = main.join("target");
    let debug = profile(&mt, "debug", 30_000, 50_000);
    let release = profile(&mt, "release", 0, 40_000);
    age_secs(&mt, 2 * HOUR);
    age_secs(&debug, 2 * HOUR);
    age_secs(&release, 3 * 86_400);
    let wtt = wt.join("target");
    let wdebug = profile(&wtt, "debug", 20_000, 60_000);
    let clone = wdebug.join("build/vpx-0a1b/out/build/libvpx");
    std::fs::create_dir_all(clone.join(".git")).unwrap();
    std::fs::write(clone.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
    std::fs::write(clone.join("vpx.c"), vec![5_u8; 10_000]).unwrap();
    age_secs(&wtt, 5 * 86_400);
    Trees { main, wt }
}

#[test]
fn a_confirmed_removal_frees_rust_output_in_stages_oldest_first() {
    let s = sandbox();
    let t = two_trees(&s);
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed.push(t.main.clone());
    only(&mut c, &[Item::RustTarget]);

    // A plan names every stage in order and counts nothing twice.
    let plan = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Plan);
    let m = |rel: &str| t.main.join(rel).display().to_string();
    let w = |rel: &str| t.wt.join(rel).display().to_string();
    assert_eq!(
        targets(&plan),
        [
            w("target/debug/incremental"),
            m("target/debug/incremental"),
            m("target/release"),
            w("target"),
            m("target"),
        ],
        "{:?}",
        plan.entries
    );
    let whole = size::of(
        &t.main.join("target"),
        &s.home,
        size::Budget::new(Duration::from_secs(60), u64::MAX),
    )
    .bytes
        + size::of(
            &t.wt.join("target"),
            &s.home,
            size::Budget::new(Duration::from_secs(60), u64::MAX),
        )
        .bytes;
    assert_eq!(plan.would_free, whole, "{:?}", plan.entries);
    assert!(t.wt.join("target/debug/incremental").exists());

    // For real: everything goes, the build script's clone included (#1446); sources stay.
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(
        report
            .entries
            .iter()
            .all(|e| matches!(e.outcome, Outcome::Freed { .. })),
        "{:?}",
        report.entries
    );
    assert!(!t.main.join("target").exists());
    assert!(
        !t.wt.join("target").exists(),
        "{:?} {:?}",
        report.entries,
        walkdir_list(&t.wt.join("target"))
    );
    assert!(t.main.join("Cargo.toml").exists() && t.wt.join("Cargo.toml").exists());
    assert!(t.main.join(".git").exists() && t.wt.join(".git").exists());
    assert!(report.freed >= whole);
}

#[test]
fn rust_output_being_built_or_open_stays() {
    let s = sandbox();
    let t = two_trees(&s);
    // A build runs in the worktree (working folder there), cargo holds the main debug lock,
    // and a program keeps a file of the main release profile open.
    let mut sys = cargo_sys();
    sys.cwds = Some(vec![("cargo".into(), t.wt.join("crates/x"))]);
    sys.open = Some(vec![t.main.join("target/release/deps/lib.rlib")]);
    let lock = std::fs::File::open(t.main.join("target/debug/.cargo-lock")).unwrap();
    lock.try_lock().unwrap();
    // Windows lists neither working folders nor open files: there the build and the program
    // hold real files, which the rename probe finds.
    #[cfg(windows)]
    let held = [
        std::fs::File::open(t.wt.join("target/debug/incremental/s/q.bin")).unwrap(),
        std::fs::File::open(t.main.join("target/release/deps/lib.rlib")).unwrap(),
    ];
    let mut c = ctx(&s, &sys);
    c.managed.push(t.main.clone());
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    #[cfg(windows)]
    drop(held);
    let reason = |target: &Path| {
        report
            .entries
            .iter()
            .find(|e| e.target == target.display().to_string())
            .map(|e| e.outcome.clone())
    };
    let skipped = |r: &str| {
        Some(Outcome::Skipped {
            reason: r.to_owned(),
        })
    };
    if cfg!(windows) {
        for target in [
            t.wt.join("target/debug/incremental"),
            t.main.join("target/debug/incremental"),
            t.main.join("target/release"),
        ] {
            assert!(
                matches!(reason(&target), Some(Outcome::Skipped { .. })),
                "{}: {:?}",
                target.display(),
                report.entries
            );
        }
    } else {
        assert_eq!(
            reason(&t.wt.join("target/debug/incremental")),
            skipped("build-running:cargo")
        );
        assert_eq!(reason(&t.wt.join("target")), skipped("build-running:cargo"));
        assert_eq!(
            reason(&t.main.join("target/debug/incremental")),
            skipped("build-lock-held")
        );
        assert_eq!(
            reason(&t.main.join("target/release")),
            skipped("open-files")
        );
    }
    assert!(t.wt.join("target/debug/incremental").exists());
    assert!(t.main.join("target/debug/incremental").exists());
    assert!(t.main.join("target/release").exists());
    lock.unlock().unwrap();
    drop(lock);

    // A compiler naming the tree in its command line counts as a build too; an editor's
    // language server idling there does not.
    let mut sys = cargo_sys();
    sys.procs = Some(vec![
        Proc {
            pid: 7,
            command: format!("/x/bin/rustc --crate-name a {}/src/lib.rs", t.wt.display()),
        },
        Proc {
            pid: 8,
            command: "/x/bin/rust-analyzer".into(),
        },
    ]);
    sys.cwds = Some(vec![("rust-analyzer".into(), t.main.clone())]);
    let mut c = ctx(&s, &sys);
    c.managed.push(t.main.clone());
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(
        t.wt.join("target/debug/incremental").exists(),
        "{:?}",
        report.entries
    );
    assert!(!t.main.join("target").exists(), "{:?}", report.entries);
    // Working folders unknown: nothing goes (not on Windows, which has none to list).
    if !cfg!(windows) {
        let mut sys = cargo_sys();
        sys.cwds = None;
        let mut c = ctx(&s, &sys);
        c.managed.push(t.main.clone());
        only(&mut c, &[Item::RustTarget]);
        let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
        assert!(t.wt.join("target").exists(), "{:?}", report.entries);
    }
}

#[test]
fn a_freshly_built_profile_keeps_its_incremental_data() {
    let s = sandbox();
    let repo = cargo_repo(&s);
    let debug = profile(&repo.join("target"), "debug", 10_000, 10_000);
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed.push(repo.clone());
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(debug.join("incremental").exists(), "{:?}", report.entries);
    age_secs(&repo.join("target"), 20 * 60);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(!debug.join("incremental").exists(), "{:?}", report.entries);
    assert!(
        debug.join("deps").exists(),
        "built within the hour: the profile stays"
    );
}

#[test]
fn a_linked_target_and_one_cargo_does_not_use_stay() {
    let s = sandbox();
    let repo = cargo_repo(&s);
    // `target` is a link to a folder elsewhere: never followed.
    let shared = s.home.join("shared-target");
    let debug = profile(&shared, "debug", 10_000, 10_000);
    age(&shared, 30);
    link_dir(&shared, &repo.join("target"));
    // A second checkout whose cargo builds into `CARGO_TARGET_DIR`; its own `target/` is old.
    let other = s.home.join("dev/other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q"]);
    std::fs::write(other.join("Cargo.toml"), "[package]").unwrap();
    std::fs::write(other.join(".gitignore"), "target/\n").unwrap();
    let stale = profile(&other.join("target"), "debug", 10_000, 10_000);
    age(&other.join("target"), 30);
    let mut sys = cargo_sys();
    sys.cargo_elsewhere
        .push((other.clone(), s.home.join("cargo-target")));
    let mut c = ctx(&s, &sys);
    c.managed.extend([repo.clone(), other.clone()]);
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    let mut why: Vec<String> = report
        .entries
        .iter()
        .filter_map(|e| match &e.outcome {
            Outcome::Skipped { reason } if !e.target.is_empty() => Some(reason.clone()),
            Outcome::Skipped { .. } => None,
            other => panic!("{other:?}"),
        })
        .collect();
    why.sort();
    assert_eq!(why, ["target-elsewhere", "target-is-link"]);
    assert!(debug.join("incremental").exists());
    assert!(stale.join("incremental").exists());
}

#[test]
fn a_disk_that_recovers_mid_run_stops_the_pass() {
    let s = sandbox();
    let a = leftover(&s.temp, "a", 300_000);
    let b = leftover(&s.temp, "b", 200_000);
    let sys = Fake::quiet();
    // Low before the first step, enough free before the second.
    sys.free.lock().unwrap().extend([1, 1_000]);
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(&c, low(1_000), Mode::Real);
    assert_eq!(report.entries.len(), 1, "{:?}", report.entries);
    assert!(
        a.exists() != b.exists(),
        "the pass stopped once enough was free"
    );
    assert!(report.target_reached);
    // Without a reading the pass goes on by what it freed.
    let report = run_automatic_cleanup(&c, low(1_000), Mode::Real);
    assert!(!a.exists() && !b.exists(), "{:?}", report.entries);
    assert!(!report.target_reached, "need not reached, no reading");
}

fn walkdir_list(p: &Path) -> Vec<PathBuf> {
    let mut out = vec![p.to_path_buf()];
    if let Ok(l) = std::fs::read_dir(p) {
        for e in l.flatten() {
            out.extend(walkdir_list(&e.path()));
        }
    }
    out
}

fn reasons(report: &Report, item: Item) -> Vec<(String, String)> {
    report
        .entries
        .iter()
        .filter(|e| e.item == item && !e.target.is_empty())
        .filter_map(|e| match &e.outcome {
            Outcome::Skipped { reason } => Some((
                Path::new(&e.target)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                reason.clone(),
            )),
            _ => None,
        })
        .collect()
}

/// A checkout with `package.json`, a lockfile and installed `node_modules`.
fn node_repo(s: &Sandbox, name: &str) -> PathBuf {
    let repo = s.home.join("dev").join(name);
    std::fs::create_dir_all(repo.join("node_modules/.bin")).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("package.json"), "{}").unwrap();
    std::fs::write(repo.join("package-lock.json"), "{}").unwrap();
    std::fs::write(repo.join(".gitignore"), "node_modules/\n").unwrap();
    std::fs::write(repo.join("node_modules/.package-lock.json"), "{}").unwrap();
    write_synced(&repo.join("node_modules/.bin/x"), 1, 50_000);
    repo
}

/// Sets the work tree of `repo` and its git state (index, HEAD) to `days` ago; git's read-only
/// objects stay as they are.
fn rest_repo(repo: &Path, days: u64) {
    for e in std::fs::read_dir(repo).unwrap().flatten() {
        if e.file_name() != ".git" {
            age(&e.path(), days);
        }
    }
    for name in ["index", "HEAD", "logs/HEAD", "ORIG_HEAD"] {
        let f = repo.join(".git").join(name);
        if f.is_file() {
            age(&f, days);
        }
    }
    age_secs_one(repo, days * 86_400);
}

/// Sets only `path` itself to `secs` ago.
fn age_secs_one(path: &Path, secs: u64) {
    set_modified(path, SystemTime::now() - Duration::from_secs(secs));
}

#[test]
fn node_modules_go_after_a_quiet_week_once_the_user_confirmed() {
    let s = sandbox();
    let idle = node_repo(&s, "idle");
    let busy = node_repo(&s, "busy");
    rest_repo(&idle, 8);
    rest_repo(&busy, 3);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    c.managed.extend([idle.clone(), busy.clone()]);
    only(&mut c, &[Item::NodeModules]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(!idle.join("node_modules").exists(), "{:?}", report.entries);
    assert!(busy.join("node_modules").exists());
    assert_eq!(
        reasons(&report, Item::NodeModules),
        [("node_modules".to_owned(), "used-recently".to_owned())]
    );
    // Sources and the lockfile stay.
    assert!(idle.join("package-lock.json").exists() && idle.join("package.json").exists());
}

#[test]
fn the_user_s_repositories_are_never_cleaned_on_the_interval_or_with_the_caches() {
    let s = sandbox();
    let repo = cargo_repo(&s);
    let target = repo.join("target");
    profile(&target, "debug", 10_000, 10_000);
    rest_repo(&repo, 30);
    let modules = node_repo(&s, "web");
    rest_repo(&modules, 30);
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed.extend([repo.clone(), modules.clone()]);
    for item in [
        Item::RustTarget,
        Item::NodeModules,
        Item::FrameworkCaches,
        Item::SwiftBuild,
    ] {
        assert!(item.users_repo());
        assert_eq!(
            due(item, &c, Reason::Scheduled),
            Err("users-repo-only-when-short")
        );
        assert_eq!(due(item, &c, low(0)), Err("users-repo-only-when-short"));
        assert_eq!(due(item, &c, Reason::Confirmed), Ok(()));
    }
    // A confirmation reaches nothing else.
    assert_eq!(
        due(Item::TempLeftovers, &c, Reason::Confirmed),
        Err("not-part-of-the-confirmation")
    );
    // Idle for a month: the interval and the pass for a low disk leave it (a pass for short
    // space in the user's repositories follows that one, `Reason::ReposShort`).
    run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(target.join("debug/deps").exists());
    assert!(modules.join("node_modules").exists());
    // Once confirmed, it goes; sources stay.
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    assert!(!target.exists(), "{:?}", report.entries);
    assert!(
        !modules.join("node_modules").exists(),
        "{:?}",
        report.entries
    );
    assert!(repo.join("Cargo.toml").exists() && modules.join("package.json").exists());
}

/// #1675: a satellite cleans by the same rules, but has no repository of the user's own: its
/// clones and worktrees are left to their own rules (even when confirmed), while what any
/// machine cleans goes there too.
#[test]
fn a_satellite_never_cleans_its_worktrees_or_clones_but_its_temp_leftovers() {
    let s = sandbox();
    let clone = cargo_repo(&s);
    let target = clone.join("target");
    profile(&target, "debug", 10_000, 10_000);
    rest_repo(&clone, 30);
    let root = s.home.join("gitoodo/worktrees");
    std::fs::create_dir_all(&root).unwrap();
    let state_dir = s.home.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let old = leftover(&s.temp, "tmp.old", 5_000);
    age(&old, 30);
    let repos = service::satellite_repos(&root, &clone, &state_dir, vec!["a/o/r#1".into()]);
    assert!(repos.managed.is_empty());
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed.clone_from(&repos.managed);
    c.elsewhere.clone_from(&repos.elsewhere);
    c.active_runs.clone_from(&repos.active_runs);
    only(
        &mut c,
        &[
            Item::TempLeftovers,
            Item::RustTarget,
            Item::NodeModules,
            Item::FrameworkCaches,
            Item::SwiftBuild,
        ],
    );
    for reason in [Reason::Scheduled, low(0), Reason::Confirmed] {
        let report = run_automatic_cleanup(&c, reason, Mode::Real);
        assert!(target.join("debug/deps").exists(), "{:?}", report.entries);
    }
    assert!(!old.exists(), "old temp leftovers go on a satellite too");
}

#[test]
fn old_agent_package_releases_go_the_current_and_newest_stay() {
    let s = sandbox();
    let pkg = s.home.join(".codex/packages/daemon");
    let rel = pkg.join("releases");
    for v in [
        "0.168.0-arm64",
        "0.169.0-arm64",
        "0.170.0-arm64",
        "0.171.0-arm64",
    ] {
        std::fs::create_dir_all(rel.join(v)).unwrap();
        write_synced(&rel.join(v).join("bin"), 2, 20_000);
    }
    link_dir(&rel.join("0.170.0-arm64"), &pkg.join("current"));
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::AgentPackages]);
    // Switched just now: everything stays, and says why.
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(rel.join("0.168.0-arm64").exists());
    assert_eq!(
        reasons(&report, Item::AgentPackages),
        [("0.168.0-arm64".to_owned(), "updated-recently".to_owned())]
    );
    // A day later the oldest goes; the one before the current stays as a way back.
    c.now += 2 * 86_400;
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(!rel.join("0.168.0-arm64").exists(), "{:?}", report.entries);
    assert!(rel.join("0.169.0-arm64").exists());
    // While the disk runs low the way back goes too; current and newest never.
    let report = run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(!rel.join("0.169.0-arm64").exists(), "{:?}", report.entries);
    assert!(rel.join("0.170.0-arm64").exists() && rel.join("0.171.0-arm64").exists());
}

#[test]
fn npx_packages_go_after_two_quiet_weeks() {
    let s = sandbox();
    let cache = s.home.join(".npm");
    let old = cache.join("_npx/aaa");
    let young = cache.join("_npx/bbb");
    let today = cache.join("_npx/ccc");
    for d in [&old, &young, &today] {
        std::fs::create_dir_all(d.join("node_modules")).unwrap();
        write_synced(&d.join("node_modules/x.js"), 3, 20_000);
    }
    age(&old, 20);
    age(&young, 2);
    let mut sys = Fake::quiet();
    sys.tools.push(("npm".into(), PathBuf::from("/bin/npm")));
    sys.answers.push((
        "npm config get cache".into(),
        Ran::Exited {
            code: 0,
            stdout: format!("{}\n", cache.display()),
        },
    ));
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::NpxCache]);
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(!old.exists(), "{:?}", report.entries);
    assert!(young.exists());
    // Under pressure what rested a day goes (#1804); what was used today stays.
    let report = run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(!young.exists(), "{:?}", report.entries);
    assert!(today.exists());
}

/// #1804: under pressure (the disk runs low, or a build waits for room) every "used recently"
/// rule waits a day at the most; rules that are shorter stay as they are, and outside a pass
/// for short space nothing changes.
#[test]
fn under_pressure_what_rested_a_day_may_go() {
    for normal in [7, 14, 30, 90] {
        assert_eq!(Reason::Scheduled.rest_days(normal), normal);
        assert_eq!(Reason::Confirmed.rest_days(normal), normal);
        assert_eq!(low(0).rest_days(normal), PRESSURE_REST_DAYS);
        assert_eq!(repos_short().rest_days(normal), PRESSURE_REST_DAYS);
    }
    assert_eq!(low(0).rest_days(0), 0);
    assert!(repos_short().low() && repos_short().eager());
    assert_eq!(repos_short().name(), "repos_short");
}

fn repos_short() -> Reason {
    Reason::ReposShort {
        need_bytes: u64::MAX,
        goal_free: 0,
    }
}

/// `node_repo` with its files committed: no uncommitted changes.
fn committed_node_repo(s: &Sandbox, name: &str) -> PathBuf {
    let repo = node_repo(s, name);
    git(
        &repo,
        &["add", "package.json", "package-lock.json", ".gitignore"],
    );
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "x",
        ],
    );
    repo
}

/// A pass for short space in the user's repositories (#1804): their build output goes by itself
/// when space is short, recently used folders and working copies with uncommitted changes
/// included; only what was built in the last minutes stays, and nothing but build output goes.
#[test]
fn short_space_takes_the_user_s_recently_used_build_output() {
    let s = sandbox();
    // Worked in an hour ago, with uncommitted and untracked files: its output goes anyway.
    let used = committed_node_repo(&s, "used");
    std::fs::write(used.join("package.json"), r#"{"name":"changed"}"#).unwrap();
    std::fs::write(used.join("notes.txt"), "draft").unwrap();
    age_secs(&used.join("node_modules"), HOUR);
    // Installed a moment ago: it stays.
    let fresh = committed_node_repo(&s, "fresh");
    // A crate built half an hour ago in a tree someone works in right now.
    let crate_repo = cargo_repo(&s);
    let target = crate_repo.join("target");
    profile(&target, "debug", 10_000, 10_000);
    age_secs(&target, HOUR / 2);
    std::fs::write(crate_repo.join("draft.rs"), "fn main() {}").unwrap();
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed
        .extend([used.clone(), fresh.clone(), crate_repo.clone()]);
    for item in [
        Item::RustTarget,
        Item::NodeModules,
        Item::FrameworkCaches,
        Item::SwiftBuild,
    ] {
        assert_eq!(due(item, &c, repos_short()), Ok(()));
    }
    // Only the user's repositories: the rest had its pass before.
    assert_eq!(
        due(Item::TempLeftovers, &c, repos_short()),
        Err("not-part-of-the-pass")
    );
    assert_eq!(
        due(Item::NpmCache, &c, repos_short()),
        Err("not-part-of-the-pass")
    );
    // The pass for a low disk before it leaves them alone.
    run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(used.join("node_modules").exists());
    assert!(target.join("debug/deps").exists());

    let report = run_automatic_cleanup(&c, repos_short(), Mode::Real);
    assert!(!used.join("node_modules").exists(), "{:?}", report.entries);
    assert!(!target.exists(), "{:?}", report.entries);
    assert!(fresh.join("node_modules").exists(), "{:?}", report.entries);
    assert_eq!(
        reasons(&report, Item::NodeModules),
        [("node_modules".to_owned(), "built-recently".to_owned())]
    );
    // Sources, untracked files and git data stay.
    for kept in [
        used.join("package.json"),
        used.join("notes.txt"),
        used.join(".git/HEAD"),
        crate_repo.join("Cargo.toml"),
        crate_repo.join("draft.rs"),
        crate_repo.join(".git/HEAD"),
    ] {
        assert!(kept.exists(), "{}", kept.display());
    }
    assert!(report.freed >= 50_000 + 20_000, "{}", report.freed);
}

/// A pass for short space never takes what a build uses: built in the last minutes, cargo's
/// lock held, a build tool working in the tree, or the user's exclusion.
#[test]
fn short_space_keeps_build_output_being_built_locked_or_excluded() {
    let s = sandbox();
    let t = two_trees(&s);
    // Built five minutes ago: everything in the main checkout's debug profile stays.
    let fresh = cargo_repo_named(&s, "fresh");
    profile(&fresh.join("target"), "debug", 10_000, 10_000);
    age_secs(&fresh.join("target"), 5 * 60);
    // An excluded checkout.
    let mine = cargo_repo_named(&s, "mine");
    profile(&mine.join("target"), "debug", 10_000, 10_000);
    age(&mine.join("target"), 3);
    let mut sys = cargo_sys();
    sys.cwds = Some(vec![("cargo".into(), t.wt.join("crates/x"))]);
    let lock = std::fs::File::open(t.main.join("target/debug/.cargo-lock")).unwrap();
    lock.try_lock().unwrap();
    #[cfg(windows)]
    let held = std::fs::File::open(t.wt.join("target/debug/incremental/s/q.bin")).unwrap();
    let mut c = ctx(&s, &sys);
    c.managed
        .extend([t.main.clone(), fresh.clone(), mine.clone()]);
    c.exclude.push(mine.join("target"));
    only(&mut c, &[Item::RustTarget]);
    let report = run_automatic_cleanup(&c, repos_short(), Mode::Real);
    #[cfg(windows)]
    drop(held);
    lock.unlock().unwrap();
    drop(lock);
    let why = |target: &Path| {
        report
            .entries
            .iter()
            .find(|e| e.target == target.display().to_string())
            .map(|e| e.outcome.clone())
    };
    assert_eq!(
        why(&fresh.join("target")),
        Some(Outcome::Skipped {
            reason: "built-recently".into()
        }),
        "{:?}",
        report.entries
    );
    assert!(fresh.join("target/debug/incremental").exists());
    assert!(t.wt.join("target/debug/incremental").exists());
    assert!(t.main.join("target/debug/incremental").exists());
    assert!(mine.join("target/debug/incremental").exists());
    if !cfg!(windows) {
        assert_eq!(
            why(&t.wt.join("target/debug/incremental")),
            Some(Outcome::Skipped {
                reason: "build-running:cargo".into()
            })
        );
        assert_eq!(
            why(&t.main.join("target/debug/incremental")),
            Some(Outcome::Skipped {
                reason: "build-lock-held".into()
            })
        );
    }
    assert!(
        matches!(why(&mine.join("target")), Some(Outcome::Skipped { .. })),
        "{:?}",
        report.entries
    );
    // The main checkout's release profile holds no lock and goes.
    assert!(
        !t.main.join("target/release").exists(),
        "{:?}",
        report.entries
    );
}

/// A pass for short space goes in stages – caches inside build folders, whole build folders,
/// `node_modules`, `__pycache__` – within one the largest first, and stops at its goal.
#[test]
fn short_space_goes_caches_first_then_whole_folders_largest_first_and_stops_at_the_goal() {
    let s = sandbox();
    let t = two_trees(&s);
    let web = committed_node_repo(&s, "web");
    std::fs::write(web.join(".gitignore"), "node_modules/\n__pycache__/\n").unwrap();
    std::fs::create_dir_all(web.join("tools/__pycache__")).unwrap();
    write_synced(&web.join("tools/__pycache__/a.pyc"), 6, 200_000);
    age_secs(&web.join("tools"), HOUR);
    age_secs(&web.join("node_modules"), HOUR);
    let sys = cargo_sys();
    let mut c = ctx(&s, &sys);
    c.managed.extend([t.main.clone(), web.clone()]);
    only(
        &mut c,
        &[Item::RustTarget, Item::NodeModules, Item::FrameworkCaches],
    );
    let plan = run_automatic_cleanup(&c, repos_short(), Mode::Plan);
    let m = |rel: &str| t.main.join(rel).display().to_string();
    let w = |rel: &str| t.wt.join(rel).display().to_string();
    let order: Vec<String> = plan
        .entries
        .iter()
        .filter(|e| matches!(e.outcome, Outcome::WouldFree { .. }))
        .map(|e| e.target.clone())
        .collect();
    assert_eq!(
        order,
        [
            // Caches inside build folders, the largest first.
            m("target/release"),
            m("target/debug/incremental"),
            w("target/debug/incremental"),
            // Whole build folders, the largest first.
            m("target"),
            w("target"),
            web.join("node_modules").display().to_string(),
            // The largest of all, but cheap and last.
            web.join("tools/__pycache__").display().to_string(),
        ],
        "{:?}",
        plan.entries
    );
    // For real with a goal: the first two caches reach it, the rest stays.
    let report = run_automatic_cleanup(
        &c,
        Reason::ReposShort {
            need_bytes: 50_000,
            goal_free: 0,
        },
        Mode::Real,
    );
    assert!(report.target_reached, "{:?}", report.entries);
    assert!(!t.main.join("target/release").exists());
    assert!(!t.main.join("target/debug/incremental").exists());
    assert!(t.wt.join("target/debug/incremental").exists());
    assert!(t.main.join("target/debug/deps").exists());
    assert!(web.join("node_modules").exists());
    assert!(web.join("tools/__pycache__").exists());
}

/// A pass the user waits for learns what went so far after every removal.
#[test]
fn a_pass_tells_its_progress_after_every_removal() {
    let s = sandbox();
    let a = leftover(&s.temp, "a", 300_000);
    let b = leftover(&s.temp, "b", 200_000);
    let sys = Fake::quiet();
    let seen = Mutex::new(Vec::new());
    let tell = |freed: u64| seen.lock().unwrap().push(freed);
    let mut c = ctx(&s, &sys);
    c.progress = Some(&tell);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(!a.exists() && !b.exists());
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0] < seen[1] && seen[1] == report.freed, "{seen:?}");
}

/// [`cargo_repo`] under another name.
fn cargo_repo_named(s: &Sandbox, name: &str) -> PathBuf {
    let repo = s.home.join("dev").join(name);
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("Cargo.toml"), "[package]").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    repo
}

#[test]
fn the_storage_page_learns_per_part_what_went_and_why_the_rest_stays() {
    use super::status::{Kept, State};
    assert_eq!(Kept::of("built-recently"), Kept::Recent);
    assert_eq!(Kept::of("build-running:cargo"), Kept::InUse);
    assert_eq!(Kept::of("in-use-by:node"), Kept::InUse);
    assert_eq!(Kept::of("open-files-unknown"), Kept::Unknown);
    assert_eq!(Kept::of("target-elsewhere"), Kept::Protected);
    let s = sandbox();
    let idle = node_repo(&s, "idle");
    let busy = node_repo(&s, "busy");
    rest_repo(&idle, 20);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    c.managed.extend([idle, busy]);
    only(&mut c, &[Item::NodeModules]);
    let report = run_automatic_cleanup(&c, Reason::Confirmed, Mode::Real);
    let mut state = State::default();
    state.record(&report);
    let parts = state.parts(report.finished_at);
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].key, "build");
    assert!(parts[0].freed >= 50_000, "{parts:?}");
    // The person's repositories lose build output only after their confirmation (#1418): what
    // went counts as confirmed, never as freed by itself, and what stayed is no "stays for now".
    assert_eq!(parts[0].confirmed_day, parts[0].freed, "{parts:?}");
    assert_eq!(parts[0].auto_day, 0, "{parts:?}");
    assert!(parts[0].kept.is_empty(), "{parts:?}");
    let day = state.day(report.finished_at, None);
    assert_eq!((day.auto, day.auto_at), (0, 0));
    // A day later it is no longer "in the last 24 hours".
    let later = state.parts(report.finished_at + super::DAY);
    assert_eq!(later[0].confirmed_day, 0);
    // A plan changes nothing.
    let mut planned = State::default();
    planned.record(&run_automatic_cleanup(&c, Reason::Confirmed, Mode::Plan));
    assert!(planned.parts(report.finished_at).is_empty());
    assert!(planned.recent.is_empty());
}

/// A checkout with build output in a temp folder that checks over ssh keep young (#1917).
fn temp_checkout(temp: &Path, run: &str) -> (PathBuf, PathBuf, PathBuf) {
    let tree = temp.join("cmbuild").join(run);
    let target = tree.join("target");
    std::fs::create_dir_all(target.join("debug/.fingerprint")).unwrap();
    write_synced(&target.join("debug/big"), 1, 200_000);
    let modules = tree.join("app/node_modules/dep");
    std::fs::create_dir_all(&modules).unwrap();
    write_synced(&modules.join("index.js"), 2, 100_000);
    std::fs::write(tree.join("app/package.json"), "{}").unwrap();
    std::fs::write(tree.join("main.rs"), "fn main() {}").unwrap();
    (tree.clone(), target, tree.join("app/node_modules"))
}

#[test]
fn build_output_in_a_young_temp_folder_goes_its_sources_stay() {
    let s = sandbox();
    let (old_tree, old_target, old_modules) = temp_checkout(&s.temp, "issue7");
    age(&old_tree, 2);
    let (new_tree, new_target, _) = temp_checkout(&s.temp, "issue8");
    age_secs(&new_tree, 2 * 3600);
    // A named target folder without the run's tree around it, as `CARGO_TARGET_DIR` makes it.
    let named = s.temp.join("cmbuild/target-9");
    std::fs::create_dir_all(named.join("release/.fingerprint")).unwrap();
    write_synced(&named.join("release/x"), 3, 50_000);
    age(&named, 2);
    // Something written today keeps the shared folder young: no 7-day removal of it.
    let fresh = s.temp.join("cmbuild/fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    std::fs::write(fresh.join("note"), "x").unwrap();
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    assert!(!old_target.exists(), "{:?}", report.entries);
    assert!(!old_modules.exists());
    assert!(!named.exists());
    assert!(old_tree.join("main.rs").exists() && old_tree.join("app/package.json").exists());
    assert!(new_target.exists(), "rested less than a day");
    assert!(fresh.join("note").exists());
    assert!(report.freed >= 350_000);
    // While the disk runs low an hour of rest is enough.
    let report = run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(!new_target.exists(), "{:?}", report.entries);
    assert!(new_tree.join("main.rs").exists());
}

#[test]
fn build_output_in_temp_that_is_open_or_built_stays() {
    let s = sandbox();
    let (tree, target, modules) = temp_checkout(&s.temp, "issue7");
    age(&tree, 2);
    let mut sys = Fake::quiet();
    sys.cwds = Some(vec![("cargo".into(), tree.clone())]);
    sys.open = Some(vec![modules.join("dep/index.js")]);
    // The Windows rename probe needs a real open file in each output directory.
    #[cfg(windows)]
    let held = [
        std::fs::File::open(target.join("debug/big")).unwrap(),
        std::fs::File::open(modules.join("dep/index.js")).unwrap(),
    ];
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    let report = run_automatic_cleanup(&c, low(0), Mode::Real);
    #[cfg(windows)]
    drop(held);
    assert!(
        target.exists(),
        "a build tool works in the tree: {:?}",
        report.entries
    );
    assert!(modules.exists(), "a file in it is open");
    // The agent CLI's session folders are never looked into.
    let (live, live_target, _) = temp_checkout(&s.temp.join("claude"), "x");
    age(&live, 2);
    let sys = Fake::quiet();
    let mut c = ctx(&s, &sys);
    only(&mut c, &[Item::TempLeftovers]);
    std::fs::write(s.temp.join("claude/young"), "x").unwrap();
    let _ = run_automatic_cleanup(&c, low(0), Mode::Real);
    assert!(live_target.exists());
}

/// A daemon of a finished run: out of its worker's process tree (parent `init`), working in
/// the run's folder and holding a file there open.
#[cfg(unix)]
fn daemon_in(dir: &Path, marker: &Path) -> u32 {
    let script = format!(
        "perl -MPOSIX -e 'my ($d,$m)=@ARGV; fork && exit; POSIX::setsid(); fork && exit; \
         chdir $d; open my $f, \">\", \"$d/server.log\"; \
         open my $p, \">\", \"$m.tmp\"; print $p $$; close $p; rename \"$m.tmp\", $m; \
         $SIG{{TERM}}=\"IGNORE\"; sleep 120' '{}' '{}'",
        dir.display(),
        marker.display()
    );
    let status = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    for _ in 0..200 {
        if let Some(pid) = std::fs::read_to_string(marker)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the daemon did not start");
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    // A zombie is gone for this purpose.
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

#[cfg(unix)]
#[test]
fn a_run_folder_goes_only_after_the_daemon_in_it_ended_and_a_persons_process_stays() {
    let s = sandbox();
    let runs = s.temp.join("gitoodo/runs");
    // Case 1 of #2987: the folder carries its renamed name when the cleanup sees it.
    let orphan = leftover(&runs, ".tmpwvlzXm", 1_000);
    let outside = s.temp.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let daemon = daemon_in(&orphan, &s.temp.join("daemon.pid"));
    let mut person = std::process::Command::new("/bin/sleep")
        .arg("60")
        .current_dir(&orphan)
        .spawn()
        .unwrap();
    age(&orphan, 1);
    let mut c = ctx(&s, &Host);
    only(&mut c, &[Item::RunTemp]);
    run_automatic_cleanup(&c, Reason::Scheduled, Mode::Real);
    let daemon_left = pid_alive(daemon);
    let person_left = person.try_wait().unwrap().is_none();
    let _ = person.kill();
    let _ = person.wait();
    if daemon_left {
        let _ = std::process::Command::new("/bin/kill")
            .args(["-9", &daemon.to_string()])
            .status();
    }
    assert!(!daemon_left, "the daemon ended");
    assert!(person_left, "a person's process (it has a parent) stays");
}
