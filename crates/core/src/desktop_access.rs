//! Which macOS privacy grants the workers' desktop control has (#1449–#1452).
//!
//! macOS attributes Accessibility and Screen Recording to the *responsible process*, not to the
//! program that calls the API. Workers run under the dispatcher service (on a worker machine under
//! the satellite service), so the grants that count belong to the service's executable
//! (`GitoodoService.app`, `de.gitoodo.app.service`), never to the app. A check from the app process
//! would read the app's own grants and could say "granted" while every worker is refused.
//!
//! Every check therefore runs in the workers' context: in the dispatcher or satellite itself, in a
//! worker (`gitoodo desktop`, `gitoodo desktop-turn`), or for the app as a one-off job of the
//! service's executable in the desktop session (`gitoodo desktop-access`, started through
//! [`crate::gui_session::run`], so launchd makes that executable its own responsible process).
//!
//! The newest result lives in [`FILE`] in the state folder: what a check read, or what a worker's
//! refusal (`PERM_DENIED`) showed. It also remembers, per permission, the code requirement of the
//! executable it was last granted to: when a permission is missing again and the executable's
//! requirement changed since (an ad hoc or development signature, another team), macOS no longer
//! matches the old grant to the new build, so the grant counts as stale and the app offers to
//! request it again (#1452). See `docs/permissions.md` ("Agent Desktop").
use crate::agent_desktop::{self, Permission};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// File of the newest record in the state folder.
pub const FILE: &str = "desktop-access.json";
/// A record this young counts without a new check (the dispatcher checks every
/// [`CHECK_EVERY_SECS`]; workers and the app check on every request).
pub const FRESH_SECS: i64 = 15 * 60;
/// How often the dispatcher reads the grants of its own process.
pub const CHECK_EVERY_SECS: i64 = 5 * 60;
/// The permissions that block desktop control when missing, in the order the app shows them.
pub const BLOCKING: [&str; 2] = ["accessibility", "screen_recording"];

/// What wrote a record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A check of the permission state.
    #[default]
    Check,
    /// A worker's desktop command was refused (`PERM_DENIED`); the state was read right after.
    Denial,
}

/// The executable macOS attributes the workers' grants to, and its code requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub client: PathBuf,
    /// The designated requirement (`codesign -d -r-`); for an unsigned file its digest.
    pub requirement: Option<String>,
}

/// The newest permission state in the workers' context on this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// As Agent Desktop reported it there.
    pub permissions: Vec<Permission>,
    /// Unix seconds of the read.
    pub at: i64,
    #[serde(default)]
    pub source: Source,
    /// The executable the grants belong to (the service's), when the writer knew it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Its code requirement at the read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    /// Per permission: the code requirement the client had when it was last seen granted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub granted_for: BTreeMap<String, String>,
    /// Unix seconds of the newest refusal a worker got, until a check finds everything granted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied_at: Option<i64>,
}

impl Record {
    /// The permissions that keep desktop control from working.
    #[must_use]
    pub fn missing(&self) -> Vec<String> {
        self.permissions
            .iter()
            .filter(|p| agent_desktop::blocking(p))
            .map(|p| p.name.clone())
            .collect()
    }

    /// The missing permissions that were granted to an earlier build of the client: macOS keeps
    /// the old entry but does not apply it to the new code.
    #[must_use]
    pub fn stale(&self) -> Vec<String> {
        let Some(now) = self.requirement.as_deref() else {
            return Vec::new();
        };
        self.missing()
            .into_iter()
            .filter(|name| self.granted_for.get(name).is_some_and(|was| was != now))
            .collect()
    }

    /// Whether the record is young enough to count at `now`.
    #[must_use]
    pub fn fresh(&self, now: i64) -> bool {
        (0..=FRESH_SECS).contains(&(now - self.at))
    }
}

