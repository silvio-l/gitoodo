//! Tier C made decidable: for every extra worktree and every group of agent history the facts a
//! decision needs, the recommendation that follows from them, and the action that goes with it.
//!
//! - **Worktrees:** branch state (merged into the base branch / on the server / only here),
//!   uncommitted changes, unpushed commits, the last change and whether something uses it. A
//!   merged, clean, pushed worktree that rested [`WORKTREE_IDLE_DAYS`] may go as a whole (`git
//!   worktree remove`, then `git worktree prune`; the branch stays); otherwise only its ignored
//!   build output, and unpushed work keeps everything. The forge adds the pull request of the
//!   branch ([`Pulls`], #1543): an open one keeps the worktree (the autopilot may still work on
//!   it), a merged one with the worktree's head counts as merged even after its branch was
//!   deleted, and a forge that could not be asked never lets a worktree go as a whole.
//! - **Agent history** (session transcripts, handoff folders): user data, never removed by
//!   itself. Per project, counts and sizes per age band, by the newest modification time inside
//!   (access times are not reliable: volumes mount with `noatime`/`relatime`). Older than 30 days
//!   and no active session: "probably dispensable", pre-selected; 7–30 days: "check"; newer or
//!   in use: "keep", never selectable.

use super::items::Guards;
use super::remove::{self, Scope};
use super::size::{self, Budget, Meter};
use super::{Cancel, DAY};
use crate::forge::branches::{BranchPull, PullOpen};
use crate::hygiene::git;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead as _, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Days without a change after which a merged, clean and pushed worktree counts as finished.
pub const WORKTREE_IDLE_DAYS: i64 = 3;

/// Build output folders at the top of a worktree (ignored by git, created again by a build).
pub const BUILD_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".build",
    ".next",
    ".turbo",
    ".gradle",
    "build",
    "dist",
];

/// A group of agent history is listed from this size on.
pub const HISTORY_MIN_BYTES: u64 = 100_000_000;

/// Where a worktree's commits are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    /// Its commit is part of the base branch on the server.
    Merged,
    /// Every commit is on the server, not merged yet.
    Pushed,
    /// Commits exist only here.
    Local,
    /// git could not tell.
    Unknown,
}

/// What the forge says about the pull request of a worktree's branch (#1543).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Pull {
    /// An open pull request has the branch as its head.
    Open { number: u64, url: String },
    /// A merged pull request ended at the worktree's head commit.
    Merged {
        number: u64,
        url: String,
        /// The branch it went into.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    /// The forge knows no open pull request of the branch and no merged one of its head.
    None,
    /// The forge could not be asked (unreachable, no access, a repository it does not know).
    Unknown,
}

/// The pull requests of the managed repositories, read once (one listing per repository) before
/// the facts are gathered, by the repository's git folder.
#[derive(Debug, Clone, Default)]
pub struct Pulls {
    /// The forge was asked at all; `false` (the default): the facts carry no pull request and
    /// the advice follows git alone.
    asked: bool,
    /// The shared git folder of a checkout and its pull requests (`None`: the forge failed).
    repos: Vec<(PathBuf, Option<Vec<BranchPull>>)>,
    /// The target branch of each repository by its git folder ([`crate::repo_branches`]).
    targets: Vec<(PathBuf, String)>,
}

impl Pulls {
    /// Pull requests are asked for; repositories not added count as "unknown".
    #[must_use]
    pub fn asked() -> Self {
        Self {
            asked: true,
            repos: Vec::new(),
            targets: Vec::new(),
        }
    }

    /// The target branch of the repository checked out at `checkout`; trees of a repository
    /// without one are measured against nothing, so none counts as merged.
    pub fn add_target(&mut self, checkout: &Path, branch: &str) {
        if let Some(dir) = common_dir(checkout) {
            self.targets.push((dir, branch.to_owned()));
        }
    }

    /// The target branch of the repository of `tree`, when one was given.
    fn target_of(&self, tree: &Path) -> Option<&str> {
        let dir = common_dir(tree)?;
        self.targets
            .iter()
            .find(|(d, _)| *d == dir)
            .map(|(_, b)| b.as_str())
    }

