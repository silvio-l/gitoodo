//! macOS "Full Disk Access" (#2788): whether this process has it, and whether Gitoodo's folders
//! make it worth asking for. Neither the probe nor the need rule opens a folder, so neither makes
//! the system ask anything.

use crate::orchestration::config::Config;
use crate::orchestration::dispatch::worktree::expand_home;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Whether a process has Full Disk Access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullDiskAccess {
    Granted,
    Missing,
    /// The probe could not tell (no probe file, or an unexpected error).
    Unknown,
}

/// The privacy database, readable only with Full Disk Access. macOS refuses to open it without
/// a prompt: no dialog exists for this permission.
const PROBE_FILE: &str = "Library/Application Support/com.apple.TCC/TCC.db";

/// The state this process has; `None` where the permission does not exist (not macOS) or cannot be
/// given (sandboxed App Store build).
#[must_use]
pub fn probe() -> Option<FullDiskAccess> {
    if !cfg!(target_os = "macos") || std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some() {
        return None;
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let files = [home.join(PROBE_FILE), Path::new("/").join(PROBE_FILE)];
    Some(probe_with(&files, |file| {
        std::fs::File::open(file).map(drop)
    }))
}

/// The first probe file that gives an answer decides.
fn probe_with(files: &[PathBuf], open: impl Fn(&Path) -> io::Result<()>) -> FullDiskAccess {
    files
        .iter()
        .map(|file| state_of(&open(file)))
        .find(|state| *state != FullDiskAccess::Unknown)
        .unwrap_or(FullDiskAccess::Unknown)
}

/// What opening a probe file says.
fn state_of(opened: &io::Result<()>) -> FullDiskAccess {
    match opened {
        Ok(()) => FullDiskAccess::Granted,
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => FullDiskAccess::Missing,
        Err(_) => FullDiskAccess::Unknown,
    }
}

/// Folders below the home folder whose contents macOS lists only after asking.
const GUARDED: [&[&str]; 5] = [
    &["Desktop"],
    &["Documents"],
    &["Downloads"],
    &["Library", "Mobile Documents"],
    &["Library", "CloudStorage"],
];

/// Whether macOS asks before `folder` is read: it lies on a removable or network volume or in a
/// guarded folder. Compares names only, ignoring case like the default file system.
#[must_use]
pub fn is_guarded(folder: &Path, home: &Path) -> bool {
    let folder = names(folder);
    let home = names(home);
    if folder.len() > 1 && folder[0] == "volumes" {
        return true;
    }
    folder.strip_prefix(home.as_slice()).is_some_and(|rest| {
        GUARDED.iter().any(|guarded| {
            rest.len() >= guarded.len()
                && guarded
                    .iter()
                    .zip(rest)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
        })
    })
}

/// The lower-case names of an absolute path.
fn names(path: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy().to_ascii_lowercase()),
            Component::ParentDir => drop(names.pop()),
            _ => {}
        }
    }
    names
}

/// Where `path` really leads, following links part by part, so the parts of a folder that does not
/// exist yet still lead through the links above them.
fn resolve(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            resolved.pop();
            continue;
        }
        resolved.push(part);
        if let Ok(target) = std::fs::canonicalize(&resolved) {
            resolved = target;
        }
    }
    resolved
}

/// The need rule: Full Disk Access is worth asking for when macOS guards one of Gitoodo's
/// `folders`, or a folder prompt was declined before.
#[must_use]
pub fn needed(folders: &[PathBuf], home: &Path, refused: bool) -> bool {
    refused || folders.iter().any(|folder| is_guarded(folder, home))
}

/// Every folder the settings point Gitoodo at: clone folder, worktree folder, the folders with the
/// user's checkouts and the working copies set per repository. Copies found by searching lie below
/// these. Symlinks are followed (a name lookup, which asks nothing), so a link to another volume
/// counts as that volume.
#[must_use]
pub fn configured_folders(config: &Config, home: &Path) -> Vec<PathBuf> {
    let dispatch = &config.dispatch;
    [&dispatch.clone_root, &dispatch.worktree_root]
        .into_iter()
        .chain(&dispatch.projects_folders)
        .chain(config.repos.iter().filter_map(|r| r.local_path.as_ref()))
        .filter(|folder| !folder.trim().is_empty())
        .map(|folder| resolve(&expand_home(folder.trim(), home)))
        .collect()
}

/// In the app's config folder: the folders macOS refused to list.
const REFUSED_FILE: &str = "folder-access-refused.json";