/// The record after a new read: `permissions` replace the old ones, the client's identity is
/// kept from `previous` when the writer does not know it (a worker), and every granted
/// permission notes the requirement it is granted for.
#[must_use]
pub fn observe(
    previous: Option<&Record>,
    permissions: Vec<Permission>,
    identity: Option<&Identity>,
    source: Source,
    at: i64,
) -> Record {
    let (client, requirement) = match identity {
        Some(identity) => (
            Some(identity.client.to_string_lossy().into_owned()),
            identity.requirement.clone(),
        ),
        None => (
            previous.and_then(|p| p.client.clone()),
            previous.and_then(|p| p.requirement.clone()),
        ),
    };
    let mut granted_for = previous.map(|p| p.granted_for.clone()).unwrap_or_default();
    if let Some(requirement) = &requirement {
        for permission in permissions.iter().filter(|p| p.state == "granted") {
            granted_for.insert(permission.name.clone(), requirement.clone());
        }
    }
    let blocked = permissions.iter().any(agent_desktop::blocking);
    let denied_at = match source {
        Source::Denial => Some(at),
        Source::Check if blocked => previous.and_then(|p| p.denied_at),
        Source::Check => None,
    };
    Record {
        permissions,
        at,
        source,
        client,
        requirement,
        granted_for,
        denied_at,
    }
}

/// The record in `state_dir`; `None` without one or when it is unreadable.
#[must_use]
pub fn load(state_dir: &Path) -> Option<Record> {
    let bytes = std::fs::read(state_dir.join(FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes `record` to `state_dir` (through a temporary file, so a reader never sees half).
///
/// # Errors
/// The state folder cannot be written.
pub fn save(state_dir: &Path, record: &Record) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
    let tmp = state_dir.join(format!("{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, state_dir.join(FILE))
}

/// Notes a new read in `state_dir` and logs a change of the missing permissions; returns the
/// record written (or the one that could not be written).
pub fn note(
    state_dir: &Path,
    permissions: Vec<Permission>,
    identity: Option<&Identity>,
    source: Source,
    at: i64,
) -> Record {
    let previous = load(state_dir);
    let record = observe(previous.as_ref(), permissions, identity, source, at);
    let before = previous.as_ref().map(Record::missing).unwrap_or_default();
    let missing = record.missing();
    let stale = record.stale();
    if source == Source::Denial {
        tracing::warn!(
            event = "desktop_access.denied",
            missing = %missing.join(","),
            "a worker's desktop command was refused for a missing macOS permission"
        );
    } else if before != missing {
        tracing::info!(
            event = "desktop_access.changed",
            missing = %missing.join(","),
            stale = %stale.join(","),
            "the workers' desktop permissions changed"
        );
    }
    if !stale.is_empty() && previous.as_ref().is_none_or(|p| p.stale() != stale) {
        tracing::info!(
            event = "desktop_access.stale",
            permissions = %stale.join(","),
            "a grant belongs to an earlier build of the service; it must be requested again"
        );
    }
    if let Err(err) = save(state_dir, &record) {
        tracing::warn!(event = "desktop_access.unwritable", "not recorded: {err}");
    }
    record
}

/// Whether Agent Desktop's output reports a refusal for a missing permission: some JSON object
/// in it (a reply per line, a batch with nested results) has `"code": "PERM_DENIED"`. Text inside
/// strings (a skill that explains the code) never counts.
#[must_use]
pub fn denied(output: &[u8]) -> bool {
    fn walk(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(map) => {
                map.get("code").and_then(serde_json::Value::as_str) == Some("PERM_DENIED")
                    || map.values().any(walk)
            }
            serde_json::Value::Array(items) => items.iter().any(walk),
            _ => false,
        }
    }
    serde_json::Deserializer::from_slice(output)
        .into_iter::<serde_json::Value>()
        .map_while(Result::ok)
        .any(|value| walk(&value))
}

/// The designated requirement in the output of `codesign -d -r-` (`designated => …`).
#[must_use]
pub fn parse_requirement(codesign: &str) -> Option<String> {
    codesign.lines().find_map(|line| {
        line.trim()
            .strip_prefix("designated => ")
            .map(|r| r.trim().to_owned())
            .filter(|r| !r.is_empty())
    })
}

/// The code requirement of `exe`: its designated requirement, or for a file without a
/// signature its SHA-256 (macOS ties such a grant to the exact file).
#[must_use]
pub fn requirement(exe: &Path) -> Option<String> {
    if cfg!(target_os = "macos")
        && let Ok(out) = std::process::Command::new("/usr/bin/codesign")
            .args(["-d", "-r-"])
            .arg(exe)
            .stdin(std::process::Stdio::null())
            .output()
        && out.status.success()
    {
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if let Some(requirement) = parse_requirement(&text) {
            return Some(requirement);
        }
    }
    // In pieces: a program is tens of megabytes, more than a background service may hold.
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(exe).ok()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Some(format!(
        "sha256:{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ))
}

/// The identity of this process as the client of its own grants (the dispatcher, the satellite,
/// the `desktop-access` job).
#[must_use]
pub fn identity_here() -> Option<Identity> {
    // Started by the satellite's starter (#1657): macOS files the grants under the starter.
    if let Some(launcher) = std::env::var_os(crate::service_launcher::ENV)
        .map(PathBuf::from)
        .filter(|p| crate::service_launcher::is_launcher(p) && p.is_file())
    {
        return Some(Identity {
            requirement: requirement(&launcher),
            client: launcher,
        });
    }
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    Some(Identity {
        requirement: requirement(&exe),
        client: exe,
    })
}

/// The executable the workers on this computer run under: on a worker computer the program of
/// its satellite service (#1160: the workers another computer sends run under it, and a grant
/// for the app's helper does not reach them); else the service's program (inside the app for
/// login items, else the installed helper or CLI copy); before the services are installed, the
/// program the app ships for them.
#[must_use]
pub fn service_client() -> Option<PathBuf> {
    crate::paths::state_dir()
        .ok()
        .and_then(|dir| crate::gui_session::satellite_program(&dir))
        .filter(|p| p.is_file())
        .or_else(|| {
            crate::cli_install::service_exe()
                .or_else(crate::cli_install::bundle_program_here)
                .filter(|p| p.is_file())
        })
}

/// The bundle identifier macOS files the grants of `client` under, when it is the service
/// helper; `None` for a bare executable (its grants are filed by path).
#[must_use]
pub fn bundle_identifier(client: &Path) -> Option<&'static str> {
    let bundle = client.parent()?.parent()?.parent()?;
    (bundle.file_name()? == crate::cli_install::HELPER_BUNDLE)
        .then_some(crate::paths::SERVICE_HELPER_IDENTIFIER)
}

/// The service name `tccutil` uses for `permission`.
#[must_use]
pub fn tcc_service(permission: &str) -> Option<&'static str> {
    match permission {
        "accessibility" => Some("Accessibility"),
        "screen_recording" => Some("ScreenCapture"),
        _ => None,
    }
}

/// The System Settings deep link for `permission`.
#[must_use]
pub fn settings_url(permission: &str) -> Option<&'static str> {
    match permission {
        "accessibility" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        }
        "screen_recording" => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        }
        _ => None,
    }
}

