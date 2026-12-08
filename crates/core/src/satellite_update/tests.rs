use super::*;

fn facts(outdated: bool, updating: bool) -> HostFacts {
    HostFacts {
        os: "linux".into(),
        cores: 8,
        free_memory_mb: 4096,
        workers: 1,
        outdated: outdated.then(|| "outdated build: box runs another build".to_owned()),
        updating,
        ..HostFacts::default()
    }
}

fn mismatch(remote: &str, updating: bool) -> HelloError {
    HelloError::Mismatch {
        remote: remote.into(),
        message: format!("satellite box runs gitoodo {remote}"),
        updating,
    }
}

fn online() -> HostState {
    HostState::Online {
        version: crate::version().into(),
        os: "linux".into(),
        cores: 8,
        free_memory_mb: 4096,
        workers: 0,
        commit: None,
    }
}

fn failed(kind: HostErrorKind) -> Result<HostState, HostError> {
    Err(HostError::new(kind, format!("{} broke", kind.as_str())))
}

#[test]
fn handshakes_say_what_is_needed() {
    assert_eq!(need_of(Ok(&facts(false, false))), Need::Current);
    assert_eq!(need_of(Ok(&facts(true, false))), Need::Update);
    assert_eq!(need_of(Ok(&facts(true, true))), Need::Waiting);
    // Another system behind this build's commit (#1435, #1465): updated, or waiting for its
    // switch.
    let behind = HostFacts {
        outdated: Some("outdated build: hp runs gitoodo 0.1.0 from an older source state".into()),
        ..facts(false, false)
    };
    assert_eq!(need_of(Ok(&behind)), Need::Update);
    let switching = HostFacts {
        updating: true,
        ..behind
    };
    assert_eq!(need_of(Ok(&switching)), Need::Waiting);
    assert_eq!(need_of(Err(&mismatch("0.0.1", false))), Need::Update);
    assert_eq!(need_of(Err(&mismatch("0.0.1", true))), Need::Waiting);
    // Unreadable versions are replaced; only a newer one is left alone.
    assert_eq!(need_of(Err(&mismatch("junk", false))), Need::Update);
    assert!(matches!(
        need_of(Err(&mismatch("999.0.0", false))),
        Need::Newer(m) if m.contains("999.0.0")
    ));
    for other in [
        HelloError::Unreachable {
            cause: crate::ssh_failure::Cause::NoAnswer,
            message: "down".into(),
        },
        HelloError::Missing("not installed".into()),
        HelloError::NotStarted("did not start".into()),
        HelloError::Protocol("odd".into()),
        HelloError::Start("no ssh".into()),
    ] {
        assert_eq!(need_of(Err(&other)), Need::Unknown, "{other:?}");
    }
}

/// The trigger: the first poll that finds another build starts one install, the next polls wait
/// for it instead of starting a second one.
#[test]
fn an_outdated_machine_is_installed_once_at_a_time() {
    let mut updater = Updater::default();
    assert_eq!(updater.observe("box", &Need::Update, 0), Observed::Install);
    assert_eq!(updater.get("box").unwrap().phase, Phase::Updating);
    assert!(updater.handles("box"));
    assert_eq!(updater.observe("box", &Need::Update, 20), Observed::Idle);
    // The poll during the install sees the new build already: the attempt still reports.
    assert_eq!(updater.observe("box", &Need::Current, 30), Observed::Idle);
    assert_eq!(updater.finish("box", Ok(online()), 40), Finished::Done);
    assert_eq!(updater.get("box"), None);
    assert!(updater.views().is_empty());
}

#[test]
fn an_up_to_date_machine_is_never_installed() {
    let mut updater = Updater::default();
    for now in [0, 20, 40] {
        assert_eq!(updater.observe("box", &Need::Current, now), Observed::Idle);
        assert_eq!(updater.observe("box", &Need::Unknown, now), Observed::Idle);
    }
    assert!(updater.views().is_empty());
    assert!(updater.handles("box"), "nothing to do is no notice either");
}

