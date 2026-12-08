//! Tier C: large folders that are the user's own or that a program needs, so nothing happens
//! to them by itself. The Storage page lists them; "Remove" (build output of projects Gitoodo
//! does not manage, Xcode's device support folders) runs once the user confirmed it. Extra
//! worktrees and agent history come with their facts and a recommendation ([`decide`]): a
//! finished worktree goes as a whole, an unfinished one only loses its build output, history
//! goes per age band the user picked; everything else only opens the folder.

use super::decide::{self, Advice};
use super::items::Guards;
use super::remove::{self, Scope};
use super::size::{Budget, Meter};
use super::system::System;
use super::{Cancel, Mode, guard};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Shown from this size on.
pub const MIN_BYTES: u64 = 500_000_000;

/// What the user can do with a suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Act {
    /// Removed after the user confirmed, strictly below `scope`.
    Remove { scope: PathBuf },
    /// A finished worktree: `git worktree remove` after the user confirmed; the branch stays.
    Worktree,
    /// Only the ignored build output of a worktree; code and commits stay.
    BuildOutput,
    /// Agent history: the pieces in the age bands the user picked.
    History {
        source: String,
        root: PathBuf,
        project: Option<String>,
    },
    /// Only opened in the file manager.
    Reveal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    /// `build_elsewhere`, `worktree`, `xcode_archives`, `device_support`, `android_sdk`,
    /// `package_store`, `models`, `agent_history`, `unknown_cache`.
    pub kind: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub complete: bool,
    pub act: Act,
    /// An extra worktree's facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<decide::TreeFacts>,
    /// A history group's facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<decide::HistoryFacts>,
    /// The recommendation and its reason ([`decide::tree_advice`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<Advice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Unix seconds of the newest write inside (two levels down), where it was read (a worker
    /// machine's build output, #1680); `None`: not read or unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
}

/// A worker machine's suggestion as it reports it to its main host with its disk (#1680,
/// `disk::Report::suggestions`): what goes as a whole after the person confirmed it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    /// [`Suggestion::kind`]: `build_elsewhere`, `device_support`.
    pub kind: String,
    /// The folder as the machine writes it (without Windows' `\\?\`).
    pub path: String,
    pub bytes: u64,
    /// The size is complete (not cut off by the measuring budget).
    #[serde(default)]
    pub complete: bool,
    /// Unix seconds of the newest write inside; `None`: unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
}

impl Offer {
    #[must_use]
    pub fn of(s: &Suggestion) -> Self {
        Self {
            id: s.id.clone(),
            kind: s.kind.clone(),
            path: shown(&s.path),
            bytes: s.bytes,
            complete: s.complete,
            changed: s.changed,
        }
    }
}

/// `\\?\C:\x` → `C:\x`: how a person writes a path `canonicalize` returned on Windows.
#[must_use]
pub fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.to_owned(),
        _ => text,
    }
}

/// How a confirmed removal on a worker machine goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemovalState {
    Running,
    Done,
    Failed,
}

/// A removal the person confirmed for a worker machine's suggestion (#1680), reported with the
/// machine's disk until a while after it ended (`disk::Report::removals`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    /// The suggestion's id.
    pub id: String,
    pub path: String,
    pub state: RemovalState,
    /// Bytes that went.
    #[serde(default)]
    pub bytes: u64,
    /// Unix seconds it started, or ended once it did.
    pub at: i64,
    /// Why it did not go (a short code such as `in-use`, `changed-recently`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Where to look.
pub struct Places {
    pub home: PathBuf,
    /// Managed checkouts and all their worktrees (their build output is tier B).
    pub managed: Vec<PathBuf>,
    /// Linked and agent worktrees of the managed repositories (may hold unpushed work).
    pub worktrees: Vec<PathBuf>,
    /// Gitoodo's worktree root and data: never suggested.
    pub counted: Vec<PathBuf>,
}

