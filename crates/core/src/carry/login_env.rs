//! The credential variables a carried text reads that the dispatcher's own environment lacks
//! (#1413): a service (LaunchAgent, systemd unit, Windows service) does not get what only the
//! person's shell profile exports. They are looked up where a fresh sign-in sets them, never in
//! another process:
//!
//! - Unix: the person's login shell is asked once, as an interactive login shell
//!   (`$SHELL -lic`), for exactly the referenced names, within [`TIMEOUT`];
//! - Windows: the user's and the system's environment in the registry (`reg query`).
//!
//! A name neither has stays unresolved and is reported ([`super::SkipReason::NotSet`]).

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

/// How long the login shell may take to print the values.
pub const TIMEOUT: Duration = Duration::from_secs(5);

const BEGIN: &str = "__gitoodo_env_begin__";
const END: &str = "__gitoodo_env_end__";
/// Printed after the last value: everything asked for is out.
const DONE: &str = "__gitoodo_env_done__";

/// Whether `name` is a plain variable name, safe to put into a shell command.
fn plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= 128
}

/// The values of `names` where a fresh sign-in of this computer's user sets them; names
/// without a value are left out. Blocking, at most [`TIMEOUT`] on Unix.
#[must_use]
pub fn lookup(names: &[String]) -> BTreeMap<String, String> {
    let names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| plain_name(n))
        .collect();
    if names.is_empty() {
        return BTreeMap::new();
    }
    if cfg!(windows) {
        return registry_values(&names);
    }
    crate::agent::detect::login_shell()
        .map(|shell| shell_values(&shell, &names, TIMEOUT))
        .unwrap_or_default()
}

