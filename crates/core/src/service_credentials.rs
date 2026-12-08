//! Headless token storage for the background services (#1208): where no system keyring answers
//! (a Linux server without a desktop session), `gitoodo account add` keeps the token as a systemd
//! credential. The token is one file per account in `<state>/credentials`, readable only by the
//! user (folder 0700, file 0600), and both services load it through a drop-in
//! (`LoadCredential=gitoodo-token-<id>:<file>`) that this module writes next to their units. The
//! CLI in a terminal reads the same file (see [`crate::secrets`]), so `labels migrate` and
//! `repo activate` need no extra step. Nothing else ever holds the token.

use crate::secrets::service_credential_name;
use crate::service_install::Service;
use std::path::{Path, PathBuf};

/// Folder of the credential files inside the state folder.
pub const FOLDER: &str = "credentials";

/// The credential folder: `<state>/credentials`.
///
/// # Errors
/// The state folder is unknown (no home).
pub fn folder() -> Result<PathBuf, String> {
    crate::paths::state_dir()
        .map(|dir| dir.join(FOLDER))
        .map_err(|e| e.to_string())
}

/// The credential file of `account_id` in `folder`.
#[must_use]
pub fn file_in(folder: &Path, account_id: &str) -> PathBuf {
    folder.join(service_credential_name(account_id))
}

/// The drop-in of `service` for `account_id` below the systemd user unit folder `unit_dir`:
/// `<unit>.d/<credential name>.conf`.
#[must_use]
pub fn drop_in_path(unit_dir: &Path, service: Service, account_id: &str) -> PathBuf {
    unit_dir
        .join(format!("{}.d", service.unit()))
        .join(format!("{}.conf", service_credential_name(account_id)))
}

/// The drop-in text that hands `file` to the service as the account's credential. systemd
/// expands `%` specifiers, so a `%` in the path is doubled; whitespace and control characters
/// cannot be written in `LoadCredential=` and are refused.
///
/// # Errors
/// The path holds whitespace or a control character, or is not UTF-8.
pub fn drop_in(account_id: &str, file: &Path) -> Result<String, String> {
    let path = file
        .to_str()
        .ok_or_else(|| format!("{}: the path is not UTF-8", file.display()))?;
    if path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "{path}: systemd cannot load a credential from a path with spaces; set \
             GITOODO_STATE_DIR or XDG_STATE_HOME to a folder without them"
        ));
    }
    let name = service_credential_name(account_id);
    let path = path.replace('%', "%%");
    Ok(format!(
        "# Written by `gitoodo account` for account {account_id}; removed by `gitoodo account remove`.\n\
         [Service]\n\
         LoadCredential={name}:{path}\n"
    ))
}

/// Writes `token` to `file` with mode 0600 in a folder with mode 0700: first to a fresh file
/// beside it, then renamed over, so a reader never sees half a token.
///
/// # Errors
/// The folder or file cannot be written.
#[cfg(unix)]
pub fn write_token(file: &Path, token: &str) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
    let dir = file
        .parent()
        .ok_or_else(|| format!("{}: no folder", file.display()))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: no file name", file.display()))?;
    let temp = dir.join(format!(".{name}.{}", std::process::id()));
    let _ = std::fs::remove_file(&temp);
    let written = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        out.write_all(token.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&temp, file)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{}: {e}", file.display()));
    }
    Ok(())
}

/// Removes a file; a missing one is fine.
fn remove(path: &Path) -> Result<bool, String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// What [`store`] and [`forget`] did, one line each.
pub type Notes = Vec<String>;

/// Keeps `token` as the credential of `account_id` in `folder` and writes the drop-in of every
/// service into `unit_dir`. Does not talk to systemd; see [`apply`].
///
/// # Errors
/// A path systemd cannot load, or a file that cannot be written.
#[cfg(unix)]
pub fn store_in(
    folder: &Path,
    unit_dir: &Path,
    account_id: &str,
    token: &str,
) -> Result<Notes, String> {
    let file = file_in(folder, account_id);
    let text = drop_in(account_id, &file)?;
    write_token(&file, token)?;
    let mut notes = vec![format!(
        "token kept as systemd credential {} in {} (readable only by you)",
        service_credential_name(account_id),
        file.display()
    )];
    for service in Service::ALL {
        let path = drop_in_path(unit_dir, service, account_id);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        notes.push(format!("drop-in {}", path.display()));
    }
    Ok(notes)
}

