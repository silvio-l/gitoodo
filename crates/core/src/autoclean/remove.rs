//! The only code of the automatic cleanup that removes files (G5, G6, G9).
//!
//! * **Scope:** every removal stays strictly below a canonical scope root; a link among the
//!   ancestors inside the scope refuses the target.
//! * **Identity:** a target and its parent are bound to their file identity when planned and
//!   bound again right before the removal; inside a tree every entry and its parent are bound
//!   again right before it goes. Any difference skips.
//! * **Links:** symlinks, junctions and other reparse points are never followed; a link is removed
//!   itself, never what it points to.
//! * **Never:** an entry named `.git` (a nested repository) or the keep marker anywhere in the
//!   tree keeps the whole target; the "never" places and the user's exclusions are checked
//!   before anything else.
//! * **Honest bytes:** a file counts with its private size once its last link goes; a clone or
//!   a file with further hard links frees nothing and counts nothing.
//! * **Cancel is sticky:** once [`Cancel`] fires (or its deadline passed) no further entry goes.
//!
//! What remains: std has no directory-handle-relative removal, so a swap between the last
//! re-bind of a parent and the removal of its child stays possible within a very short window.

use super::Cancel;
use super::guard;
use super::size;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

/// Identity of one entry: device and inode on Unix; creation time and attributes on Windows
/// (std exposes no file index there; together with the kind check it still tells a swapped-in
/// folder from the bound one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    volume: u64,
    index: u64,
}

impl FileId {
    fn of_meta(meta: &Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Self {
                volume: meta.dev(),
                index: meta.ino(),
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            Self {
                volume: u64::from(meta.file_attributes()),
                index: meta.creation_time(),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = meta;
            Self {
                volume: 0,
                index: 0,
            }
        }
    }

    /// Identity of the entry at `path`, without following a final link.
    ///
    /// # Errors
    /// The entry cannot be read.
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self::of_meta(&fs::symlink_metadata(path)?))
    }
}

/// An entry as seen without following links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    /// Symlink, junction or other reparse point.
    Link,
    /// Unix domain socket (removed only inside a bound folder when orphaned).
    Socket,
    /// Named pipe / FIFO (removed only inside a bound folder).
    Fifo,
    /// Device or other special entry: never removed.
    Other,
}

fn kind_of(meta: &Metadata) -> Kind {
    let ft = meta.file_type();
    if ft.is_symlink() {
        return Kind::Link;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return Kind::Link;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt as _;
        if ft.is_socket() {
            return Kind::Socket;
        }
        if ft.is_fifo() {
            return Kind::Fifo;
        }
    }
    if ft.is_dir() {
        Kind::Dir
    } else if ft.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

/// Identity and kind of one entry at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub id: FileId,
    pub kind: Kind,
}

fn snapshot(path: &Path) -> io::Result<(Snapshot, Metadata)> {
    let meta = fs::symlink_metadata(path)?;
    Ok((
        Snapshot {
            id: FileId::of_meta(&meta),
            kind: kind_of(&meta),
        },
        meta,
    ))
}

/// Why a target was left alone; stable codes for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    OutsideScope,
    AncestorLink,
    Missing,
    IdentityChanged,
    Unverified,
    Unsupported,
    /// A "never" place, an exclusion of the user or a keep marker.
    Never(&'static str),
    /// A nested repository inside the tree.
    NestedRepo,
}

impl Refusal {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::OutsideScope => "outside-scope",
            Self::AncestorLink => "ancestor-link",
            Self::Missing => "missing",
            Self::IdentityChanged => "identity-changed",
            Self::Unverified => "identity-unverified",
            Self::Unsupported => "unsupported-entry",
            Self::Never(why) => why,
            Self::NestedRepo => "nested-repository",
        }
    }
}

/// The area removals may happen in: strictly below a canonical root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    root: PathBuf,
}

impl Scope {
    /// # Errors
    /// The root does not exist or is no folder.
    pub fn new(root: &Path) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        if !fs::metadata(&root)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scope root is not a folder",
            ));
        }
        Ok(Self { root })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether `target` lies strictly inside the scope, reached without a link on the way.
    ///
    /// # Errors
    /// The refusal.
    pub fn check(&self, target: &Path) -> Result<(), Refusal> {
        let lexical = target.is_absolute()
            && !target
                .components()
                .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
            && target.starts_with(&self.root)
            && target != self.root;
        let parent = target
            .parent()
            .filter(|_| lexical)
            .ok_or(Refusal::OutsideScope)?;
        match fs::canonicalize(parent) {
            Ok(c) if c == parent => Ok(()),
            Ok(_) => Err(Refusal::AncestorLink),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Refusal::Missing),
            Err(_) => Err(Refusal::Unverified),
        }
    }
}

