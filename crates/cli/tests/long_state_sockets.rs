//! Foreground services (`classifier`, `dispatcher`, `satellite`) start and stay reachable by their
//! regular clients when `GITOODO_STATE_DIR` (or `HOME` as well) is too long for `sun_path`
//! (#2908), while separate state folders stay isolated and short state paths keep their direct
//! `<state>/<name>.sock` files and `0700`/`0600` permissions.

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use gitoodo_core::dispatcher_rpc::{self, Reply as DispatchReply, Request as DispatchRequest};
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::satellite_client::Session;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const AMPLE_DISK: &str = "102400/204800";
const NO_AGENT_UPDATES: &str = "GITOODO_TEST_NO_AGENT_UPDATES";

struct GuardedChild(Child);

impl Drop for GuardedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct IsolatedEnv {
    _root: tempfile::TempDir,
    home: PathBuf,
    config: PathBuf,
    state: PathBuf,
}

impl IsolatedEnv {
    /// Builds an isolated environment whose `state` path has at least `min_state_len` bytes and
    /// whose `home` path has at least `min_home_len` bytes.
    fn with_lengths(tag: &str, min_home_len: usize, min_state_len: usize) -> Self {
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let home = padded(root.path().join(format!("h-{tag}")), min_home_len);
        let config = root.path().join(format!("c-{tag}"));
        let state = padded(root.path().join(format!("s-{tag}")), min_state_len);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        Self {
            _root: root,
            home,
            config,
            state,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_gitoodo"));
        cmd.args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env("GITOODO_CONFIG_DIR", &self.config)
            .env("GITOODO_STATE_DIR", &self.state)
            .env(gitoodo_core::keep_awake::TEST_OFF_ENV, "1")
            .env(gitoodo_core::hygiene::disk::TEST_DISK_ENV, AMPLE_DISK)
            .env(NO_AGENT_UPDATES, "1")
            .stdin(Stdio::null());
        cmd
    }

    fn spawn_service(&self, name: &str) -> (GuardedChild, PathBuf) {
        let stderr_path = self._root.path().join(format!("{name}.stderr"));
        let stderr_file = std::fs::File::create(&stderr_path).unwrap();
        let child = self
            .command(&[name])
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file))
            .spawn()
            .unwrap();
        (GuardedChild(child), stderr_path)
    }

    fn run_client(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn fake_ssh_script(&self) -> PathBuf {
        let exe = env!("CARGO_BIN_EXE_gitoodo");
        let script = self._root.path().join("fake-ssh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nexec /usr/bin/env -i HOME='{}' PATH='/usr/bin:/bin' GITOODO_TEST_FAKE_KEYCHAIN=1 GITOODO_CONFIG_DIR='{}' GITOODO_STATE_DIR='{}' {}='1' {}='{AMPLE_DISK}' {NO_AGENT_UPDATES}=1 '{exe}' satellite --stdio\n",
                self.home.display(),
                self.config.display(),
                self.state.display(),
                gitoodo_core::keep_awake::TEST_OFF_ENV,
                gitoodo_core::hygiene::disk::TEST_DISK_ENV,
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }
}

fn padded(mut path: PathBuf, min_len: usize) -> PathBuf {
    while path.as_os_str().len() < min_len {
        let need = (min_len - path.as_os_str().len()).min(40);
        let segment = "x".repeat(need.max(4));
        path = path.join(segment);
    }
    path
}

fn wait_until(
    limit: Duration,
    child: &mut GuardedChild,
    stderr_path: &Path,
    mut ready: impl FnMut() -> bool,
) {
    let start = Instant::now();
    while start.elapsed() < limit {
        if ready() {
            return;
        }
        let exited = child.0.try_wait().unwrap();
        assert!(
            exited.is_none(),
            "service exited early with {exited:?}: {}",
            std::fs::read_to_string(stderr_path).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        ready(),
        "service did not become ready within {limit:?}: {}",
        std::fs::read_to_string(stderr_path).unwrap_or_default()
    );
}

fn assert_private_socket(socket: &Path) {
    let sock_mode = std::fs::symlink_metadata(socket)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(
        sock_mode,
        0o600,
        "socket {} mode {sock_mode:o}",
        socket.display()
    );
    let dir = socket.parent().unwrap();
    let dir_mode = std::fs::symlink_metadata(dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        dir_mode,
        0o700,
        "socket folder {} mode {dir_mode:o}",
        dir.display()
    );
}

#[tokio::test]
async fn all_three_services_start_and_stay_isolated_with_long_state_paths() {
    // 120+ byte state dirs make direct `<state>/{daemon,satellite,dispatcher}.sock` 132..136 bytes
    // (> 104-byte macOS SUN_LEN), matching the reproduction from #2831.
    let env_a = IsolatedEnv::with_lengths("a", 0, 120);
    let env_b = IsolatedEnv::with_lengths("b", 0, 120);
    assert!(env_a.state.join("daemon.sock").as_os_str().len() >= 130);
    assert!(env_a.state.join("satellite.sock").as_os_str().len() >= 132);
    assert!(env_a.state.join("dispatcher.sock").as_os_str().len() >= 134);

    let (mut classifier_a, cls_err_a) = env_a.spawn_service("classifier");
    let (mut dispatcher_a, dsp_err_a) = env_a.spawn_service("dispatcher");
    let (mut satellite_a, sat_err_a) = env_a.spawn_service("satellite");

    // Classifier reachable through its regular CLI client (`gitoodo status --json`).
    wait_until(
        Duration::from_secs(15),
        &mut classifier_a,
        &cls_err_a,
        || env_a.run_client(&["status", "--json"]).status.success(),
    );
    let status_out = env_a.run_client(&["status", "--json"]);
    assert!(status_out.status.success(), "{status_out:?}");
    let _: serde_json::Value = serde_json::from_slice(&status_out.stdout).unwrap();

    // Dispatcher reachable through its regular CLI client (`gitoodo usage --json`).
    wait_until(
        Duration::from_secs(15),
        &mut dispatcher_a,
        &dsp_err_a,
        || env_a.run_client(&["usage", "--json"]).status.success(),
    );
    let usage_out = env_a.run_client(&["usage", "--json"]);
    assert!(usage_out.status.success(), "{usage_out:?}");
    let _: serde_json::Value = serde_json::from_slice(&usage_out.stdout).unwrap();

    // Satellite reachable through `gitoodo satellite --restart-idle` and `--stdio` bridge.
    wait_until(
        Duration::from_secs(15),
        &mut satellite_a,
        &sat_err_a,
        || {
            let out = env_a.run_client(&["satellite", "--restart-idle"]);
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("restart=current")
        },
    );
    let ssh_a = env_a.fake_ssh_script();
    let mut session_a = Session::open_with(ssh_a.to_str().unwrap(), &Link::key("a")).unwrap();
    let reply = session_a
        .call(&DispatchRequest::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        })
        .await
        .unwrap();
    assert!(matches!(reply, DispatchReply::Hello { .. }), "{reply:?}");

    // Another long state folder (`env_b`) sees none of `env_a`'s running services...
    assert!(
        !env_b.run_client(&["status", "--json"]).status.success(),
        "env_b reached env_a's classifier"
    );
    assert!(
        !env_b.run_client(&["usage", "--json"]).status.success(),
        "env_b reached env_a's dispatcher"
    );
    let idle_b = env_b.run_client(&["satellite", "--restart-idle"]);
    assert!(
        String::from_utf8_lossy(&idle_b.stdout).contains("restart=none"),
        "env_b reached env_a's satellite: {idle_b:?}"
    );

    // ...and starts its own three services side by side without socket collisions.
    let (mut classifier_b, cls_err_b) = env_b.spawn_service("classifier");
    let (mut dispatcher_b, dsp_err_b) = env_b.spawn_service("dispatcher");
    let (mut satellite_b, sat_err_b) = env_b.spawn_service("satellite");

    wait_until(
        Duration::from_secs(15),
        &mut classifier_b,
        &cls_err_b,
        || env_b.run_client(&["status", "--json"]).status.success(),
    );
    wait_until(
        Duration::from_secs(15),
        &mut dispatcher_b,
        &dsp_err_b,
        || env_b.run_client(&["usage", "--json"]).status.success(),
    );
    wait_until(
        Duration::from_secs(15),
        &mut satellite_b,
        &sat_err_b,
        || {
            let out = env_b.run_client(&["satellite", "--restart-idle"]);
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("restart=current")
        },
    );

    // Check socket locations (inside `<HOME>/.gitoodo-sock/<hash>`) and `0700`/`0600` permissions.
    let sock_root = env_a.home.join(".gitoodo-sock");
    let entries: Vec<PathBuf> = std::fs::read_dir(&sock_root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    for name in [
        "daemon.sock",
        dispatcher_rpc::SOCKET_NAME,
        dispatcher_rpc::SATELLITE_SOCKET_NAME,
    ] {
        assert_private_socket(&entries[0].join(name));
    }
}

#[test]
fn short_state_paths_keep_direct_sockets_and_permissions() {
    let env = IsolatedEnv::with_lengths("short", 0, 0);
    assert!(env.state.join("dispatcher.sock").as_os_str().len() <= 100);

    let (mut classifier, cls_err) = env.spawn_service("classifier");
    let (mut dispatcher, dsp_err) = env.spawn_service("dispatcher");
    let (mut satellite, sat_err) = env.spawn_service("satellite");

    wait_until(Duration::from_secs(15), &mut classifier, &cls_err, || {
        env.run_client(&["status", "--json"]).status.success()
    });
    wait_until(Duration::from_secs(15), &mut dispatcher, &dsp_err, || {
        env.run_client(&["usage", "--json"]).status.success()
    });
    wait_until(Duration::from_secs(15), &mut satellite, &sat_err, || {
        let out = env.run_client(&["satellite", "--restart-idle"]);
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("restart=current")
    });

    for name in [
        "daemon.sock",
        dispatcher_rpc::SOCKET_NAME,
        dispatcher_rpc::SATELLITE_SOCKET_NAME,
    ] {
        assert_private_socket(&env.state.join(name));
    }
    assert!(!env.home.join(".gitoodo-sock").exists());
}
