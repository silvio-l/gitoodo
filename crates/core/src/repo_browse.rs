//! File browser of a repository's local working copy (#2057): lists one folder at a time, reads a
//! text file and saves, creates or deletes one. Every path is relative to the working copy: `..`
//! and absolute paths are refused, and git's own folder (`.git`) is neither listed nor touched.
//! Links (a git-ignored `.env` linked in from the main checkout, for example) are listed with
//! where they lead and can be followed for viewing, also out of the working copy; nothing is ever
//! saved, created or deleted through a link, so every change stays in the working copy itself.
//! Nothing here commits, stages or pushes; a change stays in the working copy like an edit in any
//! editor.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

/// Largest file opened as text; bigger ones are shown as too large.
pub const MAX_TEXT_BYTES: u64 = 1024 * 1024;

/// Most entries one folder lists; the rest is counted, not sent.
pub const MAX_ENTRIES: usize = 2000;

/// Git's own folder: hidden and never written.
const GIT_DIR: &str = ".git";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Dir,
    File,
    /// A link; [`Entry::target`] says where it leads, [`Entry::to`] what lies there.
    Link,
}

/// What a link leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkTo {
    Dir,
    File,
    /// Nothing: the target is gone, or the links lead in a circle.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    /// Size in bytes, files and links to files only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Links only: the absolute path the link leads to (as written in the link, made absolute,
    /// when it leads nowhere).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Links only: what lies at [`Entry::target`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<LinkTo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    /// Folders first, then files and links, each by name.
    pub entries: Vec<Entry>,
    /// Entries left out beyond [`MAX_ENTRIES`].
    pub more: usize,
    /// Where the folder really lies when a link on its path leads there; it is then only for
    /// viewing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Why a browse step did not go through; the page words each one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum BrowseError {
    /// The path is not one inside the working copy (`..`, absolute, `.git`, a link into `.git`).
    #[error("the path is outside the working copy")]
    Outside,
    /// A change through a link: links are followed for viewing only.
    #[error("the path leads through a link, which is followed for viewing only")]
    Link,
    #[error("the file or folder does not exist")]
    Missing,
    /// Saving a new file where one exists already.
    #[error("a file or folder with this name exists already")]
    Exists,
    #[error("the file is too large to open as text")]
    TooLarge,
    #[error("the file is no text file")]
    Binary,
    /// The file changed on disk since it was opened; saving would overwrite that.
    #[error("the file changed since it was opened")]
    Changed,
    #[error("the file system refused the operation")]
    Io,
}

impl From<std::io::Error> for BrowseError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::NotFound => Self::Missing,
            ErrorKind::AlreadyExists => Self::Exists,
            _ => Self::Io,
        }
    }
}

/// An opened text file and the revision a later save checks against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextFile {
    pub content: String,
    pub revision: String,
    /// Where the file really lies when a link on its path leads there; it is then only for
    /// viewing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// What a step does with a path: links are followed for viewing only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    /// List or read: links are followed, also out of the working copy (never into its `.git`).
    View,
    /// Save, create or delete: the path must not lead through any link.
    Change,
}

/// A path checked by [`resolve`]: where it really lies and whether a link on the way led there.
struct Resolved {
    path: PathBuf,
    via_link: bool,
}

impl Resolved {
    /// The real place, for the page, when a link led there.
    fn target(&self) -> Option<String> {
        self.via_link.then(|| shown(&self.path))
    }
}

/// `path` as the page shows it: without the `\\?\` that resolving puts in front on Windows.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => rest.to_owned(),
        _ => text,
    }
}

/// The parts of a relative path (`a/b/c`); `None` for anything that could leave the copy.
fn parts(rel: &str) -> Option<Vec<&str>> {
    let rel = rel.trim_matches('/');
    if rel.is_empty() {
        return Some(Vec::new());
    }
    if rel.contains('\\') || rel.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    let clean = parts.iter().all(|part| {
        !part.is_empty() && *part != "." && *part != ".." && !part.eq_ignore_ascii_case(GIT_DIR)
    });
    // A drive or root prefix that `Path` would see on this system.
    let plain = Path::new(rel)
        .components()
        .all(|c| matches!(c, Component::Normal(_)));
    (clean && plain).then_some(parts)
}

/// `path` with its links resolved. A link whose target is gone, or links leading in a circle,
/// answer [`BrowseError::Missing`].
fn real(path: &Path) -> Result<PathBuf, BrowseError> {
    path.canonicalize().map_err(|err| {
        if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            BrowseError::Missing
        } else {
            BrowseError::from(err)
        }
    })
}

