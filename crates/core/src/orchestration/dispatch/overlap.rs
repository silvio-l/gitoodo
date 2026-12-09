//! Overlap wait (#1576): an issue whose files a running branch of the same repository already
//! changes waits a bounded time instead of starting at once, so the second branch does not
//! conflict as soon as the first lands.
//!
//! - A candidate's expected files are the repository paths its body names in backticks
//!   ([`expected_files`]); an issue that names none is unknown and never waits.
//! - A running issue's files (`in-progress` or `in-review`: its branch has not landed) are the
//!   files its branch changes, as the dispatcher last read them from its working copy here
//!   ([`BranchFiles`]), together with the paths its own body names (a run on a worker machine
//!   leaves only those).
//! - Files every branch touches and that merge by union (changelogs, `update::is_changelog`)
//!   never count.
//! - The wait is bounded ([`MAX_WAIT_SECS`]): past it the issue starts anyway. Nobody is asked.

use super::update::is_changelog;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How long an issue waits for an overlapping branch before it starts anyway.
pub const MAX_WAIT_SECS: i64 = 30 * 60;

/// Records older than this are dropped from both files.
const KEEP_SECS: i64 = 7 * 24 * 3600;

/// How many files a branch record keeps (a branch that changes more is no useful signal and is
/// cut, never dropped).
const MAX_FILES: usize = 500;

/// The repository paths `body` names in backticks: an inline code span without spaces that
/// contains a `/` or ends in a file extension (a letter after the last dot), without a URL
/// scheme, a leading `./`, a `:line` or a `::item` suffix. Union-merged files are left out.
#[must_use]
pub fn expected_files(body: &str) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    // Fenced blocks hold commands and output, not the files the issue is about.
    let mut fenced = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        for (i, span) in line.split('`').enumerate() {
            if i % 2 == 1
                && let Some(path) = as_path(span)
            {
                files.insert(path);
            }
        }
    }
    files
}

fn as_path(span: &str) -> Option<String> {
    let span = span.trim();
    if span.is_empty()
        || span.len() > 200
        || span.contains(char::is_whitespace)
        || span.contains("://")
        || span.starts_with('-')
        || span.starts_with('/')
        || span.starts_with('~')
        || span.contains([
            '<', '>', '*', '{', '}', '$', '(', ')', '=', '@', '#', '"', '\'',
        ])
    {
        return None;
    }
    let mut path = span.strip_prefix("./").unwrap_or(span);
    if let Some((head, _)) = path.split_once("::") {
        path = head;
    }
    if let Some((head, tail)) = path.split_once(':')
        && tail
            .chars()
            .all(|c| c.is_ascii_digit() || c == ':' || c == '-')
    {
        path = head;
    }
    let path = path.trim_end_matches(['.', ',', ';']);
    if path.contains(':') || path.contains("..") || path.ends_with('/') {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, ext)| ext);
    let has_extension = extension.is_some_and(|e| {
        (1..=8).contains(&e.len())
            && e.starts_with(|c: char| c.is_ascii_alphabetic())
            && e.chars().all(|c| c.is_ascii_alphanumeric())
    });
    let is_path = path.contains('/')
        && path
            .split('/')
            .all(|part| (!part.is_empty() && !part.starts_with('.')) || part == ".github");
    if !(has_extension || is_path) || is_changelog(path) {
        return None;
    }
    // A version (`v1.2`) or a domain-like word (`e.g`) is no file: a file name has a stem of
    // more than one character or lives in a folder.
    if !path.contains('/') && name.split('.').next().is_some_and(|stem| stem.len() < 2) {
        return None;
    }
    Some(path.to_owned())
}

/// Whether `a` and `b` touch the same file; a folder named on one side (`src/ui/`, written
/// without extension) covers the files below it on the other.
fn overlapping(a: &BTreeSet<String>, b: &BTreeSet<String>) -> BTreeSet<String> {
    let covers = |dir: &str, file: &str| {
        !has_extension(dir) && file.starts_with(dir) && file[dir.len()..].starts_with('/')
    };
    let mut both = BTreeSet::new();
    for x in a {
        for y in b {
            if x == y || covers(x, y) {
                both.insert(y.clone());
            } else if covers(y, x) {
                both.insert(x.clone());
            }
        }
    }
    both.retain(|f| !is_changelog(f));
    both
}