/// Folders of the home folder where projects usually live.
const PROJECT_ROOTS: &[&str] = &[
    "Developer",
    "Projects",
    "projects",
    "src",
    "code",
    "Code",
    "dev",
    "repos",
    "git",
    "tmp",
    "work",
];

/// Caches in `~/.cache` that have a name here (tier B or known stores).
const KNOWN_CACHE: &[&str] = &[
    "huggingface",
    "ms-playwright",
    "pip",
    "uv",
    "go-build",
    "pnpm",
    "yarn",
    "node-gyp",
    "CocoaPods",
    "JetBrains",
    "gitoodo",
];

fn id(kind: &str, path: &Path) -> String {
    let digest = Sha256::digest(format!("{kind}\0{}", path.display()).as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Finds the suggestions (a background job: it measures); `pulls`: the pull requests of the
/// managed repositories for the worktrees' facts. Once `cancel` fired, the walks end at once.
#[must_use]
pub fn find(
    places: &Places,
    sys: &dyn System,
    pulls: &decide::Pulls,
    now: i64,
    cancel: &super::Cancel,
) -> Vec<Suggestion> {
    let home = &places.home;
    let mut found: Vec<(&str, PathBuf, Act)> = removable_places(places);
    for w in &places.worktrees {
        found.push(("worktree", w.clone(), Act::Reveal));
    }
    if cfg!(target_os = "macos") {
        found.push((
            "xcode_archives",
            home.join("Library/Developer/Xcode/Archives"),
            Act::Reveal,
        ));
        found.push(("android_sdk", home.join("Library/Android/sdk"), Act::Reveal));
    } else {
        found.push(("android_sdk", home.join("Android/Sdk"), Act::Reveal));
    }
    for store in [
        ".cargo/registry",
        "go/pkg/mod",
        ".m2/repository",
        ".nuget/packages",
        ".pub-cache",
        ".rustup/toolchains",
    ] {
        found.push(("package_store", home.join(store), Act::Reveal));
    }
    for models in [".cache/huggingface", ".ollama/models", ".lmstudio/models"] {
        found.push(("models", home.join(models), Act::Reveal));
    }
    for cache in unknown_caches(home) {
        found.push(("unknown_cache", cache, Act::Reveal));
    }
    let mut out = measured(places, found, Some(cancel));
    let mut guards = Guards::new(sys);
    for s in out.iter_mut().filter(|s| s.kind == "worktree") {
        let facts = decide::tree_facts(&s.path, home, &mut guards, pulls);
        let (advice, why) = decide::tree_advice(&facts, now);
        s.act = match advice {
            Advice::Safe => Act::Worktree,
            Advice::BuildOnly => Act::BuildOutput,
            _ => Act::Reveal,
        };
        s.tree = Some(facts);
        s.advice = Some(advice);
        s.why = Some(why.to_owned());
    }
    out.extend(history(home, &mut guards, now));
    out.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    out
}

/// What may go as a whole after one confirmation: build output of projects Gitoodo does not
/// manage and, on macOS, Xcode's device support folders.
fn removable_places(places: &Places) -> Vec<(&'static str, PathBuf, Act)> {
    let mut found = Vec::new();
    for p in unmanaged_build(places) {
        let scope = p.parent().map(Path::to_path_buf).unwrap_or_default();
        found.push(("build_elsewhere", p, Act::Remove { scope }));
    }
    if cfg!(target_os = "macos") {
        let xcode = places.home.join("Library/Developer/Xcode");
        for name in [
            "iOS DeviceSupport",
            "watchOS DeviceSupport",
            "tvOS DeviceSupport",
            "visionOS DeviceSupport",
        ] {
            found.push((
                "device_support",
                xcode.join(name),
                Act::Remove {
                    scope: xcode.clone(),
                },
            ));
        }
    }
    found
}

/// The folders of `found` that exist, lie outside Gitoodo's own places and hold at least
/// [`MIN_BYTES`], measured.
fn measured(
    places: &Places,
    found: Vec<(&str, PathBuf, Act)>,
    cancel: Option<&super::Cancel>,
) -> Vec<Suggestion> {
    let mut meter = Meter::new(&places.home);
    meter.stop = cancel.cloned();
    meter.skip.extend(places.counted.iter().cloned());
    found
        .into_iter()
        .filter(|(_, p, _)| dir(p) && !places.counted.iter().any(|c| p.starts_with(c)))
        .filter_map(|(kind, path, act)| {
            let size = meter.measure(&path, Budget::new(Duration::from_secs(60), 3_000_000));
            (size.bytes >= MIN_BYTES).then(|| Suggestion {
                id: id(kind, &path),
                kind: kind.to_owned(),
                path,
                bytes: size.bytes,
                complete: size.complete,
                act,
                tree: None,
                history: None,
                advice: None,
                why: None,
                changed: None,
            })
        })
        .collect()
}

/// Seconds a worker machine's build output must have rested before it is offered (#1680): a
/// build that wrote a moment ago may still run there, perhaps in a session from elsewhere.
pub const REST_SECS: i64 = 3600;

/// The suggestions of a worker machine (#1680): only what goes as a whole after one
/// confirmation on the main host ([`removable_places`]), rested [`REST_SECS`] and used by
/// nothing that runs now, each with the time of its newest write. A background job: it
/// measures.
#[must_use]
pub fn removable(places: &Places, sys: &dyn System, now: i64) -> Vec<Suggestion> {
    let mut guards = Guards::new(sys);
    rested(
        measured(places, removable_places(places), None),
        &mut guards,
        now,
    )
}

/// The measured `found` that rested [`REST_SECS`] and nothing uses, largest first.
fn rested(found: Vec<Suggestion>, guards: &mut Guards<'_>, now: i64) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = found
        .into_iter()
        .filter_map(|mut s| {
            let changed = newest(&s.path)?;
            if now - changed < REST_SECS || guards.uses(&s.path).is_some() {
                return None;
            }
            s.changed = Some(changed);
            Some(s)
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    out
}

/// The newest write in `path`, two levels down (a build touches its profile folders).
fn newest(path: &Path) -> Option<i64> {
    super::size::newest_write(path, 2, Budget::new(Duration::from_secs(10), 200_000))
}

/// Whether the suggestion `s` of a worker machine still is one (#1680), right before it goes:
/// it goes as a whole, the folder is there, outside Gitoodo's own places and the managed
/// checkouts, still the build output it was (a `target/` with its `CACHEDIR.TAG`, a
/// `node_modules` next to a `package.json`), rested and used by nothing.
///
/// # Errors
/// Why it is no suggestion any more.
pub fn still_offered(
    s: &Suggestion,
    places: &Places,
    guards: &mut Guards<'_>,
    now: i64,
) -> Result<(), &'static str> {
    if !matches!(s.act, Act::Remove { .. }) {
        return Err("not-removable");
    }
    if !dir(&s.path) {
        return Err("gone");
    }
    if places
        .counted
        .iter()
        .chain(&places.managed)
        .any(|c| s.path.starts_with(c) || c.starts_with(&s.path))
    {
        return Err("gitoodo-place");
    }
    if s.kind == "build_elsewhere" && !build_output(&s.path) {
        return Err("no-build-output");
    }
    if newest(&s.path).is_none_or(|t| now - t < REST_SECS) {
        return Err("changed-recently");
    }
    if let Some(why) = guards.uses_now(&s.path) {
        tracing::info!(
            event = "autoclean.suggestion_in_use",
            target = %s.path.display(),
            reason = %why,
            "suggestion in use"
        );
        return Err("in-use");
    }
    Ok(())
}

/// Whether `path` is build output as [`unmanaged_build`] finds it.
fn build_output(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    (name == "target" && guard::cachedir_tag(path))
        || (name == "node_modules"
            && path
                .parent()
                .is_some_and(|p| p.join("package.json").is_file()))
}

/// The groups of agent history from [`decide::HISTORY_MIN_BYTES`] on, with their age bands.
fn history(home: &Path, guards: &mut Guards<'_>, now: i64) -> Vec<Suggestion> {
    decide::history_groups(home)
        .into_iter()
        .filter_map(|g| {
            let bytes: u64 = g.pieces.iter().map(|p| p.bytes).sum();
            if bytes < decide::HISTORY_MIN_BYTES {
                return None;
            }
            let facts = decide::history_facts(&g, guards, now);
            let advice = [Advice::Likely, Advice::Check]
                .into_iter()
                .find(|a| facts.bands.iter().any(|b| b.advice == *a))
                .unwrap_or(Advice::Keep);
            let kind = if g.source == "handoffs" {
                "handoffs"
            } else {
                "transcripts"
            };
            let key = format!("{}\0{}", g.source, g.project.as_deref().unwrap_or_default());
            Some(Suggestion {
                id: id(kind, Path::new(&format!("{}\0{key}", g.root.display()))),
                kind: kind.to_owned(),
                path: g.root.clone(),
                bytes,
                complete: true,
                act: Act::History {
                    source: g.source.to_owned(),
                    root: g.root.clone(),
                    project: g.project.clone(),
                },
                tree: None,
                history: Some(facts),
                advice: Some(advice),
                why: None,
                changed: None,
            })
        })
        .collect()
}

/// Folders right in the home folder that hold no projects: the system's and the user's own
/// files (macOS asks before a walk of some of them, [`guard::prompting`]).
const HOME_SKIP: &[&str] = &[
    "Library",
    "AppData",
    "Applications",
    "Documents",
    "Desktop",
    "Downloads",
    "Pictures",
    "Movies",
    "Music",
    "Videos",
    "Public",
];

/// Levels looked into below the usual project folders.
const PROJECT_DEPTH: usize = 4;
/// Levels looked into below the other folders right in the home folder: an ad-hoc checkout
/// such as `~/w1162` (#1680).
const HOME_DEPTH: usize = 2;

/// Rust `target/` (with `CACHEDIR.TAG`) and `node_modules` (next to a `package.json`) of
/// projects Gitoodo does not manage: down to [`PROJECT_DEPTH`] levels in the usual project
/// folders and [`HOME_DEPTH`] in the other folders of the home folder.
fn unmanaged_build(places: &Places) -> Vec<PathBuf> {
    let home = &places.home;
    // On a disk that ignores case `Code` and `code` are one folder: walk it once.
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize, usize)> = Vec::new();
    for p in PROJECT_ROOTS
        .iter()
        .map(|r| home.join(r))
        .filter(|p| dir(p))
    {
        let real = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if !seen.contains(&real) {
            seen.push(real);
            stack.push((p, 0, PROJECT_DEPTH));
        }
    }
    for e in std::fs::read_dir(home).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        let skip = name.starts_with('.')
            || HOME_SKIP.iter().any(|s| name.eq_ignore_ascii_case(s))
            || PROJECT_ROOTS.iter().any(|r| name.eq_ignore_ascii_case(r))
            || guard::never(&path, home).is_some()
            || guard::prompting(&path, home);
        if !skip && e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
            stack.push((path, 1, HOME_DEPTH));
        }
    }
    let mut out = Vec::new();
    let mut visited = 0_u32;
    while let Some((d, level, depth)) = stack.pop() {
        visited += 1;
        if visited > 20_000 {
            break;
        }
        if places
            .managed
            .iter()
            .chain(&places.counted)
            .any(|m| d.starts_with(m))
        {
            continue;
        }
        let Ok(list) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in list.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
                continue;
            }
            let path = e.path();
            let name = e.file_name();
            if name == "target" && guard::cachedir_tag(&path) {
                out.push(path);
            } else if name == "node_modules" {
                if d.join("package.json").is_file() {
                    out.push(path);
                }
            } else if level < depth && !name.to_string_lossy().starts_with('.') {
                stack.push((path, level + 1, depth));
            }
        }
    }
    out
}