/// #1166: a machine that fails while unreachable is tried again as soon as it answers, not
/// after the rest of the back-off; a machine that stays reachable keeps the back-off.
#[test]
fn an_unreachable_machine_is_updated_as_soon_as_it_is_back() {
    let mut updater = Updater::default();
    assert_eq!(updater.observe("box", &Need::Update, 0), Observed::Install);
    assert_eq!(
        updater.finish("box", failed(HostErrorKind::Unreachable), 10),
        Finished::Retry
    );
    let retry = updater.get("box").unwrap().retry_at.unwrap();
    assert_eq!(updater.observe("box", &Need::Update, 20), Observed::Idle);
    assert_eq!(updater.observe("box", &Need::Unknown, 30), Observed::Idle);
    assert!(40 < retry, "the back-off still runs");
    assert_eq!(updater.observe("box", &Need::Update, 40), Observed::Install);
    // Failing again while reachable waits the back-off again.
    assert_eq!(
        updater.finish("box", failed(HostErrorKind::Unreachable), 50),
        Finished::Retry
    );
    assert_eq!(updater.observe("box", &Need::Update, 60), Observed::Idle);
}

/// Failures wait the machine-fault back-off and notice once, after [`NOTICE_AFTER`] of them;
/// later failures stay quiet, and a success ends it.
#[test]
fn failures_back_off_and_are_noticed_once() {
    let mut updater = Updater::default();
    let mut now = 0;
    let mut waits = Vec::new();
    let mut notices = Vec::new();
    for _ in 0..5 {
        assert_eq!(
            updater.observe("box", &Need::Update, now),
            Observed::Install
        );
        match updater.finish("box", failed(HostErrorKind::DownloadFailed), now) {
            Finished::Notice(notice) => notices.push(notice),
            Finished::Retry => {}
            other => panic!("{other:?}"),
        }
        let state = updater.get("box").unwrap();
        let retry = state.retry_at.unwrap();
        assert_eq!(
            updater.observe("box", &Need::Update, retry - 1),
            Observed::Idle,
            "no attempt before the back-off"
        );
        waits.push(retry - now);
        now = retry;
    }
    assert_eq!(waits, [60, 120, 300, 600, 900]);
    assert_eq!(notices.len(), 1, "one notice, not one per attempt");
    let notice = &notices[0];
    assert_eq!(notice.reason, "download_failed");
    assert!(
        notice.message.contains("could not be downloaded"),
        "{}",
        notice.message
    );
    assert!(notice.message.contains("download_failed broke"));
    let state = updater.get("box").unwrap();
    assert_eq!(state.phase, Phase::Failed);
    assert_eq!(state.reason.as_deref(), Some("download_failed"));
    assert!(!state.automatic());
    assert!(
        !updater.handles("box"),
        "its fault may raise its own notice now"
    );
    // Fixed (or updated by hand): the next poll finds the build and the entry goes.
    assert_eq!(
        updater.observe("box", &Need::Current, now),
        Observed::Resolved
    );
    assert_eq!(updater.get("box"), None);
}

#[test]
fn early_failures_retry_quietly_and_still_count_as_automatic() {
    let mut updater = Updater::default();
    updater.observe("box", &Need::Update, 0);
    assert_eq!(
        updater.finish("box", failed(HostErrorKind::Unreachable), 0),
        Finished::Retry
    );
    let state = updater.get("box").unwrap();
    assert_eq!(state.phase, Phase::Retrying);
    assert!(state.automatic());
    // An install that went through while the machine still reports its old build is a failure.
    updater.observe("box", &Need::Update, 60);
    let still = HostState::VersionMismatch {
        version: "0.1.0".into(),
        message: "outdated build".into(),
        updating: false,
        facts: None,
    };
    assert_eq!(updater.finish("box", Ok(still), 60), Finished::Retry);
    assert_eq!(
        updater.get("box").unwrap().reason.as_deref(),
        Some(STILL_OUTDATED)
    );
}

/// An install that reports success while the machine is still compared with another build (a
/// helper copy signed apart, say) never loops: another build seen right after it counts as a
/// failure with the back-off, and the third one is noticed once.
#[test]
fn an_install_that_does_not_hold_backs_off_instead_of_looping() {
    let mut updater = Updater::default();
    let mut now = 0;
    let mut installs = Vec::new();
    let mut notices = Vec::new();
    while now < 2_000 {
        match updater.observe("box", &Need::Update, now) {
            Observed::Install => {
                installs.push(now);
                assert_eq!(updater.finish("box", Ok(online()), now), Finished::Done);
            }
            Observed::Notice(notice) => notices.push(notice),
            Observed::Idle => {}
            Observed::Resolved => panic!("never current"),
        }
        now += 20;
    }
    // Install, seen outdated (1st failure), wait 60 s; install, 2nd, wait 120 s; install, 3rd
    // (noticed), wait 300 s; ... never once per poll.
    assert_eq!(installs, [0, 80, 220, 540, 1160]);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].reason, STILL_OUTDATED);
    assert!(
        notices[0].message.contains("still"),
        "{}",
        notices[0].message
    );
    assert_eq!(updater.get("box").unwrap().phase, Phase::Failed);
    // A confirmed install ends it quietly.
    let mut fine = Updater::default();
    assert_eq!(fine.observe("box", &Need::Update, 0), Observed::Install);
    assert_eq!(fine.finish("box", Ok(online()), 0), Finished::Done);
    assert_eq!(fine.observe("box", &Need::Current, 20), Observed::Idle);
    assert_eq!(fine.observe("box", &Need::Update, 40), Observed::Install);
}