/// `rel` under `root`, its links resolved. `existing` asks for a path that exists; otherwise only
/// its folder must. Viewing may follow a link out of the working copy, never into its `.git`; a
/// change never leads through a link at all.
fn resolve(
    root: &Path,
    rel: &str,
    existing: bool,
    access: Access,
) -> Result<Resolved, BrowseError> {
    let parts = parts(rel).ok_or(BrowseError::Outside)?;
    // A new path needs a name; the top of the copy is no file.
    if !existing && parts.is_empty() {
        return Err(BrowseError::Outside);
    }
    let base = root.canonicalize().map_err(|_| BrowseError::Missing)?;
    let path = parts.iter().fold(base.clone(), |dir, part| dir.join(part));
    let checked = if existing {
        real(&path)?
    } else {
        let parent = path.parent().ok_or(BrowseError::Outside)?;
        let name = path.file_name().ok_or(BrowseError::Outside)?;
        real(parent)?.join(name)
    };
    // `path` has no `..` and starts at the resolved top, so only a link can make the two differ.
    let via_link = checked != path;
    if inside_git(&checked, &base) {
        return Err(BrowseError::Outside);
    }
    if via_link && access == Access::Change {
        return Err(BrowseError::Link);
    }
    Ok(Resolved {
        path: checked,
        via_link,
    })
}

/// `path` without its `.` and `..` parts, worked out on the text alone (for a link that leads
/// nowhere and so cannot be resolved on disk).
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The listing entry of the link `path`: where it leads and what lies there.
fn link_entry(name: String, path: &Path) -> Entry {
    let (target, to, size) = match path.canonicalize() {
        Ok(real) => {
            let meta = fs::metadata(&real).ok();
            let to = if meta.as_ref().is_some_and(fs::Metadata::is_dir) {
                LinkTo::Dir
            } else {
                LinkTo::File
            };
            let size = meta.filter(|m| !m.is_dir()).map(|m| m.len());
            (Some(shown(&real)), to, size)
        }
        Err(_) => {
            // Gone or circular: the target as written, made absolute against the link's folder.
            let written = fs::read_link(path).ok().map(|raw| {
                let at = path
                    .parent()
                    .map_or_else(|| raw.clone(), |dir| dir.join(&raw));
                shown(&tidy(&at))
            });
            (written, LinkTo::Missing, None)
        }
    };
    Entry {
        name,
        kind: EntryKind::Link,
        size,
        target,
        to: Some(to),
    }
}

/// Whether `path` lies in git's folder of `base` (reached through a link, for example).
fn inside_git(path: &Path, base: &Path) -> bool {
    path.strip_prefix(base)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|first| first.as_os_str().eq_ignore_ascii_case(GIT_DIR))
}

/// The entries of the folder `rel` (`""` for the top of the working copy).
pub fn list(root: &Path, rel: &str) -> Result<Listing, BrowseError> {
    let resolved = resolve(root, rel, true, Access::View)?;
    let dir = &resolved.path;
    if !dir.is_dir() {
        return Err(BrowseError::Missing);
    }
    let mut entries = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(GIT_DIR) {
            continue;
        }
        let Ok(kind) = item.file_type() else { continue };
        let entry = if kind.is_symlink() {
            link_entry(name, &item.path())
        } else if kind.is_dir() {
            Entry {
                name,
                kind: EntryKind::Dir,
                size: None,
                target: None,
                to: None,
            }
        } else {
            Entry {
                name,
                kind: EntryKind::File,
                size: item.metadata().ok().map(|m| m.len()),
                target: None,
                to: None,
            }
        };
        entries.push(entry);
    }
    entries.sort_by(|a, b| {
        (a.kind != EntryKind::Dir)
            .cmp(&(b.kind != EntryKind::Dir))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let more = entries.len().saturating_sub(MAX_ENTRIES);
    entries.truncate(MAX_ENTRIES);
    Ok(Listing {
        entries,
        more,
        target: resolved.target(),
    })
}

fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The text file `rel`; refuses folders, binary files and files over [`MAX_TEXT_BYTES`]. A file a
/// link leads to is read where it really lies, also outside the working copy.
pub fn read(root: &Path, rel: &str) -> Result<TextFile, BrowseError> {
    let resolved = resolve(root, rel, true, Access::View)?;
    let path = &resolved.path;
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(BrowseError::Missing);
    }
    if meta.len() > MAX_TEXT_BYTES {
        return Err(BrowseError::TooLarge);
    }
    let bytes = fs::read(path)?;
    if bytes.contains(&0) {
        return Err(BrowseError::Binary);
    }
    let revision = revision(&bytes);
    let content = String::from_utf8(bytes).map_err(|_| BrowseError::Binary)?;
    Ok(TextFile {
        content,
        revision,
        target: resolved.target(),
    })
}

