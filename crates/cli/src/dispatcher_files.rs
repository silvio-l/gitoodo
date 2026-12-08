//! "Files for worker machines" (`gitoodo_core::satellite_files`) on the dispatcher's side: every
//! [`FILES_SECS`] (at once when the app asks) the chosen files are read again and handed to the
//! fleet, whose polls send what changed (`fleet::files`). The status shows per machine what it
//! holds. The content stays in memory, never in a log or the status.

use super::{Dispatcher, Hub};
use crate::fleet::files::{self, FilesOffer};
use gitoodo_core::satellite_files::{Guard, HostStatus, offer};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often the chosen files are read again: a changed file reaches the worker machines
/// within this time and the next check of each machine.
pub(super) const FILES_SECS: u64 = 60;

static LAST: Mutex<Option<Instant>> = Mutex::new(None);
static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Reads the files again in the next round (the list changed in the app).
pub(super) fn ask() {
    ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn due() -> bool {
    let asked = ASKED.swap(false, std::sync::atomic::Ordering::Relaxed);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let due = asked || last.is_none_or(|t| t.elapsed() >= Duration::from_secs(FILES_SECS));
    if due {
        *last = Some(Instant::now());
    }
    due
}

/// `status` without the copies left in place whose note the person dismissed and that wait
/// for the machine's next check.
fn without_dismissed(name: &str, mut status: HostStatus) -> HostStatus {
    let dismissed = files::dismissing(name);
    status.kept.retain(|rel| !dismissed.contains(rel));
    status
}

impl Hub {
    /// The person dismissed the note that `paths` were left in place on `host`: gone from the
    /// status at once, passed on to the machine at its next check.
    pub fn dismiss_files(&self, host: &str, paths: &[String]) {
        files::dismiss(host, paths.iter().cloned());
        let mut all = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = all.remove(host) {
            all.insert(host.to_owned(), without_dismissed(host, status));
        }
        tracing::info!(
            event = "dispatch.files_dismissed",
            host = %host,
            paths = paths.len(),
            "copies left in place on a worker machine were dismissed"
        );
    }
}

impl Dispatcher {
    /// The machines' state every round; the chosen files when due.
    pub(super) async fn refresh_files(&self) {
        let config = self.last_good_config().unwrap_or_default();
        self.hub.set_files(
            self.fleet
                .snapshot()
                .into_iter()
                .filter(|(name, _)| config.hosts.iter().any(|h| &h.name == name))
                .filter_map(|(name, facts)| {
                    let status = without_dismissed(&name, facts.files?);
                    Some((name, status))
                })
                .collect::<BTreeMap<_, _>>(),
        );
        if config.hosts.is_empty() || !due() {
            return;
        }
        let list = config.satellite_files;
        let read = tokio::task::spawn_blocking(move || {
            let home = gitoodo_core::agent::detect::home_dir()?;
            let guard = Guard::here(&home);
            Some(offer::survey(&list, &home, &guard, true))
        })
        .await
        .ok()
        .flatten();
        let Some(read) = read else {
            return;
        };
        tracing::debug!(
            event = "dispatch.files_read",
            entries = read.entries.len(),
            files = read.files.len(),
            "the files chosen for worker machines"
        );
        self.fleet.set_files(FilesOffer {
            source: self.main_host_id(),
            offer: Arc::new(read),
            last: Arc::default(),
        });
    }
}