/// What the plan bound: the target and its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub target: Snapshot,
    pub parent: FileId,
}

/// The rules every target meets before planning and again before removal.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub home: PathBuf,
    /// The user's exclusions (G7).
    pub exclude: Vec<PathBuf>,
}

/// Binds `target` for a later [`remove`]: scope, "never" places, exclusions, keep markers,
/// identity.
///
/// # Errors
/// Why it may not go.
pub fn bind(scope: &Scope, rules: &Rules, target: &Path) -> Result<Binding, Refusal> {
    scope.check(target)?;
    if let Some(why) = guard::never(target, &rules.home) {
        return Err(Refusal::Never(why));
    }
    if guard::excluded(target, &rules.exclude) {
        return Err(Refusal::Never("excluded-by-user"));
    }
    if guard::kept(target, scope.root()) {
        return Err(Refusal::Never("keep-marker"));
    }
    let parent = target.parent().ok_or(Refusal::OutsideScope)?;
    let parent = FileId::of(parent).map_err(|e| io_refusal(&e))?;
    let (snap, _) = snapshot(target).map_err(|e| io_refusal(&e))?;
    if matches!(snap.kind, Kind::Socket | Kind::Fifo | Kind::Other) {
        return Err(Refusal::Unsupported);
    }
    // The name must be spelled as on disk, so a case variant cannot hide a protected name.
    if snap.kind != Kind::Link {
        match fs::canonicalize(target) {
            Ok(p) if p == target => {}
            Ok(_) => return Err(Refusal::Unverified),
            Err(e) => return Err(io_refusal(&e)),
        }
    }
    Ok(Binding {
        target: snap,
        parent,
    })
}

fn io_refusal(e: &io::Error) -> Refusal {
    if e.kind() == io::ErrorKind::NotFound {
        Refusal::Missing
    } else {
        Refusal::Unverified
    }
}

/// What one removal did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    /// Private bytes that went (G9).
    pub bytes: u64,
    /// Everything went.
    pub complete: bool,
    /// Stopped by the cancel or its deadline.
    pub cancelled: bool,
    /// Entries that stayed, with the first reasons (at most a few).
    pub failures: Vec<String>,
}

/// Removes the bound `target` after binding it again (G6). Never follows a link; a nested
/// repository or a keep marker inside keeps what holds it.
///
/// # Errors
/// The target changed since it was bound or may not go any more; nothing was removed.
pub fn remove(
    scope: &Scope,
    rules: &Rules,
    target: &Path,
    planned: Binding,
    cancel: &Cancel,
) -> Result<Removed, Refusal> {
    remove_as(scope, rules, target, planned, cancel, false)
}

/// [`remove`] for a folder that is scratch space as a whole (#1680, `autoclean::scratch`): the
/// checkouts a worker made in it go with their `.git`; a keep marker still keeps what holds it.
///
/// # Errors
/// As [`remove`].
pub fn remove_scratch(
    scope: &Scope,
    rules: &Rules,
    target: &Path,
    planned: Binding,
    cancel: &Cancel,
) -> Result<Removed, Refusal> {
    remove_as(scope, rules, target, planned, cancel, true)
}

fn remove_as(
    scope: &Scope,
    rules: &Rules,
    target: &Path,
    planned: Binding,
    cancel: &Cancel,
    scratch: bool,
) -> Result<Removed, Refusal> {
    let now = bind(scope, rules, target)?;
    if now != planned {
        return Err(Refusal::IdentityChanged);
    }
    if !scratch && planned.target.kind == Kind::Dir && guard::holds_repo(target) {
        return Err(Refusal::NestedRepo);
    }
    let parent = target.parent().ok_or(Refusal::OutsideScope)?;
    let mut run = Deletion {
        cancel,
        out: Removed::default(),
        scratch,
    };
    let complete = run.remove(target, planned.target, parent, planned.parent);
    run.out.complete = complete && !run.out.cancelled;
    Ok(run.out)
}

