//! A repository renamed on the forge is renamed on this machine too (#2524), so the forge, the
//! working copy and Gitoodo always use the same name.
//!
//! * `origin` of the working copy is pointed at the new name at once. Gitoodo finds the copy by
//!   `origin` ([`crate::repo_clone::resolve`]), so this keeps it from cloning the repository anew.
//! * The folder of the working copy and every folder of its linked worktrees named after the
//!   repository (`<old>` or `<old>-…`, e.g. `<worktree_root>/<old>/<n>`) get the new name, then
//!   `git worktree repair` reconnects the worktrees. A copy in `<clone_root>/<owner>/<repo>` moves
//!   to the new owner's folder too.
//! * Folders are moved only while no process works in them (its current folder is inside);
//!   otherwise the move waits ([`Outcome::Busy`]) and is tried again with the next listing. A
//!   target that exists already is left alone, so nothing is ever overwritten.

use crate::repo_clone::{clone_dir, same_repo};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What [`sync`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Everything carries the new name; `copy` is where the working copy is now.
    Done {
        copy: PathBuf,
        moved: Vec<(PathBuf, PathBuf)>,
    },
    /// A process works in one of the folders; `origin` is updated, the folders wait. `folders`
    /// are the ones that wait for it (their current paths), so the app can name what holds them.
    Busy { folders: Vec<PathBuf> },
}

/// The short name of a full name (`owner/name` → `name`).
fn short(full_name: &str) -> &str {
    full_name.rsplit('/').next().unwrap_or(full_name)
}

/// `remote` with `old` replaced by `new` at its end (https or ssh, with or without `.git`);
/// `None` when it does not end in `old`.
#[must_use]
pub fn renamed_url(remote: &str, old: &str, new: &str) -> Option<String> {
    let (body, git) = remote
        .strip_suffix(".git")
        .map_or((remote, ""), |body| (body, ".git"));
    let body = body.trim_end_matches('/');
    let cut = body.len().checked_sub(old.len())?;
    if !body.is_char_boundary(cut) || !body[cut..].eq_ignore_ascii_case(old) {
        return None;
    }
    let before = &body[..cut];
    (before.ends_with('/') || before.ends_with(':')).then(|| format!("{before}{new}{git}"))
}

/// The new name of a folder named after the repository (`old` or `old-…`).
#[must_use]
pub fn renamed_folder(name: &str, old: &str, new: &str) -> Option<String> {
    if name == old {
        return Some(new.to_owned());
    }
    name.strip_prefix(old)
        .filter(|rest| rest.starts_with('-'))
        .map(|rest| format!("{new}{rest}"))
}

/// The folder of the worktree at `path` named after the repository and its new path: the worktree
/// folder itself or one of the two above it (`<root>/<old>/<n>`, `<root>/<old>/feat/x`), the
/// highest that matches. Folders further up are never taken for the repository's own.
#[must_use]
pub fn folder_move(path: &Path, old: &str, new: &str) -> Option<(PathBuf, PathBuf)> {
    path.ancestors()
        .take(3)
        .filter_map(|dir| {
            let name = dir.file_name()?.to_string_lossy();
            renamed_folder(&name, old, new)
                .map(|next| (dir.to_path_buf(), dir.with_file_name(next)))
        })
        .last()
}

/// `path` after `moves` (the first move it lies in).
#[must_use]
pub fn moved(path: &Path, moves: &[(PathBuf, PathBuf)]) -> PathBuf {
    moves
        .iter()
        .find_map(|(from, to)| path.strip_prefix(from).ok().map(|rest| to.join(rest)))
        .unwrap_or_else(|| path.to_path_buf())
}

/// The folders to move for a working copy at `copy` with the linked worktrees `linked`: the copy
/// (to `new_clone_dir` when it sits at `old_clone_dir`, else beside itself) and the folders of the
/// worktrees named after the repository. Moves inside another move, of missing folders and onto
/// existing targets are left out.
#[must_use]
pub fn plan(
    copy: &Path,
    linked: &[PathBuf],
    (old_clone_dir, new_clone_dir): (&Path, &Path),
    old: &str,
    new: &str,
) -> Vec<(PathBuf, PathBuf)> {
    let (old, new) = (short(old), short(new));
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let main = if copy == old_clone_dir && old_clone_dir != new_clone_dir {
        Some((copy.to_path_buf(), new_clone_dir.to_path_buf()))
    } else {
        copy.file_name()
            .and_then(|name| renamed_folder(&name.to_string_lossy(), old, new))
            .map(|name| (copy.to_path_buf(), copy.with_file_name(name)))
    };
    moves.extend(main);
    for path in linked {
        if moves.iter().any(|(from, _)| path.starts_with(from)) {
            continue;
        }
        if let Some(step) = folder_move(path, old, new)
            && !moves.iter().any(|(from, _)| *from == step.0)
        {
            moves.push(step);
        }
    }
    moves.retain(|(from, to)| from.is_dir() && !to.exists());
    moves
}