    /// The pull requests of the repository checked out at `checkout`; `None`: the forge failed.
    pub fn add(&mut self, checkout: &Path, found: Option<Vec<BranchPull>>) {
        if let Some(dir) = common_dir(checkout) {
            self.repos.push((dir, found));
        }
    }

    /// The pull request of `tree` (on `branch`, at commit `head`); `None` when not asked.
    #[must_use]
    pub fn of(&self, tree: &Path, branch: Option<&str>, head: Option<&str>) -> Option<Pull> {
        if !self.asked {
            return None;
        }
        let Some(dir) = common_dir(tree) else {
            return Some(Pull::Unknown);
        };
        let found = self
            .repos
            .iter()
            .find(|(d, _)| *d == dir)
            .and_then(|(_, list)| list.as_deref());
        Some(found.map_or(Pull::Unknown, |list| pull_of(list, branch, head)))
    }
}

/// The shared git folder of `tree` (all worktrees of one repository have the same).
fn common_dir(tree: &Path) -> Option<PathBuf> {
    let out = git(
        tree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    let dir = PathBuf::from(out.trim());
    Some(std::fs::canonicalize(&dir).unwrap_or(dir))
}

/// The pull request of a worktree on `branch` at `head` among the repository's `list`: an open
/// one with the branch as head first, else a merged one that ended at `head` (its branch may be
/// gone or renamed), else none.
#[must_use]
pub fn pull_of(list: &[BranchPull], branch: Option<&str>, head: Option<&str>) -> Pull {
    let open = list
        .iter()
        .filter(|p| p.state == PullOpen::Open && branch.is_some_and(|b| p.branch == b))
        .max_by_key(|p| p.number);
    if let Some(p) = open {
        return Pull::Open {
            number: p.number,
            url: p.url.clone(),
        };
    }
    let merged = list
        .iter()
        .filter(|p| p.state == PullOpen::Merged && head.is_some() && p.head.as_deref() == head)
        .max_by_key(|p| p.number);
    merged.map_or(Pull::None, |p| Pull::Merged {
        number: p.number,
        url: p.url.clone(),
        base: p.base.clone(),
    })
}

/// What the page recommends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Advice {
    /// The whole worktree may go.
    Safe,
    /// Only its build output may go; code and commits stay.
    BuildOnly,
    /// Agent history: probably dispensable, pre-selected for a confirmation.
    Likely,
    /// Agent history: the user should look first, not pre-selected.
    Check,
    /// Nothing may go; the reason says why.
    Keep,
}

/// The facts of one extra worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeFacts {
    /// Checked-out branch; `None`: a detached head.
    pub branch: Option<String>,
    /// The remote branch merges are checked against (`origin/main` …).
    pub base: Option<String>,
    pub state: Branch,
    /// Changed or new files git does not ignore.
    pub dirty: bool,
    /// Commits on no remote branch.
    pub unpushed: u32,
    /// Unix seconds of the newest change (files changed or added, index, HEAD; modification
    /// times).
    pub changed: Option<i64>,
    /// What uses it right now (a program working in it, open files, a run); `None`: nothing.
    pub in_use: Option<String>,
    /// git lists it as a worktree of its repository (only then `git worktree remove` applies).
    pub registered: bool,
    /// Its ignored build output folders and their size.
    pub build: Vec<PathBuf>,
    pub build_bytes: u64,
    /// The pull request of its branch; `None`: the forge was not asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<Pull>,
}

