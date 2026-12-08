//! Offline skill packages. Only unchanged, app-managed installations may be replaced.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

const MANIFEST: &str = ".gitoodo-package.json";

// Serialize app mutations; concurrent IPC requests must not replace one another's staging.
static MUTATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct File<'a> {
    pub name: &'a str,
    pub content: &'a [u8],
    pub executable: bool,
}

pub struct Package<'a> {
    pub name: &'a str,
    pub files: &'a [File<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Missing,
    Current,
    Outdated,
    Modified,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub state: State,
    pub managed: bool,
}

/// How one file of a protected installation differs from Gitoodo's version (#602).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Present in both, different content or mode.
    Changed,
    /// Only in the installed folder.
    Added,
    /// Only in Gitoodo's version.
    Missing,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Difference {
    pub file: String,
    pub change: Change,
}

/// Hidden folder inside the skills folder for replaced installations (#602). Agents only load
/// `<skills>/<name>/SKILL.md`, so a copy two levels below is never picked up as a skill.
pub const BACKUPS: &str = ".gitoodo-backups";

#[derive(Deserialize, Serialize)]
struct Manifest {
    version: u8,
    name: String,
    files: BTreeMap<String, String>,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

fn fingerprint(bytes: &[u8], executable: bool) -> String {
    if cfg!(unix) {
        format!("{}:{}", digest(bytes), executable)
    } else {
        digest(bytes)
    }
}

/// Packages received over SSH must never address files outside their own directory.
pub fn validate(package: &Package<'_>) -> io::Result<()> {
    let normal = |name: &str| {
        !name.is_empty()
            && !name.contains(['\\', ':', '\0'])
            && name
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
    };
    if !normal(package.name) || package.name.contains('/') || package.name.starts_with('.') {
        return Err(io::Error::other("invalid skill package name"));
    }
    let mut names = std::collections::BTreeSet::new();
    for file in package.files {
        if !normal(file.name)
            || file.name.split('/').next() == Some(MANIFEST)
            || !names.insert(file.name)
        {
            return Err(io::Error::other("invalid skill package entry"));
        }
    }
    for name in &names {
        for (index, _) in name.match_indices('/') {
            if names.contains(&name[..index]) {
                return Err(io::Error::other("skill file conflicts with directory"));
            }
        }
    }
    if !names.contains("SKILL.md") {
        return Err(io::Error::other("missing skill instructions"));
    }
    Ok(())
}

fn expected(package: &Package<'_>) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for file in package.files {
        result.insert(
            file.name.to_owned(),
            fingerprint(file.content, file.executable),
        );
        let mut parent = Path::new(file.name).parent();
        while let Some(path) = parent.filter(|p| !p.as_os_str().is_empty()) {
            result.insert(
                format!("{}/", path.to_string_lossy().replace('\\', "/")),
                String::new(),
            );
            parent = path.parent();
        }
    }
    result
}

/// Links and unknown files are conflicts, never installation targets.
fn inventory(root: &Path, dir: &Path, files: &mut BTreeMap<String, String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) {
            return Err(io::Error::other("linked or unsupported package entry"));
        }
        let relative = path.strip_prefix(root).map_err(io::Error::other)?;
        let name = relative.to_string_lossy().replace('\\', "/");
        if kind.is_dir() {
            files.insert(format!("{name}/"), String::new());
            inventory(root, &path, files)?;
        } else if relative != Path::new(MANIFEST) {
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt as _;
                entry.metadata()?.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            files.insert(name, fingerprint(&fs::read(path)?, executable));
        }
    }
    Ok(())
}

pub fn status(skills: &Path, package: &Package<'_>) -> io::Result<Status> {
    validate(package)?;
    let dir = skills.join(package.name);
    let metadata = match fs::symlink_metadata(&dir) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Status {
                state: State::Missing,
                managed: false,
            });
        }
        Err(error) => return Err(error),
    };
    let conflict = || Status {
        state: State::Modified,
        managed: false,
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Ok(conflict());
    }
    let mut actual = BTreeMap::new();
    if inventory(&dir, &dir, &mut actual).is_err() {
        return Ok(conflict());
    }
    let manifest = fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok());
    let managed = manifest
        .as_ref()
        .is_some_and(|m| m.version == 1 && m.name == package.name && m.files == actual);
    let state = if actual == expected(package) {
        State::Current
    } else if managed {
        State::Outdated
    } else {
        State::Modified
    };
    Ok(Status { state, managed })
}