/// The current folders of the running processes, where the system tells them cheaply (Linux
/// `/proc`, macOS `lsof`); `None` elsewhere, where a folder in use fails to move instead.
#[must_use]
pub fn process_folders() -> Option<Vec<PathBuf>> {
    if cfg!(target_os = "linux") {
        let entries = std::fs::read_dir("/proc").ok()?;
        return Some(
            entries
                .flatten()
                .filter_map(|e| std::fs::read_link(e.path().join("cwd")).ok())
                .collect(),
        );
    }
    if cfg!(target_os = "macos") {
        let out = Command::new("lsof")
            .args(["-a", "-d", "cwd", "-Fn"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        return Some(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|line| line.strip_prefix('n'))
                .map(PathBuf::from)
                .collect(),
        );
    }
    None
}

/// The folders of `moves` that one of `folders` (current folders of processes) lies in.
#[must_use]
pub fn busy(moves: &[(PathBuf, PathBuf)], folders: &[PathBuf]) -> Vec<PathBuf> {
    moves
        .iter()
        .filter(|(from, _)| folders.iter().any(|folder| folder.starts_with(from)))
        .map(|(from, _)| from.clone())
        .collect()
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The linked worktrees of the repository at `copy` (not the copy itself).
fn linked_worktrees(copy: &Path) -> Vec<PathBuf> {
    git(copy, &["worktree", "list", "--porcelain"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .filter(|path| path != copy)
        .collect()
}

/// Brings the working copy at `copy` of the repository renamed from `old` to `new` on the server
/// `base_url` in line (see the module). `clone_root` is the configured clone folder, `home` the
/// home folder. Blocking: runs `git`.
#[must_use]
pub fn sync(
    copy: &Path,
    base_url: &str,
    (old, new): (&str, &str),
    clone_root: &str,
    home: &Path,
) -> Outcome {
    if let Some(origin) = git(copy, &["remote", "get-url", "origin"])
        && same_repo(&origin, base_url, old)
        && let Some(url) = renamed_url(&origin, old, new)
        && git(copy, &["remote", "set-url", "origin", &url]).is_some()
    {
        tracing::info!(event = "repo_rename_origin", component = "sync", from = %old, to = %new, "pointed origin at the renamed repository");
    }
    let linked = linked_worktrees(copy);
    let clone_dirs = (
        clone_dir(clone_root, home, old),
        clone_dir(clone_root, home, new),
    );
    let mut moves = plan(copy, &linked, (&clone_dirs.0, &clone_dirs.1), old, new);
    // Never the home folder or a folder above it.
    moves.retain(|(from, _)| !home.starts_with(from));
    if moves.is_empty() {
        return Outcome::Done {
            copy: copy.to_path_buf(),
            moved: Vec::new(),
        };
    }
    let held = process_folders().map_or_else(Vec::new, |folders| busy(&moves, &folders));
    if !held.is_empty() {
        return Outcome::Busy { folders: held };
    }
    let mut done = Vec::new();
    for (from, to) in &moves {
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(from, to).is_err() {
            break;
        }
        done.push((from.clone(), to.clone()));
    }
    let copy_now = moved(copy, &done);
    let linked_now: Vec<String> = linked
        .iter()
        .map(|path| moved(path, &done).to_string_lossy().into_owned())
        .collect();
    let mut args = vec!["worktree", "repair"];
    args.extend(linked_now.iter().map(String::as_str));
    let _ = git(&copy_now, &args);
    if done.len() < moves.len() {
        // A folder could not be moved (in use on a system without the process check): the rest
        // waits for the next try; what moved is connected already.
        return Outcome::Busy {
            folders: moves[done.len()..]
                .iter()
                .map(|(from, _)| moved(from, &done))
                .collect(),
        };
    }
    Outcome::Done {
        copy: copy_now,
        moved: done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_follows_the_rename_over_every_protocol() {
        let r = |url| renamed_url(url, "o/old", "o/new");
        assert_eq!(
            r("http://h:3300/o/old.git").as_deref(),
            Some("http://h:3300/o/new.git")
        );
        assert_eq!(r("https://h/o/old").as_deref(), Some("https://h/o/new"));
        assert_eq!(r("git@h:o/old.git").as_deref(), Some("git@h:o/new.git"));
        assert_eq!(r("https://h/o/Old/").as_deref(), Some("https://h/o/new"));
        assert_eq!(r("https://h/x/o/older.git"), None);
        assert_eq!(
            renamed_url("https://h/o/old.git", "o/old", "p/new").as_deref(),
            Some("https://h/p/new.git")
        );
    }

    #[test]
    fn folders_named_after_the_repository_are_renamed() {
        assert_eq!(renamed_folder("old", "old", "new").as_deref(), Some("new"));
        assert_eq!(
            renamed_folder("old-wt-fix", "old", "new").as_deref(),
            Some("new-wt-fix")
        );
        assert_eq!(renamed_folder("older", "old", "new"), None);
        assert_eq!(
            folder_move(Path::new("/w/o/old/feat/old-x"), "old", "new"),
            Some((PathBuf::from("/w/o/old"), PathBuf::from("/w/o/new")))
        );
        assert_eq!(
            folder_move(Path::new("/old/a/b/c"), "old", "new"),
            None,
            "a folder far above the worktree is not the repository's"
        );
    }

    fn mkdirs(root: &Path, dirs: &[&str]) {
        for dir in dirs {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
    }

    #[test]
    fn the_plan_moves_the_copy_and_the_worktree_folders_but_never_onto_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        mkdirs(
            root,
            &[
                "repos/o/old",
                "repos/o/old-wt-fix",
                "wt/old/4",
                "wt/old/pr-7",
                "other/o/old/feat/x",
                "other/o/new",
            ],
        );
        let copy = root.join("repos/o/old");
        let linked = [
            root.join("repos/o/old-wt-fix"),
            root.join("wt/old/4"),
            root.join("wt/old/pr-7"),
            root.join("other/o/old/feat/x"),
        ];
        let clone = (root.join("repos/o/old"), root.join("repos/o/new"));
        let moves = plan(&copy, &linked, (&clone.0, &clone.1), "o/old", "o/new");
        assert_eq!(
            moves,
            [
                (root.join("repos/o/old"), root.join("repos/o/new")),
                (
                    root.join("repos/o/old-wt-fix"),
                    root.join("repos/o/new-wt-fix")
                ),
                (root.join("wt/old"), root.join("wt/new")),
            ],
            "other/o/new exists, so other/o/old stays"
        );
        assert_eq!(moved(&root.join("wt/old/4"), &moves), root.join("wt/new/4"));
    }

    #[test]
    fn a_copy_in_the_clone_folder_moves_to_the_new_owner() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        mkdirs(root, &["repos/o/old"]);
        let copy = root.join("repos/o/old");
        let clone = (root.join("repos/o/old"), root.join("repos/p/new"));
        assert_eq!(
            plan(&copy, &[], (&clone.0, &clone.1), "o/old", "p/new"),
            [(copy.clone(), root.join("repos/p/new"))]
        );
    }

    #[test]
    fn a_process_inside_a_folder_holds_the_move_back() {
        let moves = [
            (PathBuf::from("/r/o/old"), PathBuf::from("/r/o/new")),
            (PathBuf::from("/w/old"), PathBuf::from("/w/new")),
        ];
        assert_eq!(
            busy(&moves, &[PathBuf::from("/w/old/3")]),
            [PathBuf::from("/w/old")]
        );
        assert!(busy(&moves, &[PathBuf::from("/r/o/older")]).is_empty());
    }

    #[test]
    fn a_renamed_working_copy_with_worktrees_is_moved_and_reconnected() {
        let tmp = tempfile::tempdir().unwrap();
        // Resolve aliases such as /var on macOS. On Windows, keep the original temp path:
        // `git worktree add` rejects a target starting with the canonicalized `\\?\` prefix.
        let root = if cfg!(windows) {
            tmp.path().to_path_buf()
        } else {
            tmp.path().canonicalize().unwrap()
        };
        let copy = root.join("repos/o/old");
        std::fs::create_dir_all(&copy).unwrap();
        let run = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git -C {dir:?} {args:?} failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&copy, &["init", "-q", "-b", "main"]);
        run(
            &copy,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        );
        run(
            &copy,
            &["remote", "add", "origin", "http://h:3300/o/old.git"],
        );
        let worktree = root.join("wt/old/4");
        run(
            &copy,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "w",
                &worktree.to_string_lossy(),
            ],
        );
        let home = root.clone();
        let outcome = sync(
            &copy,
            "http://h:3300",
            ("o/old", "o/new"),
            &root.join("repos").to_string_lossy(),
            &home,
        );
        let new_copy = root.join("repos/o/new");
        let Outcome::Done { copy: now, .. } = outcome else {
            panic!("not done: {outcome:?}");
        };
        assert_eq!(now, new_copy);
        assert_eq!(
            git(&new_copy, &["remote", "get-url", "origin"]).as_deref(),
            Some("http://h:3300/o/new.git")
        );
        let new_worktree = root.join("wt/new/4");
        assert_eq!(
            git(&new_worktree, &["rev-parse", "--abbrev-ref", "HEAD"]).as_deref(),
            Some("w"),
            "the worktree reaches its repository again"
        );
        assert_eq!(linked_worktrees(&new_copy), [new_worktree]);
    }
}
