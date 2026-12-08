use super::release::{Archive, ChecksumSource};
use super::*;
#[cfg(unix)]
use crate::orchestration::dispatch::satellite::sha256_hex;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn linux() -> Machine {
    parse_probe("os=Linux x86_64\nuser=tester\nhome=/home/tester\nsystemd=yes\nlinger=no\n")
}

fn mac() -> Machine {
    parse_probe("os=Darwin arm64\nuser=ada\nhome=/Users/ada\n")
}

fn windows() -> Machine {
    parse_probe(
        "os=Windows x86_64\r\nuser=LAB\\ada\r\nhome=C:\\Users\\ada\r\ndata=C:\\Users\\ada\\AppData\\Local\r\n",
    )
}

fn repo() -> RunnerScope {
    RunnerScope::Repo {
        full_name: "team/app".into(),
    }
}

fn host() -> HostConfig {
    HostConfig {
        name: "lab".into(),
        ssh: "lab.local".into(),
        ..HostConfig::default()
    }
}

fn lay(kind: RunnerKind, machine: &Machine) -> Layout {
    layout(
        kind,
        release::pinned(kind),
        "lab",
        machine,
        "https://forge.example/",
        &repo(),
    )
    .unwrap()
}

#[test]
fn the_probe_and_the_system_are_read() {
    let m = linux();
    assert_eq!(m.user, "tester");
    assert_eq!(m.systemd, Some(true));
    assert_eq!(m.linger, Some(false));
    let w = windows();
    assert_eq!(w.user, "LAB\\ada");
    assert_eq!(w.data, "C:\\Users\\ada\\AppData\\Local");
    assert_eq!(
        Platform::from_uname("Darwin arm64").map(Platform::label),
        Some("macos-arm64".into())
    );
    assert_eq!(
        Platform::from_uname("Windows aarch64").map(Platform::label),
        Some("windows-arm64".into())
    );
    assert_eq!(Platform::from_uname("FreeBSD amd64"), None);
    assert_eq!(Platform::from_uname("Linux riscv64"), None);
}

#[test]
fn labels_match_the_gate_the_setup_writes() {
    let p = Platform::from_uname("Linux x86_64").unwrap();
    assert_eq!(labels(p), vec!["gitoodo-gate", "linux-x64"]);
    // The gate's checks are a POSIX script: a Windows runner does not take it.
    let w = Platform::from_uname("Windows x86_64").unwrap();
    assert_eq!(labels(w), vec!["windows-x64"]);
    // The repository setup picks the gate label among a forge's runners.
    let found = crate::forge::settings::CiRunners {
        runners: vec![crate::forge::settings::CiRunner {
            online: true,
            labels: labels(p),
        }],
        complete: true,
    };
    assert_eq!(
        crate::repo_setup::pick_runner(&found, None),
        crate::repo_setup::Runner::Found(GATE_LABEL.into())
    );
}

#[test]
fn the_layout_follows_each_system() {
    let l = lay(RunnerKind::Forgejo, &linux());
    assert_eq!(l.dir, "/home/tester/.local/share/gitoodo-ci-runner");
    assert_eq!(l.program, format!("{}/forgejo-runner", l.dir));
    assert_eq!(l.marker, format!("{}/.runner", l.dir));
    assert_eq!(l.service, ServiceKind::SystemdUser);
    assert_eq!(
        l.service_file,
        "/home/tester/.config/systemd/user/gitoodo-ci-runner.service"
    );
    assert_eq!(l.register_url, "https://forge.example");
    assert_eq!(l.name, "gitoodo-lab");

    let m = lay(RunnerKind::Github, &mac());
    assert_eq!(
        m.program,
        "/Users/ada/.local/share/gitoodo-ci-runner/runner/run.sh"
    );
    assert_eq!(m.service, ServiceKind::LaunchAgent);
    assert!(
        m.service_file
            .ends_with(&format!("/Library/LaunchAgents/{LAUNCH_AGENT_LABEL}.plist"))
    );
    assert_eq!(m.register_url, "https://forge.example/team/app");
    assert!(LAUNCH_AGENT_LABEL.ends_with(".ci-runner"));

    let w = lay(RunnerKind::Gitlab, &windows());
    assert_eq!(w.dir, "C:\\Users\\ada\\AppData\\Local\\gitoodo-ci-runner");
    assert_eq!(w.program, format!("{}\\gitlab-runner.exe", w.dir));
    assert_eq!(w.service, ServiceKind::ScheduledTask);
    assert_eq!(w.service_file, TASK_NAME);
}

