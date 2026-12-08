//! Finds Gitoodo's worktrees and branches (#771). Read-only: runs `git worktree list`,
//! `for-each-ref`, `status`, `rev-list` and `merge-base`/`merge-tree`, never anything that
//! changes refs, the index or files of a checkout.

use super::{git, is_issue_branch, marker};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Short branch name (`gitoodo/7-x`); `None` when detached or bare.
    pub branch: Option<String>,
    /// Registered, but the folder is gone (`git worktree prune` would drop it).
    pub prunable: bool,
    pub locked: bool,
}

/// Parses `git worktree list --porcelain`; the first entry is the main checkout.
#[must_use]
pub fn parse_worktrees(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut current: Option<Entry> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                out.push(entry);
            }
            current = Some(Entry {
                path: PathBuf::from(path),
                branch: None,
                prunable: false,
                locked: false,
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(name) = line.strip_prefix("branch ") {
                entry.branch = Some(name.strip_prefix("refs/heads/").unwrap_or(name).to_owned());
            } else if line.starts_with("prunable") {
                entry.prunable = true;
            } else if line.starts_with("locked") {
                entry.locked = true;
            }
        }
    }
    if let Some(entry) = current {
        out.push(entry);
    }
    out
}

/// What decides whether removing would lose work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Facts {
    /// Uncommitted or untracked (not ignored) files in the worktree.
    pub dirty: bool,
    /// Commits of the branch on neither `origin/<base>` nor any `origin/*` branch.
    pub unique_commits: u32,
    /// Everything the branch changes is already in `origin/<base>` (also after a squash or
    /// rebase merge): merging it would change nothing.
    pub content_merged: bool,
    /// The branch holds work of its own (#1813): commits of its own, or a commit made on it or
    /// taken over from elsewhere that its reflog records. A branch only cut from the base and
    /// never committed to is an ancestor of the base as well, yet it is fresh, not merged.
    /// Absent from older satellites, and unknown without a reflog: `false`, so nothing is
    /// removed as merged on a guess.
    #[serde(default)]
    pub own_commits: bool,
    /// The facts could be read; unknown facts always count as work that could be lost.
    pub known: bool,
}

impl Facts {
    /// The branch's own work is in the base (#1813): its content is merged and it had work of
    /// its own to merge. A fresh branch without a commit is never merged.
    #[must_use]
    pub const fn merged(&self) -> bool {
        self.known && self.content_merged && self.own_commits
    }

    /// Removing would lose something: uncommitted files, or commits that are neither on the
    /// remote nor merged in content. Unknown facts count as loss.
    #[must_use]
    pub const fn would_lose_work(&self) -> bool {
        !self.known || self.dirty || (self.unique_commits > 0 && !self.content_merged)
    }
}

/// One worktree or branch of Gitoodo's.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    /// The checkout (clone or the user's own) the worktree or branch belongs to; for an orphan
    /// folder the one its broken git link names, the folder itself when there is none.
    pub checkout: PathBuf,
    /// `None`: a branch without a worktree.
    pub path: Option<PathBuf>,
    pub branch: Option<String>,
    pub marker: Option<marker::Marker>,
    /// Registered in the checkout, but the folder is gone.
    pub missing: bool,
    /// A folder below the worktree root that no checkout knows (its git link is broken).
    pub orphan: bool,
    /// What an orphan folder holds; `None` for anything else, a folder that could not be read,
    /// and from older satellites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<super::orphan::Contents>,
    pub facts: Facts,
}

impl Found {
    /// A stable id for the app's actions: the worktree path, or `<checkout>#<branch>`.
    #[must_use]
    pub fn id(&self) -> String {
        match &self.path {
            Some(path) => path.display().to_string(),
            None => format!(
                "{}#{}",
                self.checkout.display(),
                self.branch.as_deref().unwrap_or_default()
            ),
        }
    }
}

