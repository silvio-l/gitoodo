//! What an orphan folder holds (#771): an issue folder below the worktree root (`<root>/<repo>/<n>`)
//! whose git link is broken, so git can no longer say what is in it. Its files are sorted here:
//! build output (`target/`, `node_modules/`, …) and system junk are never work; every other file
//! counts as saved when its content is on the remote, i.e. reachable from a remote-tracking
//! branch of the checkout the folder belonged to. A folder whose every file is saved (or that is
//! empty) can go without a word; one with files saved nowhere is saved like an ended worker's
//! worktree: [`snapshot`] commits them on a branch of that checkout, which goes out as a backup
//! branch before the folder is removed. Only a folder that cannot be saved stays for the user.

use super::marker;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Folders that only hold what a build, a package manager or a tool creates again.
pub const BUILD_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "dist",
    "build",
    ".build",
    "out",
    ".next",
    ".nuxt",
    ".output",
    ".svelte-kit",
    ".turbo",
    ".cache",
    ".parcel-cache",
    ".angular",
    ".gradle",
    ".dart_tool",
    "DerivedData",
    "Pods",
    "coverage",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".venv",
    "venv",
    ".tox",
];

/// Files a system leaves behind by itself.
const JUNK_FILES: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini"];

/// Above this many files nothing is compared; they all count as saved nowhere.
const MAX_FILES: usize = 20_000;

/// What an orphan folder holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    /// Its size on disk, build output included.
    pub bytes: u64,
    /// Files neither build output nor on the remote: work that would be lost.
    pub unsaved: u32,
}

/// The blobs reachable from each checkout's remote-tracking branches, read once per round;
/// `None` for a checkout git could not read.
pub type Pushed = HashMap<PathBuf, Option<HashSet<String>>>;

/// What the orphan folder `path` holds; `None` when it cannot be read.
#[must_use]
pub fn contents(path: &Path, pushed: &mut Pushed) -> Option<Contents> {
    let mut bytes = 0_u64;
    let mut files = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries {
            let entry = entry.ok()?;
            let at = entry.path();
            let meta = std::fs::symlink_metadata(&at).ok()?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // The broken git link itself is no work, nor is build output.
            if (dir == path && name == ".git")
                || (meta.is_dir() && BUILD_DIRS.contains(&name.as_ref()))
            {
                bytes += crate::agent::cleanup::size_of(&at);
            } else if meta.is_dir() {
                stack.push(at);
            } else if meta.file_type().is_symlink() || JUNK_FILES.contains(&name.as_ref()) {
                // A link points elsewhere: removing the folder removes only the link.
                bytes += meta.len();
            } else {
                bytes += meta.len();
                files.push(at);
            }
        }
    }
    let unsaved = if files.is_empty() {
        0
    } else {
        unsaved_files(path, &files, pushed)
    };
    Some(Contents {
        bytes,
        unsaved: u32::try_from(unsaved).unwrap_or(u32::MAX),
    })
}

/// The build output folders inside the orphan folder `path` ([`BUILD_DIRS`], never through a
/// link): what [`contents`] counts as no work and [`snapshot`] never saves. Removes nothing.
#[must_use]
pub fn build_dirs(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let at = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&at) else {
                continue;
            };
            if !meta.is_dir() {
                continue;
            }
            let name = entry.file_name();
            if BUILD_DIRS.contains(&name.to_string_lossy().as_ref()) {
                found.push(at);
            } else {
                stack.push(at);
            }
        }
    }
    found.sort();
    found
}

/// The checkout the orphan folder `path` belonged to: the one its broken git link names, else
/// the one its siblings' working worktrees belong to (`<root>/<repo>/*`, all of them the same);
/// `None` when neither tells.
///
/// A removal that a locked file stopped halfway (Windows, #1901) loses the `.git` link first
/// and leaves the rest of the folder behind: without the siblings nothing in it could be shown
/// to be on the remote, and the folder, its build output included, stayed for the person for
/// good.
#[must_use]
pub fn checkout(path: &Path) -> Option<PathBuf> {
    marker::git_dir(path)
        .and_then(|dir| marker::checkout_of(&dir))
        .filter(|c| c.join(".git").exists())
        .or_else(|| sibling_checkout(path))
}

/// The one checkout the working worktrees next to `path` belong to; `None` without such a
/// worktree or when they belong to more than one.
fn sibling_checkout(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let mut found: Option<PathBuf> = None;
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        let at = entry.path();
        if at == path || !at.is_dir() {
            continue;
        }
        let Some(checkout) = marker::git_dir(&at)
            .filter(|dir| dir.join("HEAD").exists())
            .and_then(|dir| marker::checkout_of(&dir))
            .filter(|c| c.join(".git").exists())
        else {
            continue;
        };
        match &found {
            Some(known) if *known != checkout => return None,
            Some(_) => {}
            None => found = Some(checkout),
        }
    }
    found
}