fn has_extension(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|n| n.rsplit_once('.'))
        .is_some_and(|(stem, _)| !stem.is_empty())
}

/// A running issue of the candidate's repository and the files its branch changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub number: u64,
    pub files: BTreeSet<String>,
}

/// What the overlap rule says about one candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// It may start.
    Start,
    /// It waits for issue `other`, whose branch changes `files` too.
    Wait { other: u64, files: BTreeSet<String> },
}

/// The overlap rule for candidate `number` with `expected` files against the `running` issues
/// of its repository: it waits while a running branch changes one of its files and fewer than
/// [`MAX_WAIT_SECS`] passed since it first waited (`since`, unix seconds; `None` when it did
/// not wait yet). Unknown files (none expected, none known for a running issue) never block.
#[must_use]
pub fn verdict(
    number: u64,
    expected: &BTreeSet<String>,
    running: &[Running],
    since: Option<i64>,
    now: i64,
) -> Verdict {
    if expected.is_empty() || since.is_some_and(|s| now - s >= MAX_WAIT_SECS) {
        return Verdict::Start;
    }
    running
        .iter()
        .filter(|r| r.number != number)
        .find_map(|r| {
            let files = overlapping(expected, &r.files);
            (!files.is_empty()).then_some(Verdict::Wait {
                other: r.number,
                files,
            })
        })
        .unwrap_or(Verdict::Start)
}

/// The files issue branches change, by issue key (`overlap-branches.json` in the state folder):
/// read by the dispatcher from the working copies here, or from the forge for a branch without
/// one (a run on a worker machine, an earlier branch of a ready issue). The dispatcher writes it
/// ([`BranchFiles::update`]), the classifier reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchFiles {
    #[serde(default)]
    pub branches: BTreeMap<String, BranchRecord>,
}

/// One branch's changed files and when they were read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRecord {
    pub files: BTreeSet<String>,
    /// Unix seconds of the read.
    pub at: i64,
    /// The branch's head commit the forge compared, so an unchanged branch is not compared
    /// again; absent for a read from a working copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

impl BranchFiles {
    #[must_use]
    pub fn path(state_dir: &Path) -> PathBuf {
        state_dir.join("overlap-branches.json")
    }

    /// The record in `state_dir`; empty when absent or unreadable (unknown never blocks).
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        read_json(&Self::path(state_dir))
    }

    /// Records `files` for `key` at `now` and drops records older than a week.
    pub fn record(&mut self, key: &str, files: BTreeSet<String>, now: i64) {
        self.record_head(key, files, None, now);
    }

    /// Like [`Self::record`], with the head commit the forge compared.
    pub fn record_head(
        &mut self,
        key: &str,
        files: impl IntoIterator<Item = String>,
        head: Option<String>,
        now: i64,
    ) {
        let files = files
            .into_iter()
            .filter(|f| !is_changelog(f))
            .take(MAX_FILES)
            .collect();
        let record = BranchRecord {
            files,
            at: now,
            head,
        };
        self.branches.insert(key.to_owned(), record);
        self.branches.retain(|_, r| now - r.at < KEEP_SECS);
    }

    /// The files recorded for `key`; empty when none are known.
    #[must_use]
    pub fn files_of(&self, key: &str) -> BTreeSet<String> {
        self.branches
            .get(key)
            .map(|r| r.files.clone())
            .unwrap_or_default()
    }

    /// Writes the record to `state_dir`.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        write_json(&Self::path(state_dir), self)
    }

    /// Drops confirmed closed issues under the same lock as branch reads, only while
    /// their records still match the snapshot from before the forge queries.
    ///
    /// # Errors
    /// The lock cannot be taken or the file cannot be written.
    pub fn prune_closed(
        state_dir: &Path,
        closed: &BTreeSet<String>,
        observed: &Self,
    ) -> std::io::Result<()> {
        locked(state_dir, "overlap-branches.lock", || {
            let mut record = Self::load(state_dir);
            let before = record.branches.len();
            record.branches.retain(|key, value| {
                !closed.contains(key) || observed.branches.get(key) != Some(value)
            });
            if record.branches.len() != before {
                record.save(state_dir)?;
            }
            Ok(())
        })
    }

    /// Reads, changes with `change` and writes the record in `state_dir` under an exclusive lock
    /// (`overlap-branches.lock`), so starts and forge reads at the same time never drop each
    /// other's records. Blocks while another writer holds the lock.
    ///
    /// # Errors
    /// The lock cannot be taken or the file cannot be written.
    pub fn update(state_dir: &Path, change: impl FnOnce(&mut Self)) -> std::io::Result<()> {
        locked(state_dir, "overlap-branches.lock", || {
            let mut record = Self::load(state_dir);
            change(&mut record);
            record.save(state_dir)
        })
    }
}