/// Canonical form for comparisons (`/var` vs `/private/var`); the path itself when it is gone.
#[must_use]
pub fn canon(path: &Path) -> PathBuf {
    // A missing tail (a pruned worktree folder, its gone repository folder) is put back below
    // the nearest folder that exists, so a gone path compares like the existing root: on Windows
    // both carry the same `\\?\` prefix (#1682).
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return missing.iter().rev().fold(real, |p, name| p.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `path` lies strictly below `root` (both canonical).
#[must_use]
pub fn below(path: &Path, root: &Path) -> bool {
    let (path, root) = (canon(path), canon(root));
    path != root && path.starts_with(&root)
}

/// What the scan needs to know.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    /// The worktree root (expanded).
    pub root: &'a Path,
    /// Branch prefix (`gitoodo`).
    pub prefix: &'a str,
    /// The target branch of each checkout (canonical path), as determined for its repository
    /// ([`crate::repo_branches`], #2712).
    pub bases: &'a BTreeMap<PathBuf, String>,
}

impl Options<'_> {
    /// The branch `checkout`'s work is measured against: the one determined for its repository,
    /// else what the clone itself records as the remote's default branch (`origin/HEAD`), else
    /// none (empty): without a target nothing counts as merged, so nothing is removed.
    #[must_use]
    pub fn base_of(&self, checkout: &Path) -> String {
        self.bases
            .get(&canon(checkout))
            .cloned()
            .or_else(|| local_default(checkout))
            .unwrap_or_default()
    }
}

/// The default branch the clone records for its remote (`refs/remotes/<remote>/HEAD`).
#[must_use]
pub fn local_default(checkout: &Path) -> Option<String> {
    let remotes = git(checkout, &["remote"]).ok()?;
    remotes
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .find_map(|remote| {
            let head = git(
                checkout,
                &[
                    "symbolic-ref",
                    "--short",
                    &format!("refs/remotes/{remote}/HEAD"),
                ],
            )
            .ok()?;
            head.trim()
                .strip_prefix(&format!("{remote}/"))
                .filter(|b| !b.is_empty())
                .map(str::to_owned)
        })
}

/// The worktree admin folders of `checkout` by the worktree path they point to.
fn admin_dirs(checkout: &Path) -> HashMap<PathBuf, PathBuf> {
    let Ok(common) = git(checkout, &["rev-parse", "--git-common-dir"]) else {
        return HashMap::new();
    };
    let common = Path::new(common.trim());
    let common = if common.is_absolute() {
        common.to_path_buf()
    } else {
        checkout.join(common)
    };
    let Ok(dirs) = std::fs::read_dir(common.join("worktrees")) else {
        return HashMap::new();
    };
    dirs.flatten()
        .filter_map(|d| {
            let link = std::fs::read_to_string(d.path().join("gitdir")).ok()?;
            let dot_git = PathBuf::from(link.trim());
            let worktree = dot_git.parent()?.to_path_buf();
            Some((canon(&worktree), d.path()))
        })
        .collect()
}

/// Whether a worktree entry is Gitoodo's: it carries the marker, or it sits below the root on an
/// issue branch (from before the marker).
#[must_use]
pub fn is_ours(entry: &Entry, has_marker: bool, opts: &Options<'_>) -> bool {
    if has_marker {
        return true;
    }
    entry
        .branch
        .as_deref()
        .is_some_and(|b| is_issue_branch(b, opts.prefix))
        && below(&entry.path, opts.root)
}

