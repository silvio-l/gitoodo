//! The worker machine's side of "files for worker machines" (`gitoodo_core::satellite_files`):
//! the `Files*` requests of a main host. The files land at the same path below this machine's
//! home folder, readable for the user only; the record of what Gitoodo placed lives in the state
//! folder. A main host out of touch for [`EXPIRY_DAYS`] days loses its unchanged copies here
//! ([`watch_expiry`]). Logs name counts and paths, never content.

use gitoodo_core::carry::lifetime;
use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::satellite_files::place::Place;
use gitoodo_core::satellite_files::{
    EXPIRY_DAYS, EXPIRY_SECS, FileState, Guard, PART, TargetReport, Wanted,
};
use std::path::PathBuf;

fn error(message: impl Into<String>) -> Reply {
    Reply::Error {
        message: message.into(),
    }
}

fn places() -> Result<(PathBuf, PathBuf), String> {
    let state = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let home = gitoodo_core::agent::detect::home_dir()
        .ok_or_else(|| "the home folder of this machine is unknown".to_owned())?;
    Ok((state, home))
}

fn place(source: &str) -> Result<Place, String> {
    let (state, home) = places()?;
    let guard = Guard::here(&home);
    Ok(Place::new(&state, &home, source, guard))
}

fn note(source: &str, report: &TargetReport) {
    let count = |state| report.files.iter().filter(|f| f.state == state).count();
    tracing::info!(
        event = "satellite.files_state",
        source = %source,
        synced = count(FileState::Synced),
        pending = count(FileState::Pending),
        failed = count(FileState::Failed),
        conflict = count(FileState::Conflict),
        removed = report.removed.len(),
        kept = report.kept.len(),
        "the chosen files of a main host were checked"
    );
}

/// Answers one `Files*` request (file work, on a blocking thread).
pub(super) async fn handle(request: Request) -> Reply {
    tokio::task::spawn_blocking(move || handle_now(request))
        .await
        .unwrap_or_else(|_| error("the chosen files could not be handled"))
}

fn handle_now(request: Request) -> Reply {
    match request {
        Request::FilesSync {
            source,
            files,
            dismiss,
        } => {
            let place = match place(&source) {
                Ok(place) => place,
                Err(message) => return error(message),
            };
            match place.sync(&files, &dismiss, lifetime::now_secs()) {
                Ok(report) => {
                    note(&source, &report);
                    Reply::FilesState(report)
                }
                Err(message) => error(message),
            }
        }
        Request::FilesBlob {
            source,
            rel,
            sha256,
            size,
            offset,
            data,
            last,
        } => {
            let Some(bytes) = data.decode() else {
                return error(format!("a part of {rel} arrived damaged"));
            };
            if bytes.len() > PART {
                return error(format!("a part of {rel} is too large"));
            }
            let place = match place(&source) {
                Ok(place) => place,
                Err(message) => return error(message),
            };
            let want = Wanted { rel, sha256, size };
            match place.receive(&want, offset, &bytes, last, lifetime::now_secs()) {
                Ok(Some(file)) => {
                    tracing::info!(
                        event = "satellite.file_received",
                        source = %source,
                        path = %file.rel,
                        state = ?file.state,
                        reason = ?file.reason,
                        size,
                        "a chosen file of a main host arrived"
                    );
                    Reply::FilesState(TargetReport {
                        files: vec![file],
                        ..TargetReport::default()
                    })
                }
                Ok(None) => Reply::Ok,
                Err(message) => error(message),
            }
        }
        Request::FilesDrop { source } => match place(&source) {
            Ok(place) => {
                let report = place.drop_all();
                note(&source, &report);
                Reply::FilesState(report)
            }
            Err(message) => error(message),
        },
        _ => error("this request is not about the chosen files"),
    }
}

/// Removes the copies of every main host that has not been in touch for [`EXPIRY_DAYS`] days
/// (unchanged ones only, as on removal): at the service's start and every
/// [`lifetime::CHECK_EVERY`] after, also when no main host ever connects again.
pub(super) async fn watch_expiry() {
    loop {
        let expired = tokio::task::spawn_blocking(|| {
            let (state, home) = places().ok()?;
            let now = lifetime::now_secs();
            Some(
                Place::sources(&state)
                    .into_iter()
                    .filter_map(|name| {
                        Place::named(&state, &home, &name, Guard::here(&home))
                            .expire(now, EXPIRY_SECS)
                            .map(|report| (name, report))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        for (source, report) in expired {
            tracing::info!(
                event = "satellite.files_expired",
                source = %source,
                days = EXPIRY_DAYS,
                removed = report.removed.len(),
                kept = report.kept.len(),
                "the chosen files of a main host out of touch were removed"
            );
        }
        tokio::time::sleep(lifetime::CHECK_EVERY).await;
    }
}

/// Removes the copies every main host placed here (`gitoodo satellite --drop-carried`); copies
/// changed here since stay.
pub(super) fn drop_everything() {
    let Ok((state, home)) = places() else {
        return;
    };
    let names = Place::sources(&state);
    for name in &names {
        let report = Place::named(&state, &home, name, Guard::here(&home)).drop_all();
        note(name, &report);
    }
}
