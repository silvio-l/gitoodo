use super::*;

#[test]
fn only_commit_hashes_go_into_a_command() {
    assert!(valid_commit("0123abc"));
    assert!(valid_commit(&"a".repeat(40)));
    assert!(!valid_commit("012345"));
    assert!(!valid_commit("abc; rm -rf ~"));
    assert!(!valid_commit("$(id)aaaaaaa"));
    assert!(!valid_commit(""));
}

#[test]
fn the_toolchain_answer_is_read() {
    assert_eq!(parse_found("toolchain=yes\n").toolchain, Some(true));
    assert_eq!(
        parse_found("noise\r\ntoolchain=no\r\n"),
        Found {
            toolchain: Some(false),
            installed: None
        }
    );
    assert_eq!(parse_found(""), Found::default());
    let commit = "A".repeat(40);
    assert_eq!(
        parse_found(&format!("toolchain=yes\ninstalled={commit}\n")).installed,
        Some("a".repeat(40))
    );
    assert_eq!(parse_found("installed=; rm -rf ~").installed, None);
    assert!(installed_command(RemoteShell::Posix, &"c".repeat(40)).contains(INSTALLED_MARK));
}

/// Both shells: the build embeds the commit, writes the upload `activate_command` installs,
/// and looks for `cargo` where rustup puts it.
#[test]
fn the_build_speaks_the_machine_shell() {
    let commit = "c".repeat(40);
    let posix = build_command(RemoteShell::Posix, &commit, "token1234");
    assert!(
        posix.contains(&format!("GITOODO_COMMIT={commit}")),
        "{posix}"
    );
    assert!(posix.contains("--locked -p gitoodo-cli"));
    assert!(posix.contains(".local/bin/gitoodo.upload"));
    assert!(posix.contains("$HOME/.cargo/bin"));
    assert!(toolchain_command(RemoteShell::Posix).starts_with("mkdir -p .cache/gitoodo-build"));
    for shell in [RemoteShell::PowerShell, RemoteShell::Cmd] {
        let windows = build_command(shell, &commit, "token1234");
        assert!(windows.starts_with("powershell -NoProfile"), "{windows}");
        assert!(toolchain_command(shell).starts_with("powershell -NoProfile"));
        for command in [
            lock_command(shell, "token1234"),
            release_command(shell, "token1234"),
            progress_command(shell),
        ] {
            assert!(command.starts_with("powershell -NoProfile"), "{command}");
        }
    }
}

#[test]
fn a_failed_build_keeps_its_last_lines() {
    let log: String = (0..40).map(|i| format!("line {i}\n")).collect();
    let tail = build_tail(&format!("ssh failed: {log}"));
    assert!(tail.starts_with("line 25"), "{tail}");
    assert!(tail.ends_with("line 39"), "{tail}");
    let long = "x".repeat(5000);
    assert_eq!(build_tail(&long).chars().count(), MAX_LOG_CHARS);
    assert_eq!(build_tail(""), "");
}

/// The archive holds the workspace and the crates of the commit, nothing of the working tree.
#[tokio::test]
async fn the_archive_holds_only_the_commit_sources() {
    let Some(source) = Source::of_this_build().await else {
        return; // Not run from a Git checkout with this commit.
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("src.tar.gz");
    source.archive(&file).await.unwrap();
    let listed = std::process::Command::new("tar")
        .arg("-tzf")
        .arg(&file)
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.lines().any(|l| l == "Cargo.lock"), "{listed}");
    assert!(listed.lines().any(|l| l.starts_with("crates/core/")));
    // Every workspace member's manifest, or cargo stops there (#1894 added `src-mobile`).
    assert!(
        listed.lines().any(|l| l == "src-mobile/Cargo.toml"),
        "{listed}"
    );
    assert!(
        listed.lines().any(|l| l == "src-tauri/Cargo.toml"),
        "{listed}"
    );
    assert!(
        !listed
            .lines()
            .any(|l| l.starts_with("src/") || l.starts_with("site/"))
    );
    let missing = Source {
        commit: "0".repeat(40),
        ..source
    };
    assert!(!missing.exists().await);
    assert_eq!(
        missing.archive(&file).await.unwrap_err().kind,
        HostErrorKind::NoSource
    );
}

/// Windows keeps a build running after its connection was cut, and its open files keep the
/// folder from being unpacked again: with the lock held, such builds are ended first.
#[test]
fn a_windows_build_ends_lockless_builds_before_unpacking() {
    let script = windows_build_script();
    let own = script.find("if(-not (Own))").unwrap();
    let stop = script.find("$n=Stop-Foreign").unwrap();
    let unpack = script
        .find("Remove-Item -Recurse -Force -LiteralPath src")
        .unwrap();
    assert!(own < stop && stop < unpack, "{script}");
    assert!(script.contains("-p gitoodo-cli > ..\\build.log*"));
    assert!(script.contains("taskkill /T /F /PID"));
}

