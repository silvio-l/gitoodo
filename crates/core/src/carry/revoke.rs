//! Drops this computer still owes its former worker machines (#1416).
//!
//! A machine removed from the list while it is unreachable keeps what this computer carried
//! there (files, credentials) and the sign-ins it was handed (#1259). Removing it records a
//! [`Revocation`] in the state folder ([`FILE`]) with what is needed to reach it; the dispatcher
//! tries each one on every round until the machine answers and confirms the drop, then forgets
//! it ([`settle`]). A machine that is added again under its name or address is polled as usual,
//! and its entry goes ([`retain`]): its poll drops or carries by the user's choice.
//!
//! Independently, the machine drops a setup by itself after [`super::lifetime::EXPIRY_DAYS`]
//! without contact.

use crate::dispatcher_rpc::{Reply, Request};
use crate::orchestration::config::HostConfig;
use crate::orchestration::dispatch::satellite::Link;
use crate::remote_machine::RemoteShell;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The list of open drops below the state folder.
pub const FILE: &str = "carry-revocations.json";
const LOCK: &str = "carry-revocations.lock";

/// One former worker machine that still holds this computer's setup or sign-ins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocation {
    /// Its name in the list it was removed from.
    pub name: String,
    /// How to reach it, as configured (`HostConfig`): never a password.
    pub ssh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password: bool,
    #[serde(default, skip_serializing_if = "RemoteShell::is_posix")]
    pub shell: RemoteShell,
    /// When it was removed (seconds since the epoch).
    pub since: i64,
}

impl Revocation {
    /// The drop owed to `host`, removed at `now`.
    #[must_use]
    pub fn of(host: &HostConfig, now: i64) -> Self {
        Self {
            name: host.name.clone(),
            ssh: host.ssh.clone(),
            port: host.port,
            password: host.password,
            shell: host.shell,
            since: now,
        }
    }

    fn host(&self) -> HostConfig {
        HostConfig {
            name: self.name.clone(),
            ssh: self.ssh.clone(),
            port: self.port,
            password: self.password,
            shell: self.shell,
            ..HostConfig::default()
        }
    }

    /// How to reach it, as when it was configured.
    #[must_use]
    pub fn link(&self) -> Link {
        self.host().link()
    }

    /// Whether `host` is this machine again (the same name or the same address).
    #[must_use]
    pub fn is(&self, host: &HostConfig) -> bool {
        self.name == host.name || (self.ssh == host.ssh && self.port == host.port)
    }
}