/// The recommendation for a worktree, with its reason: `in_use`, `unknown`, `unpushed`,
/// `pr_open`, `dirty`, `pr_unknown`, `not_merged`, `recent`, `not_registered`, `safe`.
#[must_use]
pub fn tree_advice(f: &TreeFacts, now: i64) -> (Advice, &'static str) {
    let build_or_keep = |why| {
        if f.build_bytes > 0 {
            (Advice::BuildOnly, why)
        } else {
            (Advice::Keep, why)
        }
    };
    if f.in_use.is_some() {
        return (Advice::Keep, "in_use");
    }
    if f.state == Branch::Unknown {
        return (Advice::Keep, "unknown");
    }
    if f.unpushed > 0 || f.state == Branch::Local {
        return (Advice::Keep, "unpushed");
    }
    if matches!(f.pull, Some(Pull::Open { .. })) {
        return build_or_keep("pr_open");
    }
    if f.dirty {
        return build_or_keep("dirty");
    }
    if f.pull == Some(Pull::Unknown) {
        return build_or_keep("pr_unknown");
    }
    if f.state != Branch::Merged {
        return build_or_keep("not_merged");
    }
    if f.changed.is_none_or(|t| now - t < WORKTREE_IDLE_DAYS * DAY) {
        return build_or_keep("recent");
    }
    if !f.registered {
        return build_or_keep("not_registered");
    }
    (Advice::Safe, "safe")
}

fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The base `tree` is measured against: the repository's target branch on the remote that has
/// it (a renamed remote included), else what the clone's `HEAD` of its remote points to. No
/// fixed branch names are tried: with neither, the tree is never judged merged.
fn base_branch(tree: &Path, pulls: &Pulls) -> Option<String> {
    if let Some(target) = pulls.target_of(tree) {
        let remote = crate::hygiene::scan::remote_of(tree, target);
        let full = format!("{remote}/{target}");
        return git(tree, &["rev-parse", "--verify", "-q", &full])
            .is_ok()
            .then_some(full);
    }
    let remote = crate::hygiene::scan::remote_of(tree, "");
    let head = format!("{remote}/HEAD");
    let name = git(tree, &["rev-parse", "--abbrev-ref", &head]).ok()?;
    let name = name.trim();
    (!name.is_empty() && name != head).then(|| name.to_owned())
}

/// Whether git lists `tree` as a worktree of its repository.
fn registered(tree: &Path) -> bool {
    let Ok(list) = git(tree, &["worktree", "list", "--porcelain"]) else {
        return false;
    };
    let me = std::fs::canonicalize(tree).unwrap_or_else(|_| tree.to_path_buf());
    crate::hygiene::scan::parse_worktrees(&list)
        .into_iter()
        .any(|e| std::fs::canonicalize(&e.path).unwrap_or(e.path) == me)
}

/// The facts of `tree` (git, the file system, what runs right now and the pull request of its
/// branch in `pulls`).
pub fn tree_facts(tree: &Path, home: &Path, guards: &mut Guards<'_>, pulls: &Pulls) -> TreeFacts {
    let branch = git(tree, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    let head = git(tree, &["rev-parse", "-q", "--verify", "HEAD"])
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty());
    let pull = pulls.of(tree, branch.as_deref(), head.as_deref());
    let mut base = base_branch(tree, pulls);
    let unpushed = git(tree, &["rev-list", "--count", "HEAD", "--not", "--remotes"])
        .ok()
        .and_then(|n| n.trim().parse::<u32>().ok());
    let merged = base
        .as_deref()
        .map(|b| git(tree, &["merge-base", "--is-ancestor", "HEAD", b]).is_ok());
    let status = git(tree, &["status", "--porcelain", "--untracked-files=normal"]);
    let mut state = match (unpushed, merged, &status) {
        (Some(_), Some(true), Ok(_)) => Branch::Merged,
        (Some(0), _, Ok(_)) => Branch::Pushed,
        (Some(_), _, Ok(_)) => Branch::Local,
        _ => Branch::Unknown,
    };
    let mut unpushed = unpushed.unwrap_or(0);
    // A pull request merged at this head: its commits are on the server (squashed or rebased
    // into the base, kept by the pull request), even once its branch is deleted.
    if let Some(Pull::Merged { base: into, .. }) = &pull
        && status.is_ok()
        && state != Branch::Merged
    {
        state = Branch::Merged;
        unpushed = 0;
        if let Some(into) = into {
            base = Some(format!(
                "{}/{into}",
                crate::hygiene::scan::remote_of(tree, into)
            ));
        }
    }
    let mut build = Vec::new();
    let mut meter = Meter::new(home);
    let mut build_bytes = 0;
    for name in BUILD_DIRS {
        let dir = tree.join(name);
        if real_dir(&dir) && super::items::build::ignored_untracked(tree, name) {
            build_bytes += meter
                .measure(&dir, Budget::new(Duration::from_secs(60), 3_000_000))
                .bytes;
            build.push(dir);
        }
    }
    TreeFacts {
        branch,
        base,
        state,
        dirty: status.as_ref().is_ok_and(|s| !s.trim().is_empty()),
        unpushed,
        changed: super::items::build::activity(tree),
        in_use: guards.uses(tree),
        registered: registered(tree),
        build,
        build_bytes,
        pull,
    }
}