/// Gitoodo's worktrees and branches in `checkout`, with their facts. The main checkout and
/// foreign worktrees are left out; so are user branches.
///
/// # Errors
/// `checkout` is no git repository.
pub fn scan_checkout(checkout: &Path, opts: &Options<'_>) -> Result<Vec<Found>, String> {
    let text = git(checkout, &["worktree", "list", "--porcelain"])?;
    let entries = parse_worktrees(&text);
    let admins = admin_dirs(checkout);
    let mut checked_out = BTreeSet::new();
    let mut out = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if let Some(b) = &entry.branch {
            checked_out.insert(b.clone());
        }
        if i == 0 {
            continue;
        }
        let admin = admins.get(&canon(&entry.path));
        let found_marker = admin.and_then(|a| marker::read(a));
        if !is_ours(entry, found_marker.is_some(), opts) {
            continue;
        }
        let missing = entry.prunable || !entry.path.exists();
        let facts = facts(
            checkout,
            (!missing).then_some(entry.path.as_path()),
            entry.branch.as_deref(),
            &opts.base_of(checkout),
        );
        out.push(Found {
            checkout: checkout.to_path_buf(),
            path: Some(entry.path.clone()),
            branch: entry.branch.clone(),
            marker: found_marker,
            missing,
            orphan: false,
            contents: None,
            facts,
        });
    }
    let pattern = format!("refs/heads/{}/", opts.prefix);
    let refs = git(
        checkout,
        &["for-each-ref", "--format=%(refname:short)", &pattern],
    )?;
    for branch in refs.lines().map(str::trim).filter(|b| !b.is_empty()) {
        if checked_out.contains(branch) || !is_issue_branch(branch, opts.prefix) {
            continue;
        }
        out.push(Found {
            checkout: checkout.to_path_buf(),
            path: None,
            branch: Some(branch.to_owned()),
            marker: None,
            missing: false,
            orphan: false,
            contents: None,
            facts: facts(checkout, None, Some(branch), &opts.base_of(checkout)),
        });
    }
    Ok(out)
}

/// Facts of a worktree (`path`) or a branch. Unknown pieces leave `known` false.
#[must_use]
pub fn facts(checkout: &Path, path: Option<&Path>, branch: Option<&str>, base: &str) -> Facts {
    let mut facts = Facts {
        known: true,
        ..Facts::default()
    };
    if let Some(path) = path {
        match git(path, &["status", "--porcelain", "--untracked-files=normal"]) {
            Ok(text) => facts.dirty = !text.trim().is_empty(),
            Err(_) => facts.known = false,
        }
    }
    let Some(branch) = branch else {
        // Detached: commits cannot be told apart from the base without a branch.
        facts.known = false;
        return facts;
    };
    let remote = remote_of(checkout, base);
    let upstream = format!("{remote}/{base}");
    let reference = format!("refs/heads/{branch}");
    match git(
        checkout,
        &[
            "rev-list",
            "--count",
            &reference,
            "--not",
            &upstream,
            &format!("--remotes={remote}"),
        ],
    ) {
        Ok(text) => facts.unique_commits = text.trim().parse().unwrap_or(u32::MAX),
        Err(_) => facts.known = false,
    }
    facts.content_merged = content_merged(checkout, &reference, &upstream);
    facts.own_commits = facts.unique_commits > 0 || worked_on(checkout, &reference, &remote, base);
    facts
}

/// The remote `base` is measured against: `origin` when it holds the branch (Gitoodo's own fetch
/// writes `origin/<base>`), else the one remote that does (a clone whose remote was renamed),
/// else `origin`.
#[must_use]
pub fn remote_of(checkout: &Path, base: &str) -> String {
    let has = |remote: &str| {
        git(
            checkout,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/remotes/{remote}/{base}"),
            ],
        )
        .is_ok()
    };
    if has("origin") {
        return "origin".to_owned();
    }
    git(checkout, &["remote"])
        .ok()
        .and_then(|list| {
            list.lines()
                .map(str::trim)
                .find(|r| !r.is_empty() && has(r))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "origin".to_owned())
}