/// A busy machine: installed now, the service switches once its workers are done; meanwhile no
/// second install, and once it runs the build its entry ends.
#[test]
fn a_busy_machine_installs_now_and_switches_later() {
    let mut updater = Updater::default();
    updater.observe("box", &Need::Update, 0);
    let waiting = HostState::VersionMismatch {
        version: "0.1.0".into(),
        message: "keeps the previous build until the workers are done".into(),
        updating: true,
        facts: None,
    };
    assert_eq!(updater.finish("box", Ok(waiting), 0), Finished::Waiting);
    let state = updater.get("box").unwrap();
    assert_eq!(state.phase, Phase::Waiting);
    assert!(state.automatic());
    assert_eq!(updater.observe("box", &Need::Waiting, 20), Observed::Idle);
    // Another system cannot tell that the update waits: it is asked again only after a while.
    assert_eq!(updater.observe("box", &Need::Update, 40), Observed::Idle);
    assert_eq!(
        updater.observe("box", &Need::Update, WAIT_RECHECK_SECS),
        Observed::Install
    );
    assert_eq!(
        updater.finish("box", Ok(online()), WAIT_RECHECK_SECS),
        Finished::Done
    );
}

/// #1464: a waiting machine is asked to switch at once and then every [`SWITCH_SECS`]; a poll
/// that cannot reach it mid-update keeps it waiting, and once it runs the build the entry ends.
#[test]
fn a_waiting_machine_is_asked_to_switch_and_survives_going_offline() {
    let mut updater = Updater::default();
    assert!(!updater.switch_due("box", 0), "nothing known");
    assert_eq!(updater.observe("box", &Need::Waiting, 0), Observed::Idle);
    assert!(updater.switch_due("box", 0));
    assert!(!updater.switch_due("box", 20));
    assert!(updater.switch_due("box", SWITCH_SECS));
    // Offline mid-update: still waiting, still automatic, no install, no notice.
    assert_eq!(updater.observe("box", &Need::Unknown, 80), Observed::Idle);
    let state = updater.get("box").unwrap();
    assert_eq!(state.phase, Phase::Waiting);
    assert!(state.automatic());
    assert!(updater.handles("box"));
    // Back with the build: resolved.
    assert_eq!(
        updater.observe("box", &Need::Current, 200),
        Observed::Resolved
    );
    assert!(!updater.switch_due("box", 300));
}

/// A switch that fails (the service there is busy or does not answer) is asked again later;
/// an install under way is never asked to switch, and a build of the source shows as such.
#[test]
fn a_failed_switch_is_asked_again_and_an_install_is_left_alone() {
    let mut updater = Updater::default();
    assert_eq!(updater.observe("box", &Need::Update, 0), Observed::Install);
    assert!(updater.note_build("box", BuildProgress::Building { steps: 0 }, 0));
    assert!(updater.get("box").unwrap().building);
    assert!(!updater.switch_due("box", 0), "installing, not waiting");
    let waiting = HostState::VersionMismatch {
        version: "0.1.0".into(),
        message: "busy".into(),
        updating: true,
        facts: None,
    };
    assert_eq!(updater.finish("box", Ok(waiting), 0), Finished::Waiting);
    assert!(!updater.get("box").unwrap().building);
    assert!(!updater.switch_due("box", 30), "just asked by the install");
    assert!(updater.switch_due("box", SWITCH_SECS));
    assert!(updater.switch_due("box", 2 * SWITCH_SECS), "asked again");
}