/// Runs `binary args` and returns stdout when it ends successfully within `timeout`; blocking,
/// for the synchronous CLI commands.
#[must_use]
pub fn run_blocking(binary: &Path, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut child = std::process::Command::new(binary)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.by_ref().take(1024 * 1024).read_to_end(&mut bytes);
        bytes
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // Past the deadline the reader is left behind: a grandchild (a shell that forks instead of
    // `exec`ing, as Linux's `sh` does) still holds the pipe open after the kill, and joining it
    // would wait for that process instead of the deadline.
    status.filter(std::process::ExitStatus::success)?;
    reader.join().ok()
}

/// Agent Desktop's permission state in this process's context, read blocking; `None` where it
/// is not installed or does not answer, and off macOS (no grants there).
#[must_use]
pub fn read_blocking() -> Option<Vec<Permission>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let native = agent_desktop::installed()?;
    let reply = run_blocking(&native, &["permissions"], Duration::from_secs(30))?;
    agent_desktop::parse_permissions(&reply)
}

/// Asks the system for the missing permissions in this process's context (the native prompts
/// of Accessibility and Screen Recording, shown for the responsible process); with `reset`, the
/// stale entries of the service are removed first so the prompt applies to this build.
pub fn request_blocking(reset: &[String]) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let client = identity_here().map(|i| i.client);
    if let Some(identifier) = client.as_deref().and_then(bundle_identifier) {
        for permission in reset {
            let Some(service) = tcc_service(permission) else {
                continue;
            };
            // Only the service's own entry, only when it no longer matches this build.
            let done = std::process::Command::new("/usr/bin/tccutil")
                .args(["reset", service, identifier])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            tracing::info!(
                event = "desktop_access.reset",
                permission = %permission,
                done,
                "stale grant of the service reset before requesting it again"
            );
        }
    }
    if let Some(native) = agent_desktop::installed() {
        let asked = run_blocking(
            &native,
            &["permissions", "--request"],
            Duration::from_secs(60),
        )
        .is_some();
        tracing::info!(
            event = "desktop_access.requested",
            asked,
            "the system was asked for the workers' desktop permissions"
        );
    }
}