/// Folders of `~/.cache` with no known owner (2 GB and more after measuring).
fn unknown_caches(home: &Path) -> Vec<PathBuf> {
    let Ok(list) = std::fs::read_dir(home.join(".cache")) else {
        return Vec::new();
    };
    list.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter(|e| !KNOWN_CACHE.iter().any(|k| e.file_name() == *k))
        .map(|e| e.path())
        .collect()
}

/// What the user confirmed: a suggestion, and for history the age bands (lower bounds in days).
#[derive(Debug, Clone, Copy)]
pub struct Confirmed<'a> {
    pub id: &'a str,
    pub days: &'a [i64],
}

/// Carries out the confirmed suggestion (not "reveal" ones): the facts (with the pull requests
/// in `pulls`) and guards once more, then the removal. Returns the bytes freed.
///
/// # Errors
/// Unknown suggestion, not removable, the facts changed, or a guard refused.
pub fn act(
    state_dir: &Path,
    confirmed: Confirmed<'_>,
    rules: &remove::Rules,
    sys: &dyn System,
    pulls: &decide::Pulls,
    now: i64,
) -> Result<u64, String> {
    let state = super::status::State::load(state_dir);
    let s = state
        .suggestions
        .iter()
        .find(|s| s.id == confirmed.id)
        .ok_or("unknown-suggestion")?;
    let mut guards = Guards::new(sys);
    let freed = match &s.act {
        Act::Remove { scope } => remove_confirmed(s, scope, rules, &mut guards)?,
        Act::Worktree => decide::remove_tree(&s.path, rules, &mut guards, pulls, now)?,
        Act::BuildOutput => decide::remove_build(&s.path, rules, &mut guards)?,
        Act::History {
            source,
            root,
            project,
        } => {
            if confirmed.days.is_empty() {
                return Err("nothing-picked".into());
            }
            let group = decide::history_groups(&rules.home)
                .into_iter()
                .find(|g| g.source == source && g.root == *root && g.project == *project)
                .ok_or("gone")?;
            decide::remove_history(&group, confirmed.days, &mut guards, now)?
        }
        Act::Reveal => return Err("not-removable".into()),
    };
    let removed = s.id.clone();
    super::status::update(state_dir, |st| {
        st.suggestions.retain(|x| x.id != removed);
        st.total_freed = st.total_freed.saturating_add(freed);
    })
    .map_err(|e| e.to_string())?;
    Ok(freed)
}

