//! The dispatcher's pull of the satellites' warnings and errors (#2558): every [`EVERY`] it asks
//! each satellite for the warn and error lines since its last pull and mirrors them into the log
//! folder ([`gitoodo_core::logging::mirror`]). The satellites keep their whole log themselves.
//! A satellite that is off or too old for the request is skipped until the next pull.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::logging::mirror;
use gitoodo_core::orchestration::config::{Config, HostConfig};

/// Gap between two pulls.
pub const EVERY: Duration = Duration::from_secs(300);
/// Longest wait for one satellite's answer.
const ANSWER: Duration = Duration::from_secs(30);
/// Most pulls in a row from one satellite that has more lines (a storm catches up in steps).
const CATCH_UP: usize = 5;

/// Pulls every [`EVERY`] while the dispatcher runs; the first pull waits one gap, so the start
/// of the service is not slowed down.
pub async fn collect(config_dir: PathBuf) {
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + EVERY, EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let Ok(log_dir) = gitoodo_core::paths::log_dir() else {
            continue;
        };
        let hosts = Config::load(&config_dir)
            .map(|config| config.hosts)
            .unwrap_or_default();
        for host in &hosts {
            pull(&log_dir, host).await;
        }
    }
}

async fn pull(log_dir: &Path, host: &HostConfig) {
    let link = host.link();
    for _ in 0..CATCH_UP {
        let since_ms = mirror::since(log_dir, &host.name, crate::run_trace::now_ms());
        let request = Request::LogLines { since_ms };
        let call = gitoodo_core::satellite_client::call_once(&link, &request);
        let reply = tokio::time::timeout(ANSWER, call).await;
        let (lines, more) = match reply {
            Ok(Ok(Reply::LogLines { lines, more })) => (lines, more),
            Ok(Ok(_)) => {
                tracing::debug!(event = "satellite_logs.unsupported", host = %host.name, "satellite too old for the log pull");
                return;
            }
            Ok(Err(err)) => {
                tracing::debug!(event = "satellite_logs.unreachable", host = %host.name, error = %err, "satellite log pull failed");
                return;
            }
            Err(_) => {
                tracing::debug!(event = "satellite_logs.unreachable", host = %host.name, "satellite log pull timed out");
                return;
            }
        };
        let dir = log_dir.to_path_buf();
        let name = host.name.clone();
        let written = tokio::task::spawn_blocking(move || mirror::append(&dir, &name, &lines))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        match written {
            Ok(count) if count > 0 => {
                tracing::debug!(event = "satellite_logs.pulled", host = %host.name, count, "satellite warnings mirrored");
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(event = "satellite_logs.write_failed", host = %host.name, error = %err, "satellite log mirror not written");
                return;
            }
        }
        if !more {
            return;
        }
    }
}