/// How old a record may be before a turn request reads the grants again.
pub const TURN_RECHECK_SECS: i64 = 60;

/// The missing permissions of the workers' desktop control on this computer, read again when
/// the record is older than `max_age`: directly when this process runs in the workers' context,
/// from an SSH session as a job of the service's program in the desktop session (where the
/// grants of the workers apply). Empty off macOS, without Agent Desktop, and when nothing could
/// be read and no fresh record says otherwise. `identity` is this process's when it is the
/// client itself (the dispatcher, the satellite); a worker passes `None`.
#[must_use]
pub fn missing_here(
    state_dir: &Path,
    now: i64,
    max_age: i64,
    identity: impl FnOnce() -> Option<Identity>,
) -> Vec<String> {
    if !cfg!(target_os = "macos") || agent_desktop::installed().is_none() {
        return Vec::new();
    }
    let previous = load(state_dir);
    if let Some(record) = previous
        .as_ref()
        .filter(|r| (0..=max_age).contains(&(now - r.at)))
    {
        return record.missing();
    }
    let read = if crate::gui_session::needed() {
        service_client().and_then(|client| {
            let args = ["desktop".to_owned(), "permissions".to_owned()];
            let (code, reply) =
                crate::gui_session::run(&client, &args, None, Duration::from_secs(40)).ok()?;
            let permissions = (code == 0)
                .then(|| agent_desktop::parse_permissions(&reply))
                .flatten()?;
            let identity = Identity {
                requirement: requirement(&client),
                client,
            };
            Some((permissions, Some(identity)))
        })
    } else {
        read_blocking().map(|p| (p, identity()))
    };
    match read {
        Some((permissions, identity)) => note(
            state_dir,
            permissions,
            identity.as_ref(),
            Source::Check,
            now,
        )
        .missing(),
        None => previous
            .filter(|r| r.fresh(now))
            .map(|r| r.missing())
            .unwrap_or_default(),
    }
}

/// The last JSON line of `output` as a record (what `gitoodo desktop-access` prints).
#[must_use]
pub fn parse_record(output: &[u8]) -> Option<Record> {
    String::from_utf8_lossy(output)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|line| serde_json::from_str(line).ok())
}

/// Reads (with `request`: first asks the system for) the workers' grants as the service's
/// program: `gitoodo desktop-access` as a one-off job of that program in the desktop session,
/// so macOS attributes the check and its dialogs to it, not to the caller (the app). `reset`
/// names stale grants of the service to remove before the request. `None` off macOS, before any
/// service program exists, and when the job gave no answer.
#[must_use]
pub fn in_service(request: bool, reset: &[String]) -> Option<Record> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let client = service_client()?;
    let mut args = vec!["desktop-access".to_owned()];
    if request {
        args.push("--request".to_owned());
    }
    let reset: Vec<&str> = reset
        .iter()
        .map(String::as_str)
        .filter(|name| tcc_service(name).is_some())
        .collect();
    if request && !reset.is_empty() {
        args.push("--reset".to_owned());
        args.push(reset.join(","));
    }
    let timeout = Duration::from_secs(if request { 120 } else { 45 });
    match crate::gui_session::run(&client, &args, None, timeout) {
        Ok((0, output)) => parse_record(&output),
        Ok((code, _)) => {
            tracing::warn!(
                event = "desktop_access.unchecked",
                code,
                "the service's program gave no permission state"
            );
            None
        }
        Err(err) => {
            tracing::warn!(
                event = "desktop_access.unchecked",
                "cannot ask as the service's program: {err}"
            );
            None
        }
    }
}