/// The waiting candidates (`overlap-waits.json`), by issue key; written by the classifier, so the
/// wait stays bounded across rounds and restarts, and read for the queue row's hover text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waits {
    #[serde(default)]
    pub waits: BTreeMap<String, Wait>,
}

/// One candidate's wait: since when, for which running issue and on which files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// Unix seconds it began waiting.
    pub since: i64,
    /// The running issue whose branch changes the same files.
    pub other: u64,
    #[serde(default)]
    pub files: Vec<String>,
}

impl Wait {
    /// Whether it still waits at `now` (the bound has not passed).
    #[must_use]
    pub const fn waits(&self, now: i64) -> bool {
        now - self.since < MAX_WAIT_SECS
    }
}

impl Waits {
    /// The wait of `key` the queue shows at `now`: only one that has not passed its bound.
    #[must_use]
    pub fn current(&self, key: &str, now: i64) -> Option<Wait> {
        self.waits.get(key).filter(|w| w.waits(now)).cloned()
    }

    #[must_use]
    pub fn path(state_dir: &Path) -> PathBuf {
        state_dir.join("overlap-waits.json")
    }

    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        read_json(&Self::path(state_dir))
    }

    /// Writes the waits to `state_dir`, without those that began more than twice the bound ago
    /// (the issue started or left the queue long since).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&mut self, state_dir: &Path, now: i64) -> std::io::Result<()> {
        self.waits.retain(|_, w| now - w.since < 2 * MAX_WAIT_SECS);
        write_json(&Self::path(state_dir), self)
    }

    /// Reads, changes with `change` and writes the waits in `state_dir` under an exclusive lock
    /// (`overlap-waits.lock`); returns what `change` returned.
    ///
    /// # Errors
    /// The lock cannot be taken or the file cannot be written.
    pub fn update<T>(
        state_dir: &Path,
        now: i64,
        change: impl FnOnce(&mut Self) -> T,
    ) -> std::io::Result<T> {
        locked(state_dir, "overlap-waits.lock", || {
            let mut waits = Self::load(state_dir);
            let out = change(&mut waits);
            waits.save(state_dir, now)?;
            Ok(out)
        })
    }
}

/// Runs `body` while holding an exclusive lock on the file `name` in `state_dir`; the lock ends
/// with the file handle, also when the process dies.
fn locked<T>(
    state_dir: &Path,
    name: &str,
    body: impl FnOnce() -> std::io::Result<T>,
) -> std::io::Result<T> {
    std::fs::create_dir_all(state_dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_dir.join(name))?;
    lock.lock()?;
    body()
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{n}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// One branch read from the forge: its issue key, the files it changes and its head commit.
pub type ForgeRead = (String, BTreeSet<String>, String);

/// A branch to read from the forge: the issue's key and number, and the branch name its current
/// title gives (used only where the forge lists no branches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeWanted {
    pub key: String,
    pub number: u64,
    pub by_title: String,
}