/// The folders whose prompt was declined and that were not readable since.
#[must_use]
pub fn refused_folders(dir: &Path) -> BTreeSet<PathBuf> {
    std::fs::read(dir.join(REFUSED_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Remembers what an attempt to list folders showed: `refused` are added, `readable` forgotten.
///
/// # Errors
/// The file cannot be written.
pub fn record_listing(dir: &Path, refused: &[PathBuf], readable: &[PathBuf]) -> io::Result<()> {
    let before = refused_folders(dir);
    let mut after = before.clone();
    after.retain(|folder| !readable.contains(folder));
    after.extend(refused.iter().cloned());
    if after == before {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(&after).map_err(io::Error::other)?;
    std::fs::write(dir.join(REFUSED_FILE), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/sam";

    fn need(folder: &str, refused: bool) -> bool {
        needed(&[PathBuf::from(folder)], Path::new(HOME), refused)
    }

    #[test]
    fn volumes_and_guarded_folders_need_access() {
        for folder in [
            "/Volumes/Work/repos",
            "/Volumes/nas",
            "/volumes/nas",
            "/Users/sam/Desktop",
            "/Users/sam/Documents/code",
            "/Users/sam/downloads/x",
            "/Users/sam/Library/Mobile Documents/com~apple~CloudDocs/code",
            "/Users/sam/Library/CloudStorage/Drive",
            "/Users/sam/Developer/../Documents",
        ] {
            assert!(need(folder, false), "{folder}");
        }
    }

    #[test]
    fn plain_folders_need_nothing() {
        for folder in [
            "/Users/sam",
            "/Users",
            "/Users/sam/Documents/../Developer",
            "/Users/sam/gitoodo/repos",
            "/Users/sam/Developer",
            "/Users/sam/DesktopApps",
            "/Users/sam/code/Documents",
            "/Users/sam/Library/Application Support",
            "/srv/repos",
            "/Volumes",
        ] {
            assert!(!need(folder, false), "{folder}");
        }
        assert!(!needed(&[], Path::new(HOME), false));
    }

    #[test]
    fn a_declined_prompt_needs_access() {
        assert!(need("/Users/sam/gitoodo", true));
        assert!(needed(&[], Path::new(HOME), true));
    }

    #[test]
    fn every_configured_folder_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let home = root.join("home");
        let clones = root.join("clones");
        let worktrees = home.join("Desktop").join("worktrees");
        let projects = home.join("Documents");
        let working_copy = home.join("Downloads").join("repo");
        let mut config = Config::default();
        assert!(!needed(&configured_folders(&config, &home), &home, false));
        config.dispatch.clone_root = clones.to_str().unwrap().into();
        config.dispatch.worktree_root = "~/Desktop/worktrees".into();
        config.dispatch.projects_folders = vec!["~/Documents".into()];
        let mut repo = crate::orchestration::config::RepoConfig::observed("account", "org/repo");
        repo.local_path = Some("~/Downloads/repo".into());
        config.repos.push(repo);
        assert_eq!(
            configured_folders(&config, &home),
            [clones, worktrees, projects, working_copy]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_still_to_be_created_follows_the_links_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join("disk")).unwrap();
        std::os::unix::fs::symlink(root.join("disk"), root.join("link")).unwrap();
        assert_eq!(
            resolve(&root.join("link/new/repos")),
            root.join("disk/new/repos")
        );
    }

    #[test]
    fn the_probe_result_maps_to_a_state() {
        let error = |kind| Err(io::Error::from(kind));
        assert_eq!(state_of(&Ok(())), FullDiskAccess::Granted);
        assert_eq!(
            state_of(&error(io::ErrorKind::PermissionDenied)),
            FullDiskAccess::Missing
        );
        assert_eq!(
            state_of(&error(io::ErrorKind::NotFound)),
            FullDiskAccess::Unknown
        );
    }

    #[test]
    fn a_missing_probe_file_passes_to_the_next() {
        let files = [PathBuf::from("gone"), PathBuf::from("there")];
        let state = probe_with(&files, |file| {
            Err(io::Error::from(if file == Path::new("gone") {
                io::ErrorKind::NotFound
            } else {
                io::ErrorKind::PermissionDenied
            }))
        });
        assert_eq!(state, FullDiskAccess::Missing);
        assert_eq!(probe_with(&[], |_| Ok(())), FullDiskAccess::Unknown);
    }

    #[test]
    fn refusals_are_kept_until_the_folder_is_readable() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = PathBuf::from("/Users/sam/Desktop");
        record_listing(dir.path(), std::slice::from_ref(&desktop), &[]).unwrap();
        assert!(refused_folders(dir.path()).contains(&desktop));
        record_listing(dir.path(), &[], std::slice::from_ref(&desktop)).unwrap();
        assert!(refused_folders(dir.path()).is_empty());
    }
}