/// Removes the credential of `account_id` from `folder` and its drop-ins from `unit_dir`.
///
/// # Errors
/// A file exists but cannot be removed.
pub fn forget_in(folder: &Path, unit_dir: &Path, account_id: &str) -> Result<Notes, String> {
    let mut notes = Vec::new();
    let file = file_in(folder, account_id);
    if remove(&file)? {
        notes.push(format!("credential {} removed", file.display()));
    }
    for service in Service::ALL {
        let path = drop_in_path(unit_dir, service, account_id);
        if remove(&path)? {
            notes.push(format!("drop-in {} removed", path.display()));
        }
        // An empty `<unit>.d` folder is ours to tidy; one with other files stays.
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok(notes)
}

/// Whether `account_id` has its credential file and the drop-in of every service.
#[must_use]
pub fn present_in(folder: &Path, unit_dir: &Path, account_id: &str) -> bool {
    file_in(folder, account_id).is_file()
        && Service::ALL
            .into_iter()
            .all(|service| drop_in_path(unit_dir, service, account_id).is_file())
}

/// Whether `account_id`'s token is kept as a service credential on this machine.
#[must_use]
pub fn present(account_id: &str) -> bool {
    match (folder(), crate::service_install::systemd_user_dir()) {
        (Ok(folder), Ok(units)) => present_in(&folder, &units, account_id),
        _ => false,
    }
}

/// [`store_in`] for this user, then reloads systemd and restarts the running services so they
/// load the credential. Without `systemctl` the files stay and a note says so.
///
/// # Errors
/// See [`store_in`].
#[cfg(unix)]
pub fn store(account_id: &str, token: &str) -> Result<Notes, String> {
    let units = crate::service_install::systemd_user_dir()?;
    let mut notes = store_in(&folder()?, &units, account_id, token)?;
    notes.extend(apply());
    Ok(notes)
}

/// [`forget_in`] for this user, then reloads systemd and restarts the running services.
///
/// # Errors
/// See [`forget_in`].
pub fn forget(account_id: &str) -> Result<Notes, String> {
    // Without a unit folder (no home, Windows) there are no drop-ins and no credential to drop.
    let (Ok(folder), Ok(units)) = (folder(), crate::service_install::systemd_user_dir()) else {
        return Ok(Notes::new());
    };
    let mut notes = forget_in(&folder, &units, account_id)?;
    if !notes.is_empty() {
        notes.extend(apply());
    }
    Ok(notes)
}

/// Reloads the systemd user manager and restarts the services that run (`try-restart`), so a
/// changed credential reaches them. The dispatcher's workers outlive the restart (#965).
fn apply() -> Notes {
    let run = |args: &[&str]| {
        std::process::Command::new("systemctl")
            .args(args)
            .output()
            .map_err(|e| e.to_string())
            .and_then(|out| {
                if out.status.success() {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
                }
            })
    };
    if let Err(e) = run(&["--user", "daemon-reload"]) {
        return vec![format!(
            "note: systemd did not reload ({e}); `gitoodo service install all` picks the \
             credential up once systemd runs"
        )];
    }
    let mut notes = Vec::new();
    for service in Service::ALL {
        match run(&["--user", "try-restart", service.unit()]) {
            Ok(()) => {}
            Err(e) => notes.push(format!("warning: {} not restarted: {e}", service.unit())),
        }
    }
    notes.push("systemd reloaded; running services restarted with the credential".to_owned());
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_in_loads_the_named_credential_and_escapes_specifiers() {
        let text = drop_in("gitea-nas.1", Path::new("/home/u/100%/credentials/x")).unwrap();
        assert!(text.contains("[Service]\n"));
        assert!(
            text.contains("LoadCredential=gitoodo-token-gitea-nas-1:/home/u/100%%/credentials/x\n")
        );
        assert!(drop_in("a", Path::new("/home/my user/x")).is_err());
    }

    #[test]
    fn drop_ins_sit_beside_both_units() {
        let units = Path::new("/u");
        assert_eq!(
            drop_in_path(units, Service::Classifier, "A.b"),
            Path::new("/u/gitoodo.service.d/gitoodo-token-a-b.conf")
        );
        assert_eq!(
            drop_in_path(units, Service::Dispatcher, "A.b"),
            Path::new("/u/gitoodo-dispatcher.service.d/gitoodo-token-a-b.conf")
        );
    }

    #[cfg(unix)]
    #[test]
    fn store_keeps_the_token_private_and_forget_removes_everything() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("state").join(FOLDER);
        let units = root.path().join("systemd/user");
        let notes = store_in(&folder, &units, "acc-1", "secret-token").unwrap();
        assert!(
            notes.iter().all(|n| !n.contains("secret-token")),
            "{notes:?}"
        );
        let file = file_in(&folder, "acc-1");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "secret-token");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&folder), 0o700);
        assert!(present_in(&folder, &units, "acc-1"));
        let drop_in =
            std::fs::read_to_string(drop_in_path(&units, Service::Dispatcher, "acc-1")).unwrap();
        assert!(drop_in.contains(&format!("gitoodo-token-acc-1:{}", file.display())));
        assert!(!drop_in.contains("secret-token"));
        // A second store replaces the token in place.
        store_in(&folder, &units, "acc-1", "new-token").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new-token");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

        let removed = forget_in(&folder, &units, "acc-1").unwrap();
        assert_eq!(removed.len(), 3, "{removed:?}");
        assert!(!file.exists());
        assert!(!present_in(&folder, &units, "acc-1"));
        assert!(!units.join("gitoodo.service.d").exists());
        assert!(forget_in(&folder, &units, "acc-1").unwrap().is_empty());
    }
}
