//! macOS: the fixed starter of the satellite service on a worker Mac (#1657).
//!
//! macOS files the desktop grants (Accessibility, Screen Recording) under the program launchd
//! started, the responsible process, and its children inherit them. The satellite's own program
//! (`~/.local/bin/gitoodo`) is replaced with every update, from sources with different
//! signatures (a copy of the app's build, a release, a build made on that machine). A grant made
//! for one of them is bound to that signature, so an update silently ends it while System
//! Settings still shows it switched on, and `tccutil` cannot reset the entry of a bare program.
//!
//! So the satellite job starts a frozen copy of the program instead, "Gitoodo Service" in its
//! own folder, which only runs `launch -- <program> <args>`: it starts the installed program as
//! its child and waits for it. The copy never changes with updates, so a grant made for it once
//! holds across all of them; a new copy (only when it is missing) lands in a new folder, so it
//! gets a clean entry in System Settings instead of an outdated one.
use std::path::{Path, PathBuf};

/// The file name of the starter; System Settings lists a bare program by its file name.
pub const FILE_NAME: &str = "Gitoodo Service";

/// The argument that makes the program act as the starter: `launch -- <program> <args>`.
pub const LAUNCH: &str = "launch";

/// Set by the starter for the program it starts: the starter's own path, the client macOS files
/// the grants under ([`crate::desktop_access::identity_here`]).
pub const ENV: &str = "GITOODO_SERVICE_LAUNCHER";

/// The folder of the starters: next to the installed CLI folder of the services
/// (`~/Library/Application Support/<id>/service`).
#[must_use]
pub fn root() -> Option<PathBuf> {
    root_of(&crate::paths::bin_dir().ok()?)
}

/// [`root`] for a CLI folder `bin_dir` (pure).
#[must_use]
pub fn root_of(bin_dir: &Path) -> Option<PathBuf> {
    Some(bin_dir.parent()?.join("service"))
}

/// Whether `path` is a starter below `root` (pure).
#[must_use]
pub fn is_launcher_in(path: &Path, root: &Path) -> bool {
    path.file_name().is_some_and(|n| n == FILE_NAME)
        && path.parent().and_then(Path::parent) == Some(root)
}

/// Whether `path` is a starter of this user.
#[must_use]
pub fn is_launcher(path: &Path) -> bool {
    root().is_some_and(|root| is_launcher_in(path, &root))
}

/// The starter in `root`, when one is there: the newest one that is a file.
#[must_use]
pub fn existing_in(root: &Path) -> Option<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(FILE_NAME))
        .filter(|path| path.is_file())
        .map(|path| {
            let at = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (at, path)
        })
        .collect();
    found.sort();
    found.pop().map(|(_, path)| path)
}

/// The starter in `root`, made from `program` when none is there yet: a copy (never a link, so
/// an update of `program` leaves it as it is) in a folder named after the copy's content.
/// Other starters' folders are removed, so only one entry can hold the grants.
///
/// # Errors
/// The folder or the copy cannot be written.
pub fn ensure_in(root: &Path, program: &Path) -> std::io::Result<PathBuf> {
    if let Some(existing) = existing_in(root) {
        return Ok(existing);
    }
    let bytes = std::fs::read(program)?;
    let hash = crate::carry::sha256_hex(&bytes);
    let folder = root.join(&hash[..12]);
    std::fs::create_dir_all(&folder)?;
    let temp = folder.join(format!(".{FILE_NAME}.part"));
    std::fs::write(&temp, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
    }
    let path = folder.join(FILE_NAME);
    std::fs::rename(&temp, &path)?;
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.filter_map(Result::ok) {
            if entry.path() != folder {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    tracing::info!(
        event = "service_launcher.created",
        path = %path.display(),
        "the satellite service starts through a fixed starter that keeps its desktop grants"
    );
    Ok(path)
}

/// [`ensure_in`] in [`root`].
///
/// # Errors
/// No home folder, or see [`ensure_in`].
pub fn ensure(program: &Path) -> std::io::Result<PathBuf> {
    let root = root().ok_or_else(|| std::io::Error::other("no folder for the service starter"))?;
    ensure_in(&root, program)
}

/// The command line that runs `program args` under `launcher` (pure).
#[must_use]
pub fn wrap(launcher: &Path, program: &Path, args: &[String]) -> (PathBuf, Vec<String>) {
    let mut all = vec![
        LAUNCH.to_owned(),
        "--".to_owned(),
        program.to_string_lossy().into_owned(),
    ];
    all.extend(args.iter().cloned());
    (launcher.to_path_buf(), all)
}

/// The program and arguments of a starter's command line: `launch -- <program> <args>`.
#[must_use]
pub fn parse_launch(args: &[String]) -> Option<(&str, &[String])> {
    match args {
        [launch, dashes, program, rest @ ..] if launch == LAUNCH && dashes == "--" => {
            Some((program.as_str(), rest))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_starter_is_a_frozen_copy_made_once() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("service");
        let program = tmp.path().join("gitoodo");
        std::fs::write(&program, b"build one").unwrap();

        let first = ensure_in(&root, &program).unwrap();
        assert!(is_launcher_in(&first, &root));
        assert_eq!(std::fs::read(&first).unwrap(), b"build one");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&first).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }

        // An update of the program leaves the starter as it is.
        std::fs::write(&program, b"build two").unwrap();
        assert_eq!(ensure_in(&root, &program).unwrap(), first);
        assert_eq!(std::fs::read(&first).unwrap(), b"build one");

        // A missing starter is made again, in a new folder; leftovers go.
        std::fs::remove_file(&first).unwrap();
        let second = ensure_in(&root, &program).unwrap();
        assert_ne!(second.parent(), first.parent());
        assert_eq!(std::fs::read(&second).unwrap(), b"build two");
        assert!(!first.parent().unwrap().exists());
    }

    #[test]
    fn only_a_starter_in_its_own_folder_counts() {
        let root = Path::new("/u/Library/Application Support/x/service");
        assert!(is_launcher_in(&root.join("abc").join(FILE_NAME), root));
        assert!(!is_launcher_in(&root.join(FILE_NAME), root));
        assert!(!is_launcher_in(&root.join("abc").join("gitoodo"), root));
        assert!(!is_launcher_in(Path::new("/u/.local/bin/gitoodo"), root));
        assert_eq!(
            root_of(Path::new("/u/Library/Application Support/x/bin")).unwrap(),
            root
        );
    }

    #[test]
    fn the_command_line_round_trips() {
        let args = vec!["desktop".to_owned(), "permissions".to_owned()];
        let (program, line) = wrap(
            Path::new("/s/abc/Gitoodo Service"),
            Path::new("/u/.local/bin/gitoodo"),
            &args,
        );
        assert_eq!(program, Path::new("/s/abc/Gitoodo Service"));
        let (target, rest) = parse_launch(&line).unwrap();
        assert_eq!(target, "/u/.local/bin/gitoodo");
        assert_eq!(rest, args.as_slice());
        assert!(parse_launch(&["launch".to_owned(), "x".to_owned()]).is_none());
        assert!(parse_launch(&["satellite".to_owned()]).is_none());
    }
}