/// A build of the source reports its steps (#1466): shown once it compiled one, and the update
/// counts as going on while it beats and compiles something new.
#[test]
fn a_build_that_goes_on_is_progressing_and_shows_its_step() {
    let mut updater = Updater::default();
    assert_eq!(updater.observe("box", &Need::Update, 0), Observed::Install);
    assert!(!updater.progressing("box", 0), "no build reported yet");
    assert!(updater.note_build("box", BuildProgress::Building { steps: 0 }, 0));
    assert_eq!(
        updater.get("box").unwrap().build_step,
        None,
        "no step before the first crate"
    );
    assert!(!updater.note_build("box", BuildProgress::Building { steps: 40 }, 30));
    assert_eq!(updater.get("box").unwrap().build_step, Some(40));
    assert!(updater.progressing("box", 60));
    // Another computer's build holds the folder and goes on: waited for, still going on.
    updater.note_build("box", BuildProgress::Waiting { steps: 41 }, 90);
    assert!(updater.progressing("box", 120));
    // No beat for over two minutes: the build no longer counts as going on.
    assert!(!updater.progressing("box", 90 + 121));
    // Beats, but nothing new compiled for 20 minutes: stuck.
    let mut t = 90;
    while t <= 90 + BUILD_STALL_SECS {
        t += 30;
        updater.note_build("box", BuildProgress::Building { steps: 41 }, t);
    }
    assert!(
        !updater.progressing("box", t),
        "a build without new steps is stuck"
    );
    updater.note_build("box", BuildProgress::Building { steps: 42 }, t + 30);
    assert!(updater.progressing("box", t + 30));
    // Installed: the switch follows within its own bound.
    let waiting = HostState::VersionMismatch {
        version: "0.1.0".into(),
        message: "busy".into(),
        updating: true,
        facts: None,
    };
    let done = t + 60;
    assert_eq!(updater.finish("box", Ok(waiting), done), Finished::Waiting);
    let state = updater.get("box").unwrap();
    assert!(!state.building);
    assert_eq!(state.build_step, None);
    assert!(updater.progressing("box", done + SWITCH_MAX_SECS));
    assert!(!updater.progressing("box", done + SWITCH_MAX_SECS + 1));
    assert!(!updater.progressing("other", done));
}

/// A restart waits for its machine's update for half an hour, as long as the update provably
/// goes on, but never beyond the hard bound.
#[test]
fn the_update_hold_lasts_while_the_build_goes_on_up_to_its_bound() {
    assert!(!hold_over(HOLD_SECS - 1, false));
    assert!(hold_over(HOLD_SECS, false));
    assert!(!hold_over(HOLD_SECS, true));
    assert!(!hold_over(HOLD_MAX_SECS - 1, true));
    assert!(hold_over(HOLD_MAX_SECS, true));
    // The bound covers the longest build and the switch after it.
    let build = i64::try_from(crate::remote_build::BUILD_MAX_SECS).unwrap();
    assert!(HOLD_MAX_SECS >= build + 10 * 60);
}

/// No build for the machine: one notice, no further attempt (no loop).
#[test]
fn a_machine_without_a_build_is_named_once_and_not_tried_again() {
    let mut updater = Updater::default();
    updater.observe("intel", &Need::Update, 0);
    let Finished::Notice(notice) = updater.finish("intel", failed(HostErrorKind::NoBuild), 0)
    else {
        panic!("no build is noticed at once");
    };
    assert_eq!(notice.reason, "no_build");
    assert!(notice.message.contains("no Gitoodo build fits intel"));
    for now in [20, 3600, 86_400] {
        assert_eq!(updater.observe("intel", &Need::Update, now), Observed::Idle);
    }
    let state = updater.get("intel").unwrap();
    assert_eq!(state.phase, Phase::NoBuild);
    assert_eq!(state.retry_at, None);
    assert!(!state.automatic());
}

#[test]
fn a_newer_machine_is_never_downgraded() {
    let mut updater = Updater::default();
    let newer = Need::Newer("satellite box runs gitoodo 9.0.0, newer".into());
    assert_eq!(updater.observe("box", &newer, 0), Observed::Idle);
    let state = updater.get("box").unwrap();
    assert_eq!(state.phase, Phase::Newer);
    assert!(state.message.unwrap().contains("9.0.0"));
    assert!(!updater.handles("box"));
}

#[test]
fn every_reason_has_plain_words_and_the_status_reads_back() {
    for reason in REASONS {
        assert!(!plain(reason).is_empty());
        assert_eq!(static_reason(reason), reason);
    }
    assert_eq!(static_reason("other"), STILL_OUTDATED);
    let view = MachineUpdate {
        host: "box".into(),
        phase: Phase::Failed,
        reason: Some("upload_failed".into()),
        message: Some("scp failed".into()),
        failures: 3,
        retry_at: Some(900),
        building: false,
        build_step: None,
    };
    let wire = serde_json::to_value(&view).unwrap();
    assert_eq!(wire["phase"], "failed");
    assert_eq!(serde_json::from_value::<MachineUpdate>(wire).unwrap(), view);
}

