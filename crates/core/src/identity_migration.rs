//! One-time move from the former app identifier to [`crate::paths::IDENTIFIER`] (#595).
//!
//! Gitoodo 0.1.x used a personal identifier ([`LEGACY_IDENTIFIER`]) for its folders, launchd
//! labels and keychain access group. The first start of a newer build moves what it left:
//!
//! 1. Services ([`retire_legacy_agents`], [`stop_registered_services`]): the old launchd agents
//!    and login items (macOS) are stopped and removed; scheduled tasks (Windows) and systemd units
//!    (Linux), whose names never carried the identifier, are stopped because they run the CLI
//!    copy below the old folder. Which services were registered (and switched off) is written to
//!    [`PENDING_FILE`] in the new config folder; [`adopt_pending`] registers them again under the
//!    new identity and removes the file once that worked.
//! 2. Folders ([`folder_moves_for`], [`move_folder`]): config (settings, accounts, orchestration,
//!    worktree records), state, logs, web data and the CLI copy. A folder is renamed as a whole;
//!    when the new one exists already (a service started under the new identity first), the
//!    entries are moved one by one and the newer entry wins, so nothing is overwritten. Every
//!    step is a rename on the same volume: an interrupted run leaves each entry either here or
//!    there and the next start continues.
//! 3. Keychain ([`move_keychain_items`], macOS direct build): the tokens in the data protection
//!    keychain move from the old access group ([`LEGACY_KEYCHAIN_GROUP`], still claimed by the
//!    app's entitlements for exactly this) to the shared group. Each item is copied, read back,
//!    and only then deleted from the old group. Windows Credential Manager and the Secret Service
//!    key their entries by the service name `gitoodo` only, so nothing moves there.
//!
//! Idempotent: with nothing left of the old identity every step finds nothing and does nothing.
//! The notes name paths, labels and counts, never a token. Tests run on temporary folders and a
//! fake keychain and service manager; they never touch the user's installation.
//!
//! The old identifier lives in this file only (`scripts/check-identifier.py` allows it here, in
//! the app's entitlements and in the uninstallers' cleanup of old leftovers).

use std::path::{Path, PathBuf};

use crate::paths::{self, Platform};
use crate::service_install::Service;

macro_rules! legacy_identifier {
    () => {
        "online.lindstedt.gitoodo"
    };
}

/// The identifier of Gitoodo 0.1.x (folders, launchd labels, bundle id).
pub const LEGACY_IDENTIFIER: &str = legacy_identifier!();

/// The keychain access group of Gitoodo 0.1.x (`<team>.<old identifier>`).
pub const LEGACY_KEYCHAIN_GROUP: &str = concat!("Q7V3X27S2U.", legacy_identifier!());

/// File in the new config folder listing the services to register again after the move.
pub const PENDING_FILE: &str = "identity-migration.json";

/// The launchd label `service` had under the old identifier.
#[must_use]
pub fn legacy_label(service: Service) -> String {
    let suffix = service
        .label()
        .strip_prefix(paths::IDENTIFIER)
        .unwrap_or_default();
    format!("{LEGACY_IDENTIFIER}{suffix}")
}

// --- Folders ------------------------------------------------------------------------------------

/// One folder of the old identity and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderMove {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// `<parent of dir>/<old identifier>` → `dir`, when `dir` is named after the new identifier.
fn sibling_move(dir: &Path) -> Option<FolderMove> {
    (dir.file_name()? == paths::IDENTIFIER).then(|| FolderMove {
        from: dir.with_file_name(LEGACY_IDENTIFIER),
        to: dir.to_path_buf(),
    })
}