/// Removes the ignored build output of `tree` (each folder checked again: real, ignored,
/// untracked, nothing open, no program working there). Returns the bytes freed.
///
/// # Errors
/// Something uses the worktree, or no folder could go.
pub fn remove_build(
    tree: &Path,
    rules: &remove::Rules,
    guards: &mut Guards<'_>,
) -> Result<u64, String> {
    if let Some(why) = guards.uses_now(tree) {
        return Err(format!("in-use:{why}"));
    }
    let scope = Scope::new(tree).map_err(|_| "scope-unverified")?;
    let cancel = Cancel::new().until(Instant::now() + Duration::from_secs(30 * 60));
    let mut freed = 0;
    let mut last_err = None;
    for name in BUILD_DIRS {
        let dir = tree.join(name);
        if !real_dir(&dir) || !super::items::build::ignored_untracked(tree, name) {
            continue;
        }
        let done = remove::bind(&scope, rules, &dir)
            .and_then(|b| remove::remove(&scope, rules, &dir, b, &cancel));
        match done {
            Ok(r) => freed += r.bytes,
            Err(r) => last_err = Some(r.code().to_owned()),
        }
    }
    match last_err {
        Some(e) if freed == 0 => Err(e),
        _ => Ok(freed),
    }
}

/// Removes the worktree `tree` once its facts (with its pull request in `pulls`) still say "safe": its build output first (honest
/// bytes), then `git worktree remove` (never forced: git refuses changed or new files) and `git
/// worktree prune`. The branch stays. Returns the bytes freed.
///
/// # Errors
/// The facts changed (the reason), or git refused.
pub fn remove_tree(
    tree: &Path,
    rules: &remove::Rules,
    guards: &mut Guards<'_>,
    pulls: &Pulls,
    now: i64,
) -> Result<u64, String> {
    let facts = tree_facts(tree, &rules.home, guards, pulls);
    let (advice, why) = tree_advice(&facts, now);
    if advice != Advice::Safe {
        return Err(format!("state-changed:{why}"));
    }
    if guard_refuses(tree, rules) {
        return Err("excluded-by-user".into());
    }
    let common = git(
        tree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map_err(|_| "git-unknown")?;
    let common = PathBuf::from(common.trim());
    let main = git(
        &common,
        &["rev-parse", "--path-format=absolute", "--show-toplevel"],
    )
    .ok()
    .map(|t| PathBuf::from(t.trim()))
    .or_else(|| common.parent().map(Path::to_path_buf))
    .ok_or("git-unknown")?;
    let build = remove_build(tree, rules, guards).unwrap_or(0);
    let rest = size::of(
        tree,
        &rules.home,
        Budget::new(Duration::from_secs(60), 3_000_000),
    )
    .bytes;
    if let Some(why) = guards.uses_now(tree) {
        return Err(format!("in-use:{why}"));
    }
    // Git takes no Windows `\\?\` path, which the canonical one carries.
    let path = super::suggest::shown(tree);
    git(&main, &["worktree", "remove", &path]).map_err(|_| "worktree-remove-refused")?;
    let _ = git(&main, &["worktree", "prune"]);
    tracing::info!(
        event = "autoclean.worktree_removed",
        target = %tree.display(),
        bytes = build + rest,
        "worktree removed"
    );
    Ok(build + if tree.exists() { 0 } else { rest })
}

/// The user's exclusions and keep markers also protect a whole worktree.
fn guard_refuses(tree: &Path, rules: &remove::Rules) -> bool {
    super::guard::excluded(tree, &rules.exclude) || tree.join(super::guard::KEEP_MARKER).exists()
}

// ---------------------------------------------------------------------------------------------
// Agent history

/// Age bands of agent history, as lower bounds in days: older than 90, 30–90, 7–30, newer.
pub const BANDS: [i64; 4] = [90, 30, 7, 0];

/// The recommendation for one piece of history `age_days` old (newest modification inside).
/// `project_active`: an agent works in its project right now; `in_use`: the piece itself is open
/// or named by a running program.
#[must_use]
pub fn history_advice(age_days: i64, project_active: bool, in_use: bool) -> Advice {
    if in_use || age_days < 7 {
        Advice::Keep
    } else if age_days < 30 || project_active {
        Advice::Check
    } else {
        Advice::Likely
    }
}

/// The band a piece of history belongs to (index into [`BANDS`]); one in use is always in the
/// newest band.
#[must_use]
pub fn band_of(age_days: i64, in_use: bool) -> usize {
    if in_use {
        return BANDS.len() - 1;
    }
    BANDS
        .iter()
        .position(|lower| age_days >= *lower)
        .unwrap_or(BANDS.len() - 1)
}

/// One age band of a history group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    /// Lower bound in days (`BANDS`).
    pub days: i64,
    pub count: u32,
    pub bytes: u64,
    pub advice: Advice,
}