/// The real install path against a fake machine (`ssh`/`scp` scripts that also answer the
/// handshake) and a fake release server: nothing leaves this computer.
#[cfg(unix)]
mod flows {
    use super::super::*;
    use crate::orchestration::dispatch::satellite::sha256_hex;
    use crate::remote_version::{asset_url, triple_for};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A base no test may reach: proves a flow needs no network.
    const CLOSED: &str = "http://127.0.0.1:9";

    /// `uname -sm`, `std::env::consts::OS` and `ARCH` of this process's system.
    fn local() -> (String, &'static str, &'static str) {
        let os = if std::env::consts::OS == "macos" {
            "Darwin"
        } else {
            "Linux"
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            other => other,
        };
        (
            format!("{os} {arch}"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    }

    /// A supported system that differs from this process's.
    fn foreign() -> (String, &'static str, &'static str) {
        if std::env::consts::OS == "linux" && std::env::consts::ARCH == "x86_64" {
            ("Darwin arm64".into(), "macos", "aarch64")
        } else {
            ("Linux x86_64".into(), "linux", "x86_64")
        }
    }

    /// One fake machine. Before an install its satellite reports `before` (version, build);
    /// after one (`activated` marker) it reports this version and `after_build`, and as
    /// `installed` the build that waits while `--restart-idle` answers `busy`.
    struct Machine<'a> {
        uname: &'a str,
        os: &'a str,
        arch: &'a str,
        before: (&'a str, Option<&'a str>),
        after_build: Option<&'a str>,
        installed: Option<&'a str>,
        restart: &'a str,
        upload_hash: &'a str,
        scp_fails: bool,
        /// The commit the satellite names before an install (after one: this build's).
        before_commit: Option<&'a str>,
        /// `cargo` is there (#1465).
        toolchain: bool,
        /// A build of the source there fails.
        build_fails: bool,
    }

    impl Machine<'static> {
        /// The knobs a test does not set.
        const fn plain() -> Self {
            Self {
                uname: "",
                os: "",
                arch: "",
                before: ("", None),
                after_build: None,
                installed: None,
                restart: "current",
                upload_hash: "",
                scp_fails: false,
                before_commit: None,
                toolchain: true,
                build_fails: false,
            }
        }
    }

    fn script(dir: &Path, name: &str, body: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    fn hello(
        m: &Machine<'_>,
        (version, build): (&str, Option<&str>),
        installed: Option<&str>,
        commit: Option<&str>,
    ) -> String {
        let mut reply = serde_json::json!({
            "reply": "hello",
            "version": version,
            "os": m.os,
            "cores": 8,
            "free_memory_mb": 4096,
            "workers": 1,
            "arch": m.arch,
        });
        if let Some(build) = build {
            reply["build"] = build.into();
        }
        if let Some(installed) = installed {
            reply["installed"] = installed.into();
        }
        if let Some(commit) = commit {
            reply["commit"] = commit.into();
            reply["protocol"] = crate::dispatcher_rpc::PROTOCOL.into();
        }
        reply.to_string()
    }

    fn tools(dir: &Path, m: &Machine<'_>) -> Tools {
        let d = dir.display();
        let (version, build) = m.before;
        let old = hello(m, (version, build), None, m.before_commit);
        let new = hello(
            m,
            (crate::version(), m.after_build),
            m.installed,
            crate::build_id::commit(),
        );
        let toolchain = if m.toolchain { "yes" } else { "no" };
        let build_step = if m.build_fails {
            "echo 'Compiling gitoodo-core' >&2; echo 'error[E0425]: cannot find value `x`' >&2; exit 1"
        } else {
            "touch \"$D/built\"; echo built=ok"
        };
        let mut check = format!("echo 'version=gitoodo {version}'");
        if let Some(build) = build {
            check.push_str(&format!("; echo 'build={build}  .local/bin/gitoodo'"));
        }
        let ssh = script(
            dir,
            "ssh",
            &format!(
                r#"for last in "$@"; do :; done
case "$last" in
  *"satellite --stdio"*) read line; if [ -f "{d}/activated" ]; then echo '{new}'; else echo '{old}'; fi ;;
  *"printf 'os="*) echo "os={uname}"; {check} ;;
  *"--restart-idle"*) touch "{d}/restarted"; echo "restart={restart}" ;;
  s=*) echo "{uname}" ;;
  "mkdir -p .cache/gitoodo-build"*) touch "{d}/asked_toolchain"; echo "toolchain={toolchain}" ;;
  "set -e; d="*) D="{d}"; {build_step} ;;
  *"echo lock=ok"*) touch "{d}/locked"; echo lock=ok ;;
  *"rm -rf lock"*) touch "{d}/released" ;;
  *"printf 'now="*) echo now=1 ;;
  "mkdir -p "*) : ;;
  f=*) echo "{hash}  .local/bin/gitoodo.upload" ;;
  "rm -f "*) touch "{d}/removed" ;;
  chmod*) touch "{d}/activated" ;;
  *kill*) touch "{d}/killed"; exit 1 ;;
  *) exit 1 ;;
