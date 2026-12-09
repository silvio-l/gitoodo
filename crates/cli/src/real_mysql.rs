//! The real run of the orphan watchdog and the emergency brake with a real MySQL test server
//! (#3000, part of #2987). All tests are ignored: they need a MySQL server program and take
//! a minute each. Run them with
//!
//! `GITOODO_MYSQL_BASE=<folder with bin/mysqld> cargo test -p gitoodo-cli real_mysql -- --ignored --test-threads=1 --nocapture`
//!
//! and read the printed log lines (run, process ID, program, reason).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "a manual test run that prints its evidence"
)]

use crate::emergency_brake::{History, Limits, check};
use crate::orphan_watch::{MARKER_ENV, sweep};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn base() -> PathBuf {
    PathBuf::from(
        std::env::var("GITOODO_MYSQL_BASE").expect("GITOODO_MYSQL_BASE: folder with bin/mysqld"),
    )
}

fn bin(name: &str) -> PathBuf {
    base().join("bin").join(name)
}

/// A server folder: the data folder is initialised, the paths are the server's own.
struct Server {
    dir: PathBuf,
}

impl Server {
    fn new(dir: &Path) -> Self {
        std::fs::create_dir_all(dir).unwrap();
        let status = Command::new(bin("mysqld"))
            .arg("--no-defaults")
            .arg("--initialize-insecure")
            .arg(format!("--basedir={}", base().display()))
            .arg(format!("--datadir={}", dir.join("db").display()))
            .arg(format!("--log-error={}", dir.join("init.err").display()))
            .status()
            .unwrap();
        assert!(status.success(), "initialising the data folder failed");
        Self {
            dir: dir.to_owned(),
        }
    }

    fn socket(&self) -> PathBuf {
        // Sockets have a short path limit.
        PathBuf::from(format!("/tmp/gt3000-{}.sock", self.port()))
    }

    fn port(&self) -> u16 {
        let sum: u32 = self.dir.to_string_lossy().bytes().map(u32::from).sum();
        u16::try_from(34000 + sum % 2000).unwrap()
    }

    /// Starts the server the way an agent does: from a shell that ends at once (the server is
    /// then without a parent), `--daemonize` or put into the background.
    fn start(
        &self,
        marker: Option<&str>,
        tmpdir: Option<&Path>,
        extra: &[String],
        daemonize: bool,
    ) -> u32 {
        let mut args = vec![
            "--no-defaults".to_owned(),
            format!("--basedir={}", base().display()),
            format!("--datadir={}", self.dir.join("db").display()),
            format!("--socket={}", self.socket().display()),
            format!("--port={}", self.port()),
            "--mysqlx=OFF".to_owned(),
            format!("--pid-file={}", self.dir.join("mysqld.pid").display()),
            format!("--log-error={}", self.dir.join("err.log").display()),
        ];
        args.extend(extra.iter().cloned());
        if daemonize {
            args.push("--daemonize".to_owned());
        }
        let script = if daemonize {
            "\"$0\" \"$@\" >/dev/null 2>&1"
        } else {
            "nohup \"$0\" \"$@\" >/dev/null 2>&1 &"
        };
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(script)
            .arg(bin("mysqld"))
            .args(&args)
            .env_remove(MARKER_ENV)
            .stdin(Stdio::null());
        if let Some(m) = marker {
            cmd.env(MARKER_ENV, m);
        }
        if let Some(t) = tmpdir {
            cmd.env("TMPDIR", t);
        }
        assert!(cmd.status().unwrap().success());
        self.wait_ready()
    }

