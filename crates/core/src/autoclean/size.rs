//! Clone-aware, hard-link-once measurement (report section 8). A plain `du` counts every APFS
//! clone in full (tens of gigabytes of browser code-signing clones that free nothing) and every
//! hard link again (cargo's `deps/`, pnpm stores). Here a file counts with its private size
//! (macOS `ATTR_CMNEXT_PRIVATESIZE`, elsewhere its allocated blocks), each inode once, links are
//! never followed, no walk crosses into another volume, and a walk that runs out of its time or
//! entry budget says so ("at least").

use super::guard;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The bytes a file holds that no other file shares: on APFS its private size (a clone holds
/// none), elsewhere on Unix its allocated blocks, on Windows its length.
#[must_use]
pub fn file_bytes(path: &Path, meta: &Metadata) -> u64 {
    #[cfg(target_os = "macos")]
    {
        if meta.is_file()
            && let Some(own) = gitoodo_scoped_folder::private_size::of(path)
        {
            return own;
        }
    }
    let _ = path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        meta.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

/// A measured size; `complete: false` reads "at least".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub bytes: u64,
    pub complete: bool,
}

impl Size {
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            bytes: 0,
            complete: true,
        }
    }

    /// Adds `other`; the sum is complete only when both are.
    #[must_use]
    pub const fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(other.bytes),
            complete: self.complete && other.complete,
        }
    }
}

/// Time and entries one walk may take.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    pub until: Instant,
    pub entries: u64,
}

impl Budget {
    #[must_use]
    pub fn new(time: Duration, entries: u64) -> Self {
        Self {
            until: Instant::now() + time,
            entries,
        }
    }
}

/// One measurement that may span several folders: each inode counts once across all of them,
/// and folders already counted (`skip`) are not counted again.
#[derive(Debug, Default)]
pub struct Meter {
    /// Hard-linked files counted already (device, inode); only Unix tells them apart.
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "hard links are told apart on Unix only")
    )]
    seen: HashSet<(u64, u64)>,
    /// Folders not to walk into (counted elsewhere, or behind a permission prompt).
    pub skip: Vec<PathBuf>,
    /// The home folder, for the folders macOS guards with a prompt.
    pub home: PathBuf,
    /// Once it fired, a walk ends at once with what it counted ("at least").
    pub stop: Option<super::Cancel>,
}

impl Meter {
    #[must_use]
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            ..Self::default()
        }
    }

    /// The private size of `root`, within `budget`.
    pub fn measure(&mut self, root: &Path, budget: Budget) -> Size {
        let Ok(meta) = std::fs::symlink_metadata(root) else {
            return Size::zero();
        };
        if meta.file_type().is_symlink() {
            return Size::zero();
        }
        if !meta.is_dir() {
            return Size {
                bytes: self.count(root, &meta),
                complete: true,
            };
        }
        let volume = device(&meta);
        let mut size = Size::zero();
        let mut entries = 0_u64;
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if self.skipped(&dir) {
                continue;
            }
            let Ok(list) = std::fs::read_dir(&dir) else {
                size.complete = false;
                continue;
            };
            for entry in list.flatten() {
                entries += 1;
                if entries > budget.entries
                    || (entries.is_multiple_of(1024)
                        && (Instant::now() > budget.until
                            || self.stop.as_ref().is_some_and(super::Cancel::is_cancelled)))
                {
                    size.complete = false;
                    return size;
                }
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                let kind = meta.file_type();
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    if device(&meta) == volume {
                        stack.push(path);
                    }
                } else if kind.is_file() {
                    size.bytes = size.bytes.saturating_add(self.count(&path, &meta));
                }
            }
        }
        size
    }

    fn skipped(&self, dir: &Path) -> bool {
        self.skip.iter().any(|s| dir == s) || guard::prompting(dir, &self.home)
    }

    /// A file's private bytes, or 0 when one of its links was counted already, or when it is
    /// a cloud placeholder without local data.
    fn count(&mut self, path: &Path, meta: &Metadata) -> u64 {
        if dataless(meta) {
            return 0;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if meta.nlink() > 1 && !self.seen.insert((meta.dev(), meta.ino())) {
                return 0;
            }
        }
        file_bytes(path, meta)
    }
}

fn device(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        meta.dev()
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0
    }
}

/// Whether a file is a cloud placeholder whose data is not on this disk (iCloud "dataless",
/// OneDrive "recall on access"): never read, counts nothing (G5).
#[must_use]
pub fn dataless(meta: &Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt as _;
        const SF_DATALESS: u32 = 0x4000_0000;
        meta.st_flags() & SF_DATALESS != 0
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        const RECALL_ON_OPEN: u32 = 0x0004_0000;
        meta.file_attributes() & (RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN) != 0
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

/// The private size of `root` on its own (a fresh [`Meter`]).
#[must_use]
pub fn of(root: &Path, home: &Path, budget: Budget) -> Size {
    Meter::new(home).measure(root, budget)
}

/// Unix seconds of a file time.
fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    let t = t.ok()?;
    let d = t.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_secs()).ok()
}

