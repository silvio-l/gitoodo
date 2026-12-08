//! "Files for worker machines" on the main host's side of a poll
//! (`gitoodo_core::satellite_files`): after the carried setup, the machine gets the list of the
//! chosen files with their hashes (`FilesSync`), answers which it holds, and only the files that
//! wait for their content go there, in parts (`FilesBlob`). A machine whose "take my setup
//! along" switch is off gets an empty list: the copies Gitoodo placed there go. An older
//! satellite refuses `FilesSync`, and nothing goes to it.
//!
//! A machine is checked when the chosen files changed here, or the person dismissed a copy
//! left in place there ([`dismiss`]), and otherwise once a minute, not at every poll. Logs name
//! counts and paths, never content.

use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::satellite_client::Session;
use gitoodo_core::satellite_files::offer::Offer;
use gitoodo_core::satellite_files::{
    Chunk, FileReport, FileState, HostStatus, PART, Reason, TargetReport, Wanted,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often a machine whose files did not change here is checked again.
pub const CHECK_SECS: u64 = 60;

/// Copies left in place the person dismissed, per machine, until its next check passes them on.
static DISMISSED: Mutex<BTreeMap<String, BTreeSet<String>>> = Mutex::new(BTreeMap::new());

/// The person dismissed the note that `paths` were left in place on `host`.
pub fn dismiss(host: &str, paths: impl IntoIterator<Item = String>) {
    DISMISSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(host.to_owned())
        .or_default()
        .extend(paths);
}

/// The dismissals of `host` not yet passed on (the status leaves them out meanwhile).
#[must_use]
pub fn dismissing(host: &str) -> BTreeSet<String> {
    DISMISSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(host)
        .cloned()
        .unwrap_or_default()
}

fn take_dismissed(host: &str) -> Vec<String> {
    DISMISSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(host)
        .map(|paths| paths.into_iter().collect())
        .unwrap_or_default()
}

/// What this computer sends, as the dispatcher read it last.
#[derive(Debug, Clone, Default)]
pub struct FilesOffer {
    /// This dispatcher's main host id: the record name on the machines.
    pub source: String,
    pub offer: Arc<Offer>,
    /// What each machine said last, with the offer's stamp and the switch it was sent for.
    pub last: Arc<Mutex<BTreeMap<String, Checked>>>,
}

/// One machine's last check.
#[derive(Debug, Clone)]
pub struct Checked {
    stamp: String,
    on: bool,
    at: Instant,
    status: HostStatus,
}

impl FilesOffer {
    /// The check of `name` that still stands: same files, same switch, less than
    /// [`CHECK_SECS`] ago, and nothing waiting.
    fn standing(&self, name: &str, stamp: &str, on: bool) -> Option<HostStatus> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let checked = last.get(name)?;
        let settled = checked.status.error.is_none()
            && checked
                .status
                .files
                .iter()
                .all(|f| f.state != FileState::Pending);
        (checked.stamp == stamp
            && checked.on == on
            && settled
            && checked.at.elapsed() < Duration::from_secs(CHECK_SECS))
        .then(|| checked.status.clone())
    }

    fn remember(&self, name: &str, stamp: String, on: bool, status: &HostStatus) {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                name.to_owned(),
                Checked {
                    stamp,
                    on,
                    at: Instant::now(),
                    status: status.clone(),
                },
            );
    }
}

async fn call(session: &mut Session, request: &Request) -> Result<Reply, String> {
    match session.call(request).await? {
        Reply::Error { message } => Err(message),
        reply => Ok(reply),
    }
}

/// Sends the content of `want` in parts; the machine's answer to the last part.
async fn send_file(
    session: &mut Session,
    source: &str,
    want: &Wanted,
    bytes: &[u8],
) -> Result<FileReport, String> {
    let mut offset = 0;
    loop {
        let end = (offset + PART).min(bytes.len());
        let last = end == bytes.len();
        let reply = call(
            session,
            &Request::FilesBlob {
                source: source.to_owned(),
                rel: want.rel.clone(),
                sha256: want.sha256.clone(),
                size: want.size,
                offset: offset as u64,
                data: Chunk::encode(&bytes[offset..end]),
                last,
            },
        )
        .await?;
        if last {
            return match reply {
                Reply::FilesState(mut report) if !report.files.is_empty() => {
                    Ok(report.files.swap_remove(0))
                }
                _ => Err(format!("{} got no answer", want.rel)),
            };
        }
        offset = end;
    }
}

