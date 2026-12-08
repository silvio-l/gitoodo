use super::*;
use std::io::{Read as _, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const FIXTURE_BYTES: u64 = 128 << 20;
const FIXTURE_RUN: &str = "r-0123456789";
const FIXTURE_ISSUE: &str = "fixture/owner/repo#17";
const HOLDER: &str = "unlinked_files::tests::hold_open_file";

struct Holder {
    child: Child,
    dir: tempfile::TempDir,
}

impl Holder {
    fn start(worker: bool, stubborn: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let executable = std::env::current_exe().unwrap();
        let mut command = if stubborn {
            let mut shell = Command::new("/bin/sh");
            shell.args(["-c", r#"trap '' TERM; exec "$@""#, "holder"]);
            shell.arg(executable);
            shell
        } else {
            Command::new(executable)
        };
        command
            .args(["--exact", HOLDER])
            .env("GITOODO_TEST_UNLINKED_FILE", dir.path())
            .env_remove(run::RUN_ID_ENV)
            .env_remove(work_key::WORK_ENV)
            .env_remove(work_key::ISSUE_ENV)
            .env_remove(crate::satellite::SATELLITE_ENV)
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        if worker {
            command
                .env(run::RUN_ID_ENV, FIXTURE_RUN)
                .env(work_key::WORK_ENV, FIXTURE_ISSUE);
        }
        let fixture = Self {
            child: command.spawn().unwrap(),
            dir,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !fixture.dir.path().join("ready").exists() {
            assert!(Instant::now() < deadline, "holder did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_file(fixture.dir.path().join("data")).unwrap();
        fixture
    }

    fn wait_for_signal(&mut self, signal: i32) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                assert_eq!(exit.signal(), Some(signal));
                return;
            }
            assert!(Instant::now() < deadline, "holder still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn hold_open_file() {
    let Some(dir) = std::env::var_os("GITOODO_TEST_UNLINKED_FILE") else {
        return;
    };
    let dir = Path::new(&dir);
    let mut file = std::fs::File::create(dir.join("data")).unwrap();
    file.write_all(&[1; 4096]).unwrap();
    file.set_len(FIXTURE_BYTES).unwrap();
    let duplicate = file.try_clone().unwrap();
    std::fs::write(dir.join("ready"), []).unwrap();
    std::io::stdin().read_exact(&mut [0]).unwrap();
    drop((file, duplicate));
}

#[test]
fn finds_size_and_pid_of_an_unlinked_file_on_other_descriptors() {
    let holder = Holder::start(false, false);
    let logs = tempfile::tempdir().unwrap();
    let found = inspect(holder.dir.path(), Some(logs.path()), false, |_, _| true).1;
    let files: Vec<_> = found
        .iter()
        .filter(|f| f.pid == holder.child.id())
        .collect();
    assert_eq!(files.len(), 1, "one file, even with two descriptors");
    assert_eq!(files[0].bytes, FIXTURE_BYTES);
    assert!(!files[0].process.is_empty());
    assert_eq!(files[0].run_id, None);
}

#[test]
fn stops_only_confirmed_ended_worker_holders() {
    let mut ended = Holder::start(true, false);
    let mut stubborn = Holder::start(true, true);
    let mut unrelated = Holder::start(false, false);
    let logs = tempfile::tempdir().unwrap();
    let inspect = |allow| {
        inspect(logs.path(), Some(logs.path()), false, |issue, _| {
            assert_eq!(issue, FIXTURE_ISSUE);
            allow
        })
        .1
    };
    let unknown = inspect(true);
    assert!(
        unknown
            .iter()
            .any(|f| { f.pid == ended.child.id() && f.run_id.as_deref() == Some(FIXTURE_RUN) }),
        "worker without an exit record is reported"
    );
    let at = crate::run_trace::now_ms();
    std::fs::write(
        logs.path().join("dispatcher.jsonl"),
        serde_json::json!({
            "ts": run::rfc3339_ms(at), "proc": "dispatcher",
            "event": "dispatch.worker_exit", "run_id": FIXTURE_RUN,
            "issue": FIXTURE_ISSUE, "ctx": { "host_lost": false }
        })
        .to_string(),
    )
    .unwrap();
    assert!(inspect(false).iter().any(|f| f.pid == ended.child.id()));
    let start = Instant::now();
    let found = inspect(true);
    assert!(found.iter().any(|f| f.pid == unrelated.child.id()));
    assert!(unrelated.child.try_wait().unwrap().is_none());
    ended.wait_for_signal(15);
    stubborn.wait_for_signal(9);
    assert!(start.elapsed() >= Duration::from_secs(10));
    assert!(
        !found
            .iter()
            .any(|f| f.pid == ended.child.id() || f.pid == stubborn.child.id())
    );
}

#[test]
fn hygiene_reply_preserves_findings_and_accepts_older_peers() {
    let old = serde_json::json!({"reply": "hygiene_found", "found": []});
    let reply: gitoodo_core::dispatcher_rpc::Reply = serde_json::from_value(old.clone()).unwrap();
    assert!(
        serde_json::to_value(reply)
            .unwrap()
            .get("unlinked_files")
            .is_none()
    );
    let mut new = old;
    new["unlinked_files"] = serde_json::json!([{
        "pid": 42, "process": "mysqld", "bytes": FIXTURE_BYTES, "issue": FIXTURE_ISSUE,
        "run_id": FIXTURE_RUN
    }]);
    let reply: gitoodo_core::dispatcher_rpc::Reply = serde_json::from_value(new.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(reply).unwrap()["unlinked_files"],
        new["unlinked_files"]
    );
}

#[test]
fn lsof_records_filter_by_volume_size_and_link_count() {
    let output = concat!(
        "p42\0cmysqld\0\n",
        "f9\0tREG\0D0x123\0s134217728\0i92\0k0\0n/private/tmp/log\0\n",
        "f10\0tREG\0D0x123\0s134217728\0i92\0k0\0n/private/tmp/log\0\n",
        "f11\0tREG\0D0x123\0s134217728\0i93\0k1\0\n",
        "f12\0tREG\0D0x456\0s134217728\0i94\0k0\0\n",
        "f13\0tREG\0D0x123\0s4096\0i95\0k0\0\n",
        "p88\0cpostgres\0\n",
        "f3\0tREG\0D0x123\0s268435456\0i92\0k0\0\n"
    );
    let files = parse_lsof(output, 0x123);
    assert_eq!(
        files
            .iter()
            .map(|f| (f.info.pid, f.info.process.as_str(), f.info.bytes))
            .collect::<Vec<_>>(),
        [(42, "mysqld", 128 << 20), (88, "postgres", 256 << 20)]
    );
}