struct Deletion<'a> {
    cancel: &'a Cancel,
    out: Removed,
    /// Scratch space: repositories inside go too.
    scratch: bool,
}

impl Deletion<'_> {
    fn fail(&mut self, path: &Path, reason: impl std::fmt::Display) -> bool {
        if self.out.failures.len() < 5 {
            self.out
                .failures
                .push(format!("{}: {reason}", path.display()));
        }
        false
    }

    fn remove(
        &mut self,
        path: &Path,
        expected: Snapshot,
        parent: &Path,
        parent_id: FileId,
    ) -> bool {
        if self.cancel.is_cancelled() {
            self.out.cancelled = true;
            return false;
        }
        match FileId::of(parent) {
            Ok(id) if id == parent_id => {}
            _ => return self.fail(path, "parent-changed"),
        }
        let (now, meta) = match snapshot(path) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
            Err(e) => return self.fail(path, e),
        };
        if now != expected {
            return self.fail(path, "identity-changed");
        }
        match now.kind {
            Kind::Link => self.finish(path, remove_link(path, &meta), 0),
            Kind::File => {
                let bytes = last_link_bytes(path, &meta);
                self.finish(path, remove_file(path, &meta), bytes)
            }
            Kind::Dir => self.remove_dir(path, expected),
            Kind::Socket => self.remove_socket(path, expected, parent, parent_id),
            Kind::Fifo => self.finish(path, fs::remove_file(path), 0),
            Kind::Other => self.fail(path, "unsupported-entry"),
        }
    }

    /// Removes an orphaned Unix domain socket inside a bound folder: skips if a process still
    /// listens on it, re-verifies parent and entry identity right before `unlink`, and counts 0
    /// freed bytes.
    fn remove_socket(
        &mut self,
        path: &Path,
        expected: Snapshot,
        parent: &Path,
        parent_id: FileId,
    ) -> bool {
        if socket_active(path) {
            return self.fail(path, "socket-in-use");
        }
        match FileId::of(parent) {
            Ok(id) if id == parent_id => {}
            _ => return self.fail(path, "parent-changed"),
        }
        match snapshot(path) {
            Ok((now, _)) if now == expected => {}
            Ok(_) => return self.fail(path, "identity-changed"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
            Err(e) => return self.fail(path, e),
        }
        self.finish(path, fs::remove_file(path), 0)
    }

    fn remove_dir(&mut self, path: &Path, expected: Snapshot) -> bool {
        let mut children: Vec<PathBuf> = match fs::read_dir(path) {
            Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(e) => return self.fail(path, e),
        };
        // Folders before files: the markers that tell build output (`CACHEDIR.TAG`,
        // `.cargo-lock`) stay until everything below them is checked (`guard::cargo_build_out`).
        children.sort_by_key(|c| !fs::symlink_metadata(c).is_ok_and(|m| m.is_dir()));
        // The listing must come from the bound folder, not from one swapped in meanwhile.
        match snapshot(path) {
            Ok((s, _)) if s == expected => {}
            _ => return self.fail(path, "identity-changed"),
        }
        let mut all_gone = true;
        for child in children {
            if self.cancel.is_cancelled() {
                self.out.cancelled = true;
                return false;
            }
            let snap = match snapshot(&child) {
                Ok((s, _)) => s,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    all_gone = self.fail(&child, e);
                    continue;
                }
            };
            // Never into another volume (a mount point).
            if matches!(snap.kind, Kind::Dir | Kind::Socket | Kind::Fifo)
                && snap.id.volume != expected.id.volume
                && cfg!(unix)
            {
                all_gone = self.fail(&child, "other-volume");
                continue;
            }
            // Something protected that appeared after planning stays, with what holds it.
            // A clone a cargo build script made in its output folder goes with it (#1446).
            if child.file_name().is_some_and(|n| {
                n == guard::KEEP_MARKER
                    || (n == ".git" && !selfinternal-notes && !guard::cargo_build_out(&child))
            }) {
                all_gone = self.fail(&child, "protected-name");
                continue;
            }
            if !self.remove(&child, snap, path, expected.id) {
                all_gone = false;
            }
        }
        if !all_gone || self.out.cancelled {
            return false;
        }
        self.finish(path, fs::remove_dir(path), 0)
    }

    fn finish(&mut self, path: &Path, result: io::Result<()>, bytes: u64) -> bool {
        match result {
            Ok(()) => {
                self.out.bytes += bytes;
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => true,
            Err(e) => self.fail(path, e),
        }
    }
}