#[test]
fn unsupported_machines_are_refused_before_anything_happens() {
    {
        let machine = mac();
        let err = layout(
            RunnerKind::Forgejo,
            "13.3.0",
            "lab",
            &machine,
            "https://f",
            &repo(),
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unsupported);
        assert!(err.message.contains("no configured"), "{}", err.message);
    }
    let mut no_systemd = linux();
    no_systemd.systemd = Some(false);
    let err = layout(
        RunnerKind::Gitea,
        "6.1.0",
        "lab",
        &no_systemd,
        "https://f",
        &repo(),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Unsupported);
    let mut odd = linux();
    odd.system = "SunOS sparc".into();
    assert!(
        layout(
            RunnerKind::Gitea,
            "6.1.0",
            "lab",
            &odd,
            "https://f",
            &repo()
        )
        .is_err()
    );
}

#[test]
fn the_preview_names_everything_the_user_must_know() {
    let l = lay(RunnerKind::Forgejo, &linux());
    let plan = build_plan(&host(), "acc", &l, &linux(), &repo(), SHA);
    assert_eq!(plan.program, "Forgejo Runner");
    assert_eq!(plan.version, release::FORGEJO_VERSION);
    assert_eq!(plan.linger, Some(false));
    assert!(!plan.run_untagged);
    let text = preview_text(&plan);
    for needle in [
        "Forgejo Runner 13.3.0",
        "official runner",
        "https://code.forgejo.org/forgejo/runner/releases/download/v13.3.0/forgejo-runner-13.3.0-linux-amd64",
        SHA,
        ".sha256",
        "verifies the download",
        "/home/tester/.local/share/gitoodo-ci-runner",
        "systemd user service gitoodo-ci-runner.service",
        "lingering",
        "account tester",
        "repository team/app",
        "gitoodo-lab",
        "gitoodo-gate, linux-x64",
        "host mode",
        "including jobs of pull requests",
        "runs its code on lab",
        "gitoodo host runner lab remove",
        "unregisters the runner",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    assert!(!text.contains("Already set up"));

    let g = lay(RunnerKind::Gitlab, &windows());
    let mut h = host();
    h.ci_runner = Some(CiRunnerConfig {
        account: "acc".into(),
        runner: RunnerKind::Gitlab,
        scope: repo(),
        name: "gitoodo-lab".into(),
        labels: vec!["windows-x64".into()],
        version: "19.0.0".into(),
        forge_id: Some(7),
    });
    let plan = build_plan(&h, "acc", &g, &windows(), &repo(), SHA);
    assert!(plan.run_untagged);
    assert_eq!(plan.linger, None);
    let text = preview_text(&plan);
    assert!(
        text.contains("scheduled task \"Gitoodo CI runner\""),
        "{text}"
    );
    assert!(text.contains("jobs without tags"), "{text}");
    assert!(
        text.contains("Already set up: GitLab Runner 19.0.0"),
        "{text}"
    );
    assert!(conflict(h.ci_runner.as_ref(), &plan).is_none());
    let other = build_plan(
        &h,
        "acc",
        &g,
        &windows(),
        &RunnerScope::Owner {
            owner: "team".into(),
        },
        SHA,
    );
    assert_eq!(
        conflict(h.ci_runner.as_ref(), &other).map(|e| e.kind),
        Some(ErrorKind::OtherRunner)
    );
}

#[test]
fn the_config_keeps_no_token_and_reads_back() {
    let config = CiRunnerConfig {
        account: "acc".into(),
        runner: RunnerKind::Forgejo,
        scope: repo(),
        name: "gitoodo-lab".into(),
        labels: vec!["gitoodo-gate".into(), "linux-x64".into()],
        version: "13.3.0".into(),
        forge_id: Some(3),
    };
    let text = serde_json::to_string(&config).unwrap();
    assert_eq!(
        text,
        r#"{"account":"acc","runner":"forgejo","scope":{"kind":"repo","full_name":"team/app"},"name":"gitoodo-lab","labels":["gitoodo-gate","linux-x64"],"version":"13.3.0","forge_id":3}"#
    );
    let back: CiRunnerConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(back, config);
    let mut h = host();
    h.ci_runner = Some(config);
    let json = serde_json::to_value(&h).unwrap();
    let again: HostConfig = serde_json::from_value(json).unwrap();
    assert_eq!(again, h);
    // A machine without a runner keeps its entry as before.
    assert!(
        serde_json::to_value(host())
            .unwrap()
            .get("ci_runner")
            .is_none()
    );
}

#[test]
fn the_token_goes_through_standard_input_only() {
    for kind in [
        RunnerKind::Forgejo,
        RunnerKind::Gitea,
        RunnerKind::Github,
        RunnerKind::Gitlab,
    ] {
        let l = lay(kind, &linux());
        let s = script::posix_install(&l, SHA, true);
        assert!(s.contains("IFS= read -r token"), "{kind:?}");
        assert!(!s.contains("--token"), "{kind:?}: {s}");
        assert!(!s.contains("token-file"), "{kind:?}");
        // The token is only in an environment assignment of the registration or in printf.
        for line in s.lines().filter(|l| l.contains("$token")) {
            assert!(
                line.contains("[ -n \"$token\" ]")
                    || line.contains("_TOKEN=\"$token\"")
                    || (line.starts_with("printf ") && line.contains("\"$token\" '")),
                "{kind:?}: {line}"
            );
        }
        assert!(
            s.contains("\ntoken=\n"),
            "{kind:?}: the token is dropped after use"
        );

        let w = lay(kind, &windows());
        let ps = script::windows_install(&w, SHA, true);
        assert!(ps.starts_with("$t=[Console]::In.ReadLine();"), "{kind:?}");
        if kind == RunnerKind::Forgejo {
            assert!(w.program.ends_with("forgejo-runner.exe"));
            assert!(ps.contains("@('https://forge.example', $t, 'gitoodo-lab') | & "));
            assert!(!ps.contains("CI_SERVER_TOKEN"));
        } else {
            assert!(ps.contains("Remove-Item Env:"), "{kind:?}");
        }
        assert!(!ps.contains("--token"), "{kind:?}");
        assert!(ps.contains("$t=$null"), "{kind:?}");
    }
}

#[test]
fn windows_runs_a_scheduled_task_of_the_user() {
    let w = layout(
        RunnerKind::Gitea,
        "6.1.0",
        "lab",
        &windows(),
        "https://f",
        &repo(),
    )
    .unwrap();
    let ps = script::windows_install(&w, SHA, true);
    assert!(ps.contains("Get-FileHash -Algorithm SHA256"));
    assert!(ps.contains("RegisterTaskDefinition('Gitoodo CI runner'"));
    assert!(ps.contains("Triggers.Create(9)"));
    assert!(ps.contains("Principal.RunLevel=0"));
    assert!(ps.contains("$u=[Security.Principal.WindowsIdentity]::GetCurrent().Name"));
    assert!(ps.contains("'daemon'") || ps.contains("\"daemon\""), "{ps}");
    let rm = script::windows_remove(&w);
    assert!(rm.contains("DeleteTask("));
    assert!(rm.contains("EndsWith('\\gitoodo-ci-runner')"));
    // The machine's shell gets it encoded.
    let cmd = script::install_command(
        crate::remote_machine::RemoteShell::PowerShell,
        &w,
        SHA,
        true,
    );
    assert!(cmd.contains("-EncodedCommand"), "{cmd}");
}

#[test]
fn macos_runs_a_launch_agent() {
    let m = lay(RunnerKind::Gitea, &mac());
    let plist = script::launch_agent(&m);
    assert!(plist.contains(&format!("<string>{LAUNCH_AGENT_LABEL}</string>")));
    assert!(plist.contains(
        "<string>/Users/ada/.local/share/gitoodo-ci-runner/gitea-runner</string><string>daemon</string>"
    ));
    assert!(plist.contains("<key>KeepAlive</key><true/>"));
    let s = script::posix_install(&m, SHA, true);
    assert!(s.contains("launchctl bootstrap"));
    let config = script::runner_config(&m);
    assert!(config.contains("- 'gitoodo-gate:host'"), "{config}");
    assert!(config.contains("- 'macos-arm64:host'"), "{config}");
    assert!(config.contains("capacity: 1"));
}

#[test]
fn failures_on_the_machine_name_their_step() {
    let err = machine_failure(
        "lab",
        Some(255),
        "ssh: connect to host lab port 22: refused",
    );
    assert_eq!(err.kind, ErrorKind::Unreachable);
    let err = machine_failure(
        "lab",
        Some(1),
        "gitoodo-ci-runner-error=checksum\nhttps://x: expected a, got b; nothing was installed\n",
    );
    assert_eq!(err.kind, ErrorKind::ChecksumMismatch);
    assert!(err.message.contains("nothing was installed"));
    let err = machine_failure(
        "lab",
        Some(1),
        "level=error msg=\"instance unreachable\"\ngitoodo-ci-runner-error=register\nthe runner could not register at https://f\n",
    );
    assert_eq!(err.kind, ErrorKind::RegisterFailed);
    assert!(
        err.message.contains("instance unreachable"),
        "{}",
        err.message
    );
    assert_eq!(
        machine_failure("lab", Some(2), "boom").kind,
        ErrorKind::CommandFailed
    );
}

#[test]
fn checksum_sources_are_shown() {
    let l = lay(RunnerKind::Github, &linux());
    assert_eq!(l.asset.archive, Archive::TarGz);
    assert!(matches!(
        l.asset.checksum,
        ChecksumSource::ReleaseNotes { ref key, .. } if key == "linux-x64"
    ));
}

/// Runs the real POSIX scripts on this computer against a fake runner, `curl`, `systemctl` and
/// `loginctl`, through a fake `ssh` that runs the command it is given.
#[cfg(unix)]
mod on_this_computer {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    const TOKEN: &str = "registration-secret-4711";

    fn exe(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: std::path::PathBuf,
        tools: Tools,
        link: Link,
        layout: Layout,
        sha: String,
    }

    /// A fake Gitea runner: `register` writes `.runner` and notes its argv and how it got the
    /// token.
    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let runner = root.join("runner-download");
        let runner_text = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}/argv'\n\
case \"$*\" in *register*) printf '%s' \"$GITEA_RUNNER_REGISTRATION_TOKEN\" > '{log}/env-token'; \
printf '{{\\n  \"id\": 42,\\n  \"uuid\": \"u\"\\n}}' > \"$(dirname \"$0\")/.runner\";; esac\n",
            log = root.display()
        );
        std::fs::write(&runner, &runner_text).unwrap();
        let sha = sha256_hex(runner_text.as_bytes());
        exe(
            &bin.join("curl"),
            &format!(
                "#!/bin/sh\nwhile [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then shift; cp '{}' \"$1\"; fi; shift; done\n",
                runner.display()
            ),
        );
        exe(
            &bin.join("systemctl"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}/systemctl'\ncase \"$*\" in *is-active*) exit 3;; esac\nexit 0\n",
                root.display()
            ),
        );
        exe(&bin.join("loginctl"), "#!/bin/sh\necho yes\n");
        // `ssh … -- target command`: runs the command with the fakes first on PATH.
        let ssh = root.join("ssh");
        exe(
            &ssh,
            &format!(
                "#!/bin/sh\nfor a; do last=$a; done\nPATH='{}':\"$PATH\" exec sh -c \"$last\"\n",
                bin.display()
            ),
        );
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let machine = parse_probe(&format!(
            "os=Linux x86_64\nuser=tester\nhome={}\nsystemd=yes\n",
            home.display()
        ));
        let layout = layout(
            RunnerKind::Gitea,
            "6.1.0",
            "lab",
            &machine,
            "https://forge.example",
            &repo(),
        )
        .unwrap();
        Fixture {
            _tmp: tmp,
            tools: Tools {
                ssh: ssh.display().to_string(),
                scp: "scp".into(),
            },
            link: host().link(),
            layout,
            sha,
            root,
        }
    }

    #[tokio::test]
    async fn install_status_and_remove_run_end_to_end() {
        let f = fixture();
        let command = script::posix_install(&f.layout, &f.sha, true);
        assert!(!command.contains(TOKEN));
        let out = remote(
            &f.tools,
            &f.link,
            &command,
            Some(TOKEN),
            Duration::from_secs(60),
            Some(TOKEN),
        )
        .await
        .unwrap();
        assert_eq!(value(&out, "runner-id"), Some("42"), "{out}");
        assert_eq!(value(&out, "installed"), Some("6.1.0"));
        assert_eq!(value(&out, "linger"), Some("yes"));
        assert!(!out.contains(TOKEN));
        // The runner got the token through its environment, never on its command line.
        let env = std::fs::read_to_string(f.root.join("env-token")).unwrap();
        assert_eq!(env, TOKEN);
        let argv = std::fs::read_to_string(f.root.join("argv")).unwrap();
        assert!(!argv.contains(TOKEN), "{argv}");
        assert!(
            argv.contains(
                "register --no-interactive --instance https://forge.example --name gitoodo-lab"
            ),
            "{argv}"
        );
        // Nothing on disk holds it either.
        for entry in walk(Path::new(&f.layout.dir)) {
            let bytes = std::fs::read(&entry).unwrap_or_default();
            assert!(
                !String::from_utf8_lossy(&bytes).contains(TOKEN),
                "{}",
                entry.display()
            );
        }
        let unit = std::fs::read_to_string(&f.layout.service_file).unwrap();
        assert!(unit.contains("gitea-runner daemon --config"), "{unit}");
        let config = std::fs::read_to_string(format!("{}/config.yml", f.layout.dir)).unwrap();
        assert!(config.contains("'gitoodo-gate:host'"), "{config}");
        let calls = std::fs::read_to_string(f.root.join("systemctl")).unwrap();
        assert!(
            calls.contains("--user enable gitoodo-ci-runner.service"),
            "{calls}"
        );
        assert!(
            calls.contains("--user restart gitoodo-ci-runner.service"),
            "{calls}"
        );

        // Again: kept registration, no token needed.
        let again = remote(
            &f.tools,
            &f.link,
            &script::posix_install(&f.layout, &f.sha, false),
            None,
            Duration::from_secs(60),
            None,
        )
        .await
        .unwrap();
        assert_eq!(value(&again, "runner-id"), Some("42"));
        assert_eq!(
            std::fs::read_to_string(f.root.join("argv"))
                .unwrap()
                .matches("register")
                .count(),
            1
        );

        let status = remote(
            &f.tools,
            &f.link,
            &script::posix_status(&f.layout),
            None,
            Duration::from_secs(60),
            None,
        )
        .await
        .unwrap();
        assert_eq!(value(&status, "version"), Some("6.1.0"));
        assert_eq!(value(&status, "registered"), Some("yes"));
        assert_eq!(value(&status, "service"), Some("stopped"));

        let removed = remote(
            &f.tools,
            &f.link,
            &script::posix_remove(&f.layout),
            None,
            Duration::from_secs(60),
            None,
        )
        .await
        .unwrap();
        assert_eq!(value(&removed, "removed"), Some("yes"));
        assert!(!Path::new(&f.layout.dir).exists());
        assert!(!Path::new(&f.layout.service_file).exists());
        let calls = std::fs::read_to_string(f.root.join("systemctl")).unwrap();
        assert!(
            calls.contains("--user disable --now gitoodo-ci-runner.service"),
            "{calls}"
        );
        // Removing twice is fine.
        remote(
            &f.tools,
            &f.link,
            &script::posix_remove(&f.layout),
            None,
            Duration::from_secs(60),
            None,
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_wrong_checksum_installs_nothing() {
        let f = fixture();
        let err = remote(
            &f.tools,
            &f.link,
            &script::posix_install(&f.layout, SHA, true),
            Some(TOKEN),
            Duration::from_secs(60),
            Some(TOKEN),
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::ChecksumMismatch, "{}", err.message);
        assert!(
            err.message.contains("nothing was installed"),
            "{}",
            err.message
        );
        assert!(!err.message.contains(TOKEN));
        assert!(!Path::new(&f.layout.program).exists());
        assert!(!Path::new(&format!("{}/download.part", f.layout.dir)).exists());
        assert!(!f.root.join("argv").exists(), "the runner never ran");
        assert!(!Path::new(&f.layout.service_file).exists());
        assert!(
            !Path::new(&f.layout.dir).exists(),
            "the folder this run created stays"
        );
    }

    #[tokio::test]
    async fn a_token_in_the_machines_answer_is_scrubbed() {
        let f = fixture();
        let err = remote(
            &f.tools,
            &f.link,
            "IFS= read -r t; echo \"bad $t\" >&2; exit 4",
            Some(TOKEN),
            Duration::from_secs(60),
            Some(TOKEN),
        )
        .await
        .unwrap_err();
        assert!(!err.message.contains(TOKEN), "{}", err.message);
        assert!(err.message.contains("[redacted]"), "{}", err.message);
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    out.extend(walk(&p));
                } else {
                    out.push(p);
                }
            }
        }
        out
    }
}
