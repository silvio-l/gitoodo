//! The SSH bridge against a local fake `ssh` (`GITOODO_SSH`): handshake, spawn, list, kill and
//! the question forwarding that keeps the token on the main host (#308).

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::orchestration::dispatch::satellite::Link;
use gitoodo_core::satellite_client::Session;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Env {
    _dir: tempfile::TempDir,
    script: std::path::PathBuf,
    service: Child,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = self.service.kill();
        let _ = self.service.wait();
    }
}

/// The disk the service reads in every test (#1410): 100 GiB free of 200 GiB, whatever the disk
/// of the machine running the tests holds; a nearly full one would refuse every start.
const AMPLE_DISK: &str = "102400/204800";

/// Keeps the daily agent update of the satellite off (`agent_updates::TEST_OFF_ENV`): a test must
/// not update the agent tools of the machine running it (#2557).
const NO_AGENT_UPDATES: &str = "GITOODO_TEST_NO_AGENT_UPDATES";

fn satellite_dir() -> tempfile::TempDir {
    // `state/satellite.sock` must fit in sun_path even under a worker with a long TMPDIR.
    tempfile::tempdir_in("/tmp").unwrap()
}

/// Runs the satellite service in a private state folder and points the bridge at a fake `ssh`
/// that ignores the target and runs `gitoodo satellite --stdio` locally.
async fn setup() -> Env {
    setup_with(satellite_dir(), &[]).await
}