/// The reflog of `reference` shows work of its own (#1813): a commit, merge, cherry-pick or
/// revert made on it, or a start elsewhere than the base (taken over from the forge's branch).
/// A branch cut from `origin/<base>` (or `<base>`) and only moved along the base since is
/// fresh. No reflog: unknown, `false`.
fn worked_on(checkout: &Path, reference: &str, remote: &str, base: &str) -> bool {
    let Ok(log) = git(
        checkout,
        &["reflog", "show", "--format=%gs", reference, "--"],
    ) else {
        return false;
    };
    let entries: Vec<&str> = log.lines().map(str::trim).collect();
    let Some((created, later)) = entries.split_last() else {
        return false;
    };
    let from_base = [format!("{remote}/{base}"), base.to_owned()]
        .iter()
        .any(|b| *created == format!("branch: Created from {b}"));
    !from_base || later.iter().any(|entry| own_entry(entry))
}

/// A reflog entry that records work made on the branch; a fast-forward along the base is none.
fn own_entry(entry: &str) -> bool {
    let made = ["commit", "cherry-pick", "revert", "am"]
        .iter()
        .any(|w| entry.starts_with(&format!("{w}:")) || entry.starts_with(&format!("{w} (")));
    made || (entry.starts_with("merge ") && !entry.ends_with("Fast-forward"))
}

/// Merging `branch` into `upstream` would change nothing: it is an ancestor, or a three-way merge
/// gives exactly the upstream tree (squash and rebase merges). Needs git 2.38 for the second
/// check; older git answers `false` (keep and report).
#[must_use]
pub fn content_merged(checkout: &Path, branch: &str, upstream: &str) -> bool {
    if git(checkout, &["merge-base", "--is-ancestor", branch, upstream]).is_ok() {
        return true;
    }
    let Ok(base_tree) = git(checkout, &["rev-parse", &format!("{upstream}^{{tree}}")]) else {
        return false;
    };
    git(checkout, &["merge-tree", "--write-tree", upstream, branch])
        .ok()
        .and_then(|out| out.lines().next().map(|l| l.trim().to_owned()))
        .is_some_and(|tree| tree == base_tree.trim())
}

/// Rechecks the worktree after a forge lookup. A squash merge can be confirmed even while
/// the tracking base is stale if the pull records this branch, base and exact local tip.
#[must_use]
pub fn facts_with_pulls(
    checkout: &Path,
    path: Option<&Path>,
    branch: &str,
    base: &str,
    pulls: &[crate::forge::branches::BranchPull],
) -> Facts {
    let mut result = facts(checkout, path, Some(branch), base);
    let reference = format!("refs/heads/{branch}");
    if let Some(path) = path
        && !git(path, &["symbolic-ref", "--quiet", "HEAD"])
            .is_ok_and(|name| name.trim() == reference)
    {
        result.known = false;
        return result;
    }
    if let Ok(head) = git(checkout, &["rev-parse", "--verify", &reference])
        && pulls.iter().any(|pull| {
            pull.state == crate::forge::branches::PullOpen::Merged
                && pull.branch == branch
                && pull.base.as_deref() == Some(base)
                && pull.head.as_deref() == Some(head.trim())
        })
    {
        result.content_merged = true;
    }
    result
}

/// Folders below the worktree root: the checkouts their worktrees belong to, and orphans
/// (`<root>/<repo>/<n>` whose git link is broken or missing).
#[must_use]
pub fn below_root(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut checkouts = BTreeSet::new();
    let mut orphans = Vec::new();
    let Ok(repos) = std::fs::read_dir(root) else {
        return (Vec::new(), Vec::new());
    };
    for repo in repos.flatten().filter(|d| d.path().is_dir()) {
        let Ok(items) = std::fs::read_dir(repo.path()) else {
            continue;
        };
        for item in items.flatten().filter(|d| d.path().is_dir()) {
            let path = item.path();
            let numeric = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            match marker::git_dir(&path) {
                Some(dir) if dir.join("HEAD").exists() => {
                    if let Some(checkout) = marker::checkout_of(&dir) {
                        checkouts.insert(checkout);
                    }
                }
                // Session worktrees (`session-…`) are the user's; only issue folders count.
                _ if numeric => orphans.push(path),
                _ => {}
            }
        }
    }
    (checkouts.into_iter().collect(), orphans)
}