/// The script that prints each of `names` between markers, so text a profile prints and
/// values over several lines are told apart. Plain names only ([`plain_name`]); it runs in
/// POSIX shells and fish alike.
fn script(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("printf '\\n{BEGIN}{n}=%s{END}\\n' \"${n}\""))
        .chain(std::iter::once(format!("printf '\\n{DONE}\\n'")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Reads the values of the markers [`script`] prints.
fn parse(out: &str, names: &[&str]) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for name in names {
        let start = format!("{BEGIN}{name}=");
        // The last one: a profile may print the markers itself only by accident, the script
        // prints them last.
        let Some(at) = out.rfind(&start) else {
            continue;
        };
        let rest = &out[at + start.len()..];
        let Some(end) = rest.find(END) else {
            continue;
        };
        let value = &rest[..end];
        if !value.trim().is_empty() {
            values.insert((*name).to_owned(), value.to_owned());
        }
    }
    values
}

/// Runs `shell -lic` with the [`script`] for `names`, without input, and gives what it printed
/// within `timeout`; nothing when it fails or hangs (then it is killed). The output is read in
/// its own thread up to the script's last marker, so a program the profile leaves running with
/// the output open does not hold the dispatcher either.
fn shell_values(shell: &Path, names: &[&str], timeout: Duration) -> BTreeMap<String, String> {
    let Ok(mut child) = std::process::Command::new(shell)
        .args(["-lic", &script(names)])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return BTreeMap::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return BTreeMap::new();
    };
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let deadline = std::time::Instant::now() + timeout;
    let mut out = Vec::new();
    let mut done = false;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(chunk) => {
                out.extend_from_slice(&chunk);
                if String::from_utf8_lossy(&out).contains(DONE) {
                    done = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    // Once the script is through the shell ends by itself; one that hangs is stopped.
    if !done || !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    if !done {
        return BTreeMap::new();
    }
    parse(&String::from_utf8_lossy(&out), names)
}

/// Where Windows keeps the environment a fresh sign-in gets: the user's part wins over the
/// system's.
const REGISTRY_KEYS: [&str; 2] = [
    r"HKCU\Environment",
    r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
];

/// The values of `names` in the registry environment ([`REGISTRY_KEYS`]), `%NAME%` expanded.
fn registry_values(names: &[&str]) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for key in REGISTRY_KEYS {
        let mut command = std::process::Command::new("reg");
        command
            .args(["query", key])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(out) = command.output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        for (name, value) in registry_list(&String::from_utf8_lossy(&out.stdout)) {
            let Some(wanted) = names.iter().find(|n| n.eq_ignore_ascii_case(&name)) else {
                continue;
            };
            if values.contains_key(*wanted) {
                continue;
            }
            let value = crate::agent::detect::expand_percent(&value, |n| std::env::var(n).ok());
            if !value.trim().is_empty() {
                values.insert((*wanted).to_owned(), value);
            }
        }
    }
    values
}

/// The string values of a `reg query KEY` listing (`    NAME    REG_SZ    value`).
fn registry_list(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            for kind in ["REG_EXPAND_SZ", "REG_SZ"] {
                let marker = format!("    {kind}    ");
                if let Some((name, value)) = line.split_once(&marker) {
                    return Some((name.trim().to_owned(), value.trim().to_owned()));
                }
            }
            None
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names_reach_the_shell() {
        assert!(plain_name("FORGE_TOKEN") && plain_name("_x1"));
        for bad in ["", "1A", "A-B", "A;rm", "A B", "$(x)"] {
            assert!(!plain_name(bad), "{bad}");
        }
        assert!(lookup(&["A;B".to_owned()]).is_empty());
    }

    #[test]
    fn values_between_the_markers_survive_profile_noise() {
        let names = ["A_TOKEN", "B_TOKEN", "C_TOKEN"];
        let out = format!(
            "welcome\n\n{BEGIN}A_TOKEN=one{END}\n\n{BEGIN}B_TOKEN=two\nlines{END}\n\n{BEGIN}C_TOKEN={END}\n"
        );
        let got = parse(&out, &names);
        assert_eq!(got.get("A_TOKEN").map(String::as_str), Some("one"));
        assert_eq!(got.get("B_TOKEN").map(String::as_str), Some("two\nlines"));
        assert!(!got.contains_key("C_TOKEN"));
    }

    #[test]
    fn registry_listing_gives_string_values() {
        let out = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    %USERPROFILE%\\bin\r\n    FORGE_TOKEN    REG_SZ    abc def\r\n    N    REG_DWORD    0x1\r\n";
        assert_eq!(
            registry_list(out),
            vec![
                ("Path".to_owned(), "%USERPROFILE%\\bin".to_owned()),
                ("FORGE_TOKEN".to_owned(), "abc def".to_owned()),
            ]
        );
    }

    #[cfg(unix)]
    fn fake_shell(dir: &Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("shell");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn the_login_shell_gives_what_its_profile_exports() {
        let dir = tempfile::tempdir().unwrap();
        // `$1` is `-lic`, `$2` the script: a profile that exports one of the names.
        let shell = fake_shell(
            dir.path(),
            "echo 'profile says hi'\nFORGE_TOKEN=from-profile; export FORGE_TOKEN\neval \"$2\"",
        );
        let got = shell_values(
            &shell,
            &["FORGE_TOKEN", "ABSENT_TOKEN"],
            Duration::from_secs(10),
        );
        assert_eq!(
            got.get("FORGE_TOKEN").map(String::as_str),
            Some("from-profile")
        );
        assert!(!got.contains_key("ABSENT_TOKEN"));
    }

    #[cfg(unix)]
    #[test]
    fn a_hanging_login_shell_gives_nothing_within_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let shell = fake_shell(
            dir.path(),
            "FORGE_TOKEN=late; export FORGE_TOKEN\nsleep 30\neval \"$2\"",
        );
        let started = std::time::Instant::now();
        let got = shell_values(&shell, &["FORGE_TOKEN"], Duration::from_millis(300));
        assert!(got.is_empty());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_that_leaves_a_program_running_does_not_hold_the_lookup() {
        let dir = tempfile::tempdir().unwrap();
        // The background `sleep` keeps the output open after the shell has ended.
        let started = std::time::Instant::now();
        let shell = fake_shell(
            dir.path(),
            "FORGE_TOKEN=kept; export FORGE_TOKEN\nsleep 30 &\neval \"$2\"",
        );
        let got = shell_values(&shell, &["FORGE_TOKEN"], Duration::from_secs(10));
        assert_eq!(got.get("FORGE_TOKEN").map(String::as_str), Some("kept"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