/// File-level differences between the installed folder and Gitoodo's version; folders are left
/// out, a link or unreadable folder yields an error.
pub fn differences(skills: &Path, package: &Package<'_>) -> io::Result<Vec<Difference>> {
    validate(package)?;
    let dir = skills.join(package.name);
    if fs::symlink_metadata(&dir)?.file_type().is_symlink() {
        return Err(io::Error::other("the package folder is a link"));
    }
    let mut actual = BTreeMap::new();
    inventory(&dir, &dir, &mut actual)?;
    let wanted = expected(package);
    let files = |m: &BTreeMap<String, String>| {
        m.keys()
            .filter(|k| !k.ends_with('/'))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (have, want) = (files(&actual), files(&wanted));
    let mut out = Vec::new();
    for file in have.union(&want) {
        let change = match (actual.get(file), wanted.get(file)) {
            (Some(a), Some(w)) if a == w => continue,
            (Some(_), Some(_)) => Change::Changed,
            (Some(_), None) => Change::Added,
            (None, _) => Change::Missing,
        };
        out.push(Difference {
            file: file.clone(),
            change,
        });
    }
    Ok(out)
}

/// Replaces a protected installation with Gitoodo's version (#602): the existing folder moves
/// to `<skills>/.gitoodo-backups/<name>-<stamp>` first, which is returned. A link stays
/// untouched (error); a missing or managed package is simply installed.
pub fn replace(
    skills: &Path,
    package: &Package<'_>,
    stamp: &str,
) -> io::Result<Option<std::path::PathBuf>> {
    validate(package)?;
    let dir = skills.join(package.name);
    let backup = {
        let _guard = MUTATION
            .lock()
            .map_err(|_| io::Error::other("package operation unavailable"))?;
        let before = status(skills, package)?;
        if before.state == State::Missing || before.managed {
            None
        } else {
            if fs::symlink_metadata(&dir)?.file_type().is_symlink() {
                return Err(io::Error::other("the package folder is a link"));
            }
            let root = skills.join(BACKUPS);
            fs::create_dir_all(&root)?;
            let target = root.join(format!("{}-{stamp}", package.name));
            if target.exists() {
                return Err(io::Error::other("a backup with this name exists"));
            }
            fs::rename(&dir, &target)?;
            Some(target)
        }
    };
    install(skills, package)?;
    Ok(backup)
}

fn conflict() -> io::Error {
    io::Error::other("local skill changes must be kept")
}

pub fn install(skills: &Path, package: &Package<'_>) -> io::Result<()> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| io::Error::other("package operation unavailable"))?;
    let before = status(skills, package)?;
    if before.state == State::Current {
        return Ok(());
    }
    if before.state != State::Missing && !before.managed {
        return Err(conflict());
    }
    fs::create_dir_all(skills)?;
    let staged = tempfile::tempdir_in(skills)?;
    let replacement = staged.path().join("replacement");
    fs::create_dir(&replacement)?;
    for file in package.files {
        let path = replacement.join(file.name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, file.content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if file.executable { 0o755 } else { 0o644 }),
            )?;
        }
    }
    let manifest = Manifest {
        version: 1,
        name: package.name.to_owned(),
        files: expected(package),
    };
    fs::write(replacement.join(MANIFEST), serde_json::to_vec(&manifest)?)?;
    // Recheck immediately before replacement; edits made while staging must survive.
    let now = status(skills, package)?;
    if now.state != before.state || now.managed != before.managed {
        return Err(conflict());
    }
    let destination = skills.join(package.name);
    let backup = staged.path().join("previous");
    let had_previous = before.state != State::Missing;
    if had_previous {
        fs::rename(&destination, &backup)?;
    }
    if let Err(error) = fs::rename(&replacement, &destination) {
        if had_previous {
            // Preserve the previous package even if restoring its original name fails.
            if fs::rename(&backup, &destination).is_err() {
                let _preserved = staged.keep();
            }
        }
        return Err(error);
    }
    Ok(())
}

pub fn remove(skills: &Path, package: &Package<'_>) -> io::Result<()> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| io::Error::other("package operation unavailable"))?;
    let current = status(skills, package)?;
    if current.state == State::Missing {
        return Ok(());
    }
    if !current.managed {
        return Err(conflict());
    }
    let trash = tempfile::tempdir_in(skills)?;
    fs::rename(skills.join(package.name), trash.path().join("removed"))?;
    trash.close()
}

/// Who a skill folder belongs to, without knowing the expected files (Agent Desktop's skills
/// change with its version).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    Missing,
    /// Installed by Gitoodo and unchanged since.
    Managed,
    /// The user's own folder (or one changed since); Gitoodo never touches it.
    Own,
}

