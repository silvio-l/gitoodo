//! Heartbeat and watchdog of the background services (#871).
//!
//! A service's main loop calls [`Heartbeat::beat`] after every round. The time of the last beat
//! is what the app shows as "last active", so an idle service no longer reads as stale. A
//! watchdog thread outside the async runtime (it keeps running when the runtime is blocked)
//! checks the age of the last beat; when the loop has not finished a round for longer than the
//! limit, the service is hung, not idle: it logs why and exits with [`HUNG_EXIT`]. The service
//! manager restarts it (launchd `KeepAlive`, the scheduled task's restart on failure), so a hung
//! service heals itself without the user.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Exit code of a service the watchdog ended; distinct from a crash (101) or a clean stop (0).
pub const HUNG_EXIT: i32 = 75;

/// How often the watchdog looks.
const LOOK: Duration = Duration::from_secs(30);

/// When a service's main loop last finished a round.
#[derive(Debug, Default)]
pub struct Heartbeat {
    /// Unix seconds of the last beat; 0 before the first.
    last: AtomicI64,
    /// The step of the main loop under way (`""` between steps), named when the loop hangs.
    doing: Mutex<&'static str>,
}

impl Heartbeat {
    /// A heartbeat that counts from now (the start is the first sign of life).
    #[must_use]
    pub fn new() -> Arc<Self> {
        let beat = Arc::new(Self::default());
        beat.beat();
        beat
    }

    /// One round finished.
    pub fn beat(&self) {
        self.last.store(now_secs(), Ordering::Relaxed);
    }

    /// The main loop starts `step` (`""`: it waits for the next one).
    pub fn doing(&self, step: &'static str) {
        *self.doing.lock().unwrap_or_else(PoisonError::into_inner) = step;
    }

    /// The step under way, `""` when none.
    #[must_use]
    pub fn step(&self) -> &'static str {
        *self.doing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Unix seconds of the last beat.
    #[must_use]
    pub fn last(&self) -> i64 {
        self.last.load(Ordering::Relaxed)
    }

    /// Whether the last beat is older than `limit` at `now`.
    #[must_use]
    pub fn stale(&self, now: i64, limit: Duration) -> bool {
        let limit = i64::try_from(limit.as_secs()).unwrap_or(i64::MAX);
        now.saturating_sub(self.last()) > limit
    }
}

/// Starts the watchdog of `service` for `beat`. Only a service under a service manager is ended
/// (something restarts it); any other process only logs that it is hung.
pub fn watch(service: &'static str, beat: Arc<Heartbeat>, limit: Duration, supervised: bool) {
    let spawned = std::thread::Builder::new()
        .name(format!("{service}-watchdog"))
        .spawn(move || {
            let mut told = false;
            loop {
                std::thread::sleep(LOOK);
                let now = now_secs();
                if !beat.stale(now, limit) {
                    told = false;
                    continue;
                }
                let silent = now.saturating_sub(beat.last());
                let step = beat.step();
                if supervised {
                    // What every thread does right now, so the hang can be found afterwards.
                    let stacks = sample_stacks(service);
                    tracing::error!(
                        event = "service.watchdog_restart",
                        service,
                        silent_secs = silent,
                        step,
                        stacks = stacks
                            .as_deref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default(),
                        "main loop hung; exiting so the service manager restarts the service"
                    );
                    std::process::exit(HUNG_EXIT);
                }
                if !told {
                    tracing::error!(
                        event = "service.watchdog_hung",
                        service,
                        silent_secs = silent,
                        step,
                        "main loop hung"
                    );
                    told = true;
                }
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(event = "service.watchdog_failed", service, error = %err, "watchdog not started");
    }
}

/// Writes the stacks of all threads of this process into the log folder (`hang-<service>-<unix
/// seconds>.txt`, the system's `sample` on macOS, `eu-stack` or `gdb` where installed on Linux);
/// `None` where no such tool runs. Bounded in time: the service exits right after.
fn sample_stacks(service: &str) -> Option<std::path::PathBuf> {
    let dir = crate::paths::log_dir().ok()?;
    let file = dir.join(format!("hang-{service}-{}.txt", now_secs()));
    let pid = std::process::id().to_string();
    let path = file.to_string_lossy().into_owned();
    let tries: &[(&str, Vec<&str>)] = if cfg!(target_os = "macos") {
        &[(
            "/usr/bin/sample",
            vec![pid.as_str(), "3", "-file", path.as_str()],
        )]
    } else if cfg!(target_os = "linux") {
        &[
            ("eu-stack", vec!["-p", pid.as_str()]),
            (
                "gdb",
                vec!["-p", pid.as_str(), "-batch", "-ex", "thread apply all bt"],
            ),
        ]
    } else {
        &[]
    };
    for (program, args) in tries {
        // `sample` writes the file itself; the Linux tools print the stacks into it.
        let out = if *program == "/usr/bin/sample" {
            std::process::Stdio::null()
        } else {
            match std::fs::File::create(&file) {
                Ok(f) => std::process::Stdio::from(f),
                Err(_) => continue,
            }
        };
        let Ok(mut child) = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(out)
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            continue;
        };
        let started = std::time::Instant::now();
        let done = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if started.elapsed() < SAMPLE_LIMIT => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        if done && std::fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
            return Some(file);
        }
    }
    None
}

/// How long the stacks may take before the service exits without them.
const SAMPLE_LIMIT: Duration = Duration::from_secs(20);

fn now_secs() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_under_way_is_kept_until_the_next() {
        let beat = Heartbeat::new();
        assert_eq!(beat.step(), "");
        beat.doing("push");
        assert_eq!(beat.step(), "push");
        beat.doing("");
        assert_eq!(beat.step(), "");
    }

    #[test]
    fn a_beat_is_fresh_until_the_limit_passes() {
        let beat = Heartbeat::new();
        let now = beat.last();
        let limit = Duration::from_secs(600);
        assert!(!beat.stale(now, limit));
        assert!(!beat.stale(now + 600, limit));
        assert!(beat.stale(now + 601, limit));
        beat.beat();
        assert!(!beat.stale(beat.last() + 10, limit));
    }
}
