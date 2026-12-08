//! Keeps a worker computer from idle sleep for the duration of a job. The display may turn
//! off; the lock is held on battery too (maintainer decision on #2514).
//!
//! * macOS: a `PreventUserIdleSystemSleep` power assertion (`pmset -g assertions`).
//! * Windows: a `PowerRequestSystemRequired` power request, never a display request
//!   (`powercfg /requests`, SYSTEM).
//! * Linux: a logind inhibitor lock for `sleep:idle` through `systemd-inhibit`
//!   (`systemd-inhibit --list`). Without logind nothing is held; the caller logs why.
//!
//! [`wanted`] decides; [`Hold`] is the lock itself and ends when dropped or when
//! the process ends.

/// What the lock is called on every system (`pmset`, `powercfg`, `systemd-inhibit --list`).
pub const HOLDER: &str = "Gitoodo";
/// Why, as the systems show it next to [`HOLDER`].
pub const REASON: &str = "Gitoodo worker computer: stays awake while a job runs";

/// Set in a test's satellite service: it decides as usual but takes no real lock, so tests do
/// not keep the computer running them awake.
pub const TEST_OFF_ENV: &str = "GITOODO_TEST_NO_SLEEP_LOCK";

/// A running worker or an active lease for this computer's desktop requires the sleep lock.
#[must_use]
pub const fn wanted(workers: usize, desktop_active: bool) -> bool {
    workers > 0 || desktop_active
}

/// The held sleep lock; released when dropped (and by the system when the process ends).
#[derive(Debug)]
pub struct Hold {
    #[cfg(target_os = "macos")]
    _assertion: gitoodo_scoped_folder::SleepAssertion,
    #[cfg(windows)]
    _request: gitoodo_pipe_security::SystemRequired,
    #[cfg(all(unix, not(target_os = "macos")))]
    inhibit: linux::Inhibitor,
}

impl Hold {
    /// Takes the lock. Blocks briefly on Linux (it checks that the inhibitor started).
    ///
    /// # Errors
    /// The system refused the lock or has no way to hold one (Linux without logind); the text
    /// says why, for the log.
    pub fn acquire() -> Result<Self, String> {
        if std::env::var_os(TEST_OFF_ENV).is_some() {
            return Err(format!("turned off for this test service ({TEST_OFF_ENV})"));
        }
        #[cfg(target_os = "macos")]
        {
            gitoodo_scoped_folder::SleepAssertion::prevent_idle_sleep(REASON).map(|assertion| {
                Self {
                    _assertion: assertion,
                }
            })
        }
        #[cfg(windows)]
        {
            gitoodo_pipe_security::SystemRequired::hold(REASON)
                .map(|request| Self { _request: request })
                .map_err(|e| format!("power request refused: {e}"))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            linux::Inhibitor::start().map(|inhibit| Self { inhibit })
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err("no sleep lock on this system".to_owned())
        }
    }

    /// Whether the lock still stands (Linux: the inhibitor process still runs).
    #[must_use]
    pub fn holds(&mut self) -> bool {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.inhibit.running()
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            true
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::io::Read as _;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::time::{Duration, Instant};

    /// How long a fresh `systemd-inhibit` must stay up to count as holding the lock: a refusal
    /// (no logind, no permission) ends it at once.
    const SETTLE: Duration = Duration::from_millis(700);

    /// `systemd-inhibit --what=sleep:idle … cat`: `cat` waits on a pipe only this process
    /// writes to, so the lock ends with this process even when it is killed.
    #[derive(Debug)]
    pub(super) struct Inhibitor {
        child: Child,
        _stdin: Option<ChildStdin>,
    }

    impl Inhibitor {
        pub(super) fn start() -> Result<Self, String> {
            let mut child = Command::new("systemd-inhibit")
                .arg("--what=sleep:idle")
                .arg(format!("--who={}", super::HOLDER))
                .arg(format!("--why={}", super::REASON))
                .arg("--mode=block")
                .arg("cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        "systemd-inhibit is missing (no systemd-logind)".to_owned()
                    } else {
                        format!("cannot start systemd-inhibit: {e}")
                    }
                })?;
            let stdin = child.stdin.take();
            let deadline = Instant::now() + SETTLE;
            while Instant::now() < deadline {
                if let Ok(Some(status)) = child.try_wait() {
                    let mut said = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        let _ = err.read_to_string(&mut said);
                    }
                    let said = said.trim();
                    return Err(if said.is_empty() {
                        format!("systemd-inhibit ended at once ({status})")
                    } else {
                        format!("systemd-inhibit ended at once ({status}): {said}")
                    });
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(Self {
                child,
                _stdin: stdin,
            })
        }

        pub(super) fn running(&mut self) -> bool {
            matches!(self.child.try_wait(), Ok(None))
        }
    }

    impl Drop for Inhibitor {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_ends_with_the_last_worker() {
        assert!(wanted(2, false));
        assert!(wanted(1, false));
        assert!(!wanted(0, false));
    }

    #[test]
    fn a_desktop_turn_holds_the_lock_even_without_workers() {
        assert!(wanted(0, true));
        assert!(!wanted(0, false));
    }

    #[test]
    fn the_lock_names_gitoodo_and_never_a_person_or_path() {
        assert_eq!(HOLDER, "Gitoodo");
        assert!(REASON.starts_with(HOLDER));
        assert!(!REASON.contains('/') && !REASON.contains('\\'));
    }
}
