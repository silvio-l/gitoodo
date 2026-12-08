//! Machine suggestions for the "Add remote machine" assistant (#440). The work is
//! `gitoodo_core::discovery`; this module only picks the real home folder and interfaces,
//! reports progress through a channel and holds the cancel flag of the running search.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitoodo_core::agent::detect::home_dir;
use gitoodo_core::discovery::network::{ProbeLimits, browse_mdns, local_targets};
use gitoodo_core::discovery::{Suggestion, known_machines, search};
use serde::Serialize;
use tauri::ipc::Channel;

use crate::error::CmdError;
use crate::hosts::{ensure_supported, error};

/// How long the search listens for announced SSH services.
const MDNS_WINDOW: Duration = Duration::from_secs(3);

/// The cancel flag of the search in progress, if any.
static RUNNING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn home() -> Result<PathBuf, CmdError> {
    home_dir().ok_or_else(|| error("tool_missing", "no home folder for ~/.ssh"))
}

/// Progress of the network search: probes done of all probes.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// What this computer's SSH setup already knows (`~/.ssh/config`, `known_hosts`); no network.
#[tauri::command]
pub fn discovery_known() -> Result<Vec<Suggestion>, CmdError> {
    ensure_supported()?;
    Ok(known_machines(&home()?).0)
}

/// Searches the local subnets for SSH machines and returns them merged with the known ones.
/// A cancelled search returns what it found until then.
#[tauri::command]
pub async fn discovery_search(on_progress: Channel<Progress>) -> Result<Vec<Suggestion>, CmdError> {
    ensure_supported()?;
    let home = home()?;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut running) = RUNNING.lock()
        && let Some(previous) = running.replace(cancel.clone())
    {
        previous.store(true, Ordering::Relaxed);
    }
    let targets: Vec<SocketAddr> = local_targets()
        .into_iter()
        .map(|ip| SocketAddr::from((ip, 22)))
        .collect();
    on_progress
        .send(Progress {
            done: 0,
            total: targets.len(),
        })
        .ok();
    let mdns_cancel = cancel.clone();
    let announced = async move {
        tokio::task::spawn_blocking(move || browse_mdns(MDNS_WINDOW, &mdns_cancel))
            .await
            .unwrap_or_default()
    };
    let found = search(
        &home,
        targets,
        ProbeLimits::default(),
        announced,
        cancel.clone(),
        move |done, total| {
            on_progress.send(Progress { done, total }).ok();
        },
    )
    .await;
    if let Ok(mut running) = RUNNING.lock()
        && running.as_ref().is_some_and(|r| Arc::ptr_eq(r, &cancel))
    {
        *running = None;
    }
    Ok(found)
}

/// Stops the running search; no new probe starts after this.
#[tauri::command]
pub fn discovery_cancel() {
    if let Ok(running) = RUNNING.lock()
        && let Some(cancel) = running.as_ref()
    {
        cancel.store(true, Ordering::Relaxed);
    }
}