/// The private bytes a file frees when it goes: all of them when this is its last link, none
/// while other links keep the data (the last of them counts it, so a hard-linked pair inside the
/// tree counts once).
fn last_link_bytes(path: &Path, meta: &Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() > 1 {
            return 0;
        }
    }
    size::file_bytes(path, meta)
}

fn remove_link(path: &Path, meta: &Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt as _;
        // Folder links and junctions go like folders, without touching what they point to.
        if meta.file_type().is_symlink_dir() || meta.is_dir() {
            return fs::remove_dir(path);
        }
    }
    let _ = meta;
    fs::remove_file(path)
}

/// Whether a Unix domain socket still has an active listener or receiver.
///
/// `ConnectionRefused` / `NotFound` prove no process is bound to the socket; `InvalidInput` /
/// `ENAMETOOLONG` mean the canonical path exceeds `sun_path` (e.g. `/private/var/folders/...`)
/// so `connect` cannot probe it (callers already checked open files via `Guards::check`). Any
/// successful connect, `WouldBlock`, or `PermissionDenied` counts as active and keeps the entry.
fn socket_active(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::net::{UnixDatagram, UnixStream};
        let is_unprobed_or_dead = |e: &io::Error| {
            matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::InvalidInput
            ) || e.raw_os_error() == Some(nix::errno::Errno::ENAMETOOLONG as i32)
        };
        match UnixStream::connect(path) {
            Ok(_) => true,
            Err(e) if is_unprobed_or_dead(&e) => false,
            Err(e) if e.raw_os_error() == Some(nix::errno::Errno::EPROTOTYPE as i32) => {
                match UnixDatagram::unbound().and_then(|s| s.connect(path)) {
                    Ok(()) => true,
                    Err(de) => !is_unprobed_or_dead(&de),
                }
            }
            Err(_) => true,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// Removes a file; on Windows a read-only file is made writable first.
fn remove_file(path: &Path, meta: &Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        if meta.permissions().readonly() {
            let mut p = meta.permissions();
            #[expect(
                clippy::permissions_set_readonly_false,
                reason = "Windows: clears the read-only attribute of a file that goes"
            )]
            p.set_readonly(false);
            fs::set_permissions(path, p)?;
        }
    }
    let _ = meta;
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(home: &Path) -> Rules {
        Rules {
            home: home.to_path_buf(),
            exclude: Vec::new(),
        }
    }

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        (dir, root)
    }

    #[cfg(unix)]
    fn setup_sockets() -> (tempfile::TempDir, PathBuf) {
        // Keep the bound socket paths short even after macOS resolves `/tmp` to `/private/tmp`.
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        (dir, root)
    }

    fn write_synced(path: &Path, bytes: usize) {
        use std::io::Write as _;
        let mut f = fs::File::create(path).unwrap();
        f.write_all(&vec![1_u8; bytes]).unwrap();
        f.sync_all().unwrap();
    }

    #[test]
    fn a_bound_tree_goes_with_honest_bytes() {
        let (_dir, root) = setup();
        let target = root.join("cache");
        fs::create_dir_all(target.join("a/b")).unwrap();
        // Written through to the disk: a file just written may have no blocks yet (delayed
        // allocation under load), and the removal counts blocks, not apparent sizes.
        write_synced(&target.join("a/b/f"), 8192);
        write_synced(&target.join("g"), 4096);
        let scope = Scope::new(&root).unwrap();
        let r = rules(Path::new("/nonexistent-home"));
        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(out.complete);
        assert!(out.bytes >= 12_288, "{}", out.bytes);
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_removed_themselves_and_never_followed() {
        let (_dir, root) = setup();
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious"), "keep").unwrap();
        let target = root.join("scope/cache");
        fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&outside, target.join("link")).unwrap();
        let scope = Scope::new(&root.join("scope")).unwrap();
        let r = rules(Path::new("/nonexistent-home"));
        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(out.complete);
        assert!(outside.join("precious").exists(), "the link's target stays");
        // A target reached through a link among its ancestors is refused.
        let real = root.join("real/cache");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("scope/via")).unwrap();
        assert_eq!(
            bind(&scope, &r, &root.join("scope/via/cache")),
            Err(Refusal::AncestorLink)
        );
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_count_once_and_a_swapped_target_is_skipped() {
        let (_dir, root) = setup();
        let target = root.join("t");
        fs::create_dir_all(&target).unwrap();
        write_synced(&target.join("a"), 65_536);
        fs::hard_link(target.join("a"), target.join("b")).unwrap();
        let scope = Scope::new(&root).unwrap();
        let r = rules(Path::new("/nonexistent-home"));
        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(
            out.bytes >= 65_536 && out.bytes < 2 * 65_536,
            "{}",
            out.bytes
        );
        // Swapped between plan and removal: nothing goes.
        fs::create_dir_all(&target).unwrap();
        let bound = bind(&scope, &r, &target).unwrap();
        fs::remove_dir(&target).unwrap();
        fs::create_dir_all(root.join("other")).unwrap();
        fs::rename(root.join("other"), &target).unwrap();
        fs::write(target.join("x"), "x").unwrap();
        assert_eq!(
            remove(&scope, &r, &target, bound, &Cancel::new()),
            Err(Refusal::IdentityChanged)
        );
        assert!(target.join("x").exists());
    }

    #[test]
    fn nested_repos_keep_markers_and_exclusions_keep_the_target() {
        let (_dir, root) = setup();
        let scope = Scope::new(&root).unwrap();
        let mut r = rules(Path::new("/nonexistent-home"));
        let repo = root.join("nested");
        fs::create_dir_all(repo.join("sub/.git")).unwrap();
        let bound = bind(&scope, &r, &repo).unwrap();
        assert_eq!(
            remove(&scope, &r, &repo, bound, &Cancel::new()),
            Err(Refusal::NestedRepo)
        );
        assert!(repo.join("sub/.git").exists());
        let kept = root.join("kept");
        fs::create_dir_all(&kept).unwrap();
        fs::write(kept.join(guard::KEEP_MARKER), "").unwrap();
        assert_eq!(
            bind(&scope, &r, &kept.join(guard::KEEP_MARKER)).err(),
            Some(Refusal::Never("never-git-or-keep"))
        );
        assert_eq!(bind(&scope, &r, &kept), Err(Refusal::Never("keep-marker")));
        let mine = root.join("mine");
        fs::create_dir_all(&mine).unwrap();
        r.exclude.push(mine.clone());
        assert_eq!(
            bind(&scope, &r, &mine),
            Err(Refusal::Never("excluded-by-user"))
        );
        assert_eq!(bind(&scope, &r, &root), Err(Refusal::OutsideScope));
    }

    #[test]
    fn a_cancel_stops_before_the_next_entry() {
        let (_dir, root) = setup();
        let target = root.join("t");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("a"), "a").unwrap();
        let scope = Scope::new(&root).unwrap();
        let r = rules(Path::new("/nonexistent-home"));
        let bound = bind(&scope, &r, &target).unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        let out = remove(&scope, &r, &target, bound, &cancel).unwrap();
        assert!(out.cancelled && !out.complete);
        assert!(target.join("a").exists());
    }

    #[cfg(unix)]
    #[test]
    fn orphaned_unix_sockets_and_fifos_inside_bound_dir_are_removed() {
        use std::os::unix::net::{UnixDatagram, UnixListener};
        let (_dir, root) = setup_sockets();
        let scope = Scope::new(&root).unwrap();
        let r = rules(Path::new("/nonexistent-home"));

        // Direct top-level socket or FIFO stays refused by `bind`.
        let top_sock = root.join("top.sock");
        drop(UnixListener::bind(&top_sock).unwrap());
        assert_eq!(bind(&scope, &r, &top_sock), Err(Refusal::Unsupported));
        let top_fifo = root.join("top.fifo");
        nix::unistd::mkfifo(&top_fifo, nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert_eq!(bind(&scope, &r, &top_fifo), Err(Refusal::Unsupported));

        // Inside a bound temp directory (like `ibtoold-*/IB/*.HostToRemote` and `mcd-*/bridge.sock`):
        // orphaned stream socket, orphaned datagram socket, FIFO, and a regular file all go cleanly.
        let target = root.join("ib");
        fs::create_dir_all(target.join("sub")).unwrap();
        drop(UnixListener::bind(target.join("sub/s.sock")).unwrap());
        drop(UnixDatagram::bind(target.join("d.sock")).unwrap());
        nix::unistd::mkfifo(&target.join("p.fifo"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        write_synced(&target.join("f"), 4096);

        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(out.complete, "{:?}", out.failures);
        assert!(out.failures.is_empty(), "{:?}", out.failures);
        assert!(!target.exists());

        // Same for `remove_scratch` (scratch folder containing orphaned socket + FIFO + `.git`).
        let scratch = root.join("sc");
        fs::create_dir_all(scratch.join(".git")).unwrap();
        drop(UnixListener::bind(scratch.join("b.sock")).unwrap());
        nix::unistd::mkfifo(&scratch.join("q.fifo"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        let bound = bind(&scope, &r, &scratch).unwrap();
        let out = remove_scratch(&scope, &r, &scratch, bound, &Cancel::new()).unwrap();
        assert!(out.complete, "{:?}", out.failures);
        assert!(out.failures.is_empty(), "{:?}", out.failures);
        assert!(!scratch.exists());

        // Orphaned socket whose canonical path exceeds `sun_path` (like macOS
        // `/private/var/folders/.../T/ibtoold-*/IB/*.HostToRemote`) still unlinks cleanly.
        let stage = root.join("st");
        fs::create_dir_all(&stage).unwrap();
        drop(UnixListener::bind(stage.join("s.sock")).unwrap());
        let deep_parent = root
            .join("ibtoold-01234567-89ab-cdef-0123-456789abcdef")
            .join("interface-builder-long-subdir-segment-0123456789abcdef")
            .join("IB");
        fs::create_dir_all(&deep_parent).unwrap();
        let moved = deep_parent.join("host-to-remote-long-name-0123456789abcdef");
        fs::rename(&stage, &moved).unwrap();
        assert!(
            moved.join("s.sock").as_os_str().len() > 110,
            "{}",
            moved.join("s.sock").display()
        );
        let deep_top = root.join("ibtoold-01234567-89ab-cdef-0123-456789abcdef");
        let bound = bind(&scope, &r, &deep_top).unwrap();
        let out = remove(&scope, &r, &deep_top, bound, &Cancel::new()).unwrap();
        assert!(out.complete, "{:?}", out.failures);
        assert!(out.failures.is_empty(), "{:?}", out.failures);
        assert!(!deep_top.exists());
    }

    #[cfg(unix)]
    #[test]
    fn active_unix_sockets_stay_and_symlinks_to_sockets_are_never_followed() {
        use std::os::unix::net::{UnixDatagram, UnixListener};
        let (_dir, root) = setup_sockets();
        fs::create_dir_all(root.join("scope")).unwrap();
        let scope = Scope::new(&root.join("scope")).unwrap();
        let r = rules(Path::new("/nonexistent-home"));

        // An active listening stream socket and an active datagram socket stay with `socket-in-use`.
        let target = root.join("scope/t");
        fs::create_dir_all(&target).unwrap();
        let live_stream = target.join("a.sock");
        let live_dgram = target.join("b.sock");
        let listener = UnixListener::bind(&live_stream).unwrap();
        let dgram = UnixDatagram::bind(&live_dgram).unwrap();

        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(!out.complete);
        assert!(
            out.failures.iter().any(|f| f.contains("socket-in-use")),
            "{:?}",
            out.failures
        );
        assert!(
            !out.failures.iter().any(|f| f.contains("unsupported-entry")),
            "{:?}",
            out.failures
        );
        assert!(live_stream.exists());
        assert!(live_dgram.exists());

        // Once their owners exit, the orphaned sockets go cleanly. A process that another test
        // spawns meanwhile holds copies of these descriptors until its `exec` (or for its whole
        // life if it caught them before close-on-exec was set), and the sockets rightly count as
        // in use while it does, so wait until no copy is left.
        drop(listener);
        drop(dgram);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while (socket_active(&live_stream) || socket_active(&live_dgram))
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(out.complete, "{:?}", out.failures);
        assert!(!target.exists());

        // A symlink inside the target pointing to an outside socket removes only the link.
        let outside = root.join("ext");
        fs::create_dir_all(&outside).unwrap();
        let ext_sock = outside.join("x.sock");
        drop(UnixListener::bind(&ext_sock).unwrap());
        fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&ext_sock, target.join("link.sock")).unwrap();
        let bound = bind(&scope, &r, &target).unwrap();
        let out = remove(&scope, &r, &target, bound, &Cancel::new()).unwrap();
        assert!(out.complete, "{:?}", out.failures);
        assert!(ext_sock.exists(), "outside socket must stay untouched");
    }
}