/// Runs `f` on the list under a file lock, so the app (which adds) and the dispatcher (which
/// settles) never lose each other's change; saves it when `f` says it changed.
fn update<T>(
    state_dir: &Path,
    f: impl FnOnce(&mut Vec<Revocation>) -> (bool, T),
) -> Result<T, String> {
    std::fs::create_dir_all(state_dir).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_dir.join(LOCK))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut list = load(state_dir);
    let (changed, out) = f(&mut list);
    if changed {
        let path = state_dir.join(FILE);
        if list.is_empty() {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        } else {
            let bytes = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
            crate::store::fsutil::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

/// The open drops; empty when there are none or the file cannot be read.
#[must_use]
pub fn load(state_dir: &Path) -> Vec<Revocation> {
    std::fs::read(state_dir.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Records the drop owed to a removed machine; one of the same name is replaced.
///
/// # Errors
/// The list could not be written.
pub fn add(state_dir: &Path, revocation: Revocation) -> Result<(), String> {
    update(state_dir, |list| {
        list.retain(|r| r.name != revocation.name);
        list.push(revocation);
        (true, ())
    })
}

/// Forgets a drop the machine confirmed. Only the entry recorded at `since` goes: one recorded
/// again meanwhile (the machine was added and removed again) stays.
///
/// # Errors
/// The list could not be written.
pub fn settle(state_dir: &Path, name: &str, since: i64) -> Result<(), String> {
    update(state_dir, |list| {
        let before = list.len();
        list.retain(|r| !(r.name == name && r.since == since));
        (list.len() != before, ())
    })
}

/// Keeps only the drops `keep` accepts (an entry whose machine is configured again goes);
/// returns the ones that remain.
///
/// # Errors
/// The list could not be written.
pub fn retain(
    state_dir: &Path,
    keep: impl Fn(&Revocation) -> bool,
) -> Result<Vec<Revocation>, String> {
    update(state_dir, |list| {
        let before = list.len();
        list.retain(|r| keep(r));
        (list.len() != before, list.clone())
    })
}

/// What a satellite answered to one request of a drop: done, or it does not know the request
/// (an older build, which cannot hold what the request drops).
fn confirmed(reply: Result<Reply, String>) -> Result<bool, String> {
    match reply? {
        Reply::Error { message } if message.starts_with("bad request") => Ok(false),
        Reply::Error { message } => Err(message),
        _ => Ok(true),
    }
}

/// Drops on the machine at `link` everything this computer (`source`, its main host id) gave
/// it: the sign-ins it was handed (#1259), the carried setup with its credentials and the copies
/// of the chosen files, and ends its sleep lock (#2536). Connects without waking the machine
/// (#2974). `Ok` once the machine confirmed it (or is too old to hold any of it).
///
/// # Errors
/// The machine cannot be reached or did not confirm; the text names no value.
pub async fn deliver(link: &Link, source: &str) -> Result<(), String> {
    deliver_with(&crate::satellite_client::ssh_program_name(), link, source).await
}

/// [`deliver`] with an explicit program in place of `ssh` (tests).
///
/// # Errors
/// As [`deliver`].
pub async fn deliver_with(program: &str, link: &Link, source: &str) -> Result<(), String> {
    use crate::agent::AgentKind;
    let (mut session, _) = crate::satellite_client::handshake_passive(program, link)
        .await
        .map_err(|failure| failure.error.to_string())?;
    let logins = Request::Logins {
        grants: Vec::new(),
        revoke: vec![AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Gemini],
    };
    // An older satellite ends the session after a request it does not know: it knows neither.
    if !confirmed(session.call(&logins).await)? {
        return Ok(());
    }
    if !confirmed(
        session
            .call(&Request::SetupDrop {
                source: source.to_owned(),
            })
            .await,
    )? {
        return Ok(());
    }
    // Tell it that it was removed; satellites before #2819 end their sleep lock here (#2536).
    if !confirmed(session.call(&Request::Retire).await)? {
        return Ok(());
    }
    // Last, as the newest request: the copies of the chosen files Gitoodo placed there
    // (`satellite_files`); those changed there since stay.
    confirmed(
        session
            .call(&Request::FilesDrop {
                source: source.to_owned(),
            })
            .await,
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str, ssh: &str) -> HostConfig {
        HostConfig {
            name: name.into(),
            ssh: ssh.into(),
            port: Some(2222),
            password: true,
            shell: RemoteShell::PowerShell,
            carry: Some(true),
            ..HostConfig::default()
        }
    }

    #[test]
    fn a_removed_machine_is_remembered_until_it_confirms() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert!(load(state).is_empty());
        add(state, Revocation::of(&host("hpbox", "me@hpbox"), 100)).unwrap();
        add(state, Revocation::of(&host("mini", "me@mini"), 200)).unwrap();
        let list = load(state);
        assert_eq!(list.len(), 2);
        let link = list[0].link();
        assert_eq!(link.target, "me@hpbox");
        assert_eq!(link.port, Some(2222));
        assert_eq!(link.shell, RemoteShell::PowerShell);
        assert!(matches!(
            link.sign_in,
            crate::remote_machine::SignIn::Password { .. }
        ));
        // No password, no carry choice in the file.
        let text = std::fs::read_to_string(state.join(FILE)).unwrap();
        assert!(!text.contains("carry"));

        // Removed again later: the newer entry replaces it, and the old confirmation does not
        // settle the new one.
        add(state, Revocation::of(&host("hpbox", "me@hpbox"), 300)).unwrap();
        settle(state, "hpbox", 100).unwrap();
        assert_eq!(load(state).len(), 2);
        settle(state, "hpbox", 300).unwrap();
        settle(state, "mini", 200).unwrap();
        assert!(load(state).is_empty());
        assert!(!state.join(FILE).exists());
    }

    #[test]
    fn only_a_confirmation_or_an_unknown_request_settles_a_drop() {
        assert_eq!(confirmed(Ok(Reply::Ok)), Ok(true));
        let unknown = Reply::Error {
            message: "bad request: unknown variant `setup_drop`".into(),
        };
        assert_eq!(confirmed(Ok(unknown)), Ok(false));
        let failed = Reply::Error {
            message: "keychain locked".into(),
        };
        assert!(confirmed(Ok(failed)).is_err());
        assert!(confirmed(Err("unreachable".into())).is_err());
    }

    #[test]
    fn a_machine_added_again_needs_no_drop() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        add(state, Revocation::of(&host("hpbox", "me@hpbox"), 100)).unwrap();
        add(state, Revocation::of(&host("mini", "me@mini"), 100)).unwrap();
        let configured = [host("laptop", "me@mini")];
        let left = retain(state, |r| !configured.iter().any(|h| r.is(h))).unwrap();
        assert_eq!(
            left.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            vec!["hpbox"]
        );
        assert_eq!(load(state), left);
    }
}