/// The facts of one group of agent history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryFacts {
    /// `claude`, `codex` or `handoffs`.
    pub source: String,
    /// The project the sessions worked in (a path), when known.
    pub project: Option<String>,
    /// Unix seconds of the newest modification inside (modification time; access times are
    /// not reliable).
    pub changed: Option<i64>,
    /// What works in the project right now (an agent's working folder); `None`: nothing.
    pub active: Option<String>,
    /// Pieces open or named by a running program right now.
    pub in_use: u32,
    /// Non-empty bands, oldest first.
    pub bands: Vec<Band>,
}

/// One removable piece: a session (transcript file and its folder) or a handoff folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub paths: Vec<PathBuf>,
    /// The session id a running CLI would name (`--resume <id>`).
    pub id: Option<String>,
    pub changed: i64,
    pub bytes: u64,
}

/// A group as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub source: &'static str,
    /// The folder the group lives in (a project folder of the transcripts, the handoff root,
    /// a Codex sessions root).
    pub root: PathBuf,
    pub project: Option<String>,
    pub pieces: Vec<Piece>,
}

/// Path → `-`-separated name the agent CLI uses for a project's transcript folder.
#[must_use]
pub fn project_slug(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The `cwd` field of the first lines of a JSON-lines transcript (metadata only).
fn cwd_of(file: &Path) -> Option<String> {
    let f = std::fs::File::open(file).ok()?;
    let reader = std::io::BufReader::new(f.take(256 * 1024));
    for line in reader.lines().take(50) {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let cwd = v
            .get("cwd")
            .or_else(|| v.get("payload").and_then(|p| p.get("cwd")));
        if let Some(c) = cwd.and_then(|c| c.as_str()) {
            return Some(c.to_owned());
        }
    }
    None
}

fn measure(paths: &[PathBuf], home: &Path) -> (u64, i64) {
    let mut bytes = 0;
    let mut changed = 0;
    for p in paths {
        bytes += size::of(p, home, Budget::new(Duration::from_secs(20), 500_000)).bytes;
        let t = if real_dir(p) {
            size::newest_write(p, 64, Budget::new(Duration::from_secs(20), 500_000))
        } else {
            size::modified(p)
        };
        changed = changed.max(t.unwrap_or(i64::MAX));
    }
    (bytes, changed)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|l| l.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// Transcripts of the agent CLI: `<home>/.claude/projects/<slug>/<id>.jsonl` with the session's
/// folder `<id>/` next to it; one group per project folder. Anything else there (memory …)
/// stays out.
#[must_use]
pub fn claude_groups(home: &Path) -> Vec<Group> {
    let mut out = Vec::new();
    for project in files(&home.join(".claude/projects")) {
        if !real_dir(&project) {
            continue;
        }
        let mut pieces = Vec::new();
        let mut newest: Option<(i64, PathBuf)> = None;
        for f in files(&project) {
            let is_file = std::fs::symlink_metadata(&f).is_ok_and(|m| m.is_file());
            if !is_file || f.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let Some(id) = f.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            let mut paths = vec![f.clone()];
            let folder = project.join(&id);
            if real_dir(&folder) {
                paths.push(folder);
            }
            let (bytes, changed) = measure(&paths, home);
            if newest.as_ref().is_none_or(|(t, _)| changed > *t) {
                newest = Some((changed, f.clone()));
            }
            pieces.push(Piece {
                paths,
                id: Some(id),
                changed,
                bytes,
            });
        }
        if pieces.is_empty() {
            continue;
        }
        out.push(Group {
            source: "claude",
            project: newest.and_then(|(_, f)| cwd_of(&f)),
            root: project,
            pieces,
        });
    }
    out
}

/// Sessions of the other agent CLI: `<home>/.codex/sessions/<y>/<m>/<d>/*.jsonl`, grouped by
/// the project they worked in.
#[must_use]
pub fn codex_groups(home: &Path) -> Vec<Group> {
    let root = home.join(".codex/sessions");
    let mut by_project: BTreeMap<String, Vec<Piece>> = BTreeMap::new();
    for y in files(&root).into_iter().filter(|p| real_dir(p)) {
        for m in files(&y).into_iter().filter(|p| real_dir(p)) {
            for d in files(&m).into_iter().filter(|p| real_dir(p)) {
                for f in files(&d) {
                    let is_file = std::fs::symlink_metadata(&f).is_ok_and(|m| m.is_file());
                    if !is_file || f.extension().is_none_or(|e| e != "jsonl") {
                        continue;
                    }
                    let stem = f
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let id = (stem.len() >= 36).then(|| stem[stem.len() - 36..].to_owned());
                    let (bytes, changed) = measure(std::slice::from_ref(&f), home);
                    let project = cwd_of(&f).unwrap_or_default();
                    by_project.entry(project).or_default().push(Piece {
                        paths: vec![f],
                        id,
                        changed,
                        bytes,
                    });
                }
            }
        }
    }
    by_project
        .into_iter()
        .map(|(project, pieces)| Group {
            source: "codex",
            root: root.clone(),
            project: (!project.is_empty()).then_some(project),
            pieces,
        })
        .collect()
}

/// Handoff folders (`<home>/.claude/handoffs/<name>`): written by the user's own workflow to
/// hand work to a new session, read by nothing automatically; one group.
#[must_use]
pub fn handoff_groups(home: &Path) -> Vec<Group> {
    let root = home.join(".claude/handoffs");
    let pieces: Vec<Piece> = files(&root)
        .into_iter()
        .filter(|p| real_dir(p))
        .map(|p| {
            let (bytes, changed) = measure(std::slice::from_ref(&p), home);
            Piece {
                paths: vec![p],
                id: None,
                changed,
                bytes,
            }
        })
        .collect();
    if pieces.is_empty() {
        return Vec::new();
    }
    vec![Group {
        source: "handoffs",
        root,
        project: None,
        pieces,
    }]
}

/// Whether a piece is in use: open, inside a program's working folder, or its session named by
/// a running program (`None`: unknown, counts as in use).
/// `acting`: right before it goes (see [`Guards::uses_now`]).
fn piece_in_use(piece: &Piece, guards: &mut Guards<'_>, acting: bool) -> bool {
    let used = |p: &PathBuf, g: &mut Guards<'_>| {
        if acting { g.uses_now(p) } else { g.uses(p) }
    };
    if piece.paths.iter().any(|p| used(p, guards).is_some()) {
        return true;
    }
    piece.id.as_deref().is_some_and(|id| guards.names(id))
}

/// What works in `group`'s project right now: a program whose working folder is the project
/// (or inside it), or whose folder's name is the group's transcript folder.
fn active_in(group: &Group, guards: &mut Guards<'_>) -> Option<String> {
    let cwds = guards.working_dirs()?;
    let slug = group
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    cwds.into_iter()
        .find(|(_, cwd)| {
            group
                .project
                .as_deref()
                .is_some_and(|p| cwd.starts_with(Path::new(p)))
                || (group.source == "claude" && slug.as_deref() == Some(&project_slug(cwd)))
        })
        .map(|(name, _)| name)
}

/// The facts of `group` at `now`.
pub fn history_facts(group: &Group, guards: &mut Guards<'_>, now: i64) -> HistoryFacts {
    let active = active_in(group, guards);
    let mut bands: Vec<Band> = BANDS
        .iter()
        .map(|d| Band {
            days: *d,
            count: 0,
            bytes: 0,
            advice: Advice::Keep,
        })
        .collect();
    let mut in_use = 0;
    for piece in &group.pieces {
        let busy = piece_in_use(piece, guards, false);
        in_use += u32::from(busy);
        let age = (now - piece.changed).max(0) / DAY;
        let b = &mut bands[band_of(age, busy)];
        b.count += 1;
        b.bytes += piece.bytes;
    }
    for b in &mut bands {
        b.advice = history_advice(b.days, active.is_some(), b.days == 0);
    }
    HistoryFacts {
        source: group.source.to_owned(),
        project: group.project.clone(),
        changed: group.pieces.iter().map(|p| p.changed).max(),
        active,
        in_use,
        bands: bands.into_iter().filter(|b| b.count > 0).collect(),
    }
}

/// Removes the pieces of `group` in the bands the user picked (lower bounds in days), each
/// checked again: still in that band, not in use, not "keep". Only regular files and real
/// folders inside the group's folder go. Returns the bytes freed.
///
/// # Errors
/// Nothing could go (the last reason).
pub fn remove_history(
    group: &Group,
    days: &[i64],
    guards: &mut Guards<'_>,
    now: i64,
) -> Result<u64, String> {
    let active = active_in(group, guards).is_some();
    let mut freed = 0;
    let mut last = None;
    for piece in &group.pieces {
        let busy = piece_in_use(piece, guards, true);
        let age = (now - piece.changed).max(0) / DAY;
        let band = BANDS[band_of(age, busy)];
        if !days.contains(&band) {
            continue;
        }
        if history_advice(band, active, busy) == Advice::Keep {
            last = Some("in-use-or-recent".to_owned());
            continue;
        }
        let mut whole = true;
        for p in &piece.paths {
            if let Err(e) = remove_piece(&group.root, p) {
                whole = false;
                last = Some(e);
            }
        }
        if whole {
            freed += piece.bytes;
        }
    }
    tracing::info!(
        event = "autoclean.history_removed",
        source = group.source,
        target = %group.root.display(),
        bytes = freed,
        "agent history removed after confirmation"
    );
    match last {
        Some(e) if freed == 0 => Err(e),
        _ => Ok(freed),
    }
}

/// Removes one file or folder strictly inside `root`, never following a link.
fn remove_piece(root: &Path, path: &Path) -> Result<(), String> {
    let root = std::fs::canonicalize(root).map_err(|_| "scope-unverified")?;
    let parent = path
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .ok_or("scope-unverified")?;
    if !parent.starts_with(&root) || path.file_name().is_none() {
        return Err("outside-scope".into());
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| "missing")?;
    if meta.file_type().is_symlink() {
        return Err("link".into());
    }
    let done = if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    done.map_err(|e| format!("io:{}", e.kind()))
}

/// The groups of every source on this machine.
#[must_use]
pub fn history_groups(home: &Path) -> Vec<Group> {
    let mut out = claude_groups(home);
    out.extend(codex_groups(home));
    out.extend(handoff_groups(home));
    out
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