/// An orphan folder as a found item, with what it holds ([`super::orphan::contents`]): removed
/// when that is nothing but build output and files on the remote, reported otherwise.
#[must_use]
pub fn orphan(path: &Path, pushed: &mut super::orphan::Pushed) -> Found {
    Found {
        checkout: super::orphan::checkout(path).unwrap_or_else(|| path.to_path_buf()),
        path: Some(path.to_path_buf()),
        branch: None,
        marker: None,
        missing: false,
        orphan: true,
        contents: super::orphan::contents(path, pushed),
        facts: Facts::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_is_parsed() {
        let text = "worktree /r\nHEAD abc\nbranch refs/heads/dev\n\n\
                    worktree /w/app/7\nHEAD def\nbranch refs/heads/gitoodo/7-x\n\n\
                    worktree /w/app/8\nHEAD 123\ndetached\nprunable gitdir file points to non-existent location\n\n\
                    worktree /w/app/9\nHEAD 456\nbranch refs/heads/gitoodo/9-y\nlocked\n";
        let list = parse_worktrees(text);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].branch.as_deref(), Some("dev"));
        assert_eq!(list[1].branch.as_deref(), Some("gitoodo/7-x"));
        assert!(list[2].prunable && list[2].branch.is_none());
        assert!(list[3].locked);
    }

    #[test]
    fn a_gone_path_is_resolved_below_its_nearest_existing_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(tmp.path()).unwrap();
        let gone = tmp.path().join("app").join("7");
        assert_eq!(canon(&gone), real.join("app").join("7"));
        assert!(below(&gone, tmp.path()));
        assert!(!below(tmp.path(), &gone));
    }

    #[test]
    fn ownership_needs_the_marker_or_root_and_prefix() {
        let opts = Options {
            root: Path::new("/w"),
            prefix: "gitoodo",
            bases: &BTreeMap::new(),
        };
        let entry = |path: &str, branch: &str| Entry {
            path: PathBuf::from(path),
            branch: Some(branch.to_owned()),
            prunable: false,
            locked: false,
        };
        assert!(is_ours(&entry("/w/app/7", "gitoodo/7-x"), false, &opts));
        assert!(!is_ours(
            &entry("/elsewhere/7", "gitoodo/7-x"),
            false,
            &opts
        ));
        assert!(!is_ours(
            &entry("/w/app/session-1", "agent-session/1"),
            false,
            &opts
        ));
        assert!(!is_ours(&entry("/w/app/7", "feature/7"), false, &opts));
        assert!(is_ours(&entry("/elsewhere/7", "feature/7"), true, &opts));
    }

    #[test]
    fn unknown_facts_count_as_work() {
        assert!(Facts::default().would_lose_work());
        let clean = Facts {
            known: true,
            ..Facts::default()
        };
        assert!(!clean.would_lose_work());
        let unpushed = Facts {
            unique_commits: 2,
            ..clean
        };
        assert!(unpushed.would_lose_work());
        let squashed = Facts {
            content_merged: true,
            ..unpushed
        };
        assert!(!squashed.would_lose_work());
        let dirty = Facts {
            dirty: true,
            ..squashed
        };
        assert!(dirty.would_lose_work());
    }

    fn g(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A clone whose remote is `remote`, with `target` as the branch the forge merges into
    /// (`also` is another long-lived branch next to it, e.g. `main` beside `develop`), one
    /// merged worker branch and one with work that is not merged. Returns the clone.
    fn fixture(root: &Path, target: &str, also: Option<&str>, remote: &str) -> PathBuf {
        let origin = root.join("origin.git");
        let clone = root.join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        g(&origin, &["init", "-q", "--bare", "-b", target]);
        g(root, &["clone", "-q", origin.to_str().unwrap(), "clone"]);
        g(&clone, &["checkout", "-q", "-b", target]);
        g(&clone, &["commit", "-q", "--allow-empty", "-m", "start"]);
        g(&clone, &["push", "-q", "origin", target]);
        if let Some(other) = also {
            g(
                &clone,
                &[
                    "push",
                    "-q",
                    "origin",
                    &format!("{target}:refs/heads/{other}"),
                ],
            );
        }
        g(&clone, &["branch", "gitoodo/1-done", target]);
        g(&clone, &["checkout", "-q", "-b", "gitoodo/2-open", target]);
        std::fs::write(clone.join("open.txt"), "open").unwrap();
        g(&clone, &["add", "open.txt"]);
        g(&clone, &["commit", "-q", "-m", "open work"]);
        g(&clone, &["checkout", "-q", "gitoodo/1-done"]);
        std::fs::write(clone.join("done.txt"), "done").unwrap();
        g(&clone, &["add", "done.txt"]);
        g(&clone, &["commit", "-q", "-m", "done work"]);
        g(&clone, &["checkout", "-q", target]);
        g(
            &clone,
            &["merge", "-q", "--no-ff", "-m", "merge", "gitoodo/1-done"],
        );
        g(&clone, &["push", "-q", "origin", target]);
        if remote != "origin" {
            g(&clone, &["remote", "rename", "origin", remote]);
        }
        g(&clone, &["fetch", "-q", remote]);
        clone
    }

    fn judged(clone: &Path, base: &str) -> (bool, bool) {
        let done = facts(clone, None, Some("gitoodo/1-done"), base);
        let open = facts(clone, None, Some("gitoodo/2-open"), base);
        assert!(done.known && open.known, "{done:?} {open:?}");
        (done.merged(), open.merged())
    }

    #[test]
    fn merged_is_judged_against_the_own_target_branch_of_the_repository() {
        // (target, a second long-lived branch, remote name)
        let cases: [(&str, Option<&str>, &str); 7] = [
            ("main", None, "origin"),
            ("master", None, "origin"),
            ("trunk", None, "origin"),
            ("develop", Some("main"), "origin"),
            ("dev", Some("main"), "origin"),
            ("main", None, "upstream"),
            ("trunk", None, "forge"),
        ];
        for (target, also, remote) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let clone = fixture(tmp.path(), target, also, remote);
            assert_eq!(
                judged(&clone, target),
                (true, false),
                "target {target}, also {also:?}, remote {remote}"
            );
            // Measured against a name the repository does not use, nothing is known.
            let wrong = facts(&clone, None, Some("gitoodo/1-done"), "nonexistent");
            assert!(!wrong.known || !wrong.merged(), "{wrong:?}");
        }
    }

    #[test]
    fn the_scan_takes_the_target_per_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = fixture(tmp.path(), "trunk", Some("main"), "origin");
        let root = tmp.path().join("wt");
        let mut bases = BTreeMap::new();
        bases.insert(canon(&clone), "trunk".to_owned());
        let opts = Options {
            root: &root,
            prefix: "gitoodo",
            bases: &bases,
        };
        let found = scan_checkout(&clone, &opts).unwrap();
        let by = |b: &str| {
            found
                .iter()
                .find(|f| f.branch.as_deref() == Some(b))
                .unwrap()
        };
        assert!(by("gitoodo/1-done").facts.merged());
        assert!(!by("gitoodo/2-open").facts.merged());
        // Without a determined target the clone's own record of the remote's head is used.
        g(&clone, &["remote", "set-head", "origin", "trunk"]);
        let none = BTreeMap::new();
        let opts = Options {
            root: &root,
            prefix: "gitoodo",
            bases: &none,
        };
        assert_eq!(opts.base_of(&clone), "trunk");
    }
}
