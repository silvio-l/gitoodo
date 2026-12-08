//! Which folders count as Gitoodo's worktrees for the agent clean-up (#971): exactly
//! `<worktree root>/<repo>/<issue number>`, the layout of
//! [`crate::orchestration::dispatch::worktree::worktree_path`]. Agent sessions of the user
//! (`<root>/<repo>/session-…`), the root itself and anything outside it never match. Paths are
//! compared by their components (case-insensitively on Windows), never by a text prefix, so
//! `~/gitoodo/worktrees-old/app/7` is not below `~/gitoodo/worktrees`.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf, Prefix};

/// A Gitoodo worktree an agent recorded data for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// `<root>/<repo>/<n>`, with the root as configured or as resolved, whichever matched.
    pub path: PathBuf,
    /// The issue number (the folder name).
    pub number: u64,
    key: Vec<String>,
}

/// The worktree root, Gitoodo's branch prefix and what must stay.
#[derive(Debug, Clone)]
pub struct Scope {
    /// The root as configured and as resolved (`/tmp` → `/private/tmp`), each with its key.
    roots: Vec<(PathBuf, Vec<String>)>,
    prefix: String,
    /// Worktrees whose run may still resume (a lease holds them), even if the folder is gone.
    keep: BTreeSet<Vec<String>>,
    /// Worktrees Gitoodo recorded as its own (their marker was seen), by key.
    known: BTreeSet<Vec<String>>,
    known_paths: Vec<PathBuf>,
}

impl Scope {
    /// The scope of `root`; `None` when the root is not an existing absolute folder or is the home
    /// folder (or above it): then nothing is Gitoodo's and nothing is removed. A root on a volume
    /// that is not mounted therefore never makes every worktree look removed.
    #[must_use]
    pub fn new(root: &Path, prefix: &str, home: Option<&Path>) -> Option<Self> {
        if !root.is_absolute() || !root.is_dir() || prefix.trim().is_empty() {
            return None;
        }
        let mut roots: Vec<(PathBuf, Vec<String>)> = Vec::new();
        let resolved = std::fs::canonicalize(root).ok().map(strip_verbatim);
        for form in std::iter::once(root.to_path_buf()).chain(resolved) {
            let key = key(&form)?;
            if !roots.iter().any(|(_, k)| *k == key) {
                roots.push((form, key));
            }
        }
        if let Some(home) = home {
            let homes = [Some(home.to_path_buf()), std::fs::canonicalize(home).ok()];
            for home_key in homes.iter().flatten().filter_map(|h| key(h)) {
                if roots.iter().any(|(_, k)| home_key.starts_with(k)) {
                    return None;
                }
            }
        }
        // `/` or a bare drive is never a worktree root.
        if roots.iter().any(|(_, k)| k.len() < 2) {
            return None;
        }
        Some(Self {
            roots,
            prefix: prefix.to_owned(),
            keep: BTreeSet::new(),
            known: BTreeSet::new(),
            known_paths: Vec::new(),
        })
    }

    /// Worktrees whose run may still resume (leases, running workers): their data stays even when
    /// the folder is gone.
    #[must_use]
    pub fn keeping(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        for path in paths {
            if let Some(tree) = self.worktree_of(&path) {
                self.keep.insert(tree.key);
            }
        }
        self
    }

    /// Worktrees Gitoodo recorded as its own ([`super::ledger`]); outside the root they are ignored.
    #[must_use]
    pub fn knowing(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        for path in paths {
            if let Some(tree) = self.worktree_of(&path)
                && self.known.insert(tree.key.clone())
            {
                self.known_paths.push(tree.path);
            }
        }
        self
    }

    /// The branch prefix of Gitoodo's issue branches.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The Gitoodo worktree `path` is, or lies in: `<root>/<repo>/<n>[/…]`.
    #[must_use]
    pub fn worktree_of(&self, path: &Path) -> Option<Worktree> {
        let full = key(path)?;
        let names = names(path)?;
        for (root, root_key) in &self.roots {
            let Some(rest) = full.strip_prefix(root_key.as_slice()) else {
                continue;
            };
            let [repo, number, ..] = rest else {
                continue;
            };
            if repo.is_empty() || number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(n) = number.parse::<u64>() else {
                continue;
            };
            // `names` has the same length as `full`: the original spelling of each component.
            let at = root_key.len();
            let tree_path = root.join(&names[at]).join(&names[at + 1]);
            let mut tree_key = root_key.clone();
            tree_key.extend([repo.clone(), number.clone()]);
            return Some(Worktree {
                path: tree_path,
                number: n,
                key: tree_key,
            });
        }
        None
    }

    /// Whether `branch` is Gitoodo's issue branch of issue `number` (`<prefix>/<n>-…`).
    #[must_use]
    pub fn issue_branch(&self, branch: &str, number: u64) -> bool {
        crate::hygiene::issue_number(branch, &self.prefix) == Some(number)
    }

    /// Whether Gitoodo recorded `tree` as its own.
    #[must_use]
    pub fn is_known(&self, tree: &Worktree) -> bool {
        self.known.contains(&tree.key)
    }

    /// The recorded worktrees below this root.
    #[must_use]
    pub fn known(&self) -> &[PathBuf] {
        &self.known_paths
    }