/// Unix seconds of the last write of an entry (its own modification time).
#[must_use]
pub fn modified(path: &Path) -> Option<i64> {
    secs(std::fs::symlink_metadata(path).and_then(|m| m.modified()))
}

/// The newest write anywhere in `root` (files and folders, links not followed), down to `depth`
/// levels; `None` when the walk did not finish within `budget` (unknown is never "old").
#[must_use]
pub fn newest_write(root: &Path, depth: usize, budget: Budget) -> Option<i64> {
    let mut newest = modified(root)?;
    let mut stack = vec![(root.to_path_buf(), 0_usize)];
    let mut entries = 0_u64;
    while let Some((dir, level)) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in list.flatten() {
            entries += 1;
            if entries > budget.entries
                || (entries.is_multiple_of(1024) && Instant::now() > budget.until)
            {
                return None;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if let Some(t) = secs(meta.modified()) {
                newest = newest.max(t);
            }
            if meta.is_dir() && !meta.file_type().is_symlink() && level + 1 < depth {
                stack.push((entry.path(), level + 1));
            }
        }
    }
    Some(newest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> Budget {
        Budget::new(Duration::from_secs(30), 1_000_000)
    }

    #[test]
    fn hard_links_count_once_and_links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("r");
        std::fs::create_dir_all(root.join("deps")).unwrap();
        std::fs::write(root.join("deps/lib"), vec![3_u8; 100_000]).unwrap();
        let one = of(&root, dir.path(), budget());
        assert!(one.complete);
        assert!(one.bytes >= 100_000, "{}", one.bytes);
        #[cfg(unix)]
        {
            std::fs::hard_link(root.join("deps/lib"), root.join("lib")).unwrap();
            let outside = dir.path().join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("big"), vec![1_u8; 500_000]).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            let two = of(&root, dir.path(), budget());
            assert_eq!(
                two.bytes, one.bytes,
                "the second link and the link count nothing"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn clones_count_zero() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        std::fs::write(&original, vec![9_u8; 1_000_000]).unwrap();
        let clones = dir.path().join("clones");
        std::fs::create_dir_all(&clones).unwrap();
        let cloned = std::process::Command::new("cp")
            .arg("-c")
            .arg(&original)
            .arg(clones.join("a"))
            .status()
            .is_ok_and(|s| s.success());
        if cloned && gitoodo_scoped_folder::private_size::of(&original).is_some() {
            assert_eq!(of(&clones, dir.path(), budget()).bytes, 0);
        }
    }

    #[test]
    fn an_exhausted_budget_reads_at_least() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..50 {
            std::fs::write(dir.path().join(format!("f{i}")), "x").unwrap();
        }
        let small = Budget::new(Duration::from_secs(30), 10);
        assert!(!of(dir.path(), Path::new("/nonexistent"), small).complete);
        let mut meter = Meter::new(Path::new("/nonexistent"));
        meter.skip.push(dir.path().to_path_buf());
        assert_eq!(meter.measure(dir.path(), budget()), Size::zero());
    }

    #[test]
    fn the_newest_write_is_found_or_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("f"), "x").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(40 * 86_400);
        for p in [deep.join("f"), deep.clone(), dir.path().join("a")] {
            #[cfg(windows)]
            let file = {
                use std::os::windows::fs::OpenOptionsExt as _;
                std::fs::File::options()
                    .write(true)
                    .custom_flags(0x0200_0000)
                    .open(&p)
            };
            #[cfg(not(windows))]
            let file = std::fs::File::open(&p);
            file.unwrap().set_modified(old).ok();
        }
        let newest = newest_write(dir.path(), 8, budget()).unwrap();
        assert!(newest >= modified(dir.path()).unwrap());
        assert_eq!(
            newest_write(dir.path(), 8, Budget::new(Duration::ZERO, 0)),
            None
        );
        assert_eq!(newest_write(&dir.path().join("missing"), 8, budget()), None);
    }

    /// A walk stops at once when it is cancelled, and says it counted only part.
    #[test]
    fn a_cancelled_walk_stops_and_reads_at_least() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..3000 {
            std::fs::write(dir.path().join(format!("f{i}")), "x").unwrap();
        }
        let mut meter = Meter::new(Path::new("/nonexistent"));
        assert!(meter.measure(dir.path(), budget()).complete);
        let stop = super::super::Cancel::new();
        stop.cancel();
        let mut meter = Meter::new(Path::new("/nonexistent"));
        meter.stop = Some(stop);
        assert!(!meter.measure(dir.path(), budget()).complete);
    }
}