#[test]
fn lock_tokens_are_plain() {
    let token = new_token();
    assert!(valid_token(&token), "{token}");
    assert!(!valid_token("abc"));
    assert!(!valid_token("token; rm -rf ~"));
}

#[test]
fn the_lock_and_beat_answers_are_read() {
    assert_eq!(parse_lock("lock=ok\n"), Some(Lock::Held));
    assert_eq!(parse_lock("lock=stale\r\nlock=ok\r\n"), Some(Lock::Held));
    assert_eq!(
        parse_lock("lock=busy 42 17\n"),
        Some(Lock::Busy { steps: 42, age: 17 })
    );
    assert_eq!(
        parse_lock("lock=busy  \n"),
        Some(Lock::Busy { steps: 0, age: 0 })
    );
    assert_eq!(parse_lock("noise"), None);
    assert_eq!(
        parse_beat("now=1000\r\nbeat=990 12\r\nowner=abc12345\r\n"),
        Some(Beat {
            age: 10,
            steps: 12,
            owner: "abc12345".into()
        })
    );
    assert_eq!(parse_beat("now=1000\n"), None, "no build holds the folder");
    assert_eq!(
        parse_beat("now=1000\nbeat=\nowner=x\n"),
        None,
        "half written"
    );
}

/// Runs a POSIX command of this module in `home` as ssh would (it starts there).
#[cfg(unix)]
fn sh(home: &Path, command: &str) -> (bool, String) {
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(home)
        .env("HOME", home)
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

/// One build at a time holds the folder: a second waits, only the holder gives it back, and a
/// lock left behind (no beat for five minutes) is taken over.
#[cfg(unix)]
#[test]
fn the_build_folder_is_held_by_one_build_at_a_time() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let posix = RemoteShell::Posix;
    let lock = |token: &str| parse_lock(&sh(home, &lock_command(posix, token)).1);
    assert_eq!(lock("first111"), Some(Lock::Held));
    let Some(Lock::Busy { steps: 0, age }) = lock("second22") else {
        panic!("the second build waits");
    };
    assert!(age <= 1, "{age}");
    let beat = parse_beat(&sh(home, &progress_command(posix)).1).unwrap();
    assert_eq!(beat.owner, "first111");
    // Only the holder gives it back.
    assert!(sh(home, &release_command(posix, "second22")).0);
    assert!(matches!(lock("second22"), Some(Lock::Busy { .. })));
    assert!(sh(home, &release_command(posix, "first111")).0);
    assert_eq!(parse_beat(&sh(home, &progress_command(posix)).1), None);
    assert_eq!(lock("second22"), Some(Lock::Held));
    // Its build crashed: the beat is older than five minutes.
    let dir = home.join(".cache/gitoodo-build/lock");
    let old = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - u64::try_from(STALE_SECS).unwrap()
        - 5;
    std::fs::write(dir.join("beat"), format!("{old} 7\n")).unwrap();
    let out = sh(home, &lock_command(posix, "third333")).1;
    assert!(out.contains("lock=stale"), "{out}");
    assert_eq!(parse_lock(&out), Some(Lock::Held));
    assert_eq!(
        std::fs::read_to_string(dir.join("owner")).unwrap().trim(),
        "third333"
    );
    // A lock without a beat (its build ended right after taking it) holds until it is old.
    std::fs::remove_file(dir.join("beat")).unwrap();
    assert!(matches!(lock("fourth44"), Some(Lock::Busy { .. })));
}

/// The build beats with the crates compiled so far while it runs, installs the upload, and
/// stops when another build took the folder over.
#[cfg(unix)]
#[test]
fn the_build_beats_while_it_runs() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let bin = home.join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(
        &cargo,
        "#!/bin/sh\necho '   Compiling a v1'\necho '   Compiling b v1'\nsleep 10\n\
mkdir -p \"$CARGO_TARGET_DIR/satellite\"\nprintf x > \"$CARGO_TARGET_DIR/satellite/gitoodo\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let folder = home.join(".cache/gitoodo-build");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(home.join("empty")).unwrap();
    let archive = || {
        assert!(
            std::process::Command::new("tar")
                .arg("-czf")
                .arg(folder.join("src.tar.gz"))
                .arg("-C")
                .arg(home.join("empty"))
                .arg(".")
                .status()
                .unwrap()
                .success()
        );
    };
    let posix = RemoteShell::Posix;
    let commit = "c".repeat(40);
    let command = build_command(posix, &commit, "mine1234");
    let spawn = || {
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&command)
            .current_dir(home)
            .env("HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    // Without the lock nothing is unpacked over another build.
    archive();
    let (ok, out) = sh(home, &command);
    assert!(
        !ok && out.contains("another build holds the build folder"),
        "{out}"
    );
    assert!(folder.join("src.tar.gz").exists(), "left alone");
    assert_eq!(
        parse_lock(&sh(home, &lock_command(posix, "mine1234")).1),
        Some(Lock::Held)
    );
    let running = spawn();
    std::thread::sleep(std::time::Duration::from_millis(6500));
    let beat = parse_beat(&sh(home, &progress_command(posix)).1).unwrap();
    assert_eq!((beat.owner.as_str(), beat.steps), ("mine1234", 2));
    assert!(beat.age <= FRESH_SECS);
    let out = running.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("built=ok"));
    assert!(home.join(".local/bin/gitoodo.upload").exists());
    // Taken over meanwhile (its beat looked stale to another computer): it stops.
    archive();
    let running = spawn();
    std::thread::sleep(std::time::Duration::from_secs(2));
    std::fs::write(folder.join("lock/owner"), "other123\n").unwrap();
    let out = running.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("another build took over"));
}