/// The branch of issue `number` among the forge's `listed` branches: named `<prefix>/<number>`
/// or `<prefix>/<number>-<anything>`, whatever title it was made under; of several, the one
/// with the latest commit (then the last by name).
#[must_use]
pub fn branch_for<'a>(
    listed: &'a [crate::forge::branches::RemoteBranch],
    prefix: &str,
    number: u64,
) -> Option<&'a str> {
    let exact = format!("{prefix}/{number}");
    let start = format!("{exact}-");
    listed
        .iter()
        .filter(|b| b.name == exact || b.name.starts_with(&start))
        .max_by(|a, b| {
            a.committed_at
                .cmp(&b.committed_at)
                .then_with(|| a.name.cmp(&b.name))
        })
        .map(|b| b.name.as_str())
}

/// What `branch` at `head` changes: the net change of its open pull request among `pulls`
/// (#3001), else what the forge's comparison with `base_head` names, which on internal forge/Gitea also
/// holds what merges of the base brought in. Only for hints.
///
/// # Errors
/// The forge did not answer the comparison.
pub async fn branch_changes(
    adapter: &dyn crate::forge::ForgeAdapter,
    repo: &crate::model::Repo,
    pulls: &[crate::forge::branches::BranchPull],
    (branch, head): (&str, &str),
    base_head: &str,
) -> Result<Option<Vec<String>>, crate::forge::ForgeError> {
    let open = pulls.iter().find(|p| {
        p.state == crate::forge::branches::PullOpen::Open
            && p.branch == branch
            && p.head.as_deref().is_none_or(|h| h == head)
    });
    if let Some(pull) = open
        && let Ok(Some(files)) = adapter.pull_files(repo, pull.number).await
        && files.complete
    {
        return Ok(Some(files.paths));
    }
    adapter.changed_files(repo, base_head, head).await
}

/// Compares the forge branches of `wanted` (at most `limit` of them) with the base branch
/// `base` and returns what they change (#1576). Each issue's branch is found by its stable
/// prefix in one listing of `<prefix>/…` ([`branch_for`]), so a branch made under an older
/// title still counts; a forge that lists none is asked for the name the current title gives.
/// A branch that does not exist (yet) is left out; one whose head is the one `known` already
/// holds keeps its files without a compare. The first forge error ends the read with what was
/// read so far.
pub async fn read_forge(
    adapter: &dyn crate::forge::ForgeAdapter,
    repo: &crate::model::Repo,
    (base, prefix): (&str, &str),
    wanted: &[ForgeWanted],
    known: &BranchFiles,
    limit: usize,
) -> Result<Vec<ForgeRead>, crate::forge::ForgeError> {
    let mut read = Vec::new();
    let Some(base_head) = adapter.branch_head(repo, base).await? else {
        return Ok(read);
    };
    let listed = adapter
        .list_branches(repo, prefix)
        .await
        .unwrap_or_default();
    let mut pulls = None;
    for w in wanted.iter().take(limit) {
        let key = &w.key;
        let branch = if listed.is_empty() {
            w.by_title.as_str()
        } else {
            match branch_for(&listed, prefix, w.number) {
                Some(branch) => branch,
                None => continue,
            }
        };
        let head = match adapter.branch_head(repo, branch).await {
            Ok(Some(head)) => head,
            Ok(None) => continue,
            Err(err) if read.is_empty() => return Err(err),
            Err(_) => break,
        };
        if let Some(record) = known
            .branches
            .get(key)
            .filter(|r| r.head.as_deref() == Some(head.as_str()))
        {
            read.push((key.clone(), record.files.clone(), head));
            continue;
        }
        if pulls.is_none() {
            pulls = Some(adapter.branch_pulls(repo).await.unwrap_or_default());
        }
        let pulls = pulls.as_deref().unwrap_or_default();
        match branch_changes(adapter, repo, pulls, (branch, &head), &base_head).await {
            Ok(Some(files)) => read.push((key.clone(), files.into_iter().collect(), head)),
            Ok(None) => {}
            Err(err) if read.is_empty() => return Err(err),
            Err(_) => break,
        }
    }
    Ok(read)
}