/// [`setup`] in `dir`, the service with the variables `vars` in addition.
async fn setup_with(dir: tempfile::TempDir, vars: &[(&str, std::path::PathBuf)]) -> Env {
    use std::os::unix::fs::PermissionsExt as _;
    let state = dir.path().join("state");
    let exe = env!("CARGO_BIN_EXE_gitoodo");
    let script = dir.path().join("fake-ssh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nexport GITOODO_STATE_DIR='{}'\nexport GITOODO_CONFIG_DIR='{}'\nexport {}='{AMPLE_DISK}'\nexport {NO_AGENT_UPDATES}=1\nexec '{exe}' satellite --stdio\n",
            state.display(),
            dir.path().join("config").display(),
            gitoodo_core::hygiene::disk::TEST_DISK_ENV,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let service = Command::new(exe)
        .arg("satellite")
        .env("GITOODO_STATE_DIR", &state)
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env(gitoodo_core::keep_awake::TEST_OFF_ENV, "1")
        .env("GITOODO_CONFIG_DIR", dir.path().join("config"))
        .env(gitoodo_core::hygiene::disk::TEST_DISK_ENV, AMPLE_DISK)
        .env(NO_AGENT_UPDATES, "1")
        .env_remove("XDG_RUNTIME_DIR")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .envs(vars.iter().map(|(k, v)| (*k, v.as_os_str())))
        .spawn()
        .unwrap();
    let mut env = Env {
        script,
        _dir: dir,
        service,
    };
    // Hashing several large debug executables in parallel can take much longer than five
    // seconds. An early bridge would start a detached service that Env cannot reap.
    let socket = state.join("satellite.sock");
    let startup_limit = Duration::from_secs(90);
    let ready = tokio::time::timeout(startup_limit, async {
        loop {
            let exited = env.service.try_wait().unwrap();
            assert!(
                exited.is_none(),
                "test satellite exited before listening on {socket:?}: {exited:?}"
            );
            if tokio::net::UnixStream::connect(&socket).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(
        ready.is_ok(),
        "test satellite did not listen on {socket:?} within {startup_limit:?}"
    );
    env
}

impl Env {
    fn open(&self) -> Session {
        Session::open_with(self.script.to_str().unwrap(), &Link::key("fake")).unwrap()
    }

    /// One request on a fresh bridge, after the version handshake.
    async fn call(&self, request: &Request) -> Result<Reply, String> {
        let mut s = self.open();
        s.call(&Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        })
        .await?;
        s.call(request).await
    }
}

#[tokio::test]
async fn bridge_protocol_and_ask_forwarding() {
    let env = setup().await;

    // Handshake: version and facts.
    let mut hello = env.open();
    match hello
        .call(&Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        })
        .await
        .unwrap()
    {
        Reply::Hello { os, .. } => assert!(!os.is_empty()),
        other => panic!("unexpected {other:?}"),
    }

    // Spawn, list, kill.
    let spawn = Request::Spawn {
        issue: "a/o/r#1".into(),
        worker: "gitoodo-1".into(),
        program: "sleep".into(),
        args: vec!["30".into()],
        cwd: "/tmp".into(),
        env: vec![],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: None,
        sub_agents: None,
        owner: None,
        resume: None,
    };
    assert_eq!(env.call(&spawn).await.unwrap(), Reply::Ok);
    match env.call(&Request::List).await.unwrap() {
        Reply::Workers { workers } => {
            assert_eq!(workers.len(), 1);
            assert_eq!(workers[0].issue, "a/o/r#1");
        }
        other => panic!("unexpected {other:?}"),
    }

    // Question forwarding: the satellite hands the block to a subscriber and waits for AskDone.
    let mut sub = env.open();
    sub.send(&Request::Subscribe { rejoin: false })
        .await
        .unwrap();
    assert_eq!(sub.recv::<Reply>().await.unwrap(), Some(Reply::Ok));
    let mut asker = env.open();
    let ask = tokio::spawn(async move {
        asker
            .call(&Request::Hello {
                version: env!("CARGO_PKG_VERSION").into(),
            })
            .await?;
        asker
            .call(&Request::Ask {
                issue: "a/o/r#1".into(),
                block: "QUESTION".into(),
            })
            .await
    });
    let Reply::AskForward { id, issue, block } = sub.recv::<Reply>().await.unwrap().unwrap() else {
        panic!("expected a forwarded question");
    };
    assert_eq!((issue.as_str(), block.as_str()), ("a/o/r#1", "QUESTION"));
    sub.send(&Request::AskDone { id, error: None })
        .await
        .unwrap();
    assert_eq!(ask.await.unwrap().unwrap(), Reply::Ok);

    // The confirmed question parks the worker: it is gone.
    tokio::time::sleep(Duration::from_millis(500)).await;
    match env.call(&Request::List).await.unwrap() {
        Reply::Workers { workers } => assert!(workers.is_empty()),
        other => panic!("unexpected {other:?}"),
    }

    // Report: a worker that ends on its own is reported exactly once; a running one shows its
    // silence; a worker the main host killed leaves no record.
    let quick = |issue: &str, program: &str, args: &[&str]| Request::Spawn {
        issue: issue.into(),
        worker: "gitoodo-2".into(),
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: "/tmp".into(),
        env: vec![],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: Some(format!("r-000000000{}", &issue[issue.len() - 1..])),
        sub_agents: None,
        owner: None,
        resume: None,
    };
    assert_eq!(
        env.call(&quick("a/o/r#2", "true", &[])).await.unwrap(),
        Reply::Ok
    );
    assert_eq!(
        env.call(&quick("a/o/r#3", "sleep", &["30"])).await.unwrap(),
        Reply::Ok
    );
    assert_eq!(
        env.call(&quick("a/o/r#4", "sleep", &["30"])).await.unwrap(),
        Reply::Ok
    );
    assert_eq!(
        env.call(&Request::Kill {
            issue: "a/o/r#4".into()
        })
        .await
        .unwrap(),
        Reply::Ok
    );
    tokio::time::sleep(Duration::from_millis(800)).await;
    let Reply::Report {
        exits, silent, ts, ..
    } = env.call(&Request::Report).await.unwrap()
    else {
        panic!("expected a report");
    };
    assert_eq!(exits.len(), 1, "{exits:?}");
    assert_eq!(exits[0].issue, "a/o/r#2");
    // The run ID comes back with the exit, with the satellite's clock (#749).
    assert_eq!(exits[0].run_id.as_deref(), Some("r-0000000002"));
    assert!(exits[0].at.is_some() && ts.is_some(), "{exits:?} {ts:?}");
    assert_eq!(silent.len(), 1, "{silent:?}");
    assert_eq!(silent[0].issue, "a/o/r#3");
    let Reply::Report { exits, .. } = env.call(&Request::Report).await.unwrap() else {
        panic!("expected a report");
    };
    assert!(exits.is_empty(), "drained");

    // The whole exchange (question forwarding included) worked without any account, token or
    // secret on the satellite: its config folder holds no file at all, and its state folder only
    // the service socket and its own log (#749); the question was posted by the main host, not
    // here.
    let files = |sub: &str| -> Vec<String> {
        std::fs::read_dir(env._dir.path().join(sub))
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(files("config").is_empty(), "config: {:?}", files("config"));
    let mut state = files("state");
    state.sort();
    // The emergency brake's file sizes between two looks (#2997), there once the first look of the
    // process watch ended (process IDs, paths and sizes of run processes; no secret).
    state.retain(|f| f != "emergency-brake.json");
    // Also the empty folder whose desktop leases the sleep lock watches, and on macOS the workers'
    // keychain guard (#1607), scripts and a build setting; no secret.
    let mut expected = vec!["desktop-wait", "logs", "satellite.sock"];
    if cfg!(target_os = "macos") {
        expected.push("worker-guard");
    }
    assert_eq!(state, expected);
    let log = std::fs::read_to_string(env._dir.path().join("state/logs/satellite.jsonl")).unwrap();
    assert!(
        log.lines()
            .all(|l| l.starts_with(r#"{"v":2,"#) && l.contains(r#""proc":"satellite""#)),
        "{log}"
    );

    // `gitoodo trace` on the main host asks for the satellite's own lines of a run (#749).
    let lines = trace_lines_with(&env, "r-0000000002", "satellite.worker_exit").await;
    assert!(
        lines
            .iter()
            .all(|l| l.contains(r#""run_id":"r-0000000002""#))
    );
}

/// The satellite names its build (the hash of its executable), and ends for an update only
/// while no worker runs there; `satellite --restart-idle` reports what it found.
#[tokio::test]
async fn the_service_names_its_build_and_restarts_only_when_idle() {
    let mut env = setup().await;
    let exe = env!("CARGO_BIN_EXE_gitoodo");
    let state = env._dir.path().join("state");
    let restart_idle = || {
        let out = Command::new(exe)
            .args(["satellite", "--restart-idle"])
            .env("GITOODO_STATE_DIR", &state)
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env("GITOODO_CONFIG_DIR", env._dir.path().join("config"))
            .env_remove("XDG_RUNTIME_DIR")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    let mut hello = env.open();
    match hello
        .call(&Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        })
        .await
        .unwrap()
    {
        Reply::Hello {
            build,
            arch,
            installed,
            ..
        } => {
            assert_eq!(
                build,
                gitoodo_core::build_id::of_file(std::path::Path::new(exe))
            );
            assert_eq!(arch.as_deref(), Some(std::env::consts::ARCH));
            assert_eq!(installed, None, "no other build waits");
        }
        other => panic!("unexpected {other:?}"),
    }
    // The service runs the installed build: nothing to restart.
    assert_eq!(restart_idle(), "restart=current");

    // A running worker is never stopped for an update.
    let spawn = Request::Spawn {
        issue: "a/o/r#9".into(),
        worker: "gitoodo-9".into(),
        program: "sleep".into(),
        args: vec!["30".into()],
        cwd: "/tmp".into(),
        env: vec![],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: None,
        sub_agents: None,
        owner: None,
        resume: None,
    };
    assert_eq!(env.call(&spawn).await.unwrap(), Reply::Ok);
    match env.call(&Request::RestartService).await {
        Err(message) => assert!(message.contains("busy:"), "{message}"),
        other => panic!("a busy service must refuse, got {other:?}"),
    }
    assert!(env.service.try_wait().unwrap().is_none());

    // Idle: it confirms and ends, so the next connection starts the installed build.
    let kill = Request::Kill {
        issue: "a/o/r#9".into(),
    };
    assert_eq!(env.call(&kill).await.unwrap(), Reply::Ok);
    let mut idle = false;
    for _ in 0..50 {
        if let Ok(Reply::Workers { workers }) = env.call(&Request::List).await
            && workers.is_empty()
        {
            idle = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(idle, "the worker did not end");
    assert_eq!(env.call(&Request::RestartService).await.unwrap(), Reply::Ok);
    let mut ended = false;
    for _ in 0..50 {
        if env.service.try_wait().unwrap().is_some() {
            ended = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ended, "the idle service did not end");
    // No service runs now: the next connection starts the installed build.
    assert_eq!(restart_idle(), "restart=none");
}

/// The satellite's log lines of `run_id`, once one of them contains `wanted` (the log is
/// written in the background).
async fn trace_lines_with(env: &Env, run_id: &str, wanted: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for _ in 0..20 {
        let request = Request::TraceLines {
            run_id: Some(run_id.into()),
            issue: None,
        };
        if let Ok(Reply::TraceLines { lines: got, .. }) = env.call(&request).await {
            lines = got;
        }
        if lines.iter().any(|l| l.contains(wanted)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        lines.iter().any(|l| l.contains(wanted)),
        "no {wanted} among {lines:?}"
    );
    lines
}

/// `host install` against a fake `ssh`/`scp` that work inside a temp "home": the binary arrives
/// with a matching checksum, and the handshake afterwards succeeds.
#[tokio::test]
async fn host_install_copies_and_verifies_the_binary() {
    use std::os::unix::fs::PermissionsExt as _;
    let env = setup().await;
    let dir = env._dir.path();
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let exe = env!("CARGO_BIN_EXE_gitoodo");
    let ssh = dir.join("fake-install-ssh");
    std::fs::write(
        &ssh,
        format!(
            "#!/bin/sh\nwhile [ \"$1\" != \"--\" ]; do shift; done; shift; shift\nif [ \"$1\" = gitoodo ]; then exec \"{}\"; fi\ncd '{}' && exec sh -c \"$1\"\n",
            env.script.display(),
            home.display()
        ),
    )
    .unwrap();
    let scp = dir.join("fake-scp");
    std::fs::write(
        &scp,
        format!(
            "#!/bin/sh\nwhile [ \"$1\" != \"--\" ]; do shift; done; shift\ncp \"$1\" '{}'/\"${{2#*:}}\"\n",
            home.display()
        ),
    )
    .unwrap();
    for f in [&ssh, &scp] {
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = Command::new(exe)
        .args(["host", "install", "fake"])
        .env("GITOODO_SSH", &ssh)
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env("GITOODO_SCP", &scp)
        .env("GITOODO_CONFIG_DIR", dir.join("install-config"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("installed"), "{stdout}");
    let installed = home.join(".local/bin/gitoodo");
    assert_eq!(
        std::fs::read(&installed).unwrap(),
        std::fs::read(exe).unwrap()
    );
    assert!(!home.join(".local/bin/gitoodo.upload").exists());
}

/// The arguments and token the fake agent noted for its start with `--resume`.
async fn resumed_run(out: &std::path::Path) -> Option<(String, String)> {
    for _ in 0..50 {
        let found = std::fs::read_dir(out).unwrap().flatten().find_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let pid = name.strip_prefix("args-")?.to_owned();
            let args = std::fs::read_to_string(e.path()).ok()?;
            let token = std::fs::read_to_string(out.join(format!("token-{pid}"))).ok()?;
            args.starts_with("--resume").then_some((args, token))
        });
        if let Some(run) = found {
            return Some(run);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

/// The worker machine's half of an account switch (#1274, #1284): a worker paused at the usage
/// limit ("paused until …") is ended and started again with the resume request once the machine
/// holds this computer's sign-in. It resumes its own session (`--resume <id>` with the resume
/// prompt, not the brief), gets the new token, and the machine no longer reports it paused.
#[tokio::test]
async fn a_limit_paused_worker_resumes_its_session_with_the_new_sign_in() {
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::agent::claude_store::STORE_ENV;
    use gitoodo_core::agent::login_transfer::{CLAUDE_TOKEN_ENV, Grant, Secret};
    use gitoodo_core::dispatcher_rpc::{HookEvent, Resume};
    use std::os::unix::fs::PermissionsExt as _;
    const ID: &str = "0f8e4a1c-2b3d-4e5f-8a9b-0c1d2e3f4a5b";
    const TOKEN: &str = concat!("sk", "-ant-oat01-NEWaccountFAKEfakeFAKEfake0123456789");
    let dir = satellite_dir();
    let root = dir.path().to_path_buf();
    let (home, claude) = (root.join("home"), root.join("claude"));
    let (tree, out) = (root.join("wt"), root.join("out"));
    for d in [&home, &claude, &tree, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    // An agent CLI named `claude` that notes its token and then its arguments (the marker
    // `resumed_run` looks for, so the token is there first), one file pair per process, then waits. Like Claude
    // Code it takes the token from its environment or, without one, from the store folder the
    // machine names (the user-only file: tests write no keychain item).
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("claude");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\nt=\"${CLAUDE_TOKEN_ENV}\"\n[ -n \"$t\" ] || t=$(sed -n 's/.*\"accessToken\":\"\\([^\"]*\\)\".*/\\1/p' \"${STORE_ENV}/.credentials.json\" 2>/dev/null)\nprintf '%s' \"$t\" > \"{0}/token-$$\"\nprintf '%s\\n' \"$@\" > \"{0}/args-$$\"\nexec sleep 30\n",
            out.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = setup_with(
        dir,
        &[
            ("HOME", home.clone()),
            ("CLAUDE_CONFIG_DIR", claude.clone()),
            ("CODEX_HOME", root.join("codex")),
        ],
    )
    .await;
    let spawn = |args: Vec<String>, resume: Option<Resume>| Request::Spawn {
        issue: "a/o/r#15".into(),
        worker: "gitoodo-15".into(),
        program: program.display().to_string(),
        args,
        cwd: tree.display().to_string(),
        env: vec![],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: None,
        sub_agents: None,
        owner: None,
        resume,
    };
    let started = vec![
        "--session-id".to_owned(),
        ID.to_owned(),
        "the brief".to_owned(),
    ];
    // The worker starts with this computer's old account (the machine has no own sign-in).
    let sign_in = |token: &str, account: &str| Request::Logins {
        grants: vec![Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(token),
            Some(account.into()),
        )],
        revoke: vec![],
    };
    assert_eq!(
        env.call(&sign_in(
            concat!("sk", "-ant-oat01-OLDaccountFAKE0123456789"),
            "111111111111"
        ))
        .await
        .unwrap(),
        Reply::Ok
    );
    assert_eq!(
        env.call(&spawn(started.clone(), None)).await.unwrap(),
        Reply::Ok
    );
    // Its session, where Claude Code keeps it.
    let real = tree.canonicalize().unwrap();
    let name: String = real
        .display()
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let project = claude.join("projects").join(name);
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(format!("{ID}.jsonl")), "{}\n").unwrap();
    // The weekly limit: the worker stops at its turn end and waits.
    let hook = Request::Hook {
        issue: "a/o/r#15".into(),
        event: HookEvent::StopFailure,
        usage: None,
        cost_micros: None,
        detail: None,
    };
    assert_eq!(env.call(&hook).await.unwrap(), Reply::Ok);
    let paused = |workers: &[gitoodo_core::dispatcher_rpc::WorkerInfo]| {
        workers.iter().any(|w| w.issue == "a/o/r#15" && w.limited)
    };
    match env.call(&Request::List).await.unwrap() {
        Reply::Workers { workers } => assert!(paused(&workers), "{workers:?}"),
        other => panic!("unexpected {other:?}"),
    }
    // This computer switched accounts: its sign-in arrives, then the resume.
    assert_eq!(
        env.call(&sign_in(TOKEN, "222222222222")).await.unwrap(),
        Reply::Ok
    );
    let kill = Request::Kill {
        issue: "a/o/r#15".into(),
    };
    assert_eq!(env.call(&kill).await.unwrap(), Reply::Ok);
    let mut restarted = false;
    for _ in 0..50 {
        if let Ok(Reply::Ok) = env
            .call(&spawn(started.clone(), Some(Resume { since: 0 })))
            .await
        {
            restarted = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(restarted, "the resumed worker did not start");
    // The resumed start noted its arguments and token.
    let (args, token) = resumed_run(&out).await.expect("a start with --resume");
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(&args[..2], ["--resume", ID]);
    assert!(!args.contains(&"the brief"), "{args:?}");
    assert!(
        args.last()
            .unwrap()
            .starts_with("Gitoodo was updated or restarted")
    );
    assert_eq!(token, TOKEN, "the new account's sign-in");
    // The tile's source: no longer paused.
    match env.call(&Request::List).await.unwrap() {
        Reply::Workers { workers } => {
            assert_eq!(workers.len(), 1);
            assert!(!paused(&workers), "{workers:?}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// One carried credential of `source` on the satellite, in its user-only file (the test service
/// writes no keychain item); returns the file.
async fn carry_credential(env: &Env, state: &std::path::Path, source: &str) -> std::path::PathBuf {
    use gitoodo_core::agent::login_transfer::Secret;
    use gitoodo_core::carry::{CredentialGrant, stamp};
    let value = "bridge-test-carried-value";
    let reply = env
        .call(&Request::SetupCredentials {
            source: source.into(),
            grants: vec![CredentialGrant {
                id: "FORGE_TOKEN".into(),
                stamp: stamp(value),
                secret: Secret::new(value),
            }],
            revoke: vec![],
        })
        .await
        .unwrap();
    assert!(
        matches!(&reply, Reply::SetupState(report) if report.credentials.len() == 1),
        "{reply:?}"
    );
    let file = state.join("carried-sign-in").join(format!("{source}.json"));
    assert!(
        file.exists(),
        "the credential is kept in the user-only file"
    );
    file
}

/// #1416, first way: a machine removed from the list while it was unreachable gets the drop
/// at its next contact, and nothing carried stays there.
#[tokio::test]
async fn a_recorded_drop_reaches_the_machine_at_its_next_contact() {
    use gitoodo_core::carry::revoke;
    let dir = satellite_dir();
    let state = dir.path().join("state");
    // The drop also takes back handed-on sign-ins: never this computer's own Codex login.
    let codex = dir.path().join("codex");
    let env = setup_with(dir, &[("CODEX_HOME", codex)]).await;
    let source = "studio-1a2b3c4d";
    let file = carry_credential(&env, &state, source).await;
    assert!(state.join("carried").join(source).is_dir());

    let main = tempfile::tempdir().unwrap();
    let host = gitoodo_core::orchestration::config::HostConfig {
        name: "sat".into(),
        ssh: "fake".into(),
        ..Default::default()
    };
    revoke::add(main.path(), revoke::Revocation::of(&host, 100)).unwrap();
    let owed = revoke::load(main.path()).remove(0);
    revoke::deliver_with(env.script.to_str().unwrap(), &owed.link(), source)
        .await
        .unwrap();
    revoke::settle(main.path(), &owed.name, owed.since).unwrap();

    assert!(!state.join("carried").join(source).exists());
    assert!(!file.exists(), "no carried credential stays");
    assert!(revoke::load(main.path()).is_empty(), "the drop is settled");
    let Reply::SetupState(report) = env
        .call(&Request::SetupState {
            source: source.into(),
        })
        .await
        .unwrap()
    else {
        panic!("no state");
    };
    assert!(!report.holds());
}

/// #1416, second way: a service that starts and finds a main host out of touch for longer
/// than the expiry drops its carried setup by itself, without any message.
#[tokio::test]
async fn the_service_drops_a_setup_whose_main_host_is_out_of_touch() {
    use gitoodo_core::carry::lifetime::{CONTACT_FILE, EXPIRY_SECS, now_secs};
    let dir = satellite_dir();
    let state = dir.path().join("state");
    let stale = state.join("carried").join("gone-host");
    let fresh = state.join("carried").join("polling-host");
    for (folder, at) in [
        (&stale, now_secs() - EXPIRY_SECS - 60),
        (&fresh, now_secs()),
    ] {
        std::fs::create_dir_all(folder.join("home")).unwrap();
        std::fs::write(folder.join("home").join("hook.sh"), "echo hi").unwrap();
        std::fs::write(folder.join(CONTACT_FILE), at.to_string()).unwrap();
    }
    let secrets = state.join("carried-sign-in");
    std::fs::create_dir_all(&secrets).unwrap();
    let stale_file = secrets.join("gone-host.json");
    std::fs::write(&stale_file, r#"{"FORGE_TOKEN":"bridge-test-stale"}"#).unwrap();
    let _env = setup_with(dir, &[]).await;
    for _ in 0..50 {
        if !stale.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        !stale.exists(),
        "the setup of the main host out of touch is gone"
    );
    assert!(!stale_file.exists(), "and its credentials");
    assert!(
        fresh.join("home").join("hook.sh").exists(),
        "a polling one stays"
    );
}

/// The service's disk guard reads the disk it is given, not the one of the machine running the
/// tests (#1410): a nearly full disk refuses a new worker, an ample one takes it.
#[tokio::test]
async fn the_disk_guard_follows_the_disk_the_test_sets() {
    let spawn = |issue: &str| Request::Spawn {
        issue: issue.into(),
        worker: "gitoodo-1".into(),
        program: "sleep".into(),
        args: vec!["30".into()],
        cwd: "/tmp".into(),
        env: vec![],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: None,
        sub_agents: None,
        owner: None,
        resume: None,
    };
    let full = std::path::PathBuf::from("500/204800");
    let env = setup_with(
        satellite_dir(),
        &[(gitoodo_core::hygiene::disk::TEST_DISK_ENV, full)],
    )
    .await;
    // The first reading follows the start of the service at once; until then a start goes in.
    let mut refused = None;
    for n in 0..50 {
        match env.call(&spawn(&format!("a/o/r#{n}"))).await {
            Err(e) => {
                refused = Some(e);
                break;
            }
            Ok(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    let refused = refused.expect("a start on a nearly full disk is refused");
    assert!(refused.contains("almost full"), "{refused}");

    let env = setup().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(env.call(&spawn("a/o/r#1")).await.unwrap(), Reply::Ok);
    let _ = env
        .call(&Request::Kill {
            issue: "a/o/r#1".into(),
        })
        .await;
}