/// A confirmed removal of a whole folder below `scope`.
fn remove_confirmed(
    s: &Suggestion,
    scope: &Path,
    rules: &remove::Rules,
    guards: &mut Guards<'_>,
) -> Result<u64, String> {
    guards.check(&[], std::slice::from_ref(&s.path), Mode::Real)?;
    let scope = Scope::new(scope).map_err(|_| "scope-unverified")?;
    let binding = remove::bind(&scope, rules, &s.path).map_err(|r| r.code().to_owned())?;
    let cancel = Cancel::new().until(Instant::now() + Duration::from_secs(30 * 60));
    let done = remove::remove(&scope, rules, &s.path, binding, &cancel)
        .map_err(|r| r.code().to_owned())?;
    tracing::info!(
        event = "autoclean.suggestion_removed",
        kind = %s.kind,
        target = %s.path.display(),
        bytes = done.bytes,
        complete = done.complete,
        "suggestion carried out"
    );
    Ok(done.bytes)
}

/// The path of suggestion `id`, for opening it in the file manager.
#[must_use]
pub fn path_of(state_dir: &Path, id: &str) -> Option<PathBuf> {
    super::status::State::load(state_dir)
        .suggestions
        .into_iter()
        .find(|s| s.id == id)
        .map(|s| s.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_of_unmanaged_projects_is_found_but_not_managed_one() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let other = home.join("Developer/other");
        let managed = home.join("Developer/mine");
        for p in [&other, &managed] {
            std::fs::create_dir_all(p.join("target")).unwrap();
            std::fs::write(p.join("target/CACHEDIR.TAG"), guard::CACHEDIR_SIGNATURE).unwrap();
        }
        std::fs::create_dir_all(home.join("Developer/web/node_modules")).unwrap();
        std::fs::create_dir_all(home.join("Developer/loose/node_modules")).unwrap();
        std::fs::write(home.join("Developer/web/package.json"), "{}").unwrap();
        let places = Places {
            home,
            managed: vec![managed],
            worktrees: Vec::new(),
            counted: Vec::new(),
        };
        let mut found = unmanaged_build(&places);
        found.sort();
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("other/target"));
        assert!(found[1].ends_with("web/node_modules"));
        assert!(
            find(
                &places,
                &super::super::system::Host,
                &decide::Pulls::default(),
                0,
                &super::Cancel::new(),
            )
            .is_empty(),
            "small folders are not suggested"
        );
    }

    fn tagged_target(project: &Path) -> PathBuf {
        let target = project.join("target");
        std::fs::create_dir_all(target.join("debug")).unwrap();
        std::fs::write(target.join("CACHEDIR.TAG"), guard::CACHEDIR_SIGNATURE).unwrap();
        std::fs::write(target.join("debug/app"), [1_u8; 64]).unwrap();
        target
    }

    fn removal(kind: &str, path: &Path) -> Suggestion {
        Suggestion {
            id: id(kind, path),
            kind: kind.into(),
            path: path.to_path_buf(),
            bytes: 64,
            complete: true,
            act: Act::Remove {
                scope: path.parent().unwrap().to_path_buf(),
            },
            tree: None,
            history: None,
            advice: None,
            why: None,
            changed: None,
        }
    }

    #[test]
    fn ad_hoc_checkouts_right_in_the_home_folder_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        // `~/w1162/target` and one level further down: a checkout a worker made over ssh.
        let adhoc = tagged_target(&home.join("w1162"));
        let nested = tagged_target(&home.join("tests/gtd1159"));
        // Too deep below an ordinary folder, in a skipped one, hidden or Gitoodo's own.
        tagged_target(&home.join("deep/a/b/c"));
        tagged_target(&home.join("Documents/thesis"));
        tagged_target(&home.join("AppData/Local/x"));
        tagged_target(&home.join(".hidden/x"));
        tagged_target(&home.join("gitoodo-worktrees/issue-1"));
        // A project folder holds deeper checkouts, and is walked once even where `code` and
        // `Code` are one folder (macOS, Windows).
        let project = tagged_target(&home.join("code/team/app"));
        let places = Places {
            home: home.clone(),
            managed: Vec::new(),
            worktrees: Vec::new(),
            counted: vec![home.join("gitoodo-worktrees")],
        };
        let mut found = unmanaged_build(&places);
        found.sort();
        let mut want = vec![adhoc, nested, project];
        want.sort();
        assert_eq!(found, want);
    }

    #[test]
    fn a_worker_machines_suggestion_is_checked_again_before_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let target = tagged_target(&home.join("src/app"));
        let places = Places {
            home: home.clone(),
            managed: Vec::new(),
            worktrees: Vec::new(),
            counted: vec![home.join(".cache/gitoodo-build")],
        };
        let host = super::super::system::Host;
        let mut guards = Guards::new(&host);
        let now = crate::hygiene::now_secs();
        let later = now + 2 * REST_SECS;
        let s = removal("build_elsewhere", &target);
        // Just written: neither offered nor removed.
        assert!(rested(vec![s.clone()], &mut guards, now).is_empty());
        assert_eq!(
            still_offered(&s, &places, &mut guards, now),
            Err("changed-recently")
        );
        // Rested: offered with its age, and still one.
        let offered = rested(vec![s.clone()], &mut guards, later);
        assert_eq!(offered.len(), 1);
        assert!(offered[0].changed.is_some_and(|t| t <= now));
        assert_eq!(still_offered(&s, &places, &mut guards, later), Ok(()));
        // Not to be removed as a whole, inside a place of Gitoodo's, no longer build output, gone.
        let mut reveal = s.clone();
        reveal.act = Act::Reveal;
        assert_eq!(
            still_offered(&reveal, &places, &mut guards, later),
            Err("not-removable")
        );
        let own = tagged_target(&home.join(".cache/gitoodo-build"));
        assert_eq!(
            still_offered(
                &removal("build_elsewhere", &own),
                &places,
                &mut guards,
                later
            ),
            Err("gitoodo-place")
        );
        std::fs::remove_file(target.join("CACHEDIR.TAG")).unwrap();
        assert_eq!(
            still_offered(&s, &places, &mut guards, later),
            Err("no-build-output")
        );
        std::fs::remove_dir_all(&target).unwrap();
        assert_eq!(still_offered(&s, &places, &mut guards, later), Err("gone"));
        // `node_modules` stays one only next to its `package.json`.
        let modules = home.join("web/node_modules");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::write(modules.join("x.js"), "1").unwrap();
        let m = removal("build_elsewhere", &modules);
        assert_eq!(
            still_offered(&m, &places, &mut guards, later),
            Err("no-build-output")
        );
        std::fs::write(home.join("web/package.json"), "{}").unwrap();
        assert_eq!(still_offered(&m, &places, &mut guards, later), Ok(()));
    }

    #[test]
    fn paths_are_shown_as_people_write_them() {
        assert_eq!(
            shown(Path::new(r"\\?\C:\Users\me\w1162")),
            r"C:\Users\me\w1162"
        );
        assert_eq!(shown(Path::new(r"\\?\UNC\nas\share")), r"\\?\UNC\nas\share");
        assert_eq!(shown(Path::new("/home/me/w1162")), "/home/me/w1162");
        let mut s = removal("build_elsewhere", Path::new("/home/me/w1162/target"));
        s.changed = Some(42);
        let offer = Offer::of(&s);
        assert_eq!(
            (offer.path.as_str(), offer.changed, offer.kind.as_str()),
            ("/home/me/w1162/target", Some(42), "build_elsewhere")
        );
        // The age is optional on the wire: an older satellite's state reads.
        let json = serde_json::to_string(&offer).unwrap();
        assert!(json.contains("\"changed\":42"));
        let mut bare: serde_json::Value = serde_json::from_str(&json).unwrap();
        bare.as_object_mut().unwrap().remove("changed");
        bare.as_object_mut().unwrap().remove("complete");
        let read: Offer = serde_json::from_value(bare).unwrap();
        assert_eq!((read.changed, read.complete), (None, false));
    }

    #[test]
    fn only_removable_suggestions_can_be_carried_out() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let target = dir.path().join("p/target");
        std::fs::create_dir_all(&target).unwrap();
        let reveal = Suggestion {
            id: "r".into(),
            kind: "models".into(),
            path: target.clone(),
            bytes: 1,
            complete: true,
            act: Act::Reveal,
            tree: None,
            history: None,
            advice: None,
            why: None,
            changed: None,
        };
        super::super::status::update(&state, |s| s.suggestions = vec![reveal]).unwrap();
        let rules = remove::Rules {
            home: dir.path().to_path_buf(),
            exclude: Vec::new(),
        };
        let host = super::super::system::Host;
        let ask = |id| Confirmed { id, days: &[] };
        assert_eq!(
            act(
                &state,
                ask("r"),
                &rules,
                &host,
                &decide::Pulls::default(),
                0
            ),
            Err("not-removable".into())
        );
        assert_eq!(
            act(
                &state,
                ask("x"),
                &rules,
                &host,
                &decide::Pulls::default(),
                0
            ),
            Err("unknown-suggestion".into())
        );
        assert_eq!(path_of(&state, "r"), Some(target));
    }
}