/// The files of `offer` on one machine in an open session, `on` as its "take my setup along"
/// switch says; `None` when the machine does not know the requests (older build: the session
/// is over).
pub async fn sync(
    session: &mut Session,
    offer: &FilesOffer,
    on: bool,
    name: &str,
) -> Option<HostStatus> {
    let stamp = offer.offer.stamp();
    let dismissed = take_dismissed(name);
    if dismissed.is_empty()
        && let Some(status) = offer.standing(name, &stamp, on)
    {
        return Some(status);
    }
    let wanted = if on { offer.offer.wanted() } else { Vec::new() };
    let request = Request::FilesSync {
        source: offer.source.clone(),
        files: wanted.clone(),
        dismiss: dismissed.clone(),
    };
    let answer = session.call(&request).await;
    if !matches!(answer, Ok(Reply::FilesState(_))) {
        // Not passed on: the next check tries again.
        dismiss(name, dismissed);
    }
    let mut report: TargetReport = match answer {
        Ok(Reply::FilesState(report)) => report,
        Ok(Reply::Error { message }) if message.starts_with("bad request") => return None,
        Ok(Reply::Error { message }) => {
            let status = HostStatus {
                on,
                error: Some(message),
                ..HostStatus::default()
            };
            offer.remember(name, stamp, on, &status);
            return Some(status);
        }
        Ok(_) | Err(_) => return None,
    };
    let mut sent = 0;
    let mut error = None;
    for file in &mut report.files {
        if file.state != FileState::Pending {
            continue;
        }
        let (Some(want), Some(bytes)) = (
            wanted.iter().find(|w| w.rel == file.rel),
            offer.offer.contents.get(&file.rel),
        ) else {
            continue;
        };
        match send_file(session, &offer.source, want, bytes).await {
            Ok(got) => {
                *file = got;
                sent += 1;
            }
            Err(message) => {
                *file = FileReport::new(&file.rel, FileState::Failed, Some(Reason::Transfer));
                tracing::warn!(event = "dispatch.file_not_sent", host = %name, path = %want.rel, error = %message, "a chosen file could not be sent to the worker machine");
                // The session may be broken; the next check sends the rest.
                error = Some(message);
                break;
            }
        }
    }
    if sent > 0 || !report.removed.is_empty() || !report.kept.is_empty() {
        tracing::info!(
            event = "dispatch.files_sent",
            host = %name,
            files = report.files.len(),
            sent,
            removed = report.removed.len(),
            kept = report.kept.len(),
            "the chosen files are on the worker machine"
        );
    }
    let status = HostStatus {
        on,
        at: Some(gitoodo_core::carry::lifetime::now_secs()),
        files: report.files,
        kept: report.kept,
        error,
    };
    offer.remember(name, stamp, on, &status);
    Some(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: FileState) -> HostStatus {
        HostStatus {
            on: true,
            at: Some(1),
            files: vec![FileReport::new("a.env", state, None)],
            ..HostStatus::default()
        }
    }

    #[test]
    fn a_settled_machine_is_checked_again_only_when_something_changed() {
        let offer = FilesOffer::default();
        assert!(offer.standing("ubu", "s1", true).is_none());
        offer.remember("ubu", "s1".into(), true, &status(FileState::Synced));
        assert!(offer.standing("ubu", "s1", true).is_some());
        // Other files, another switch or another machine: checked now.
        assert!(offer.standing("ubu", "s2", true).is_none());
        assert!(offer.standing("ubu", "s1", false).is_none());
        assert!(offer.standing("mini", "s1", true).is_none());
        // A file that still waits, or an error, is tried again at the next poll.
        offer.remember("ubu", "s1".into(), true, &status(FileState::Pending));
        assert!(offer.standing("ubu", "s1", true).is_none());
        let failed = HostStatus {
            error: Some("x".into()),
            ..status(FileState::Synced)
        };
        offer.remember("ubu", "s1".into(), true, &failed);
        assert!(offer.standing("ubu", "s1", true).is_none());
    }

    #[test]
    fn a_dismissal_waits_for_the_next_check_of_its_machine() {
        dismiss("dismiss-test", ["a.env".to_owned()]);
        dismiss("dismiss-test", ["b.env".to_owned(), "a.env".to_owned()]);
        assert_eq!(dismissing("dismiss-test").len(), 2);
        assert!(dismissing("other-test").is_empty());
        assert_eq!(take_dismissed("dismiss-test"), ["a.env", "b.env"]);
        assert!(dismissing("dismiss-test").is_empty());
    }
}