/// Writes `content` next to `path` and moves it into place, so a failed write never leaves half
/// a file. Keeps the file's permissions where it had some.
fn write_whole(path: &Path, content: &str) -> Result<(), BrowseError> {
    let dir = path.parent().ok_or(BrowseError::Outside)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(content.as_bytes())?;
    temp.as_file().sync_all()?;
    if let Ok(meta) = fs::metadata(path) {
        fs::set_permissions(temp.path(), meta.permissions())?;
    }
    temp.persist(path)
        .map_err(|err| BrowseError::from(err.error))?;
    Ok(())
}

/// Saves the text file `rel` when it is still at `revision` (the one [`read`] gave); returns the
/// new revision. A file that changed meanwhile is left alone ([`BrowseError::Changed`]).
pub fn save(root: &Path, rel: &str, content: &str, revision: &str) -> Result<String, BrowseError> {
    let path = resolve(root, rel, true, Access::Change)?.path;
    let current = read(root, rel)?;
    if current.revision != revision {
        return Err(BrowseError::Changed);
    }
    if content.len() as u64 > MAX_TEXT_BYTES {
        return Err(BrowseError::TooLarge);
    }
    write_whole(&path, content)?;
    Ok(self::revision(content.as_bytes()))
}

/// Creates the empty text file `rel` in an existing folder; never replaces one.
pub fn create(root: &Path, rel: &str) -> Result<String, BrowseError> {
    let path = resolve(root, rel, false, Access::Change)?.path;
    if !path.parent().is_some_and(Path::is_dir) {
        return Err(BrowseError::Missing);
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok(revision(&[]))
}

/// Deletes the file `rel` when it is still at `revision`; folders are never deleted here.
pub fn delete(root: &Path, rel: &str, revision: &str) -> Result<(), BrowseError> {
    let path = resolve(root, rel, true, Access::Change)?.path;
    if !fs::metadata(&path)?.is_file() {
        return Err(BrowseError::Missing);
    }
    // A binary or large file has no revision to compare: it may go without one.
    match read(root, rel) {
        Ok(current) if current.revision != revision => return Err(BrowseError::Changed),
        Ok(_) | Err(BrowseError::Binary | BrowseError::TooLarge) => {}
        Err(err) => return Err(err),
    }
    fs::remove_file(&path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git/config"), "[core]\n").unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.path().join("README.md"), "# Hello\n").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        fs::write(dir.path().join("logo.png"), [0x89, b'P', 0, 1]).unwrap();
        dir
    }

    #[test]
    fn lists_folders_first_and_hides_git() {
        let dir = copy();
        let listing = list(dir.path(), "").unwrap();
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["src", "b.txt", "logo.png", "README.md"]);
        assert_eq!(listing.entries[1].size, Some(1));
        assert_eq!(listing.more, 0);
        let sub = list(dir.path(), "src/").unwrap();
        assert_eq!(sub.entries[0].name, "main.rs");
    }

    #[test]
    fn refuses_paths_that_leave_the_copy() {
        let dir = copy();
        for bad in ["..", "../x", "src/../../x", ".git", ".git/config", "a\\b"] {
            assert_eq!(read(dir.path(), bad), Err(BrowseError::Outside), "{bad}");
        }
        assert_eq!(create(dir.path(), ".GIT/x"), Err(BrowseError::Outside));
        // A leading slash is the top of the copy, never the system's root.
        assert!(read(dir.path(), "/README.md").is_ok());
    }

    #[cfg(unix)]
    fn link(target: impl AsRef<Path>, at: impl AsRef<Path>) {
        std::os::unix::fs::symlink(target, at).unwrap();
    }

    #[cfg(unix)]
    fn entry<'a>(listing: &'a Listing, name: &str) -> &'a Entry {
        listing.entries.iter().find(|e| e.name == name).unwrap()
    }

    #[cfg(unix)]
    fn real_path(path: &Path) -> String {
        path.canonicalize().unwrap().display().to_string()
    }

    #[cfg(unix)]
    #[test]
    fn link_to_a_file_inside_is_listed_with_its_target_and_read_only() {
        let dir = copy();
        link("README.md", dir.path().join("docs.md"));
        let listing = list(dir.path(), "").unwrap();
        let docs = entry(&listing, "docs.md");
        assert_eq!(docs.kind, EntryKind::Link);
        assert_eq!(docs.to, Some(LinkTo::File));
        assert_eq!(docs.size, Some(8));
        let target = real_path(&dir.path().join("README.md"));
        assert_eq!(docs.target.as_deref(), Some(target.as_str()));
        let file = read(dir.path(), "docs.md").unwrap();
        assert_eq!(file.content, "# Hello\n");
        assert_eq!(file.target.as_deref(), Some(target.as_str()));
        // Plain files say nothing about a target.
        assert_eq!(read(dir.path(), "README.md").unwrap().target, None);
        assert_eq!(
            save(dir.path(), "docs.md", "x", &file.revision),
            Err(BrowseError::Link)
        );
        assert_eq!(
            delete(dir.path(), "docs.md", &file.revision),
            Err(BrowseError::Link)
        );
        assert_eq!(read(dir.path(), "README.md").unwrap().content, "# Hello\n");
        assert!(dir.path().join("docs.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn link_to_a_file_outside_is_read_but_never_written() {
        let dir = copy();
        let main = tempfile::tempdir().unwrap();
        fs::write(main.path().join(".env"), "TOKEN=abc\n").unwrap();
        link(main.path().join(".env"), dir.path().join(".env"));
        let listing = list(dir.path(), "").unwrap();
        let env = entry(&listing, ".env");
        assert_eq!(env.to, Some(LinkTo::File));
        let target = real_path(&main.path().join(".env"));
        assert_eq!(env.target.as_deref(), Some(target.as_str()));
        let file = read(dir.path(), ".env").unwrap();
        assert_eq!(file.content, "TOKEN=abc\n");
        assert_eq!(file.target.as_deref(), Some(target.as_str()));
        assert_eq!(
            save(dir.path(), ".env", "TOKEN=changed\n", &file.revision),
            Err(BrowseError::Link)
        );
        assert_eq!(
            delete(dir.path(), ".env", &file.revision),
            Err(BrowseError::Link)
        );
        assert_eq!(
            fs::read_to_string(main.path().join(".env")).unwrap(),
            "TOKEN=abc\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn folder_links_are_listed_for_viewing_and_nothing_is_created_in_them() {
        let dir = copy();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("notes.txt"), "outside\n").unwrap();
        link(outside.path(), dir.path().join("out"));
        link("src", dir.path().join("code"));
        let top = list(dir.path(), "").unwrap();
        assert_eq!(top.target, None);
        assert_eq!(entry(&top, "out").to, Some(LinkTo::Dir));
        assert_eq!(entry(&top, "out").size, None);
        assert_eq!(entry(&top, "code").to, Some(LinkTo::Dir));

        let out = list(dir.path(), "out").unwrap();
        assert_eq!(out.entries[0].name, "notes.txt");
        let real_out = real_path(outside.path());
        assert_eq!(out.target.as_deref(), Some(real_out.as_str()));
        let notes = read(dir.path(), "out/notes.txt").unwrap();
        assert_eq!(notes.content, "outside\n");
        assert_eq!(
            save(dir.path(), "out/notes.txt", "x", &notes.revision),
            Err(BrowseError::Link)
        );
        assert_eq!(create(dir.path(), "out/new.txt"), Err(BrowseError::Link));
        assert!(!outside.path().join("new.txt").exists());

        // A link inside the copy is followed too, and equally only for viewing.
        let code = list(dir.path(), "code").unwrap();
        assert_eq!(code.entries[0].name, "main.rs");
        assert!(code.target.is_some());
        assert_eq!(create(dir.path(), "code/new.rs"), Err(BrowseError::Link));
        assert!(!dir.path().join("src/new.rs").exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_into_git_stay_closed() {
        let dir = copy();
        link(dir.path().join(".git"), dir.path().join("g"));
        link(".git/config", dir.path().join("cfg"));
        assert_eq!(read(dir.path(), "g/config"), Err(BrowseError::Outside));
        assert_eq!(list(dir.path(), "g"), Err(BrowseError::Outside));
        assert_eq!(read(dir.path(), "cfg"), Err(BrowseError::Outside));
    }

    #[cfg(unix)]
    #[test]
    fn broken_links_show_their_target_and_stay_closed() {
        let dir = copy();
        link("gone/.env", dir.path().join(".env"));
        let listing = list(dir.path(), "").unwrap();
        let env = entry(&listing, ".env");
        assert_eq!(env.kind, EntryKind::Link);
        assert_eq!(env.to, Some(LinkTo::Missing));
        assert_eq!(env.size, None);
        let expected = Path::new(&real_path(dir.path())).join("gone/.env");
        assert_eq!(env.target.as_deref(), Some(expected.to_str().unwrap()));
        assert_eq!(read(dir.path(), ".env"), Err(BrowseError::Missing));
        assert_eq!(list(dir.path(), ".env"), Err(BrowseError::Missing));
        // Nothing is created where the link points, nor the link replaced.
        assert_eq!(create(dir.path(), ".env"), Err(BrowseError::Exists));
        assert!(!dir.path().join("gone").exists());

        link("../elsewhere/x", dir.path().join("src/up"));
        let up = list(dir.path(), "src").unwrap();
        let expected = Path::new(&real_path(dir.path())).join("elsewhere/x");
        assert_eq!(
            entry(&up, "up").target.as_deref(),
            Some(expected.to_str().unwrap())
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_in_a_circle_are_listed_as_missing() {
        let dir = copy();
        link("b", dir.path().join("a"));
        link("a", dir.path().join("b"));
        link("self", dir.path().join("self"));
        let listing = list(dir.path(), "").unwrap();
        for name in ["a", "b", "self"] {
            assert_eq!(entry(&listing, name).to, Some(LinkTo::Missing), "{name}");
            assert_eq!(read(dir.path(), name), Err(BrowseError::Missing), "{name}");
            assert_eq!(list(dir.path(), name), Err(BrowseError::Missing), "{name}");
        }
        let expected = Path::new(&real_path(dir.path())).join("b");
        assert_eq!(
            entry(&listing, "a").target.as_deref(),
            Some(expected.to_str().unwrap())
        );
    }

    #[test]
    fn tidy_drops_dots_on_the_text() {
        assert_eq!(tidy(Path::new("/a/b/../c/./d")), PathBuf::from("/a/c/d"));
    }

    #[test]
    fn reads_text_and_refuses_binary_and_large_files() {
        let dir = copy();
        let file = read(dir.path(), "README.md").unwrap();
        assert_eq!(file.content, "# Hello\n");
        assert_eq!(read(dir.path(), "logo.png"), Err(BrowseError::Binary));
        assert_eq!(read(dir.path(), "src"), Err(BrowseError::Missing));
        assert_eq!(read(dir.path(), "nope.txt"), Err(BrowseError::Missing));
        let big = vec![b'a'; usize::try_from(MAX_TEXT_BYTES).unwrap() + 1];
        fs::write(dir.path().join("big.txt"), big).unwrap();
        assert_eq!(read(dir.path(), "big.txt"), Err(BrowseError::TooLarge));
    }

    #[test]
    fn saves_only_over_the_opened_revision() {
        let dir = copy();
        let opened = read(dir.path(), "README.md").unwrap();
        let next = save(dir.path(), "README.md", "# Changed\n", &opened.revision).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("README.md")).unwrap(),
            "# Changed\n"
        );
        // A second window still holding the first revision cannot overwrite the change.
        assert_eq!(
            save(dir.path(), "README.md", "old", &opened.revision),
            Err(BrowseError::Changed)
        );
        assert_eq!(read(dir.path(), "README.md").unwrap().revision, next);
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = copy();
        let script = dir.path().join("run.sh");
        fs::write(&script, "echo\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let opened = read(dir.path(), "run.sh").unwrap();
        save(dir.path(), "run.sh", "echo hi\n", &opened.revision).unwrap();
        let mode = fs::metadata(&script).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn creates_new_files_only() {
        let dir = copy();
        let revision = create(dir.path(), "src/new.txt").unwrap();
        assert_eq!(read(dir.path(), "src/new.txt").unwrap().revision, revision);
        assert_eq!(create(dir.path(), "src/new.txt"), Err(BrowseError::Exists));
        assert_eq!(
            create(dir.path(), "nope/new.txt"),
            Err(BrowseError::Missing)
        );
        assert_eq!(create(dir.path(), ""), Err(BrowseError::Outside));
    }

    #[test]
    fn deletes_files_at_their_revision() {
        let dir = copy();
        let opened = read(dir.path(), "b.txt").unwrap();
        fs::write(dir.path().join("b.txt"), "changed").unwrap();
        assert_eq!(
            delete(dir.path(), "b.txt", &opened.revision),
            Err(BrowseError::Changed)
        );
        let fresh = read(dir.path(), "b.txt").unwrap();
        delete(dir.path(), "b.txt", &fresh.revision).unwrap();
        assert!(!dir.path().join("b.txt").exists());
        assert_eq!(delete(dir.path(), "src", ""), Err(BrowseError::Missing));
        delete(dir.path(), "logo.png", "").unwrap();
    }
}