/// Whether the manifest in `dir` describes exactly the files there.
fn managed_folder(dir: &Path, name: &str) -> bool {
    let mut actual = BTreeMap::new();
    if inventory(dir, dir, &mut actual).is_err() {
        return false;
    }
    fs::read(dir.join(MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok())
        .is_some_and(|m| m.version == 1 && m.name == name && m.files == actual)
}

/// [`Ownership`] of `<skills>/<name>`.
#[must_use]
pub fn ownership(skills: &Path, name: &str) -> Ownership {
    let dir = skills.join(name);
    match fs::symlink_metadata(&dir) {
        Err(_) => Ownership::Missing,
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() && managed_folder(&dir, name) => {
            Ownership::Managed
        }
        Ok(_) => Ownership::Own,
    }
}

/// Removes a package Gitoodo no longer ships (such as the former `lan-computer-use`) when it is
/// Gitoodo's unchanged installation; the user's own or changed folder stays.
pub fn remove_retired(skills: &Path, name: &str) -> io::Result<bool> {
    let _guard = MUTATION
        .lock()
        .map_err(|_| io::Error::other("package operation unavailable"))?;
    if ownership(skills, name) != Ownership::Managed {
        return Ok(false);
    }
    let trash = tempfile::tempdir_in(skills)?;
    fs::rename(skills.join(name), trash.path().join("removed"))?;
    trash.close()?;
    Ok(true)
}

/// Removes the link earlier versions made from `<home>/.claude/skills/<name>` to the shared copy
/// in `<home>/.agents/skills/<name>`, so a real copy can take its place. Any other link stays.
pub fn unlink_shared(skills: &Path, name: &str) {
    let entry = skills.join(name);
    let Some(home) = skills.parent().and_then(Path::parent) else {
        return;
    };
    let shared = home.join(".agents/skills").join(name);
    let ours = fs::symlink_metadata(&entry).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(&entry).is_ok_and(|to| to == shared);
    if ours && entry != shared {
        #[cfg(windows)]
        let _ = fs::remove_dir(&entry);
        #[cfg(not(windows))]
        let _ = fs::remove_file(&entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_packages_go_only_when_unchanged_and_shared_links_are_dropped() {
        let root = tempfile::tempdir().unwrap();
        let skills = root.path().join(".claude/skills");
        let files = [File {
            name: "SKILL.md",
            content: b"old",
            executable: false,
        }];
        let package = Package {
            name: "retired",
            files: &files,
        };
        install(&skills, &package).unwrap();
        assert_eq!(ownership(&skills, "retired"), Ownership::Managed);
        fs::write(skills.join("retired/notes.md"), "mine").unwrap();
        assert_eq!(ownership(&skills, "retired"), Ownership::Own);
        assert!(!remove_retired(&skills, "retired").unwrap());
        fs::remove_file(skills.join("retired/notes.md")).unwrap();
        assert!(remove_retired(&skills, "retired").unwrap());
        assert_eq!(ownership(&skills, "retired"), Ownership::Missing);

        #[cfg(unix)]
        {
            let shared = root.path().join(".agents/skills/q");
            fs::create_dir_all(&shared).unwrap();
            std::os::unix::fs::symlink(&shared, skills.join("q")).unwrap();
            let elsewhere = root.path().join("elsewhere");
            fs::create_dir_all(&elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, skills.join("e")).unwrap();
            unlink_shared(&skills, "q");
            unlink_shared(&skills, "e");
            assert!(fs::symlink_metadata(skills.join("q")).is_err());
            assert!(fs::symlink_metadata(skills.join("e")).is_ok());
        }
    }

    #[test]
    fn received_packages_reject_escaping_and_conflicting_paths() {
        for name in [
            "../escape",
            "/absolute",
            "scripts/../escape",
            "a\\b",
            MANIFEST,
            ".gitoodo-package.json/child",
            "SKILL.md",
            "SKILL.md/child",
        ] {
            let files = [
                File {
                    name: "SKILL.md",
                    content: b"instructions",
                    executable: false,
                },
                File {
                    name,
                    content: b"payload",
                    executable: false,
                },
            ];
            assert!(
                validate(&Package {
                    name: "demo",
                    files: &files
                })
                .is_err(),
                "{name}"
            );
        }
        for name in ["../outside", ".hidden", "a/b", ""] {
            assert!(validate(&Package { name, files: &[] }).is_err());
        }
    }

    #[test]
    fn a_protected_installation_shows_its_differences_and_is_replaced_with_a_backup() {
        const PKG: Package = Package {
            name: "demo",
            files: &[
                File {
                    name: "SKILL.md",
                    content: b"new",
                    executable: false,
                },
                File {
                    name: "scripts/run",
                    content: b"run",
                    executable: false,
                },
            ],
        };
        let root = tempfile::tempdir().unwrap();
        let skills = root.path();
        let own = skills.join("demo");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("SKILL.md"), "mine").unwrap();
        fs::write(own.join("notes.txt"), "keep").unwrap();
        assert_eq!(status(skills, &PKG).unwrap().state, State::Modified);
        assert_eq!(
            differences(skills, &PKG).unwrap(),
            vec![
                Difference {
                    file: "SKILL.md".into(),
                    change: Change::Changed
                },
                Difference {
                    file: "notes.txt".into(),
                    change: Change::Added
                },
                Difference {
                    file: "scripts/run".into(),
                    change: Change::Missing
                },
            ]
        );
        // Removing and installing still refuse the protected folder.
        assert!(remove(skills, &PKG).is_err());
        assert!(install(skills, &PKG).is_err());

        let backup = replace(skills, &PKG, "20261115").unwrap().unwrap();
        assert_eq!(backup, skills.join(BACKUPS).join("demo-20261115"));
        assert_eq!(fs::read_to_string(backup.join("SKILL.md")).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(backup.join("notes.txt")).unwrap(),
            "keep"
        );
        let now = status(skills, &PKG).unwrap();
        assert_eq!((now.state, now.managed), (State::Current, true));
        // A managed package needs no backup.
        assert_eq!(replace(skills, &PKG, "later").unwrap(), None);
    }
    const OLD: Package = Package {
        name: "test-skill",
        files: &[File {
            name: "SKILL.md",
            content: b"old",
            executable: false,
        }],
    };
    const NEW: Package = Package {
        name: "test-skill",
        files: &[
            File {
                name: "SKILL.md",
                content: b"new",
                executable: false,
            },
            File {
                name: "scripts/run",
                content: b"#!/bin/sh\n",
                executable: true,
            },
        ],
    };
    #[test]
    fn offline_install_update_remove_preserves_siblings() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("other"), b"keep").unwrap();
        assert_eq!(status(root.path(), &OLD).unwrap().state, State::Missing);
        install(root.path(), &OLD).unwrap();
        assert!(status(root.path(), &OLD).unwrap().managed);
        assert_eq!(status(root.path(), &NEW).unwrap().state, State::Outdated);
        install(root.path(), &NEW).unwrap();
        assert_eq!(status(root.path(), &NEW).unwrap().state, State::Current);
        assert_eq!(
            fs::read(root.path().join("test-skill/scripts/run")).unwrap(),
            NEW.files[1].content
        );
        remove(root.path(), &NEW).unwrap();
        remove(root.path(), &NEW).unwrap();
        assert_eq!(fs::read(root.path().join("other")).unwrap(), b"keep");
    }
    #[test]
    fn unmanaged_and_modified_installations_are_preserved() {
        for modification in [
            "changed",
            "extra_file",
            "extra_directory",
            "missing_file",
            "unmanaged",
        ] {
            let root = tempfile::tempdir().unwrap();
            install(root.path(), &OLD).unwrap();
            let dir = root.path().join(OLD.name);
            match modification {
                "changed" => fs::write(dir.join("SKILL.md"), b"local").unwrap(),
                "extra_file" => fs::write(dir.join("local"), b"local").unwrap(),
                "extra_directory" => fs::create_dir(dir.join("empty")).unwrap(),
                "missing_file" => fs::remove_file(dir.join("SKILL.md")).unwrap(),
                _ => fs::remove_file(dir.join(MANIFEST)).unwrap(),
            }
            let before = status(root.path(), &OLD).unwrap();
            assert!(!before.managed, "{modification}");
            assert!(install(root.path(), &NEW).is_err(), "{modification}");
            assert!(remove(root.path(), &OLD).is_err(), "{modification}");
            assert!(dir.is_dir());
            if modification == "unmanaged" {
                assert_eq!(before.state, State::Current);
                install(root.path(), &OLD).unwrap();
                assert!(!dir.join(MANIFEST).exists());
            } else {
                assert_eq!(before.state, State::Modified);
            }
        }
    }
    #[cfg(unix)]
    #[test]
    fn links_and_executable_changes_are_preserved() {
        use std::os::unix::{fs::PermissionsExt as _, fs::symlink};
        for linked in ["root", "file", "manifest", "permissions"] {
            let root = tempfile::tempdir().unwrap();
            let external = tempfile::tempdir().unwrap();
            fs::write(external.path().join("keep"), b"keep").unwrap();
            let dir = root.path().join(NEW.name);
            if linked == "root" {
                symlink(external.path(), &dir).unwrap();
            } else {
                install(root.path(), &NEW).unwrap();
                if linked == "permissions" {
                    fs::set_permissions(dir.join("scripts/run"), fs::Permissions::from_mode(0o644))
                        .unwrap();
                } else {
                    let file = dir.join(if linked == "file" {
                        "SKILL.md"
                    } else {
                        MANIFEST
                    });
                    fs::remove_file(&file).unwrap();
                    symlink(external.path().join("keep"), file).unwrap();
                }
            }
            assert_eq!(status(root.path(), &NEW).unwrap().state, State::Modified);
            assert!(install(root.path(), &NEW).is_err());
            assert!(remove(root.path(), &NEW).is_err());
            assert_eq!(fs::read(external.path().join("keep")).unwrap(), b"keep");
        }
    }
}
