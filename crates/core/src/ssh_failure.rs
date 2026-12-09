//! Why a worker machine could not be reached over `ssh` (#2538): one cause per failure, read
//! from what `ssh` wrote to stderr and its exit status, each with the one thing a person does
//! about it. Never the general "check the connection".

use crate::orchestration::dispatch::satellite::{Link, NOT_INSTALLED};
use crate::remote_machine::SSH_FAILED;
use serde::{Deserialize, Serialize};

/// Why the bridge to a worker machine did not come up. The wire name is what the app maps to
/// its translated reason and next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The machine's name does not resolve to an address in this network.
    NameUnresolved,
    /// Nothing answers at its address: asleep, switched off or not in this network.
    NoAnswer,
    /// The machine answers, but no ssh server accepts connections on the port.
    SshClosed,
    /// The ssh server refused the sign-in (the key is not accepted).
    LoginRefused,
    /// The machine presents another host key than the one confirmed for it.
    HostKeyChanged,
    /// Reached and signed in, but there is no Gitoodo to start.
    NotInstalled,
    /// Reached and signed in, but `gitoodo satellite` did not start or answer there.
    SatelliteFailed,
    /// `ssh` failed for a reason it did not name in a known way.
    Unknown,
}

impl Cause {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NameUnresolved => "name_unresolved",
            Self::NoAnswer => "no_answer",
            Self::SshClosed => "ssh_closed",
            Self::LoginRefused => "login_refused",
            Self::HostKeyChanged => "host_key_changed",
            Self::NotInstalled => "not_installed",
            Self::SatelliteFailed => "satellite_failed",
            Self::Unknown => "unknown",
        }
    }

    /// The machine was reached and signed in to: Gitoodo there is the problem, not the network.
    #[must_use]
    pub const fn reached(self) -> bool {
        matches!(self, Self::NotInstalled | Self::SatelliteFailed)
    }

    /// Worth one more try a few seconds later: right after waking up, the machine's network,
    /// ssh server or Gitoodo service may not be ready yet, and the next try works.
    #[must_use]
    pub const fn retried(self) -> bool {
        matches!(
            self,
            Self::SatelliteFailed | Self::NoAnswer | Self::SshClosed
        )
    }

    /// The cause and its step in a few words, without the machine's name, for notifications and
    /// the waiting issue's text (English; the app shows its own translation). `None` for
    /// [`Self::Unknown`], which names no step.
    #[must_use]
    pub const fn step(self) -> Option<&'static str> {
        Some(match self {
            Self::NameUnresolved => {
                "its name cannot be resolved in this network; add it again in Settings → Worker machines with the right name or its IP address"
            }
            Self::NoAnswer => {
                "it is asleep, switched off or not in this network; wake it up or switch it on"
            }
            Self::SshClosed => {
                "its ssh server does not accept connections; turn on remote login (the ssh server) there"
            }
            Self::LoginRefused => {
                "it refused the sign-in; remove it in Settings → Worker machines and add it again"
            }
            Self::HostKeyChanged => {
                "it presents another host key; if it was set up again, remove it in Settings → Worker machines and add it again"
            }
            Self::NotInstalled => {
                "Gitoodo is not installed there; install it in Settings → Worker machines"
            }
            Self::SatelliteFailed => {
                "Gitoodo did not start there; it is tried again by itself; if it stays, restart that computer"
            }
            Self::Unknown => return None,
        })
    }
}

/// What `ssh` said that names the cause, matched case-insensitively. Texts of OpenSSH on Linux,
/// macOS and Windows and of the shells a bridge runs in.
const NAME_UNRESOLVED: &[&str] = &[
    "could not resolve hostname",
    "name or service not known",
    "nodename nor servname",
    "no such host is known",
    "temporary failure in name resolution",
    "name does not resolve",
    "no address associated with hostname",
];
const NO_ANSWER: &[&str] = &[
    "timed out",
    "no route to host",
    "host is down",
    "network is unreachable",
    "host is unreachable",
];
/// The machine answered, but its SSH service refused or dropped the connection.
const SSH_CLOSED: &[&str] = &[
    "connection refused",
    "connection closed by remote host",
    "connection reset",
];
const HOST_KEY: &[&str] = &[
    "remote host identification has changed",
    "host key verification failed",
];
const LOGIN_REFUSED: &[&str] = &[
    "permission denied",
    "too many authentication",
    "authentication failed",
];
/// The bridge program is missing (POSIX shells, `cmd`, PowerShell).
const NOT_FOUND: &[&str] = &[
    "command not found",
    "is not recognized as",
    "gitoodo: not found",
];

fn says(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| text.contains(p))
}