/// The files the branch checked out in `worktree` changes against `origin/<base>`: committed
/// since the fork point and not yet committed (tracked files), read locally without a fetch;
/// `None` when git cannot tell (no worktree, no base ref).
#[must_use]
pub fn branch_files(worktree: &Path, base: &str) -> Option<BTreeSet<String>> {
    let git = |args: &[&str]| -> Option<String> {
        let mut command = std::process::Command::new("git");
        crate::token_git::drop_tokens(&mut command);
        let out = command
            .arg("-C")
            .arg(worktree)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    if !worktree.exists() {
        return None;
    }
    let fork = git(&["merge-base", &format!("origin/{base}"), "HEAD"])?;
    let changed = git(&["diff", "--name-only", "--no-renames", fork.trim()])?;
    Some(
        changed
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(files: &[&str]) -> BTreeSet<String> {
        files.iter().map(|f| (*f).to_owned()).collect()
    }

    #[test]
    fn the_files_an_issue_names_are_the_paths_in_backticks() {
        let body = "The bar in `src/views/dashboard/BoardNav.tsx` widens the panel; see \
                    `BoardNav.css` and `crates/core/src/resolver.rs::decide` at \
                    `src/a.ts:12`. Run `npm run test`, set `dispatch.max_workers`? no: \
                    `v1.2`, `e.g`, `https://x.org/a.md`, `--flag`, `CHANGELOG.md`, \
                    `manual/landing/`, `~/x.rs`, `<base>.rs`.\n\
                    ```\n`src/in/fence.rs`\n```\n`./scripts/ci-gates.sh`";
        assert_eq!(
            expected_files(body),
            set(&[
                "BoardNav.css",
                "crates/core/src/resolver.rs",
                "scripts/ci-gates.sh",
                "src/a.ts",
                "src/views/dashboard/BoardNav.tsx",
            ])
        );
        assert!(expected_files("Nothing named here.").is_empty());
    }

    #[test]
    fn a_shared_file_makes_the_candidate_wait_and_the_wait_is_bounded() {
        let running = [Running {
            number: 1059,
            files: set(&["src/views/dashboard/BoardNav.tsx", "CHANGELOG.md"]),
        }];
        let expected = set(&["src/views/dashboard/BoardNav.tsx"]);
        let now = 10_000;
        assert_eq!(
            verdict(1062, &expected, &running, None, now),
            Verdict::Wait {
                other: 1059,
                files: set(&["src/views/dashboard/BoardNav.tsx"])
            }
        );
        assert!(matches!(
            verdict(
                1062,
                &expected,
                &running,
                Some(now - MAX_WAIT_SECS + 1),
                now
            ),
            Verdict::Wait { .. }
        ));
        assert_eq!(
            verdict(1062, &expected, &running, Some(now - MAX_WAIT_SECS), now),
            Verdict::Start,
            "past the bound it starts anyway"
        );
    }

    #[test]
    fn union_files_and_unknown_files_never_block() {
        let running = [Running {
            number: 1,
            files: set(&["CHANGELOG.md", "manual/changelog-de.md"]),
        }];
        assert_eq!(
            verdict(2, &set(&["CHANGELOG.md"]), &running, None, 0),
            Verdict::Start
        );
        // Nothing expected: unknown.
        let busy = [Running {
            number: 1,
            files: set(&["src/a.rs"]),
        }];
        assert_eq!(verdict(2, &BTreeSet::new(), &busy, None, 0), Verdict::Start);
        // Nothing known of the running branch.
        let blank = [Running {
            number: 1,
            files: BTreeSet::new(),
        }];
        assert_eq!(
            verdict(2, &set(&["src/a.rs"]), &blank, None, 0),
            Verdict::Start
        );
        // Its own run never blocks it.
        assert_eq!(
            verdict(1, &set(&["src/a.rs"]), &busy, None, 0),
            Verdict::Start
        );
        // Other files: no wait.
        assert_eq!(
            verdict(2, &set(&["src/b.rs"]), &busy, None, 0),
            Verdict::Start
        );
    }

    #[test]
    fn a_named_folder_covers_the_files_below_it() {
        let running = [Running {
            number: 1,
            files: set(&["src/ui/Button.tsx"]),
        }];
        assert!(matches!(
            verdict(2, &set(&["src/ui"]), &running, None, 0),
            Verdict::Wait { .. }
        ));
        assert_eq!(
            verdict(2, &set(&["src/u"]), &running, None, 0),
            Verdict::Start
        );
    }

    #[test]
    fn the_records_survive_a_restart_and_forget_old_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = BranchFiles::default();
        files.record("a/o/r#1", set(&["src/a.rs", "CHANGELOG.md"]), 100);
        files.save(dir.path()).unwrap();
        let back = BranchFiles::load(dir.path());
        assert_eq!(back.branches["a/o/r#1"].files, set(&["src/a.rs"]));
        let mut later = back;
        later.record("a/o/r#2", set(&["src/b.rs"]), 100 + KEEP_SECS);
        assert!(!later.branches.contains_key("a/o/r#1"));
        let mut waits = Waits::default();
        let wait = Wait {
            since: 5,
            other: 1,
            files: vec!["src/a.rs".into()],
        };
        waits.waits.insert("a/o/r#3".into(), wait.clone());
        waits.save(dir.path(), 10).unwrap();
        let back = Waits::load(dir.path());
        assert_eq!(back.current("a/o/r#3", 10), Some(wait));
        assert_eq!(
            back.current("a/o/r#3", 5 + MAX_WAIT_SECS),
            None,
            "past the bound"
        );
        assert!(
            BranchFiles::load(&dir.path().join("missing"))
                .branches
                .is_empty()
        );
    }

    #[test]
    fn the_branch_of_an_issue_is_found_by_its_number_alone() {
        use crate::forge::branches::RemoteBranch;
        let branch = |name: &str, at: Option<i64>| RemoteBranch {
            name: name.into(),
            committed_at: at,
        };
        let listed = [
            branch("gitoodo/12-old-title", Some(10)),
            branch("gitoodo/12-newer-title", Some(20)),
            branch("gitoodo/120-other", Some(30)),
            branch("gitoodo/7", None),
        ];
        assert_eq!(
            branch_for(&listed, "gitoodo", 12),
            Some("gitoodo/12-newer-title")
        );
        assert_eq!(branch_for(&listed, "gitoodo", 7), Some("gitoodo/7"));
        assert_eq!(branch_for(&listed, "gitoodo", 1), None);
        assert_eq!(branch_for(&listed, "work", 12), None);
    }

    #[test]
    fn writers_at_the_same_time_keep_each_others_records() {
        let dir = tempfile::tempdir().unwrap();
        let writers: Vec<_> = (0..16)
            .map(|n| {
                let dir = dir.path().to_path_buf();
                std::thread::spawn(move || {
                    BranchFiles::update(&dir, |record| {
                        // Give the others time to read the same old state.
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        record.record(&format!("a/o/r#{n}"), set(&["src/a.rs"]), 100);
                    })
                    .unwrap();
                    Waits::update(&dir, 100, |waits| {
                        let wait = Wait {
                            since: 100,
                            other: n,
                            files: Vec::new(),
                        };
                        waits.waits.insert(format!("a/o/r#{n}"), wait);
                    })
                    .unwrap();
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(BranchFiles::load(dir.path()).branches.len(), 16);
        assert_eq!(Waits::load(dir.path()).waits.len(), 16);
    }

    #[test]
    fn a_branch_changes_what_it_committed_and_what_it_did_not_yet() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@e",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "dev"]);
        std::fs::write(d.join("a.txt"), "one\n").unwrap();
        std::fs::write(d.join("b.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "start"]);
        git(&["update-ref", "refs/remotes/origin/dev", "dev"]);
        git(&["checkout", "-qb", "gitoodo/1-x"]);
        std::fs::write(d.join("a.txt"), "two\n").unwrap();
        git(&["commit", "-qam", "change a"]);
        std::fs::write(d.join("b.txt"), "two\n").unwrap();
        assert_eq!(branch_files(d, "dev"), Some(set(&["a.txt", "b.txt"])));
        assert_eq!(branch_files(d, "missing"), None);
        assert_eq!(branch_files(&d.join("gone"), "dev"), None);
    }
}