esac"#,
                uname = m.uname,
                restart = m.restart,
                hash = m.upload_hash,
            ),
        );
        let scp = if m.scp_fails {
            script(dir, "scp", "echo 'lost connection' >&2; exit 1")
        } else {
            script(
                dir,
                "scp",
                &format!(
                    "for last in \"$@\"; do :; done; echo \"$last\" >> \"{d}/scp_to\"; touch \"{d}/copied\""
                ),
            )
        };
        Tools { ssh, scp }
    }

    /// One poll of the dispatcher's watcher: handshake, decision, install, result.
    async fn poll(
        updater: &mut Updater,
        tools: &Tools,
        cli: Option<&Path>,
        base: &str,
        now: i64,
    ) -> (Observed, Option<Finished>) {
        let link = Link::key("me@box");
        let hello = crate::satellite_client::handshake(&tools.ssh, &link)
            .await
            .map(|(_session, facts)| facts);
        let need = need_of(hello.as_ref());
        let observed = updater.observe("box", &need, now);
        if observed != Observed::Install {
            return (observed, None);
        }
        let result = install(tools, &link, cli, base, &|_| {}).await;
        (observed, Some(updater.finish("box", result, now)))
    }

    fn this_cli(dir: &Path) -> (std::path::PathBuf, String) {
        let cli = dir.join("gitoodo-cli");
        std::fs::write(&cli, b"this build").unwrap();
        (cli, sha256_hex(b"this build"))
    }

    #[tokio::test]
    async fn an_outdated_machine_on_this_system_is_updated_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, hash) = this_cli(dir.path());
        let mine = crate::build_id::reference().unwrap();
        let older = "0".repeat(64);
        let (uname, os, arch) = local();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), Some(&older)),
                after_build: Some(mine),
                installed: None,
                restart: "current",
                upload_hash: &hash,
                scp_fails: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (observed, finished) = poll(&mut updater, &tools, Some(&cli), CLOSED, 0).await;
        assert_eq!(observed, Observed::Install);
        assert_eq!(finished, Some(Finished::Done));
        for marker in ["copied", "activated", "restarted"] {
            assert!(dir.path().join(marker).exists(), "{marker}");
        }
        // The next poll finds it current: nothing more happens.
        std::fs::remove_file(dir.path().join("copied")).unwrap();
        let (observed, _) = poll(&mut updater, &tools, Some(&cli), CLOSED, 20).await;
        assert_eq!(observed, Observed::Idle);
        assert!(!dir.path().join("copied").exists());
        assert!(updater.views().is_empty());
    }

    #[tokio::test]
    async fn an_up_to_date_machine_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, hash) = this_cli(dir.path());
        let mine = crate::build_id::reference().unwrap();
        let (uname, os, arch) = local();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), Some(mine)),
                after_build: Some(mine),
                installed: None,
                restart: "current",
                upload_hash: &hash,
                scp_fails: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        for now in [0, 20, 40] {
            let (observed, finished) = poll(&mut updater, &tools, Some(&cli), CLOSED, now).await;
            assert_eq!((observed, finished), (Observed::Idle, None));
        }
        for marker in ["copied", "activated", "restarted"] {
            assert!(!dir.path().join(marker).exists(), "{marker}");
        }
    }

    /// Workers run there: the build is installed now, the service keeps serving them and
    /// switches once they are done. Nothing is stopped and nothing is copied twice.
    #[tokio::test]
    async fn a_busy_machine_gets_the_build_now_and_switches_later() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, hash) = this_cli(dir.path());
        let mine = crate::build_id::reference().unwrap();
        let older = "0".repeat(64);
        let (uname, os, arch) = local();
        let busy = Machine {
            uname: &uname,
            os,
            arch,
            before: (crate::version(), Some(&older)),
            after_build: Some(&older),
            installed: Some(mine),
            restart: "busy",
            upload_hash: &hash,
            scp_fails: false,
            ..Machine::plain()
        };
        let tools_busy = tools(dir.path(), &busy);
        let mut updater = Updater::default();
        let (_, finished) = poll(&mut updater, &tools_busy, Some(&cli), CLOSED, 0).await;
        assert_eq!(finished, Some(Finished::Waiting));
        assert!(dir.path().join("activated").exists());
        assert!(!dir.path().join("killed").exists(), "no worker is stopped");
        assert_eq!(updater.get("box").unwrap().phase, Phase::Waiting);
        // While the workers run, the handshake says the update waits: no second copy.
        std::fs::remove_file(dir.path().join("copied")).unwrap();
        let (observed, _) = poll(&mut updater, &tools_busy, Some(&cli), CLOSED, 20).await;
        assert_eq!(observed, Observed::Idle);
        assert!(!dir.path().join("copied").exists());
        // The workers are done, the service switched: current.
        let switched = tools(
            dir.path(),
            &Machine {
                after_build: Some(mine),
                installed: None,
                restart: "current",
                ..busy
            },
        );
        let (observed, _) = poll(&mut updater, &switched, Some(&cli), CLOSED, 40).await;
        assert_eq!(observed, Observed::Resolved);
        assert!(updater.views().is_empty());
    }

    #[tokio::test]
    async fn another_system_gets_the_verified_release_build() {
        let server = MockServer::start().await;
        let build = b"release build";
        let hash = sha256_hex(build);
        let (uname, os, arch) = foreign();
        let url = asset_url("", crate::version(), triple_for(&uname).unwrap());
        Mock::given(method("GET"))
            .and(path(format!("{url}.sha256")))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{hash}  gitoodo\n")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(url))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(build.to_vec()))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (cli, _) = this_cli(dir.path());
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: ("0.0.1", None),
                after_build: Some(&hash),
                installed: None,
                restart: "current",
                upload_hash: &hash,
                scp_fails: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (observed, finished) = poll(&mut updater, &tools, Some(&cli), &server.uri(), 0).await;
        assert_eq!(observed, Observed::Install);
        assert_eq!(finished, Some(Finished::Done));
        assert!(dir.path().join("copied").exists());
        assert!(dir.path().join("activated").exists());
        // Current now: no second download (the mocks expect one each).
        let (observed, _) = poll(&mut updater, &tools, Some(&cli), &server.uri(), 20).await;
        assert_eq!(observed, Observed::Idle);
    }

    #[tokio::test]
    async fn an_intel_mac_is_named_once_without_a_download() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, hash) = this_cli(dir.path());
        let tools = tools(
            dir.path(),
            &Machine {
                uname: "Darwin x86_64",
                os: "macos",
                arch: "x86_64",
                before: ("0.0.1", None),
                after_build: None,
                installed: None,
                restart: "current",
                upload_hash: &hash,
                scp_fails: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (_, finished) = poll(&mut updater, &tools, Some(&cli), CLOSED, 0).await;
        let Some(Finished::Notice(notice)) = finished else {
            panic!("{finished:?}");
        };
        assert_eq!(notice.reason, "no_build");
        assert!(
            notice.message.contains("Apple silicon"),
            "{}",
            notice.message
        );
        for now in [60, 900, 3600] {
            let (observed, finished) = poll(&mut updater, &tools, Some(&cli), CLOSED, now).await;
            assert_eq!((observed, finished), (Observed::Idle, None), "no loop");
        }
        assert!(!dir.path().join("copied").exists());
    }

    #[tokio::test]
    async fn a_missing_release_asset_is_named_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (uname, os, arch) = foreign();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: ("0.0.1", None),
                after_build: None,
                installed: None,
                restart: "current",
                upload_hash: "",
                scp_fails: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (_, finished) = poll(&mut updater, &tools, None, &server.uri(), 0).await;
        // Without the asset a build with its source here is built there instead (#1435); a build
        // without one names the missing build.
        if crate::remote_build::Source::of_this_build().await.is_some() {
            assert!(matches!(finished, Some(Finished::Done)), "{finished:?}");
        } else {
            assert!(
                matches!(&finished, Some(Finished::Notice(n)) if n.reason == "no_build"),
                "{finished:?}"
            );
        }
        let (observed, _) = poll(&mut updater, &tools, None, &server.uri(), 3600).await;
        assert_eq!(observed, Observed::Idle);
    }

    /// A failing copy backs off (1, then 2 minutes) and is noticed on the third failure with
    /// what failed; the installed build stays untouched.
    /// #1435, #1465: another system with this version but another commit (a dev build has no
    /// release) gets this build's source, built there, and runs this commit afterwards.
    #[tokio::test]
    async fn another_system_behind_is_built_from_this_source() {
        if crate::remote_build::Source::of_this_build().await.is_none() {
            return; // Not run from a Git checkout with this commit.
        }
        let dir = tempfile::tempdir().unwrap();
        let (uname, os, arch) = foreign();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), None),
                before_commit: Some("0123456789ab0123456789ab0123456789ab0123"),
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (observed, finished) = poll(&mut updater, &tools, None, CLOSED, 0).await;
        assert_eq!(observed, Observed::Install);
        assert_eq!(finished, Some(Finished::Done));
        for marker in [
            "asked_toolchain",
            "locked",
            "copied",
            "built",
            "released",
            "activated",
            "restarted",
        ] {
            assert!(dir.path().join(marker).exists(), "{marker}");
        }
        let sent = std::fs::read_to_string(dir.path().join("scp_to")).unwrap();
        assert!(sent.contains(crate::remote_build::REMOTE_ARCHIVE), "{sent}");
        // It runs this commit now: nothing more happens.
        std::fs::remove_file(dir.path().join("built")).unwrap();
        let (observed, _) = poll(&mut updater, &tools, None, CLOSED, 20).await;
        assert_eq!(observed, Observed::Idle);
        assert!(!dir.path().join("built").exists());
    }

    /// Another system behind without a Rust toolchain: nothing is copied, the attempts back
    /// off, and the one notice says what to install.
    #[tokio::test]
    async fn another_system_without_a_toolchain_is_named_once() {
        if crate::remote_build::Source::of_this_build().await.is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (uname, os, arch) = foreign();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), None),
                toolchain: false,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let mut notices = Vec::new();
        for now in [0, 60, 180, 480] {
            if let (_, Some(Finished::Notice(notice))) =
                poll(&mut updater, &tools, None, CLOSED, now).await
            {
                notices.push(notice);
            }
        }
        assert!(!dir.path().join("copied").exists(), "nothing copied");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].reason, "no_toolchain");
        assert!(
            notices[0].message.contains("rustup"),
            "{}",
            notices[0].message
        );
        let state = updater.get("box").unwrap();
        assert_eq!(state.reason.as_deref(), Some("no_toolchain"));
        assert!(!state.building);
    }

    /// A build that fails there keeps its last lines for the message, and nothing is
    /// installed.
    #[tokio::test]
    async fn a_failing_build_is_retried_and_says_why() {
        if crate::remote_build::Source::of_this_build().await.is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (uname, os, arch) = foreign();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), None),
                build_fails: true,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let (_, finished) = poll(&mut updater, &tools, None, CLOSED, 0).await;
        assert_eq!(finished, Some(Finished::Retry));
        assert!(!dir.path().join("activated").exists());
        assert!(
            dir.path().join("released").exists(),
            "the build folder is given back"
        );
        let state = updater.get("box").unwrap();
        assert_eq!(state.phase, Phase::Retrying);
        assert_eq!(state.reason.as_deref(), Some("build_failed"));
        let message = state.message.unwrap();
        assert!(message.contains("error[E0425]"), "{message}");
    }

    #[tokio::test]
    async fn a_failing_copy_backs_off_and_is_noticed_once() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, hash) = this_cli(dir.path());
        let older = "0".repeat(64);
        let (uname, os, arch) = local();
        let tools = tools(
            dir.path(),
            &Machine {
                uname: &uname,
                os,
                arch,
                before: (crate::version(), Some(&older)),
                after_build: None,
                installed: None,
                restart: "current",
                upload_hash: &hash,
                scp_fails: true,
                ..Machine::plain()
            },
        );
        let mut updater = Updater::default();
        let mut results = Vec::new();
        for now in [0, 30, 60, 120, 180, 380] {
            results.push(poll(&mut updater, &tools, Some(&cli), CLOSED, now).await);
        }
        let installs: Vec<_> = results
            .iter()
            .map(|(observed, _)| *observed == Observed::Install)
            .collect();
        // Attempts at 0, 60 (after 1 min) and 180 (after 2 min); 30, 120 and 380 wait.
        assert_eq!(installs, [true, false, true, false, true, false]);
        let Some(Some(Finished::Notice(notice))) = results.get(4).map(|r| r.1.clone()) else {
            panic!("{results:?}");
        };
        assert_eq!(notice.reason, "upload_failed");
        assert!(
            notice.message.contains("could not be copied"),
            "{}",
            notice.message
        );
        assert!(!dir.path().join("activated").exists());
        let state = updater.get("box").unwrap();
        assert_eq!(state.phase, Phase::Failed);
        assert_eq!(state.retry_at, Some(180 + 300));
    }
}