    /// `tree` under every form of the root (as configured and as resolved): agents record the
    /// folder as they saw it.
    #[must_use]
    pub fn forms(&self, tree: &Path) -> Vec<PathBuf> {
        let Some(found) = self.worktree_of(tree) else {
            return Vec::new();
        };
        let Some(names) = names(&found.path) else {
            return Vec::new();
        };
        let (repo, number) = (&names[names.len() - 2], &names[names.len() - 1]);
        self.roots
            .iter()
            .map(|(root, _)| root.join(repo).join(number))
            .collect()
    }

    /// Whether the data of `tree` may go: the worktree folder is gone (removed by Gitoodo or by
    /// hand) and no lease or worker still holds it. Any doubt (a reading error) keeps it.
    #[must_use]
    pub fn removable(&self, tree: &Worktree) -> bool {
        !self.keep.contains(&tree.key) && self.forms(&tree.path).iter().all(|p| gone(p))
    }

    /// Gitoodo's worktrees on disk now: `<root>/<repo>/<n>` folders carrying the ownership
    /// marker (#771).
    #[must_use]
    pub fn present(&self) -> Vec<PathBuf> {
        let Some((root, _)) = self.roots.first() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for repo in read_dirs(root) {
            for tree in read_dirs(&repo) {
                let numeric = tree
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
                if numeric && crate::hygiene::marker::read_at(&tree).is_some() {
                    out.push(tree);
                }
            }
        }
        out
    }
}

/// Real sub-folders of `dir` (no symlinks).
fn read_dirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether nothing exists at `path` (not even a dangling link). Any other reading error is not
/// "gone".
fn gone(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// `\\?\C:\x` → `C:\x` (what `canonicalize` returns on Windows).
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path,
    }
}

/// The comparison key of an absolute path: one entry per component (drive, root, names), case
/// folded on Windows. `None` for a relative path or one with `..`.
fn key(path: &Path) -> Option<Vec<String>> {
    let fold = |s: String| if cfg!(windows) { s.to_lowercase() } else { s };
    names(path).map(|names| names.into_iter().map(fold).collect())
}

/// The components of an absolute path as written; `None` for a relative path or one with `..`.
fn names(path: &Path) -> Option<Vec<String>> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(match prefix.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => format!("{}:", char::from(d)),
                _ => prefix.as_os_str().to_string_lossy().into_owned(),
            }),
            Component::RootDir => out.push(String::new()),
            Component::CurDir => {}
            Component::ParentDir => return None,
            Component::Normal(name) => out.push(name.to_string_lossy().into_owned()),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_issue_folders_below_the_root_match() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("gitoodo").join("worktrees");
        std::fs::create_dir_all(&root).unwrap();
        let scope = Scope::new(&root, "gitoodo", None).unwrap();
        let tree = scope.worktree_of(&root.join("app").join("7")).unwrap();
        assert_eq!(tree.number, 7);
        assert_eq!(
            scope
                .worktree_of(&root.join("app").join("7").join("src"))
                .unwrap()
                .number,
            7
        );
        for other in [
            root.clone(),
            root.join("app"),
            root.join("app").join("session-20261112"),
            root.join("app").join("7x"),
            tmp.path()
                .join("gitoodo")
                .join("worktrees-old")
                .join("app")
                .join("7"),
            tmp.path().join("gitoodo-worktrees").join("app").join("7"),
            tmp.path().join("app").join("7"),
            root.join("app").join("..").join("..").join("x").join("7"),
        ] {
            assert!(scope.worktree_of(&other).is_none(), "{}", other.display());
        }
        assert!(scope.worktree_of(Path::new("app/7")).is_none());
    }

    #[test]
    fn a_missing_root_or_the_home_folder_is_no_scope() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(Scope::new(&tmp.path().join("missing"), "gitoodo", None).is_none());
        assert!(Scope::new(tmp.path(), "gitoodo", Some(tmp.path())).is_none());
        assert!(Scope::new(tmp.path(), "gitoodo", Some(&tmp.path().join("home"))).is_none());
        assert!(Scope::new(tmp.path(), "", None).is_none());
        assert!(Scope::new(Path::new("/"), "gitoodo", None).is_none());
        let root = tmp.path().join("wt");
        std::fs::create_dir_all(&root).unwrap();
        assert!(Scope::new(&root, "gitoodo", Some(&tmp.path().join("home"))).is_some());
    }

    #[test]
    fn data_stays_while_the_folder_exists_or_a_lease_holds_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("wt");
        std::fs::create_dir_all(root.join("app").join("1")).unwrap();
        let scope = Scope::new(&root, "gitoodo", None)
            .unwrap()
            .keeping([root.join("app").join("2")]);
        let present = scope.worktree_of(&root.join("app").join("1")).unwrap();
        let leased = scope.worktree_of(&root.join("app").join("2")).unwrap();
        let gone = scope.worktree_of(&root.join("app").join("3")).unwrap();
        assert!(!scope.removable(&present));
        assert!(!scope.removable(&leased));
        assert!(scope.removable(&gone));
        assert!(scope.issue_branch("gitoodo/3-fix", 3));
        assert!(!scope.issue_branch("gitoodo/4-fix", 3));
        assert!(!scope.issue_branch("feature/3-fix", 3));
    }
}