/// Names the cause of a failed bridge from `ssh`'s exit status (`None`: it still ran or ended by
/// a signal) and its stderr (pure).
#[must_use]
pub fn classify(exit: Option<i32>, stderr: &str) -> Cause {
    let text = stderr.to_lowercase();
    match exit {
        Some(NOT_INSTALLED) => Cause::NotInstalled,
        // Any status other than ssh's own: signed in, the command there failed.
        Some(code) if code != SSH_FAILED => {
            if says(&text, NOT_FOUND) {
                Cause::NotInstalled
            } else {
                Cause::SatelliteFailed
            }
        }
        _ if says(&text, NAME_UNRESOLVED) => Cause::NameUnresolved,
        _ if says(&text, HOST_KEY) => Cause::HostKeyChanged,
        _ if says(&text, LOGIN_REFUSED) => Cause::LoginRefused,
        _ if says(&text, SSH_CLOSED) => Cause::SshClosed,
        _ if says(&text, NO_ANSWER) => Cause::NoAnswer,
        // Still running without a reply: connected, but nothing answered over the bridge.
        None if text.trim().is_empty() => Cause::SatelliteFailed,
        _ => Cause::Unknown,
    }
}

/// The last line `ssh` or the bridge wrote that says something, for the message.
/// Cleaned of anything that looks like a secret.
fn last_line(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .map(str::trim)
        .rev()
        .find(|l| !l.is_empty())
        .map(crate::logging::redact::clean_field)
}