    fn wait_ready(&self) -> u32 {
        let until = Instant::now() + Duration::from_secs(90);
        while Instant::now() < until {
            if self.client("SELECT 1").is_some()
                && let Some(pid) = std::fs::read_to_string(self.dir.join("mysqld.pid"))
                    .ok()
                    .and_then(|t| t.trim().parse().ok())
            {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        panic!(
            "the server did not start: {}",
            std::fs::read_to_string(self.dir.join("err.log")).unwrap_or_default()
        );
    }

    fn client(&self, sql: &str) -> Option<()> {
        use std::io::Write as _;
        let mut child = Command::new(bin("mysql"))
            .arg("--no-defaults")
            .arg("-uroot")
            .arg(format!("--socket={}", self.socket().display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        child.stdin.take()?.write_all(sql.as_bytes()).ok()?;
        child.wait().ok()?.success().then_some(())
    }
}

/// `rm -rf` under a running server: it writes while the folder goes, so try again.
fn rm_rf(dir: &Path) {
    for _ in 0..20 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("could not delete {}", dir.display());
}

fn alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn program(pid: u32) -> String {
    let out = Command::new("/bin/ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn wait_gone(pid: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn shut_down(pid: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-9", &pid.to_string()])
        .status();
}

fn show(what: &str, lines: &[serde_json::Value]) {
    for line in lines {
        println!("LOG [{what}] {line}");
    }
}

fn setup(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("gt3000-{name}-"))
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path().canonicalize().unwrap().join("runs");
    std::fs::create_dir_all(&root).unwrap();
    (dir, root)
}

/// Case 1 of #2987: a server in the run's TMPDIR, the run folder deleted under it.
#[test]
#[ignore = "needs a MySQL server program"]
fn a_server_in_the_run_tmpdir_ends_when_its_worker_ended_and_its_folder_is_gone() {
    let (_keep, root) = setup("tmpdir");
    let run = root.join("5be6e83abf9d");
    let server = Server::new(&run.join("kev157"));
    let pid = server.start(Some("worker-ended-1"), Some(&run), &[], false);
    println!("started {} pid {pid} in {}", program(pid), run.display());
    rm_rf(&run);
    assert!(alive(pid), "the server runs after its folder is gone");
    let mut ended = Vec::new();
    let lines = gitoodo_core::logging::capture_json("orphan-watch", || ended = sweep(&root));
    show("orphan-watch", &lines);
    assert!(ended.contains(&pid), "the watchdog ended {ended:?}");
    assert!(wait_gone(pid), "the server is gone");
}

/// The same without the marker (a daemon that dropped the environment): the folder tells.
#[test]
#[ignore = "needs a MySQL server program"]
fn a_server_without_marker_in_a_deleted_run_folder_ends() {
    let (_keep, root) = setup("nomarker");
    let run = root.join("c0ffee123456");
    let server = Server::new(&run.join("kev158"));
    let pid = server.start(None, None, &[], true);
    println!("started {} pid {pid} in {}", program(pid), run.display());
    rm_rf(&run);
    let mut ended = Vec::new();
    let lines = gitoodo_core::logging::capture_json("orphan-watch", || ended = sweep(&root));
    show("orphan-watch", &lines);
    let gone = ended.contains(&pid) && wait_gone(pid);
    shut_down(pid);
    assert!(gone, "the watchdog ended {ended:?}");
}

/// Case 2 of #2987: `mktemp -d /tmp/…` and `--daemonize`, outside of worktree and run folder.
#[test]
#[ignore = "needs a MySQL server program"]
fn a_daemonized_server_in_slash_tmp_ends_by_its_marker_after_its_folder_was_deleted() {
    let (_keep, root) = setup("slashtmp");
    let dir = tempfile::Builder::new()
        .prefix("wl158.")
        .tempdir_in("/tmp")
        .unwrap();
    let server = Server::new(dir.path());
    let pid = server.start(Some("worker-ended-2"), None, &[], true);
    println!(
        "started {} pid {pid} in {}",
        program(pid),
        dir.path().display()
    );
    rm_rf(&dir.path().join("db"));
    let mut ended = Vec::new();
    let lines = gitoodo_core::logging::capture_json("orphan-watch", || ended = sweep(&root));
    show("orphan-watch", &lines);
    let gone = ended.contains(&pid) && wait_gone(pid);
    shut_down(pid);
    assert!(gone, "the watchdog ended {ended:?}");
}

fn small(deleted: u64, growth: u64) -> Limits {
    Limits {
        deleted,
        growth,
        window: Duration::from_secs(600),
    }
}

/// The general log keeps the text of every query: `mebibytes` of it.
fn flood(server: &Server, mebibytes: usize) {
    let sql = format!("SELECT '{}';\n", "x".repeat(1 << 20));
    for _ in 0..mebibytes {
        server.client(&sql);
    }
}

/// The brake: a log deleted and growing.
#[test]
#[ignore = "needs a MySQL server program"]
fn the_brake_ends_a_server_whose_deleted_log_grows() {
    let (_keep, root) = setup("brake-deleted");
    let run = root.join("a1b2c3d4e5f6");
    let server = Server::new(&run.join("kev157"));
    let log = run.join("kev157").join("mysqld.log");
    let pid = server.start(
        Some("worker-live-3"),
        Some(&run),
        &[
            "--general-log=1".to_owned(),
            "--innodb-redo-log-capacity=16M".to_owned(),
            format!("--general-log-file={}", log.display()),
        ],
        false,
    );
    println!("started {} pid {pid}, log {}", program(pid), log.display());
    std::fs::remove_file(&log).unwrap();
    flood(&server, 60);
    let mut history = History::default();
    let mut ended = Vec::new();
    let lines = gitoodo_core::logging::capture_json("emergency-brake", || {
        ended = check(&root, &small(30 << 20, u64::MAX), &mut history, false);
    });
    show("emergency-brake", &lines);
    let gone = ended.contains(&pid) && wait_gone(pid);
    shut_down(pid);
    assert!(gone, "the brake ended {ended:?}");
}

/// The brake: a log in view that grows fast.
#[test]
#[ignore = "needs a MySQL server program"]
fn the_brake_ends_a_server_whose_log_grows_fast() {
    let (_keep, root) = setup("brake-growth");
    let run = root.join("f6e5d4c3b2a1");
    let server = Server::new(&run.join("kev159"));
    let log = run.join("kev159").join("mysqld.log");
    let pid = server.start(
        Some("worker-live-4"),
        Some(&run),
        &[
            "--general-log=1".to_owned(),
            "--innodb-redo-log-capacity=16M".to_owned(),
            format!("--general-log-file={}", log.display()),
        ],
        false,
    );
    println!("started {} pid {pid}, log {}", program(pid), log.display());
    let mut history = History::default();
    let first = check(&root, &small(u64::MAX, 40 << 20), &mut history, false);
    assert!(first.is_empty());
    flood(&server, 60);
    let mut ended = Vec::new();
    let lines = gitoodo_core::logging::capture_json("emergency-brake", || {
        ended = check(&root, &small(u64::MAX, 40 << 20), &mut history, false);
    });
    show("emergency-brake", &lines);
    let gone = ended.contains(&pid) && wait_gone(pid);
    shut_down(pid);
    assert!(gone, "the brake ended {ended:?}");
    assert!(!log.exists(), "the grown log was removed");
}

/// A person's server stays: started in a terminal (it has a parent), and one started with
/// `--daemonize` by hand (no parent, but no marker and not in a run folder). The brake leaves
/// it alone though its log is deleted and big.
#[test]
#[ignore = "needs a MySQL server program"]
fn a_server_a_person_started_stays() {
    let (_keep, root) = setup("human");
    // Started from a terminal: the shell stays as its parent.
    let a = tempfile::Builder::new()
        .prefix("human-a.")
        .tempdir_in("/tmp")
        .unwrap();
    let server_a = Server::new(a.path());
    let mut shell = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!(
            "'{}' --no-defaults --basedir='{}' --datadir='{}' --socket='{}' --port={} --mysqlx=OFF \
             --pid-file='{}' --log-error='{}' >/dev/null 2>&1; true",
            bin("mysqld").display(),
            base().display(),
            a.path().join("db").display(),
            server_a.socket().display(),
            server_a.port(),
            a.path().join("mysqld.pid").display(),
            a.path().join("err.log").display(),
        ))
        .env_remove(MARKER_ENV)
        .spawn()
        .unwrap();
    let pid_a = server_a.wait_ready();
    // Started by hand with --daemonize: no parent any more.
    let b = tempfile::Builder::new()
        .prefix("human-b.")
        .tempdir_in("/tmp")
        .unwrap();
    let server_b = Server::new(b.path());
    let log = b.path().join("general.log");
    let pid_b = server_b.start(
        None,
        None,
        &[
            "--general-log=1".to_owned(),
            "--innodb-redo-log-capacity=16M".to_owned(),
            format!("--general-log-file={}", log.display()),
        ],
        true,
    );
    std::fs::remove_file(&log).unwrap();
    flood(&server_b, 60);
    println!(
        "started by a person: {} pid {pid_a} (with parent), {} pid {pid_b} (daemonized, log deleted)",
        program(pid_a),
        program(pid_b)
    );
    let mut ended = Vec::new();
    let mut braked = Vec::new();
    let lines = gitoodo_core::logging::capture_json("orphan-watch", || {
        ended = sweep(&root);
        braked = check(
            &root,
            &small(30 << 20, 40 << 20),
            &mut History::default(),
            false,
        );
    });
    show(
        "orphan-watch+brake (expected: no line for the two pids)",
        &lines,
    );
    std::thread::sleep(Duration::from_secs(2));
    let stays = alive(pid_a) && alive(pid_b);
    shut_down(pid_a);
    shut_down(pid_b);
    let _ = shell.wait();
    assert!(
        !ended.contains(&pid_a) && !ended.contains(&pid_b),
        "{ended:?}"
    );
    assert!(
        !braked.contains(&pid_a) && !braked.contains(&pid_b),
        "{braked:?}"
    );
    assert!(stays, "both servers of the person run on");
}