/// The folders to move on `platform` under `env`, each named after the identifier below its
/// platform root: config and state (all platforms; on Windows the local folder also holds logs,
/// the CLI copy and WebView2's data), logs and WebKit data (macOS), the data folder with the CLI
/// copy and the web data (Linux). A folder whose path is overridden by an environment variable
/// (tests, isolated setups) is not the user's and is left alone.
#[must_use]
pub fn folder_moves_for(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<FolderMove> {
    let set = |key: &str| env(key).is_some_and(|v| !v.is_empty());
    let mut dirs = Vec::new();
    if !set(paths::CONFIG_DIR_ENV) {
        dirs.extend(paths::config_dir_for(platform, env).ok());
    }
    if !set(paths::STATE_DIR_ENV) {
        dirs.extend(paths::state_dir_for(platform, env).ok());
    }
    let mut moves: Vec<FolderMove> = Vec::new();
    // macOS keeps the state below the config folder now (#2572): the former identifier's state in
    // the caches goes straight there, after the config folder it lands in.
    let legacy_state = legacy_state_move(platform, env);
    match platform {
        Platform::MacOs => {
            if !set(paths::LOG_DIR_ENV) && !set(paths::STATE_DIR_ENV) {
                dirs.extend(paths::log_dir_for(platform, env).ok());
            }
            if let Some(home) = env("HOME").filter(|h| !h.is_empty()) {
                dirs.push(
                    PathBuf::from(home)
                        .join("Library/WebKit")
                        .join(paths::IDENTIFIER),
                );
            }
        }
        Platform::Linux => {
            if !set(paths::BIN_DIR_ENV) {
                // `<data>/<id>/bin`: the folder that moves is `<data>/<id>` (web data included).
                dirs.extend(
                    paths::bin_dir_for(platform, env)
                        .ok()
                        .and_then(|bin| bin.parent().map(Path::to_path_buf)),
                );
            }
        }
        Platform::Windows => {}
    }
    for dir in dirs {
        if let Some(m) = sibling_move(&dir)
            && !moves.contains(&m)
        {
            moves.push(m);
        }
    }
    if let Some(m) = legacy_state {
        // After the move of the folder it lies in.
        let at = moves
            .iter()
            .position(|x| m.to.starts_with(&x.to))
            .map_or(0, |i| i + 1);
        moves.insert(at, m);
    }
    moves
}

/// `~/Library/Caches/<old identifier>` → the state folder (macOS, no override).
fn legacy_state_move(
    platform: Platform,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<FolderMove> {
    Some(FolderMove {
        from: paths::legacy_state_dir_for(platform, env)?.with_file_name(LEGACY_IDENTIFIER),
        to: paths::state_dir_for(platform, env).ok()?,
    })
}

/// What [`move_folder`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MoveReport {
    /// Entries renamed into the new folder (the whole folder counts as one).
    pub moved: usize,
    /// Entries left in the old folder because the new one has its own (the newer one wins).
    pub kept: Vec<PathBuf>,
    /// Entries that could not be moved, with the error; tried again at the next start.
    pub failed: Vec<(PathBuf, String)>,
}

fn is_dir(path: &Path) -> Option<bool> {
    std::fs::symlink_metadata(path).ok().map(|m| m.is_dir())
}

/// Moves the folder `from` to `to`: a rename when `to` does not exist, otherwise entry by entry
/// (folders merged recursively, an entry `to` has already stays in `from`); `from` is removed
/// once it is empty. Nothing happens when `from` is missing or no folder. Never overwrites,
/// never copies: an interrupted move is finished by the next call.
#[must_use]
pub fn move_folder(from: &Path, to: &Path) -> MoveReport {
    let mut report = MoveReport::default();
    if is_dir(from) == Some(true) {
        merge(from, to, &mut report);
    }
    report
}

fn merge(from: &Path, to: &Path, report: &mut MoveReport) {
    match is_dir(to) {
        None => {
            if let Some(parent) = to.parent()
                && let Err(err) = std::fs::create_dir_all(parent)
            {
                report.failed.push((from.to_path_buf(), err.to_string()));
                return;
            }
            match std::fs::rename(from, to) {
                Ok(()) => report.moved += 1,
                // Moved meanwhile by another process (the CLI and the app both migrate).
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => report.failed.push((from.to_path_buf(), err.to_string())),
            }
        }
        Some(true) => {
            let entries = match std::fs::read_dir(from) {
                Ok(entries) => entries,
                Err(err) => {
                    report.failed.push((from.to_path_buf(), err.to_string()));
                    return;
                }
            };
            for entry in entries.flatten() {
                let src = entry.path();
                let dst = to.join(entry.file_name());
                match (is_dir(&src), is_dir(&dst)) {
                    (Some(true), Some(true)) => merge(&src, &dst, report),
                    (_, Some(_)) => report.kept.push(src),
                    (_, None) => merge(&src, &dst, report),
                }
            }
            // Only when empty; a kept entry keeps the folder for the uninstaller.
            let _ = std::fs::remove_dir(from);
        }
        Some(false) => report.kept.push(from.to_path_buf()),
    }
}

/// Marker in a target folder: the note about entries kept in the old folder was already shown.
const KEPT_NOTE_MARKER: &str = ".gitoodo-migration-kept-noted";

/// The notes of a move for the log or the terminal, and the markers that remember a note about
/// kept entries was shown. The markers are set by [`MigrationNotes::mark_shown`] only after the
/// caller wrote the notes: a start stopped in between shows the note again next time (#1249).
#[derive(Debug, Default)]
#[must_use]
pub struct MigrationNotes {
    pub notes: Vec<String>,
    shown: Vec<PathBuf>,
}

impl MigrationNotes {
    /// Call once the notes are written (log flushed, terminal printed): sets the markers, so
    /// the note about kept entries does not come again on every start.
    pub fn mark_shown(&self) {
        for marker in &self.shown {
            let _ = std::fs::write(marker, b"");
        }
    }

    fn extend(&mut self, other: Self) {
        self.notes.extend(other.notes);
        self.shown.extend(other.shown);
    }
}

/// Moves every folder of [`folder_moves_for`]; one note per folder that had anything to move.
pub fn migrate_folders(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> MigrationNotes {
    let mut out = MigrationNotes::default();
    let notes = &mut out.notes;
    let current_state = paths::legacy_state_dir_for(platform, env);
    for FolderMove { from, mut to } in folder_moves_for(platform, env) {
        // The former identifier's state goes to the state folder only once the current one left
        // the caches (#2572): before, it merges into the current folder there as it did since
        // #595, so the current entries win and the state move takes both along. Straight into the
        // not yet existing state folder, a stale leftover would become the state and the current
        // entries would stay behind in the caches.
        if let Some(current) = &current_state
            && from == current.with_file_name(LEGACY_IDENTIFIER)
            && is_dir(current) == Some(true)
        {
            to.clone_from(current);
        }
        let report = move_folder(&from, &to);
        if report.moved > 0 {
            notes.push(format!("moved {} to {}", from.display(), to.display()));
        }
        // Entries both folders have stay where they are (nothing is overwritten); the note says so
        // once, not on every start: a marker in the new folder remembers it was shown, set by the
        // caller after writing the note.
        let marker = to.join(KEPT_NOTE_MARKER);
        if !report.kept.is_empty() && !marker.exists() {
            notes.push(format!(
                "kept {} entries in {} that {} has as well",
                report.kept.len(),
                from.display(),
                to.display()
            ));
            out.shown.push(marker);
        }
        for (path, err) in &report.failed {
            notes.push(format!("warning: could not move {}: {err}", path.display()));
        }
    }
    out
}

// --- Services -----------------------------------------------------------------------------------

/// A service that was registered under the old identity and is registered again under the new.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingService {
    pub service: Service,
    /// The user had switched it off ("Quit everything"): it stays off.
    pub off: bool,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct PendingFile {
    services: Vec<PendingService>,
}

/// Services waiting to be registered again, from [`PENDING_FILE`] in `config`.
#[must_use]
pub fn read_pending(config: &Path) -> Vec<PendingService> {
    std::fs::read(config.join(PENDING_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PendingFile>(&bytes).ok())
        .map(|file| file.services)
        .unwrap_or_default()
}

/// Adds `services` to [`PENDING_FILE`] in `config` (already listed ones stay as they are);
/// written through a temporary file, so an interruption leaves the old list or the new.
///
/// # Errors
/// The folder or the file cannot be written.
pub fn add_pending(config: &Path, services: &[PendingService]) -> Result<(), String> {
    if services.is_empty() {
        return Ok(());
    }
    let mut all = read_pending(config);
    for pending in services {
        if !all.iter().any(|p| p.service == pending.service) {
            all.push(*pending);
        }
    }
    write_pending(config, &all)
}

fn write_pending(config: &Path, services: &[PendingService]) -> Result<(), String> {
    let path = config.join(PENDING_FILE);
    if services.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("{}: {err}", path.display())),
        };
    }
    std::fs::create_dir_all(config).map_err(|e| format!("{}: {e}", config.display()))?;
    let body = serde_json::to_vec_pretty(&PendingFile {
        services: services.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// macOS: stops and removes the agents of the old identity in launchd domain `domain`: login
/// items of the 0.1.x app (`unregister` is asked first with the old plist name; it may no longer
/// find the plist in the updated bundle) and plist agents in `launch_agents`
/// (`~/Library/LaunchAgents`). An agent counts as registered when launchd has it loaded, it is
/// switched off (`launchctl print-disabled`), or its plist exists. Each is booted out, waited
/// for, its plist removed and its switch-off record lifted (otherwise it would count again at
/// the next start). Returns the services to register again and the notes.
pub fn retire_legacy_agents(
    runner: &dyn crate::service_control::Runner,
    domain: &str,
    launch_agents: &Path,
    unregister: &dyn Fn(&str),
    sleep: &dyn Fn(std::time::Duration),
) -> (Vec<PendingService>, Vec<String>) {
    use crate::service_control::{launchd_disabled, wait_until_unloaded};
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        runner.run("launchctl", &args).ok()
    };
    let disabled = run(&["print-disabled", domain])
        .filter(|out| out.success)
        .map(|out| out.stdout)
        .unwrap_or_default();
    let mut pending = Vec::new();
    let mut notes = Vec::new();
    for service in Service::ALL {
        let label = legacy_label(service);
        let id = format!("{domain}/{label}");
        let plist = launch_agents.join(format!("{label}.plist"));
        let off = launchd_disabled(&disabled, &label);
        let loaded = run(&["print", &id]).is_some_and(|out| out.success);
        let has_plist = plist.is_file();
        if !(loaded || off || has_plist) {
            continue;
        }
        unregister(&format!("{label}.plist"));
        let _ = run(&["bootout", &id]);
        if !wait_until_unloaded(runner, &id, sleep) {
            notes.push(format!("warning: launchd still has {label}"));
        }
        if has_plist && let Err(err) = std::fs::remove_file(&plist) {
            notes.push(format!("warning: {}: {err}", plist.display()));
        }
        if off {
            let _ = run(&["enable", &id]);
        }
        notes.push(format!("old service {label} removed"));
        pending.push(PendingService { service, off });
    }
    (pending, notes)
}

/// macOS: the notes about what the move cannot carry over from the 0.1.x login items (#1248),
/// given the old state folder (before it moves) and the services [`retire_legacy_agents`] found.
/// Only when the old build registered login items at all (its `service-program.stamp`).
///
/// - Only the old bundle can unregister its login items (the Service Management framework asks
///   the calling bundle for the plist), so after an update in place they stay listed in System
///   Settings › Login Items until macOS cleans up or the old bundle is deleted. They do nothing:
///   launchd no longer finds their plist.
/// - A service that was set up but stopped is neither loaded nor switched off in launchd, and the
///   login item database is closed to the user, so the move cannot see it: it comes back as not
///   set up. Guessing from leftover files could set up a service the user had removed.
#[must_use]
pub fn legacy_login_item_notes(old_state: &Path, found: &[PendingService]) -> Vec<String> {
    if !old_state.join("service-program.stamp").is_file() {
        return Vec::new();
    }
    let mut notes = vec![format!(
        "note: the login items of the old app ({LEGACY_IDENTIFIER}.*) stay listed in System \
         Settings > Login Items until the old app is deleted; they no longer start anything"
    )];
    let missing: Vec<&str> = Service::ALL
        .into_iter()
        .filter(|s| !found.iter().any(|p| p.service == *s))
        .map(Service::arg)
        .collect();
    if !missing.is_empty() {
        notes.push(format!(
            "note: services that were set up but stopped in the old app cannot be detected and \
             show as not set up ({}); set them up again in Settings if needed",
            missing.join(", ")
        ));
    }
    notes
}

/// Windows and Linux: the scheduled tasks and systemd units keep their names, but run the CLI
/// copy below the old folder. Every registered one is stopped before its folder moves and
/// listed to be registered again with the moved copy.
#[must_use]
pub fn stop_registered_services() -> (Vec<PendingService>, Vec<String>) {
    use crate::service_control::{ProcessState, SystemRunner, process_state, target_here};
    use crate::service_install::{Registration, registration};
    let Some(platform) = crate::service_control::Platform::current() else {
        return (Vec::new(), Vec::new());
    };
    let mut pending = Vec::new();
    let mut notes = Vec::new();
    for service in Service::ALL.into_iter().filter(|s| s.supported_here()) {
        if registration(service) != Registration::Installed {
            continue;
        }
        let off = process_state(&SystemRunner, platform, service, &target_here(service)).state
            == ProcessState::Off;
        if let Err(err) = crate::service_install::stop(service) {
            notes.push(format!("warning: {} not stopped: {err}", service.arg()));
        }
        pending.push(PendingService { service, off });
    }
    (pending, notes)
}

/// Registers the services listed in [`PENDING_FILE`] again under the new identity: a login item
/// (macOS app) or a launchd agent, scheduled task or systemd unit running the CLI copy installed
/// from `source` (the app's bundled CLI). A service that was switched off is switched off again.
/// The file goes once every service is registered; a failure keeps it for the next start.
/// Blocking. Only the app calls it (never the test-access build: it shares the services).
#[must_use]
pub fn adopt_pending(config: &Path, source: Option<&Path>) -> Vec<String> {
    use crate::service_control::{SystemRunner, target_here};
    let pending = read_pending(config);
    if pending.is_empty() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let in_app = crate::cli_install::bundle_program_here().is_some();
    let exe = if in_app {
        crate::cli_install::stable_path().ok()
    } else {
        match source.map(crate::cli_install::install_service) {
            Some(Ok(binary)) => Some(binary.exe),
            Some(Err(err)) => {
                notes.push(format!("warning: CLI copy not installed: {err}"));
                None
            }
            None => None,
        }
    };
    let Some(exe) = exe else {
        notes.push("warning: no CLI to register the services with; trying again later".to_owned());
        return notes;
    };
    let mut left = Vec::new();
    for item in pending {
        match crate::service_install::install(item.service, &exe) {
            Ok(done) => {
                notes.extend(done);
                if item.off
                    && let Some(platform) = crate::service_control::Platform::current()
                    && let Err(err) = crate::service_control::stop(
                        &SystemRunner,
                        platform,
                        item.service,
                        &target_here(item.service),
                    )
                {
                    notes.push(format!(
                        "warning: {} not switched off again: {err}",
                        item.service.arg()
                    ));
                }
            }
            Err(err) => {
                notes.push(format!(
                    "warning: {} not registered again: {err}",
                    item.service.arg()
                ));
                left.push(item);
            }
        }
    }
    if let Err(err) = write_pending(config, &left) {
        notes.push(format!("warning: {err}"));
    }
    notes
}

// --- Keychain -----------------------------------------------------------------------------------

/// The keychain items of one access group, as the move needs them. The real one is
/// [`crate::secrets::AccessGroupKeychain`]; tests use a map.
pub trait GroupKeychain {
    /// Accounts with an item of `service` in `group`.
    ///
    /// # Errors
    /// The keychain refused; [`crate::secrets::SecretError::ProtectedUnavailable`] when this
    /// build has no access group at all.
    fn accounts(
        &self,
        group: &str,
        service: &str,
    ) -> Result<Vec<String>, crate::secrets::SecretError>;

    /// The item's value, `None` when there is none.
    ///
    /// # Errors
    /// The keychain refused.
    fn read(
        &self,
        group: &str,
        service: &str,
        account: &str,
    ) -> Result<Option<crate::secrets::Token>, crate::secrets::SecretError>;

    /// Adds the item.
    ///
    /// # Errors
    /// The keychain refused.
    fn add(
        &self,
        group: &str,
        service: &str,
        account: &str,
        value: &crate::secrets::Token,
    ) -> Result<(), crate::secrets::SecretError>;

    /// Deletes the item; a missing one is fine.
    ///
    /// # Errors
    /// The keychain refused.
    fn delete(
        &self,
        group: &str,
        service: &str,
        account: &str,
    ) -> Result<(), crate::secrets::SecretError>;
}

/// What [`move_keychain_items`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeychainReport {
    /// Items now only in the new group.
    pub moved: usize,
    /// Items that stay in the old group for now (account and error, never a value).
    pub failed: Vec<(String, String)>,
    /// This build has no access group (unsigned, dev, ad hoc): nothing could be looked at.
    pub unavailable: bool,
}

/// Moves the items of `services` from `from` to `to`: each value is added to `to` unless `to`
/// has its own already (then that newer one wins), read back from `to`, and only then deleted
/// from `from`. An item that fails stays in `from` and is tried again at the next start.
#[must_use]
pub fn move_keychain_items(
    keychain: &dyn GroupKeychain,
    from: &str,
    to: &str,
    services: &[&str],
) -> KeychainReport {
    use crate::secrets::SecretError;
    let mut report = KeychainReport::default();
    for service in services {
        let accounts = match keychain.accounts(from, service) {
            Ok(accounts) => accounts,
            Err(SecretError::ProtectedUnavailable) => {
                report.unavailable = true;
                return report;
            }
            Err(err) => {
                report
                    .failed
                    .push((format!("{service}/*"), err.to_string()));
                continue;
            }
        };
        for account in accounts {
            let step = || -> Result<bool, SecretError> {
                let Some(value) = keychain.read(from, service, &account)? else {
                    return Ok(false);
                };
                if keychain.read(to, service, &account)?.is_none() {
                    keychain.add(to, service, &account, &value)?;
                }
                if keychain.read(to, service, &account)?.is_none() {
                    return Err(SecretError::Keychain(
                        "the copy in the new access group cannot be read back".into(),
                    ));
                }
                keychain.delete(from, service, &account)?;
                Ok(true)
            };
            match step() {
                Ok(true) => report.moved += 1,
                Ok(false) => {}
                Err(err) => report
                    .failed
                    .push((format!("{service}/{account}"), err.to_string())),
            }
        }
    }
    report
}

// --- Entry points -------------------------------------------------------------------------------

fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// The command line's part: moves the folders only (the app also moves services and tokens).
/// For a headless install (Linux, no app) this is the whole move; `gitoodo service install`
/// then registers the services with the moved copy. Cheap when there is nothing to move.
pub fn migrate_folders_here() -> MigrationNotes {
    migrate_folders(Platform::current(), &process_env)
}

/// The app's start (before anything reads a folder or the log starts): stops the services of
/// the old identity and records them in [`PENDING_FILE`], moves the folders, then the keychain
/// items. Returns the notes for the log, which starts afterwards. Cheap when nothing of the old
/// identity is left. Not for the store build (its sandbox container is per identifier) and not
/// for the test-access build (own identifier, shares the services with a release).
pub fn migrate_app_here() -> MigrationNotes {
    let platform = Platform::current();
    let moves = folder_moves_for(platform, &process_env);
    let mut out = MigrationNotes::default();
    let notes = &mut out.notes;
    // Every old registration came with old folders (a service started under the new identity
    // first does not remove them), so without old folders there is nothing to ask launchd.
    if !moves.iter().any(|m| m.from.exists()) {
        return out;
    }
    let (pending, service_notes) = if cfg!(target_os = "macos") {
        retire_legacy_agents_here()
    } else {
        stop_registered_services()
    };
    notes.extend(service_notes);
    if platform == Platform::MacOs
        && let Some(old_state) = legacy_state_move(platform, &process_env)
    {
        notes.extend(legacy_login_item_notes(&old_state.from, &pending));
    }
    if let Ok(config) = paths::config_dir()
        && let Err(err) = add_pending(&config, &pending)
    {
        notes.push(format!(
            "warning: services to register again not recorded: {err}"
        ));
    }
    out.extend(migrate_folders(platform, &process_env));
    out.notes.extend(migrate_keychain_here());
    out
}

#[cfg(target_os = "macos")]
fn retire_legacy_agents_here() -> (Vec<PendingService>, Vec<String>) {
    let Some(home) = process_env("HOME").filter(|h| !h.is_empty()) else {
        return (Vec::new(), Vec::new());
    };
    retire_legacy_agents(
        &crate::service_control::SystemRunner,
        &crate::service_install::gui_domain(),
        &PathBuf::from(home).join("Library/LaunchAgents"),
        &crate::login_items::system::unregister_named,
        &std::thread::sleep,
    )
}

#[cfg(not(target_os = "macos"))]
const fn retire_legacy_agents_here() -> (Vec<PendingService>, Vec<String>) {
    (Vec::new(), Vec::new())
}

#[cfg(target_os = "macos")]
fn migrate_keychain_here() -> Vec<String> {
    let services = [
        crate::secrets::DEFAULT_SERVICE.to_owned(),
        crate::secrets::mirror_service(crate::secrets::DEFAULT_SERVICE),
    ];
    let services: Vec<&str> = services.iter().map(String::as_str).collect();
    let report = move_keychain_items(
        &crate::secrets::AccessGroupKeychain,
        LEGACY_KEYCHAIN_GROUP,
        paths::KEYCHAIN_GROUP,
        &services,
    );
    let mut notes = Vec::new();
    if report.moved > 0 {
        notes.push(format!(
            "moved {} keychain items to the access group {}",
            report.moved,
            paths::KEYCHAIN_GROUP
        ));
    }
    for (item, err) in report.failed {
        notes.push(format!("warning: keychain item {item} not moved: {err}"));
    }
    notes
}

#[cfg(not(target_os = "macos"))]
const fn migrate_keychain_here() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{SecretError, Token};
    use crate::service_control::{Output, Runner};
    use std::cell::RefCell;
    use std::collections::{BTreeMap, HashMap};

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn labels_keep_their_suffix() {
        assert_eq!(
            legacy_label(Service::Classifier),
            format!("{LEGACY_IDENTIFIER}.daemon")
        );
        assert_eq!(
            legacy_label(Service::Dispatcher),
            format!("{LEGACY_IDENTIFIER}.dispatcher")
        );
        assert_ne!(LEGACY_IDENTIFIER, paths::IDENTIFIER);
        assert!(LEGACY_KEYCHAIN_GROUP.starts_with(paths::APPLE_TEAM_ID));
    }

    #[test]
    fn the_folders_of_every_platform_are_planned() {
        let e = env(&[
            ("HOME", "/h"),
            ("APPDATA", r"C:\R"),
            ("LOCALAPPDATA", r"C:\L"),
        ]);
        let pairs = |platform| {
            folder_moves_for(platform, &e)
                .into_iter()
                .map(|m| (m.from, m.to))
                .collect::<Vec<_>>()
        };
        let mac = |dir: &str| {
            (
                PathBuf::from("/h").join(dir).join(LEGACY_IDENTIFIER),
                PathBuf::from("/h").join(dir).join(paths::IDENTIFIER),
            )
        };
        assert_eq!(
            pairs(Platform::MacOs),
            vec![
                mac("Library/Application Support"),
                (
                    PathBuf::from("/h/Library/Caches").join(LEGACY_IDENTIFIER),
                    PathBuf::from("/h/Library/Application Support")
                        .join(paths::IDENTIFIER)
                        .join("state"),
                ),
                mac("Library/Logs"),
                mac("Library/WebKit"),
            ]
        );
        assert_eq!(
            pairs(Platform::Linux),
            vec![mac(".config"), mac(".local/state"), mac(".local/share")]
        );
        let win = pairs(Platform::Windows);
        assert_eq!(
            win.len(),
            2,
            "logs, CLI copy and WebView2 live in the local folder"
        );
        assert_eq!(win[0].0, PathBuf::from(r"C:\R").join(LEGACY_IDENTIFIER));
        assert_eq!(win[1].1, PathBuf::from(r"C:\L").join(paths::IDENTIFIER));
    }

    #[test]
    fn the_former_identifiers_state_never_wins_over_the_current_one() {
        // #2572: a 0.1.x leftover kept by the #595 move must not become the state while the
        // current folder still lies in the caches; the current entries win and move out.
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_str().unwrap().to_owned();
        let e = env(&[("HOME", home.as_str())]);
        let caches = tmp.path().join("Library/Caches");
        write(&caches.join(LEGACY_IDENTIFIER).join("leases.json"), "stale");
        write(&caches.join(LEGACY_IDENTIFIER).join("only-old.json"), "old");
        let current = caches.join(paths::IDENTIFIER);
        write(&current.join("leases.json"), "current");
        write(&current.join("own-sessions/w-1.json"), "session");
        let _ = migrate_folders(Platform::MacOs, &e);
        let moved = crate::state_migration::migrate_for(Platform::MacOs, &e).unwrap();
        let state = paths::state_dir_for(Platform::MacOs, &e).unwrap();
        assert_eq!(read(&state.join("leases.json")), "current");
        assert_eq!(read(&state.join("own-sessions/w-1.json")), "session");
        assert_eq!(read(&state.join("only-old.json")), "old");
        // The macOS paths are simulated, but state migration creates links only on Unix hosts.
        assert_eq!(moved.linked, cfg!(unix), "{moved:?}");
        // A later start with the leftover still there: the state keeps winning.
        let _ = migrate_folders(Platform::MacOs, &e);
        assert_eq!(read(&state.join("leases.json")), "current");
        assert_eq!(
            read(&caches.join(LEGACY_IDENTIFIER).join("leases.json")),
            "stale"
        );
    }

    #[test]
    fn overridden_folders_are_not_the_users_and_stay() {
        let e = env(&[
            ("HOME", "/h"),
            (paths::CONFIG_DIR_ENV, "/c"),
            (paths::STATE_DIR_ENV, "/s"),
            (paths::BIN_DIR_ENV, "/b"),
        ]);
        assert!(folder_moves_for(Platform::Linux, &e).is_empty());
        let mac: Vec<_> = folder_moves_for(Platform::MacOs, &e)
            .into_iter()
            .map(|m| m.to)
            .collect();
        assert_eq!(
            mac,
            vec![PathBuf::from("/h/Library/WebKit").join(paths::IDENTIFIER)]
        );
        assert!(folder_moves_for(Platform::MacOs, &env(&[])).is_empty());
    }

    #[test]
    fn a_folder_moves_as_a_whole_once() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("old");
        let to = tmp.path().join("sub/new");
        write(&from.join("settings.json"), "{\"a\":1}");
        write(&from.join("bin/gitoodo"), "cli");
        let report = move_folder(&from, &to);
        assert_eq!(report.moved, 1);
        assert!(report.kept.is_empty() && report.failed.is_empty());
        assert!(!from.exists());
        assert_eq!(read(&to.join("settings.json")), "{\"a\":1}");
        assert_eq!(read(&to.join("bin/gitoodo")), "cli");
        assert_eq!(move_folder(&from, &to), MoveReport::default(), "idempotent");
    }

    #[test]
    fn an_existing_new_folder_is_merged_and_its_entries_win() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("old");
        let to = tmp.path().join("new");
        write(&from.join("settings.json"), "old settings");
        write(&from.join("accounts.json"), "accounts");
        write(&from.join("logs/app.jsonl"), "old log");
        write(&from.join("logs/classifier.jsonl"), "classifier");
        // A service of the new build started first and wrote its own log.
        write(&to.join("settings.json"), "new settings");
        write(&to.join("logs/app.jsonl"), "new log");
        let report = move_folder(&from, &to);
        assert_eq!(report.moved, 2, "accounts.json and logs/classifier.jsonl");
        assert_eq!(report.kept.len(), 2);
        assert_eq!(read(&to.join("settings.json")), "new settings");
        assert_eq!(read(&to.join("accounts.json")), "accounts");
        assert_eq!(read(&to.join("logs/app.jsonl")), "new log");
        assert_eq!(read(&to.join("logs/classifier.jsonl")), "classifier");
        // The kept entries stay for the uninstaller; nothing was overwritten or lost.
        assert_eq!(read(&from.join("settings.json")), "old settings");
        assert!(!from.join("accounts.json").exists());
        let again = move_folder(&from, &to);
        assert_eq!(again.moved, 0);
        assert_eq!(again.kept.len(), 2);
    }

    #[test]
    fn an_interrupted_merge_is_finished_by_the_next_run() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("old");
        let to = tmp.path().join("new");
        // State after a crash in the middle: part of the entries already moved.
        write(&from.join("orchestration.json"), "o");
        write(&to.join("settings.json"), "s");
        let report = move_folder(&from, &to);
        assert_eq!(report.moved, 1);
        assert!(!from.exists(), "an emptied old folder is removed");
        assert_eq!(read(&to.join("orchestration.json")), "o");
    }

    #[test]
    fn a_missing_or_odd_old_folder_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            move_folder(&tmp.path().join("none"), &tmp.path().join("new")),
            MoveReport::default()
        );
        let file = tmp.path().join("file");
        write(&file, "x");
        assert_eq!(
            move_folder(&file, &tmp.path().join("new")),
            MoveReport::default()
        );
        assert!(file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_move_as_links() {
        let tmp = tempfile::tempdir().unwrap();
        let from = tmp.path().join("old");
        let to = tmp.path().join("new");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::os::unix::fs::symlink("/nonexistent/target", from.join("link")).unwrap();
        let report = move_folder(&from, &to);
        assert_eq!(report.moved, 1);
        assert_eq!(
            std::fs::read_link(to.join("link")).unwrap(),
            PathBuf::from("/nonexistent/target")
        );
    }

    #[test]
    fn the_folders_of_a_temp_home_move_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_str().unwrap();
        let e = env(&[("HOME", home), ("XDG_CONFIG_HOME", &format!("{home}/cfg"))]);
        let platform = Platform::Linux;
        let old_config = tmp.path().join("cfg").join(LEGACY_IDENTIFIER);
        write(&old_config.join("settings.json"), "{}");
        write(
            &tmp.path()
                .join(".local/share")
                .join(LEGACY_IDENTIFIER)
                .join("bin/gitoodo"),
            "cli",
        );
        write(&tmp.path().join("cfg/other-app/x"), "untouched");
        let notes = migrate_folders(platform, &e).notes;
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().all(|n| n.starts_with("moved ")));
        assert_eq!(
            read(
                &tmp.path()
                    .join("cfg")
                    .join(paths::IDENTIFIER)
                    .join("settings.json")
            ),
            "{}"
        );
        assert!(
            tmp.path()
                .join(".local/share")
                .join(paths::IDENTIFIER)
                .join("bin/gitoodo")
                .is_file()
        );
        assert_eq!(read(&tmp.path().join("cfg/other-app/x")), "untouched");
        assert!(
            migrate_folders(platform, &e).notes.is_empty(),
            "nothing left: no note"
        );
    }

    #[test]
    fn the_note_about_kept_entries_comes_once() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_str().unwrap();
        let e = env(&[("HOME", home), ("XDG_CONFIG_HOME", &format!("{home}/cfg"))]);
        let platform = Platform::Linux;
        write(
            &tmp.path()
                .join("cfg")
                .join(LEGACY_IDENTIFIER)
                .join("settings.json"),
            "old",
        );
        write(
            &tmp.path()
                .join("cfg")
                .join(paths::IDENTIFIER)
                .join("settings.json"),
            "new",
        );
        let first = migrate_folders(platform, &e);
        assert!(
            first.notes.iter().any(|n| n.starts_with("kept 1 entries")),
            "{first:?}"
        );
        first.mark_shown();
        assert!(
            migrate_folders(platform, &e).notes.is_empty(),
            "shown once, not on every start"
        );
        assert_eq!(
            read(
                &tmp.path()
                    .join("cfg")
                    .join(LEGACY_IDENTIFIER)
                    .join("settings.json")
            ),
            "old",
            "the kept entry stays"
        );
    }

    #[test]
    fn a_start_stopped_before_the_note_was_written_shows_it_again() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_str().unwrap();
        let e = env(&[("HOME", home), ("XDG_CONFIG_HOME", &format!("{home}/cfg"))]);
        let platform = Platform::Linux;
        let old = tmp.path().join("cfg").join(LEGACY_IDENTIFIER);
        let new = tmp.path().join("cfg").join(paths::IDENTIFIER);
        write(&old.join("settings.json"), "old");
        write(&new.join("settings.json"), "new");
        // The first start moves, then stops before its notes reach the log: no marker yet.
        let stopped = migrate_folders(platform, &e);
        assert!(
            !new.join(KEPT_NOTE_MARKER).exists(),
            "no marker before the note is written"
        );
        drop(stopped);
        let next = migrate_folders(platform, &e);
        assert!(
            next.notes.iter().any(|n| n.starts_with("kept 1 entries")),
            "the next start shows the note: {next:?}"
        );
        next.mark_shown();
        assert!(new.join(KEPT_NOTE_MARKER).exists());
    }

    #[test]
    fn pending_services_survive_and_are_merged() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        assert!(read_pending(&config).is_empty());
        add_pending(&config, &[]).unwrap();
        assert!(!config.exists(), "nothing to record: no folder, no file");
        let classifier = PendingService {
            service: Service::Classifier,
            off: false,
        };
        let dispatcher = PendingService {
            service: Service::Dispatcher,
            off: true,
        };
        add_pending(&config, &[classifier]).unwrap();
        add_pending(&config, &[dispatcher, classifier]).unwrap();
        assert_eq!(read_pending(&config), vec![classifier, dispatcher]);
        write_pending(&config, &[]).unwrap();
        assert!(!config.join(PENDING_FILE).exists());
        write_pending(&config, &[]).unwrap();
    }

    /// launchd as a map of loaded labels plus a disabled list; records every call.
    struct FakeLaunchd {
        loaded: RefCell<Vec<String>>,
        disabled: Vec<String>,
        calls: RefCell<Vec<String>>,
    }

    impl Runner for FakeLaunchd {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
            self.calls
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            let ok = |stdout: String| Output {
                success: true,
                stdout,
                stderr: String::new(),
            };
            Ok(match args.first().map(String::as_str) {
                Some("print-disabled") => ok(self
                    .disabled
                    .iter()
                    .map(|l| format!("\t\"{l}\" => disabled\n"))
                    .collect()),
                Some("print") => {
                    let label = args[1].rsplit('/').next().unwrap();
                    if self.loaded.borrow().iter().any(|l| l == label) {
                        ok(format!("{} = {{\n}}\n", args[1]))
                    } else {
                        Output::default()
                    }
                }
                Some("bootout") => {
                    let label = args[1].rsplit('/').next().unwrap().to_owned();
                    self.loaded.borrow_mut().retain(|l| *l != label);
                    ok(String::new())
                }
                _ => ok(String::new()),
            })
        }
    }

    #[test]
    fn old_agents_are_retired_and_listed_once() {
        let tmp = tempfile::tempdir().unwrap();
        let agents = tmp.path().join("LaunchAgents");
        let old_plist = agents.join(format!("{}.plist", legacy_label(Service::Dispatcher)));
        write(&old_plist, "<plist/>");
        let new_plist = agents.join(format!("{}.plist", Service::Classifier.label()));
        write(&new_plist, "<plist/>");
        let launchd = FakeLaunchd {
            loaded: RefCell::new(vec![legacy_label(Service::Classifier)]),
            disabled: vec![legacy_label(Service::Dispatcher)],
            calls: RefCell::new(Vec::new()),
        };
        let unregistered = RefCell::new(Vec::new());
        let (pending, notes) = retire_legacy_agents(
            &launchd,
            "gui/501",
            &agents,
            &|name| unregistered.borrow_mut().push(name.to_owned()),
            &|_| {},
        );
        assert_eq!(
            pending,
            vec![
                PendingService {
                    service: Service::Classifier,
                    off: false
                },
                PendingService {
                    service: Service::Dispatcher,
                    off: true
                },
            ]
        );
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(!old_plist.exists());
        assert!(
            new_plist.exists(),
            "the new identity's files are not touched"
        );
        assert_eq!(
            *unregistered.borrow(),
            vec![
                format!("{}.daemon.plist", LEGACY_IDENTIFIER),
                format!("{}.dispatcher.plist", LEGACY_IDENTIFIER)
            ]
        );
        let calls = launchd.calls.borrow();
        let classifier_id = format!("gui/501/{}", legacy_label(Service::Classifier));
        let dispatcher_id = format!("gui/501/{}", legacy_label(Service::Dispatcher));
        assert!(calls.contains(&format!("launchctl bootout {classifier_id}")));
        assert!(calls.contains(&format!("launchctl enable {dispatcher_id}")));
        assert!(!calls.contains(&format!("launchctl enable {classifier_id}")));
        assert!(calls.iter().all(|c| !c.contains(paths::IDENTIFIER)));
        drop(calls);

        // The next start: launchd no longer lists them (enable lifted the switch-off record).
        let clean = FakeLaunchd {
            loaded: RefCell::new(Vec::new()),
            disabled: Vec::new(),
            calls: RefCell::new(Vec::new()),
        };
        let (pending, notes) = retire_legacy_agents(&clean, "gui/501", &agents, &|_| {}, &|_| {});
        assert!(pending.is_empty() && notes.is_empty());
        assert!(clean.calls.borrow().iter().all(|c| !c.contains("bootout")));
    }

    #[test]
    fn login_item_notes_name_what_the_move_cannot_carry_over() {
        let tmp = tempfile::tempdir().unwrap();
        // No stamp: the old build never registered login items, nothing to say.
        assert!(legacy_login_item_notes(tmp.path(), &[]).is_empty());

        write(&tmp.path().join("service-program.stamp"), "x");
        let all: Vec<PendingService> = Service::ALL
            .into_iter()
            .map(|service| PendingService {
                service,
                off: false,
            })
            .collect();
        let notes = legacy_login_item_notes(tmp.path(), &all);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("Login Items"), "{notes:?}");

        // Registered but stopped is invisible to launchd: it is named, not guessed (#1248).
        let found = [PendingService {
            service: Service::Classifier,
            off: false,
        }];
        let notes = legacy_login_item_notes(tmp.path(), &found);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].contains(Service::Dispatcher.arg()), "{notes:?}");
        assert!(!notes[1].contains(Service::Classifier.arg()), "{notes:?}");
    }

    /// Access groups as maps; `fail_add` refuses writes to that group.
    #[derive(Default)]
    struct FakeKeychain {
        items: RefCell<BTreeMap<(String, String, String), String>>,
        fail_add: Option<String>,
        unavailable: bool,
    }

    impl FakeKeychain {
        fn put(&self, group: &str, service: &str, account: &str, value: &str) {
            self.items.borrow_mut().insert(
                (group.to_owned(), service.to_owned(), account.to_owned()),
                value.to_owned(),
            );
        }
        fn get(&self, group: &str, service: &str, account: &str) -> Option<String> {
            self.items
                .borrow()
                .get(&(group.to_owned(), service.to_owned(), account.to_owned()))
                .cloned()
        }
    }

    impl GroupKeychain for FakeKeychain {
        fn accounts(&self, group: &str, service: &str) -> Result<Vec<String>, SecretError> {
            if self.unavailable {
                return Err(SecretError::ProtectedUnavailable);
            }
            Ok(self
                .items
                .borrow()
                .keys()
                .filter(|(g, s, _)| g == group && s == service)
                .map(|(_, _, a)| a.clone())
                .collect())
        }
        fn read(
            &self,
            group: &str,
            service: &str,
            account: &str,
        ) -> Result<Option<Token>, SecretError> {
            Ok(self.get(group, service, account).map(Token::new))
        }
        fn add(
            &self,
            group: &str,
            service: &str,
            account: &str,
            value: &Token,
        ) -> Result<(), SecretError> {
            if self.fail_add.as_deref() == Some(group) {
                return Err(SecretError::Keychain("refused".into()));
            }
            self.put(group, service, account, value.expose());
            Ok(())
        }
        fn delete(&self, group: &str, service: &str, account: &str) -> Result<(), SecretError> {
            self.items.borrow_mut().remove(&(
                group.to_owned(),
                service.to_owned(),
                account.to_owned(),
            ));
            Ok(())
        }
    }

    const OLD: &str = "TEAM.old";
    const NEW: &str = "TEAM.new";

    #[test]
    fn tokens_move_to_the_new_group_and_leave_the_old_one() {
        let kc = FakeKeychain::default();
        kc.put(OLD, "svc", "a", "token-a-0123456789");
        kc.put(OLD, "svc", "b", "token-b-0123456789");
        kc.put(OLD, "svc.mirrored", "a", "1");
        kc.put(OLD, "other", "x", "not ours");
        // b was stored again by the new build already: that newer copy wins.
        kc.put(NEW, "svc", "b", "token-b-newer-0123456789");
        let report = move_keychain_items(&kc, OLD, NEW, &["svc", "svc.mirrored"]);
        assert_eq!(report.moved, 3);
        assert!(report.failed.is_empty() && !report.unavailable);
        assert_eq!(
            kc.get(NEW, "svc", "a").as_deref(),
            Some("token-a-0123456789")
        );
        assert_eq!(
            kc.get(NEW, "svc", "b").as_deref(),
            Some("token-b-newer-0123456789")
        );
        assert_eq!(kc.get(NEW, "svc.mirrored", "a").as_deref(), Some("1"));
        assert_eq!(kc.get(OLD, "svc", "a"), None);
        assert_eq!(kc.get(OLD, "svc", "b"), None);
        assert_eq!(kc.get(OLD, "other", "x").as_deref(), Some("not ours"));
        let again = move_keychain_items(&kc, OLD, NEW, &["svc", "svc.mirrored"]);
        assert_eq!(again, KeychainReport::default(), "idempotent");
    }

    #[test]
    fn a_token_that_cannot_be_copied_stays_where_it_is() {
        let kc = FakeKeychain {
            fail_add: Some(NEW.to_owned()),
            ..FakeKeychain::default()
        };
        kc.put(OLD, "svc", "a", "token-a-0123456789");
        let report = move_keychain_items(&kc, OLD, NEW, &["svc"]);
        assert_eq!(report.moved, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].0, "svc/a");
        assert!(!report.failed[0].1.contains("token-a"), "never the value");
        assert_eq!(
            kc.get(OLD, "svc", "a").as_deref(),
            Some("token-a-0123456789")
        );
    }

    #[test]
    fn a_build_without_access_group_moves_nothing() {
        let kc = FakeKeychain {
            unavailable: true,
            ..FakeKeychain::default()
        };
        let report = move_keychain_items(&kc, OLD, NEW, &["svc"]);
        assert!(report.unavailable);
        assert_eq!(report.moved, 0);
    }
}