/// How many of `files` are on no remote branch of the folder's checkout (all of them without a
/// readable checkout).
fn unsaved_files(path: &Path, files: &[PathBuf], pushed: &mut Pushed) -> usize {
    let Some(checkout) = checkout(path) else {
        return files.len();
    };
    if files.len() > MAX_FILES {
        return files.len();
    }
    let Some(reachable) = pushed
        .entry(checkout.clone())
        .or_insert_with(|| remote_blobs(&checkout))
        .as_ref()
    else {
        return files.len();
    };
    let Some(hashes) = hashes(&checkout, files) else {
        return files.len();
    };
    hashes.iter().filter(|h| !reachable.contains(*h)).count()
}

fn git_command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    command
        .arg("-C")
        .arg(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

/// Every object reachable from the remote-tracking branches of `checkout`.
fn remote_blobs(checkout: &Path) -> Option<HashSet<String>> {
    let out = git_command(checkout)
        .args(["rev-list", "--objects", "--remotes"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
            .collect(),
    )
}

/// The blob id of each of `files` as `checkout` would store it, in order; `None` when git fails
/// or a path cannot be passed on a line.
fn hashes(checkout: &Path, files: &[PathBuf]) -> Option<Vec<String>> {
    let mut input = String::new();
    for file in files {
        let text = file.to_str()?;
        if text.contains('\n') {
            return None;
        }
        input.push_str(text);
        input.push('\n');
    }
    let mut child = git_command(checkout)
        .args(["hash-object", "--no-filters", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_owned())
        .collect();
    (lines.len() == files.len()).then_some(lines)
}

/// Commits what the orphan folder `path` holds (build output and system junk left out, ignored
/// files kept: they are the user's too) on top of `base` as `branch` of `checkout`, with a
/// Gitoodo author and through a scratch index: the checkout's own index, working tree and
/// current branch stay as they are. Without `base` the commit has no parent.
///
/// # Errors
/// Git fails or the scratch index cannot be made.
pub(super) fn snapshot(
    path: &Path,
    checkout: &Path,
    base: &str,
    branch: &str,
) -> Result<(), String> {
    let scratch = super::temp::scratch("orphan")
        .map_err(|e| format!("cannot create a scratch folder: {e}"))?;
    let index = scratch.path().join("index");
    let git_dir = if checkout.join(".git").is_dir() {
        checkout.join(".git")
    } else {
        checkout.to_path_buf()
    };
    let run = |args: &[&str]| -> Result<String, String> {
        let mut command = Command::new("git");
        crate::token_git::drop_tokens(&mut command);
        let out = command
            .current_dir(path)
            .arg("--git-dir")
            .arg(&git_dir)
            .arg("--work-tree")
            .arg(path)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_INDEX_FILE", &index)
            .env("GIT_AUTHOR_NAME", "Gitoodo")
            .env("GIT_AUTHOR_EMAIL", "gitoodo@localhost")
            .env("GIT_COMMITTER_NAME", "Gitoodo")
            .env("GIT_COMMITTER_EMAIL", "gitoodo@localhost")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        } else {
            Err(format!(
                "git {} failed in {}: {}",
                args.first().copied().unwrap_or_default(),
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    };
    let parent = [
        format!("refs/remotes/origin/{base}^{{commit}}"),
        format!("refs/heads/{base}^{{commit}}"),
    ]
    .iter()
    .find_map(|r| run(&["rev-parse", "--verify", "--quiet", r]).ok());
    match &parent {
        Some(sha) => run(&["read-tree", sha])?,
        None => run(&["read-tree", "--empty"])?,
    };
    let mut add = vec![
        "add".to_owned(),
        "--all".into(),
        "--force".into(),
        "--".into(),
        ".".into(),
    ];
    add.extend(
        BUILD_DIRS
            .iter()
            .map(|d| format!(":(exclude,glob)**/{d}/**")),
    );
    add.extend(JUNK_FILES.iter().map(|f| format!(":(exclude,glob)**/{f}")));
    run(&add.iter().map(String::as_str).collect::<Vec<_>>())?;
    let tree = run(&["write-tree"])?;
    let message = "gitoodo: files of an orphaned folder kept as a backup";
    let commit = match &parent {
        Some(sha) => run(&[
            "commit-tree",
            "--no-gpg-sign",
            &tree,
            "-p",
            sha,
            "-m",
            message,
        ])?,
        None => run(&["commit-tree", "--no-gpg-sign", &tree, "-m", message])?,
    };
    run(&["update-ref", &format!("refs/heads/{branch}"), &commit]).map(drop)
}

/// The repository folder and issue number of an orphan at `<root>/<repo>/<n>`, for people.
#[must_use]
pub fn repo_and_number(path: &Path) -> Option<(String, u64)> {
    let number = path.file_name()?.to_str()?.parse().ok()?;
    let repo = path.parent()?.file_name()?.to_str()?.to_owned();
    Some((repo, number))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    #[test]
    fn empty_and_build_output_only_hold_nothing_but_take_space() {
        let dir = tempfile::tempdir().unwrap();
        let orphan = dir.path().join("app/7");
        std::fs::create_dir_all(orphan.join("target/debug")).unwrap();
        std::fs::create_dir_all(orphan.join("web/node_modules/x")).unwrap();
        std::fs::write(orphan.join("target/debug/bin"), vec![0_u8; 1000]).unwrap();
        std::fs::write(orphan.join("web/node_modules/x/i.js"), "x").unwrap();
        std::fs::write(orphan.join(".DS_Store"), "x").unwrap();
        std::fs::write(orphan.join(".git"), "gitdir: /nowhere/.git/worktrees/7\n").unwrap();
        let c = contents(&orphan, &mut Pushed::new()).unwrap();
        assert_eq!(c.unsaved, 0);
        assert!(c.bytes >= 1002, "{c:?}");
        let empty = dir.path().join("app/8");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(
            contents(&empty, &mut Pushed::new()).unwrap(),
            Contents::default()
        );
        assert!(contents(&dir.path().join("app/9"), &mut Pushed::new()).is_none());
        assert_eq!(
            repo_and_number(&orphan),
            Some(("app".to_owned(), 7)),
            "named by its folders"
        );
    }

    #[test]
    fn files_count_as_saved_only_when_their_content_is_on_the_remote() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin.git");
        let user = dir.path().join("user");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "--bare"]);
        std::fs::create_dir_all(&user).unwrap();
        git(&user, &["init", "-q"]);
        std::fs::write(user.join("main.rs"), "fn main() {}\n").unwrap();
        git(&user, &["add", "."]);
        git(&user, &["commit", "-q", "-m", "one"]);
        git(
            &user,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        git(&user, &["push", "-q", "origin", "HEAD:main"]);
        git(&user, &["fetch", "-q", "origin"]);
        // A committed but unpushed file is no backup either.
        std::fs::write(user.join("local.rs"), "// only here\n").unwrap();
        git(&user, &["add", "."]);
        git(&user, &["commit", "-q", "-m", "two"]);

        let orphan = dir.path().join("root/app/7");
        std::fs::create_dir_all(orphan.join("src")).unwrap();
        let link = format!("gitdir: {}/.git/worktrees/7\n", user.display());
        std::fs::write(orphan.join(".git"), link).unwrap();
        std::fs::write(orphan.join("src/main.rs"), "fn main() {}\n").unwrap();
        let mut pushed = Pushed::new();
        assert_eq!(contents(&orphan, &mut pushed).unwrap().unsaved, 0);
        std::fs::write(orphan.join("src/local.rs"), "// only here\n").unwrap();
        std::fs::write(orphan.join("notes.md"), "new\n").unwrap();
        assert_eq!(contents(&orphan, &mut pushed).unwrap().unsaved, 2);

        // Without a readable checkout nothing can be shown to be saved.
        std::fs::write(orphan.join(".git"), "gitdir: /nowhere/.git/worktrees/7\n").unwrap();
        assert_eq!(contents(&orphan, &mut Pushed::new()).unwrap().unsaved, 3);
    }

    /// #1901: a removal stopped halfway by a locked file took the `.git` link and left the rest.
    /// A working worktree next to it names the checkout, so files on the remote count as saved
    /// and the folder can go (or be backed up) instead of staying for the person for good.
    #[test]
    fn a_folder_without_its_git_link_belongs_to_the_checkout_of_its_siblings() {
        let dir = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(dir.path()).unwrap();
        let origin = dir.join("origin.git");
        let user = dir.join("user");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "--bare"]);
        std::fs::create_dir_all(&user).unwrap();
        git(&user, &["init", "-q"]);
        std::fs::write(user.join("main.rs"), "fn main() {}\n").unwrap();
        git(&user, &["add", "."]);
        git(&user, &["commit", "-q", "-m", "one"]);
        git(
            &user,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        git(&user, &["push", "-q", "origin", "HEAD:main"]);
        git(&user, &["fetch", "-q", "origin"]);

        let orphan = dir.join("root/app/7");
        std::fs::create_dir_all(orphan.join("src")).unwrap();
        std::fs::create_dir_all(orphan.join("target/debug")).unwrap();
        std::fs::write(orphan.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(orphan.join("target/debug/app"), vec![0_u8; 64]).unwrap();
        // Alone it cannot be told apart from the person's work.
        assert_eq!(checkout(&orphan), None);
        assert_eq!(contents(&orphan, &mut Pushed::new()).unwrap().unsaved, 1);

        let sibling = dir.join("root/app/8");
        git(
            &user,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "w8",
                &sibling.to_string_lossy(),
            ],
        );
        assert_eq!(checkout(&orphan), Some(user.clone()));
        let mut pushed = Pushed::new();
        assert_eq!(contents(&orphan, &mut pushed).unwrap().unsaved, 0);
        std::fs::write(orphan.join("notes.md"), "new\n").unwrap();
        assert_eq!(contents(&orphan, &mut pushed).unwrap().unsaved, 1);

        // Siblings of two checkouts: none is guessed.
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["init", "-q"]);
        std::fs::write(other.join("x"), "x").unwrap();
        git(&other, &["add", "."]);
        git(&other, &["commit", "-q", "-m", "x"]);
        git(
            &other,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "w9",
                &dir.join("root/app/9").to_string_lossy(),
            ],
        );
        assert_eq!(checkout(&orphan), None);
    }
}
