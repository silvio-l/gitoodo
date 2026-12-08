//! Keeps Agent Desktop and Gitoodo's skills current without the user (#995): on this computer
//! the app installs the bundled skills into every assistant's skill folder, updates Agent Desktop
//! when npm has a newer version and copies its version-matched skills; for worker computers it
//! records what the last automatic setup there found, so the computer list can show a failure.
use crate::agent_desktop::{self, Permission};
use crate::satellite_host::HostError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Packages Gitoodo shipped before and removes when they are its unchanged installation.
pub const RETIRED: &[&str] = &["lan-computer-use"];
/// File in the state folder with the result per worker computer.
const RECORDS: &str = "desktop-rollout.json";

static BUSY: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Agent Desktop on this computer as the app shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LocalDesktop {
    /// Installed version; `None` when it is not installed (or does not answer).
    pub installed: Option<String>,
    /// Newest version on npm; `None` when the registry was not reachable.
    pub latest: Option<String>,
    /// Permission states as Agent Desktop reports them for the program the workers run under
    /// (the service's, `crate::desktop_access`); empty on Windows and when that program could
    /// not be asked.
    pub permissions: Vec<Permission>,
    /// Whether [`Self::permissions`] were read as the service's program (macOS).
    pub checked: bool,
    /// Missing permissions that were granted to an earlier build of the service (#1452).
    pub stale: Vec<String>,
    /// A worker was refused for a missing permission since the last good check (#1451).
    pub denied: bool,
    /// An install or update is running right now.
    pub busy: bool,
    /// Why the last automatic update failed, until one succeeds.
    pub error: Option<String>,
}