/// What one machine's workers miss for desktop tests, for the app's "needs you" line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineAccess {
    /// The worker machine's name; `None` for this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The missing permissions (`accessibility`, `screen_recording`).
    pub missing: Vec<String>,
    /// Those that were granted to an earlier build (this computer only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale: Vec<String>,
    /// A worker was refused there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub denied: bool,
}

/// This computer's entry from `record` at `now`; `None` while nothing is missing or the record
/// is too old to count.
#[must_use]
pub fn local_access(record: Option<&Record>, now: i64) -> Option<MachineAccess> {
    let record = record.filter(|r| r.fresh(now))?;
    let missing = record.missing();
    (!missing.is_empty()).then(|| MachineAccess {
        host: None,
        stale: record.stale(),
        denied: record.denied_at.is_some(),
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perm(name: &str, state: &str) -> Permission {
        Permission {
            name: name.into(),
            state: state.into(),
        }
    }

    fn identity(requirement: &str) -> Identity {
        Identity {
            client: PathBuf::from(
                "/Applications/Gitoodo.app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo",
            ),
            requirement: Some(requirement.into()),
        }
    }

    #[test]
    fn a_refusal_is_found_in_replies_and_batches_but_not_in_text() {
        assert!(denied(
            br#"{"ok":false,"error":{"code":"PERM_DENIED","message":"Accessibility"}}"#
        ));
        // A batch with one refused item, one reply per line.
        assert!(denied(
            b"{\"ok\":true,\"data\":{}}\n{\"ok\":true,\"data\":{\"results\":[{\"ok\":false,\"error\":{\"code\":\"PERM_DENIED\"}}]}}\n"
        ));
        // The skill text explains the code: no refusal.
        assert!(!denied(
            br#"{"ok":true,"data":{"content":"returns \"code\": \"PERM_DENIED\" when"}}"#
        ));
        assert!(!denied(br#"{"ok":false,"error":{"code":"STALE_REF"}}"#));
        assert!(!denied(b"not json PERM_DENIED"));
        assert!(!denied(b""));
    }

    #[test]
    fn the_designated_requirement_is_read_from_codesign() {
        let text = "Executable=/x/gitoodo\ndesignated => identifier \"de.gitoodo.app.service\" and anchor apple generic\n";
        assert_eq!(
            parse_requirement(text).as_deref(),
            Some("identifier \"de.gitoodo.app.service\" and anchor apple generic")
        );
        assert_eq!(parse_requirement("Executable=/x\n"), None);
        assert_eq!(parse_requirement("designated => \n"), None);
    }

    #[test]
    fn grants_remember_the_build_and_a_new_one_makes_them_stale() {
        let granted = observe(
            None,
            vec![
                perm("accessibility", "granted"),
                perm("screen_recording", "granted"),
                perm("automation", "unknown"),
            ],
            Some(&identity("cdhash H1")),
            Source::Check,
            100,
        );
        assert!(granted.missing().is_empty());
        assert_eq!(granted.granted_for["accessibility"], "cdhash H1");
        assert!(!granted.granted_for.contains_key("automation"));

        // Same build, the person switched it off: missing, not stale.
        let revoked = observe(
            Some(&granted),
            vec![
                perm("accessibility", "denied"),
                perm("screen_recording", "granted"),
            ],
            Some(&identity("cdhash H1")),
            Source::Check,
            200,
        );
        assert_eq!(revoked.missing(), ["accessibility"]);
        assert!(revoked.stale().is_empty());

        // A new build with another requirement: the old grant no longer applies.
        let updated = observe(
            Some(&granted),
            vec![
                perm("accessibility", "denied"),
                perm("screen_recording", "granted"),
            ],
            Some(&identity("cdhash H2")),
            Source::Check,
            300,
        );
        assert_eq!(updated.stale(), ["accessibility"]);
        // Screen Recording works with the new build and now notes it.
        assert_eq!(updated.granted_for["screen_recording"], "cdhash H2");

        // Never granted before: missing, not stale.
        let fresh = observe(
            None,
            vec![perm("accessibility", "denied")],
            Some(&identity("cdhash H2")),
            Source::Check,
            300,
        );
        assert!(fresh.stale().is_empty());
    }

    #[test]
    fn a_worker_refusal_keeps_the_identity_and_holds_until_a_good_check() {
        let checked = observe(
            None,
            vec![perm("accessibility", "granted")],
            Some(&identity("R")),
            Source::Check,
            100,
        );
        let refused = observe(
            Some(&checked),
            vec![perm("accessibility", "denied")],
            None,
            Source::Denial,
            150,
        );
        assert_eq!(refused.client, checked.client);
        assert_eq!(refused.requirement.as_deref(), Some("R"));
        assert_eq!(refused.denied_at, Some(150));
        // A check that still finds it missing keeps the refusal.
        let still = observe(
            Some(&refused),
            vec![perm("accessibility", "denied")],
            Some(&identity("R")),
            Source::Check,
            200,
        );
        assert_eq!(still.denied_at, Some(150));
        // Granted again: the refusal is over.
        let good = observe(
            Some(&still),
            vec![perm("accessibility", "granted")],
            Some(&identity("R")),
            Source::Check,
            300,
        );
        assert_eq!(good.denied_at, None);
    }

    #[test]
    fn records_round_trip_and_age() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_none());
        let record = note(
            dir.path(),
            vec![perm("accessibility", "denied")],
            Some(&identity("R")),
            Source::Denial,
            1_000,
        );
        assert_eq!(load(dir.path()), Some(record.clone()));
        assert!(record.fresh(1_000 + FRESH_SECS));
        assert!(!record.fresh(1_000 + FRESH_SECS + 1));
        // A clock that went back does not make an old record count.
        assert!(!record.fresh(500));
        let access = local_access(Some(&record), 1_010).unwrap();
        assert_eq!(access.missing, ["accessibility"]);
        assert!(access.denied);
        assert!(access.host.is_none());
        assert!(local_access(Some(&record), 1_000 + FRESH_SECS + 1).is_none());
        std::fs::write(dir.path().join(FILE), b"{broken").unwrap();
        assert!(load(dir.path()).is_none());
    }

    #[test]
    fn the_printed_record_is_the_last_line() {
        let record = observe(
            None,
            vec![perm("accessibility", "denied")],
            Some(&identity("R")),
            Source::Check,
            7,
        );
        let mut output = b"some note\n".to_vec();
        output.extend(serde_json::to_vec(&record).unwrap());
        output.extend(b"\n\n");
        assert_eq!(parse_record(&output), Some(record));
        assert_eq!(parse_record(b"no record\n"), None);
        assert_eq!(parse_record(b""), None);
    }

    #[test]
    fn only_the_service_helper_has_a_bundle_identifier() {
        assert_eq!(
            bundle_identifier(Path::new(
                "/Applications/Gitoodo.app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo"
            )),
            Some(crate::paths::SERVICE_HELPER_IDENTIFIER)
        );
        assert_eq!(
            bundle_identifier(Path::new("/Users/a/.local/bin/gitoodo")),
            None
        );
        assert_eq!(tcc_service("accessibility"), Some("Accessibility"));
        assert_eq!(tcc_service("screen_recording"), Some("ScreenCapture"));
        assert_eq!(tcc_service("automation"), None);
        assert!(
            settings_url("accessibility")
                .unwrap()
                .ends_with("Privacy_Accessibility")
        );
        assert!(
            settings_url("screen_recording")
                .unwrap()
                .ends_with("Privacy_ScreenCapture")
        );
        assert!(settings_url("automation").is_none());
    }

    #[test]
    fn a_blocking_run_returns_output_and_stops_at_its_deadline() {
        if cfg!(windows) {
            return;
        }
        let sh = Path::new("/bin/sh");
        assert_eq!(
            run_blocking(sh, &["-c", "printf ok"], Duration::from_secs(5)).as_deref(),
            Some(&b"ok"[..])
        );
        assert!(run_blocking(sh, &["-c", "exit 3"], Duration::from_secs(5)).is_none());
        let started = std::time::Instant::now();
        assert!(run_blocking(sh, &["-c", "sleep 5"], Duration::from_millis(200)).is_none());
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