/// The message for a cause: what happened and what to do, with the command to check by hand
/// (English; the app shows its own translation of the cause, this text goes to logs,
/// `gitoodo diagnose` and the technical details).
#[must_use]
pub fn message(cause: Cause, link: &Link, exit: Option<i32>, stderr: &str) -> String {
    let target = &link.target;
    let port = link.port.map_or_else(|| "22".to_owned(), |p| p.to_string());
    let check = link.check_command();
    let said = last_line(stderr)
        .map(|l| format!(" ({l})"))
        .unwrap_or_default();
    match cause {
        Cause::NameUnresolved => format!(
            "the name {target} cannot be resolved in this network{said}; remove it in Settings → Worker machines and add it again with the right name or its IP address"
        ),
        Cause::NoAnswer => format!(
            "{target} does not answer{said}: it is asleep, switched off or not in this network; wake it up or switch it on"
        ),
        Cause::SshClosed => format!(
            "{target} answers, but its ssh server does not accept connections on port {port}{said}; turn on remote login (the ssh server) there, or remove it in Settings → Worker machines and add it again with the right port"
        ),
        Cause::LoginRefused => format!(
            "{target} refused the sign-in{said}; remove it in Settings → Worker machines and add it again to set up the sign-in anew"
        ),
        Cause::HostKeyChanged => format!(
            "{target} presents another host key than the one confirmed for it{said}; if the computer was set up again, remove it in Settings → Worker machines and add it again to confirm its new key"
        ),
        Cause::NotInstalled => format!(
            "Gitoodo is not installed on {target} yet; install it in Settings → Worker machines"
        ),
        Cause::SatelliteFailed => {
            let status = exit.map_or_else(
                || "it did not answer".to_owned(),
                |c| format!("exit status {c}"),
            );
            format!(
                "{target} was reached, but `gitoodo satellite` did not start there ({status}{}); Gitoodo tries again by itself; if it stays, restart that computer; check with: {check}",
                last_line(stderr)
                    .map(|l| format!(": {l}"))
                    .unwrap_or_default()
            )
        }
        Cause::Unknown => {
            format!("ssh could not connect to {target} on port {port}{said}; check with: {check}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAIL: Option<i32> = Some(SSH_FAILED);

    /// Typical `ssh` stderr of each system maps to its cause (#2538).
    #[test]
    fn ssh_texts_map_to_their_cause() {
        let cases: &[(Option<i32>, &str, Cause)] = &[
            (
                FAIL,
                "ssh: Could not resolve hostname mbs.local: nodename nor servname provided, or not known",
                Cause::NameUnresolved,
            ),
            (
                FAIL,
                "ssh: Could not resolve hostname box: Name or service not known",
                Cause::NameUnresolved,
            ),
            (
                FAIL,
                "ssh: Could not resolve hostname box: Temporary failure in name resolution",
                Cause::NameUnresolved,
            ),
            (
                FAIL,
                "ssh: Could not resolve hostname hpbox: No such host is known. ",
                Cause::NameUnresolved,
            ),
            (
                FAIL,
                "ssh: connect to host 192.168.50.12 port 22: Operation timed out",
                Cause::NoAnswer,
            ),
            (
                FAIL,
                "ssh: connect to host 192.168.50.12 port 22: Connection timed out",
                Cause::NoAnswer,
            ),
            (
                FAIL,
                "ssh: connect to host mbs.local port 22: No route to host",
                Cause::NoAnswer,
            ),
            (
                FAIL,
                "ssh: connect to host mbs.local port 22: Host is down",
                Cause::NoAnswer,
            ),
            (
                FAIL,
                "ssh: connect to host 10.0.0.2 port 22: Network is unreachable",
                Cause::NoAnswer,
            ),
            (
                FAIL,
                "ssh: connect to host ubu port 2222: Connection refused",
                Cause::SshClosed,
            ),
            (
                FAIL,
                "me@ubu: Permission denied (publickey,password).",
                Cause::LoginRefused,
            ),
            (
                FAIL,
                "Received disconnect from 10.0.0.2 port 22:2: Too many authentication failures",
                Cause::LoginRefused,
            ),
            (
                FAIL,
                "@@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\nHost key verification failed.",
                Cause::HostKeyChanged,
            ),
            (
                FAIL,
                "kex_exchange_identification: read: Connection reset by peer",
                Cause::SshClosed,
            ),
            (
                FAIL,
                "kex_exchange_identification: banner line",
                Cause::Unknown,
            ),
            (FAIL, "", Cause::Unknown),
        ];
        for (exit, stderr, cause) in cases {
            assert_eq!(classify(*exit, stderr), *cause, "{stderr}");
        }
    }

    /// Another status than ssh's own means it signed in: only a missing program says "install"
    /// (#2538: right after waking up, an installed Gitoodo exited with status 1).
    #[test]
    fn exit_codes_tell_a_missing_program_from_one_that_failed() {
        assert_eq!(classify(Some(NOT_INSTALLED), ""), Cause::NotInstalled);
        assert_eq!(
            classify(
                Some(1),
                "'.local\\bin\\gitoodo.exe' is not recognized as an internal or external command,"
            ),
            Cause::NotInstalled
        );
        assert_eq!(
            classify(Some(1), "sh: gitoodo: command not found"),
            Cause::NotInstalled
        );
        assert_eq!(classify(Some(1), ""), Cause::SatelliteFailed);
        assert_eq!(
            classify(
                Some(1),
                "gitoodo satellite: satellite.sock: No such file or directory"
            ),
            Cause::SatelliteFailed
        );
        assert_eq!(
            classify(
                Some(1),
                "gitoodo satellite: the satellite service did not start (satellite.sock in the state folder)"
            ),
            Cause::SatelliteFailed
        );
        // Still running without a word: connected, nothing answered over the bridge.
        assert_eq!(classify(None, ""), Cause::SatelliteFailed);
        assert_eq!(
            classify(None, "ssh: connect to host x port 22: Connection timed out"),
            Cause::NoAnswer
        );
    }

    /// Each message names what happened and a concrete step, never the general advice.
    #[test]
    fn every_message_names_a_step() {
        let mut link = Link::key("mbs.local");
        link.port = Some(2222);
        for cause in [
            Cause::NameUnresolved,
            Cause::NoAnswer,
            Cause::SshClosed,
            Cause::LoginRefused,
            Cause::HostKeyChanged,
            Cause::NotInstalled,
            Cause::SatelliteFailed,
            Cause::Unknown,
        ] {
            let text = message(cause, &link, Some(1), "ssh: some reason\n");
            assert!(text.contains("mbs.local"), "{text}");
            assert!(!text.contains("check the connection"), "{text}");
            assert_eq!(
                text.contains("install"),
                cause == Cause::NotInstalled,
                "{cause:?}: {text}"
            );
        }
        assert!(message(Cause::NoAnswer, &link, FAIL, "").contains("wake it up"));
        assert!(message(Cause::SshClosed, &link, FAIL, "").contains("port 2222"));
        let failed = message(
            Cause::SatelliteFailed,
            &link,
            Some(1),
            "gitoodo satellite: boom",
        );
        assert!(
            failed.contains("exit status 1: gitoodo satellite: boom"),
            "{failed}"
        );
        assert!(
            failed.contains("ssh -p 2222 mbs.local gitoodo --version"),
            "{failed}"
        );
    }

    #[test]
    fn wire_names_round_trip() {
        for cause in [
            Cause::NameUnresolved,
            Cause::SatelliteFailed,
            Cause::Unknown,
        ] {
            let json = serde_json::to_string(&cause).unwrap();
            assert_eq!(json, format!("\"{}\"", cause.as_str()));
            assert_eq!(serde_json::from_str::<Cause>(&json).unwrap(), cause);
        }
    }
}