/// A build that no longer links (objects of a build cut off midway) cleans the profile and builds
/// once more; any other failure is not built again.
#[cfg(unix)]
#[test]
fn a_build_that_no_longer_links_is_built_once_more_from_clean() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let bin = home.join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    // `stale` stands for the broken objects; `broken` for a real compile error.
    std::fs::write(
        bin.join("cargo"),
        "#!/bin/sh
t=\"$CARGO_TARGET_DIR/satellite\"
if [ \"$1\" = clean ]; then rm -rf \"$t\"; exit 0; fi
echo build >> \"$HOME/builds\"
if [ -e \"$HOME/broken\" ]; then echo 'error[E0425]: cannot find value'; exit 101; fi
if [ -e \"$t/stale\" ]; then echo 'error: linking with `cc` failed: exit status: 1'; exit 101; fi
mkdir -p \"$t\"; printf x > \"$t/gitoodo\"
",
    )
    .unwrap();
    std::fs::set_permissions(bin.join("cargo"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let folder = home.join(".cache/gitoodo-build");
    std::fs::create_dir_all(folder.join("target/satellite")).unwrap();
    std::fs::create_dir_all(home.join("empty")).unwrap();
    let posix = RemoteShell::Posix;
    assert_eq!(
        parse_lock(&sh(home, &lock_command(posix, "mine1234")).1),
        Some(Lock::Held)
    );
    let command = build_command(posix, &"c".repeat(40), "mine1234");
    let build = || {
        assert!(
            std::process::Command::new("tar")
                .arg("-czf")
                .arg(folder.join("src.tar.gz"))
                .arg("-C")
                .arg(home.join("empty"))
                .arg(".")
                .status()
                .unwrap()
                .success()
        );
        let _ = std::fs::remove_file(home.join("builds"));
        let (ok, out) = sh(home, &command);
        let builds = std::fs::read_to_string(home.join("builds"))
            .unwrap()
            .lines()
            .count();
        (ok, out, builds)
    };
    std::fs::write(folder.join("target/satellite/stale"), "").unwrap();
    let (ok, out, builds) = build();
    assert!(
        ok && out.contains("relinked=1") && out.contains("built=ok"),
        "{out}"
    );
    assert_eq!(builds, 2);
    assert!(!folder.join("target/satellite/stale").exists(), "cleaned");
    // A build that links needs no second one.
    let (ok, out, builds) = build();
    assert!(ok && !out.contains("relinked"), "{out}");
    assert_eq!(builds, 1);
    // A compile error is not built again.
    std::fs::write(home.join("broken"), "").unwrap();
    let (ok, out, builds) = build();
    assert!(
        !ok && out.contains("E0425") && !out.contains("relinked"),
        "{out}"
    );
    assert_eq!(builds, 1);
}

/// The PowerShell script of a Windows build (sent encoded).
fn windows_build_script() -> String {
    use base64::Engine as _;
    let command = build_command(RemoteShell::PowerShell, &"c".repeat(40), "token1234");
    let encoded = command.rsplit(' ').next().unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let units: Vec<u16> = bytes
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).unwrap()
}

/// The Windows build also builds once more from clean after a link error, only then.
#[test]
fn a_windows_build_that_no_longer_links_is_built_again() {
    let script = windows_build_script();
    let check = script.find(LINK_ERRORS).expect("checks the log");
    let clean = script.find("cargo clean --profile satellite").unwrap();
    let again = script.rfind("if(Build){Fail}").unwrap();
    assert!(check < clean && clean < again, "{script}");
    assert!(script.contains("'relinked=1'"));
}

#[test]
fn the_sent_paths_follow_the_workspace_members() {
    let manifest = r#"
[workspace]
members = ["crates/cli", "crates/*", "./src-mobile", "src-tauri", "tools/x/y"]
"#;
    assert_eq!(
        source_paths(manifest),
        [
            "Cargo.toml",
            "Cargo.lock",
            "crates",
            "src-mobile",
            "src-tauri",
            "tools"
        ]
    );
    assert_eq!(source_paths("not toml ["), ["Cargo.toml", "Cargo.lock"]);
}