/// Holds [`BUSY`] while an install runs; a second one waits for none and reports busy.
struct Running;
impl Running {
    fn start() -> Option<Self> {
        BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            .then_some(Self)
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

fn remember_error(error: Option<String>) {
    *LAST_ERROR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = error;
}

/// The state of Agent Desktop here; asks npm for the newest version when `latest` is set.
pub async fn local(latest: bool) -> LocalDesktop {
    local_with(latest, false, Vec::new()).await
}

/// [`local`]; with `request` the system is first asked for the missing grants of the workers
/// (macOS), `reset` names stale ones of the service to remove before.
pub async fn local_with(latest: bool, request: bool, reset: Vec<String>) -> LocalDesktop {
    let native = agent_desktop::installed();
    let installed = match &native {
        Some(binary) => agent_desktop::version(binary).await,
        None => None,
    };
    // macOS: the grants that count are the service's, read as its program (#1449). Windows:
    // nothing to grant. Linux: as before, in this process.
    let record = if cfg!(target_os = "macos") && native.is_some() {
        tokio::task::spawn_blocking(move || crate::desktop_access::in_service(request, &reset))
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let permissions = match (&native, &record) {
        (_, Some(record)) => record.permissions.clone(),
        (Some(binary), None) if !cfg!(target_os = "macos") => {
            agent_desktop::local_permissions(binary)
                .await
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    LocalDesktop {
        checked: record.is_some(),
        stale: record.as_ref().map(|r| r.stale()).unwrap_or_default(),
        denied: record.as_ref().is_some_and(|r| r.denied_at.is_some()),
        installed,
        latest: if latest {
            agent_desktop::latest_version().await
        } else {
            None
        },
        permissions,
        busy: BUSY.load(Ordering::Acquire),
        error: LAST_ERROR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone(),
    }
}

/// What [`update_local`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Updated {
    /// Not installed here and not asked to install.
    NotInstalled,
    /// Already the newest version (or npm unreachable); skills refreshed.
    Current(String),
    /// Installed or updated to this version; skills refreshed.
    Changed(String),
    /// Another install is running.
    Busy,
}

/// Installs (`install`) or updates Agent Desktop on this computer when npm has a newer version,
/// then copies its skills into `dirs` and removes retired packages there.
///
/// # Errors
/// The install or the skills failed; the message is kept for the status until a run succeeds.
pub async fn update_local(install: bool, dirs: &[PathBuf]) -> Result<Updated, HostError> {
    let Some(_running) = Running::start() else {
        return Ok(Updated::Busy);
    };
    let result = async {
        let current = match agent_desktop::installed() {
            Some(binary) => agent_desktop::version(&binary).await,
            None => None,
        };
        if current.is_none() && !install {
            return Ok(Updated::NotInstalled);
        }
        let latest = agent_desktop::latest_version().await;
        let stale = match (&current, &latest) {
            (None, _) => true,
            (Some(have), Some(want)) => agent_desktop::newer(want, have),
            (Some(_), None) => false,
        };
        let native = if stale {
            crate::worker_setup::install_desktop().await?
        } else {
            agent_desktop::installed().ok_or_else(|| {
                HostError::new(
                    crate::satellite_host::HostErrorKind::CommandFailed,
                    "Agent Desktop is not installed",
                )
            })?
        };
        let version = agent_desktop::version(&native).await.unwrap_or_default();
        let failed = crate::worker_setup::install_desktop_skills(&native, dirs).await?;
        if !failed.is_empty() {
            return Err(HostError::new(
                crate::satellite_host::HostErrorKind::CommandFailed,
                format!("Cannot write the skills {}", failed.join(", ")),
            ));
        }
        remove_retired(dirs);
        Ok(if stale && current.as_deref() != Some(version.as_str()) {
            Updated::Changed(version)
        } else {
            Updated::Current(version)
        })
    }
    .await;
    remember_error(result.as_ref().err().map(|e| e.message.clone()));
    result
}

/// Removes Gitoodo's unchanged installations of retired packages from `dirs`.
pub fn remove_retired(dirs: &[PathBuf]) {
    for dir in dirs {
        for name in RETIRED {
            if let Err(err) = crate::skill_package::remove_retired(dir, name) {
                tracing::warn!(event = "skill_retire", skill = name, "not removed: {err}");
            }
        }
    }
}

/// What the last automatic setup on one worker computer found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRecord {
    /// Agent Desktop's version there after the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What is left to do there (one line per part), `None` when everything works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether the open point is a permission the person there must approve.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_permission: bool,
    /// The permissions still missing there (`accessibility`, `screen_recording`,
    /// `interactive_session`), so the app names them in its own language.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Unix seconds of the run.
    pub at: i64,
    /// Unix seconds when Gitoodo last asked the system there for the missing permissions by
    /// itself (#1657), so it does not ask again before [`ASK_AGAIN_SECS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<i64>,
}

/// How long Gitoodo waits before it asks a worker Mac's system again by itself for a permission
/// still missing there (#1657): the dialog and System Settings stay open there meanwhile, and a
/// person who is away should not come back to a pile of them.
pub const ASK_AGAIN_SECS: i64 = 6 * 60 * 60;

/// Whether Gitoodo should ask the system of the worker computer of `record` for its missing
/// macOS permissions by itself now (#1657): one of them is missing and it did not ask within
/// [`ASK_AGAIN_SECS`]. A signed-out Windows session is not asked for; only a person can sign in.
#[must_use]
pub fn ask_due(record: &HostRecord, now: i64) -> bool {
    let grant = record
        .missing
        .iter()
        .any(|name| crate::desktop_access::tcc_service(name).is_some());
    record.needs_permission
        && grant
        && record
            .asked_at
            .is_none_or(|at| !(0..ASK_AGAIN_SECS).contains(&(now - at)))
}

impl HostRecord {
    /// The record of a finished setup report.
    #[must_use]
    pub fn of_report(report: &crate::worker_setup::Report, at: i64) -> Self {
        Self {
            version: report.desktop_version.clone(),
            error: (!report.complete()).then(|| report.summary()),
            needs_permission: report.parts.iter().any(|p| {
                p.name == "desktop" && p.outcome == crate::worker_setup::Outcome::NeedsPermission
            }),
            missing: report
                .permissions
                .iter()
                .filter(|p| crate::agent_desktop::blocking(p))
                .map(|p| p.name.clone())
                .collect(),
            at,
            asked_at: None,
        }
    }

    /// The record of a setup that stopped with `message`; keeps the version seen before.
    #[must_use]
    pub fn failed(previous: Option<&Self>, message: String, at: i64) -> Self {
        Self {
            version: previous.and_then(|p| p.version.clone()),
            error: Some(message),
            needs_permission: false,
            missing: Vec::new(),
            at,
            asked_at: None,
        }
    }
}

/// `record` after a permission check there found `permissions`; `None` when nothing changes or
/// Agent Desktop is not set up there (a failed update stays as it is).
#[must_use]
pub fn with_permissions(
    record: &HostRecord,
    permissions: &[crate::agent_desktop::Permission],
) -> Option<HostRecord> {
    if record.version.is_none() || (record.error.is_some() && !record.needs_permission) {
        return None;
    }
    let missing: Vec<String> = permissions
        .iter()
        .filter(|p| crate::agent_desktop::blocking(p))
        .map(|p| p.name.clone())
        .collect();
    let updated = HostRecord {
        asked_at: record.asked_at.filter(|_| !missing.is_empty()),
        needs_permission: !missing.is_empty(),
        error: (!missing.is_empty()).then(|| missing_text(&missing)),
        missing,
        ..record.clone()
    };
    (updated != *record).then_some(updated)
}

/// The record's line for what is missing on a worker computer.
fn missing_text(missing: &[String]) -> String {
    if missing.iter().any(|m| m == crate::desktop_session::STUCK) {
        "Agent Desktop: the desktop check did not answer in time; Gitoodo will check again"
            .to_owned()
    } else if missing
        .iter()
        .any(|m| m == crate::desktop_session::SIGNED_OUT)
    {
        "Agent Desktop: nobody is signed in at that computer, or it is locked".to_owned()
    } else {
        format!(
            "Agent Desktop: needs {} on that computer",
            missing.join(" and ")
        )
    }
}

/// Whether the worker computer of `record` should be set up again: never set up automatically,
/// an older Agent Desktop than `latest`, or its last run failed more than a day ago.
#[must_use]
pub fn host_due(record: Option<&HostRecord>, latest: Option<&str>, now: i64) -> bool {
    let Some(record) = record else {
        return true;
    };
    let outdated = match (&record.version, latest) {
        (None, _) => true,
        (Some(have), Some(want)) => agent_desktop::newer(want, have),
        (Some(_), None) => false,
    };
    // A permission waits for a person; asking the computer again changes nothing.
    let retry = record.error.is_some() && !record.needs_permission && now - record.at >= 86_400;
    outdated || retry
}

/// The records per worker computer name.
#[must_use]
pub fn load_records(state_dir: &Path) -> BTreeMap<String, HostRecord> {
    std::fs::read(state_dir.join(RECORDS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

static RECORDS_WRITE: Mutex<()> = Mutex::new(());

/// Saves the record of `name`; `None` forgets the computer.
///
/// # Errors
/// The state folder cannot be written.
pub fn save_record(
    state_dir: &Path,
    name: &str,
    record: Option<HostRecord>,
) -> std::io::Result<()> {
    let _guard = RECORDS_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut all = load_records(state_dir);
    match record {
        Some(record) => {
            all.insert(name.to_owned(), record);
        }
        None => {
            all.remove(name);
        }
    }
    std::fs::create_dir_all(state_dir)?;
    let mut staged = tempfile::NamedTempFile::new_in(state_dir)?;
    std::io::Write::write_all(&mut staged, &serde_json::to_vec_pretty(&all)?)?;
    staged.persist(state_dir.join(RECORDS))?;
    Ok(())
}

/// Moves the record of a renamed computer to its new name (#2549); nothing to move is fine.
///
/// # Errors
/// The state folder cannot be written.
pub fn rename_record(state_dir: &Path, old: &str, new: &str) -> std::io::Result<()> {
    let record = load_records(state_dir).remove(old);
    if let Some(record) = record {
        save_record(state_dir, new, Some(record))?;
        save_record(state_dir, old, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_due_when_new_outdated_or_failed_long_ago() {
        assert!(host_due(None, Some("1.0.0"), 0));
        let current = HostRecord {
            asked_at: None,
            version: Some("1.0.0".into()),
            error: None,
            needs_permission: false,
            missing: Vec::new(),
            at: 100,
        };
        assert!(!host_due(Some(&current), Some("1.0.0"), 200));
        assert!(!host_due(Some(&current), None, 200));
        assert!(host_due(Some(&current), Some("1.1.0"), 200));
        let failed = HostRecord {
            asked_at: None,
            error: Some("x".into()),
            ..current.clone()
        };
        assert!(!host_due(Some(&failed), Some("1.0.0"), 200));
        assert!(host_due(Some(&failed), Some("1.0.0"), 100 + 86_400));
        let waiting = HostRecord {
            asked_at: None,
            needs_permission: true,
            ..failed
        };
        assert!(!host_due(Some(&waiting), Some("1.0.0"), 100 + 86_400));
    }

    #[test]
    fn permission_checks_follow_grants_and_revocations() {
        use crate::agent_desktop::Permission;
        let perm = |name: &str, state: &str| Permission {
            name: name.into(),
            state: state.into(),
        };
        let fine = HostRecord {
            asked_at: None,
            version: Some("1.3.1".into()),
            error: None,
            needs_permission: false,
            missing: Vec::new(),
            at: 1,
        };
        let granted = [
            perm("accessibility", "granted"),
            perm("automation", "unknown"),
        ];
        assert_eq!(with_permissions(&fine, &granted), None);
        let revoked = with_permissions(&fine, &[perm("accessibility", "denied")]).unwrap();
        assert!(revoked.needs_permission);
        assert_eq!(revoked.missing, ["accessibility"]);
        assert_eq!(with_permissions(&revoked, &granted), Some(fine.clone()));
        let failed = HostRecord {
            asked_at: None,
            error: Some("npm failed".into()),
            ..fine.clone()
        };
        assert_eq!(with_permissions(&failed, &granted), None);
        let never = HostRecord {
            asked_at: None,
            version: None,
            ..fine
        };
        assert_eq!(with_permissions(&never, &granted), None);
    }

    #[test]
    fn a_missing_grant_is_asked_for_by_itself_at_most_every_six_hours() {
        let perm = |name: &str, state: &str| crate::agent_desktop::Permission {
            name: name.into(),
            state: state.into(),
        };
        let waiting = HostRecord {
            version: Some("0.4.0".into()),
            error: Some("Agent Desktop: needs accessibility on that computer".into()),
            needs_permission: true,
            missing: vec!["accessibility".into()],
            at: 100,
            asked_at: None,
        };
        assert!(ask_due(&waiting, 200));
        let asked = HostRecord {
            asked_at: Some(200),
            ..waiting.clone()
        };
        assert!(!ask_due(&asked, 200 + ASK_AGAIN_SECS - 1));
        assert!(ask_due(&asked, 200 + ASK_AGAIN_SECS));
        // A clock that went back asks again rather than never.
        assert!(ask_due(&asked, 100));
        // A signed-out Windows session and a computer that needs nothing are not asked for.
        let session = HostRecord {
            missing: vec!["interactive_session".into()],
            ..waiting.clone()
        };
        assert!(!ask_due(&session, 200));
        let fine = HostRecord {
            needs_permission: false,
            missing: Vec::new(),
            error: None,
            ..waiting.clone()
        };
        assert!(!ask_due(&fine, 200));

        // The time of the last ask stays while the grant is missing and goes with it.
        let still = with_permissions(&asked, &[perm("accessibility", "denied")]);
        assert_eq!(still, None);
        let granted = with_permissions(&asked, &[perm("accessibility", "granted")]).unwrap();
        assert_eq!(granted.asked_at, None);
        let screen = with_permissions(&asked, &[perm("screen_recording", "denied")]).unwrap();
        assert_eq!(screen.asked_at, Some(200));
    }

    /// A Windows session that starts nothing holds the computer like a missing permission, is
    /// never asked for (only a person at it can act) and clears with the next passing check.
    #[test]
    fn a_stuck_windows_session_holds_until_a_check_passes() {
        use crate::desktop_session::{Health, permissions};
        let ready = HostRecord {
            version: Some("0.4.0".into()),
            at: 100,
            ..HostRecord::default()
        };
        let stuck = with_permissions(&ready, &permissions(Health::Stuck)).unwrap();
        assert!(stuck.needs_permission);
        assert_eq!(stuck.missing, ["session_stuck"]);
        assert!(stuck.error.as_deref().unwrap().contains("check again"));
        assert!(!ask_due(&stuck, 200));
        assert!(!host_due(Some(&stuck), Some("0.4.0"), 100 + 2 * 86_400));
        let back = with_permissions(&stuck, &permissions(Health::Repaired)).unwrap();
        assert!(!back.needs_permission);
        assert!(back.missing.is_empty());
        assert_eq!(back.error, None);
    }

    #[test]
    fn records_round_trip_and_forget() {
        let dir = tempfile::tempdir().unwrap();
        let record = HostRecord {
            asked_at: None,
            version: Some("0.4.0".into()),
            error: Some("Agent Desktop: approve".into()),
            needs_permission: true,
            missing: vec!["screen_recording".into()],
            at: 5,
        };
        save_record(dir.path(), "box", Some(record.clone())).unwrap();
        assert_eq!(load_records(dir.path()).get("box"), Some(&record));
        save_record(dir.path(), "box", None).unwrap();
        assert!(load_records(dir.path()).is_empty());
    }
}
