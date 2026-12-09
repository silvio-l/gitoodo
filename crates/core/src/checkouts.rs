//! The user's own checkouts (#755): which of the repos Gitoodo works on already have a working copy
//! in the folders the user names, and which folders below the home folder hold some, offered as
//! suggestions only. Nothing here writes; the app stores the chosen folders as
//! `dispatch.projects_folders`, where [`crate::repo_clone::resolve`] then finds the copies.
//!
//! Every scan is shallow and reads no more than directory entries and `.git/config` files. The
//! home scan has a time budget, so a huge home folder cannot hold the onboarding up.

use crate::repo_clone::{plain_repo_origin, same_repo};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Levels below a named folder that are searched for repositories: `<folder>/a/b/c`.
pub const SCAN_DEPTH: usize = 3;

/// Folder levels below the home folder that are listed for suggestions (`~/a/b/c`); a repository
/// directly inside one of them counts, so `~/Developer/repos/<owner>/<repo>` is found.
pub const HOME_SCAN_DEPTH: usize = 3;

/// Time the home scan may take before it stops with what it has.
pub const HOME_SCAN_BUDGET: Duration = Duration::from_secs(2);

/// Folders never searched anywhere: build output and dependencies (hidden ones are skipped too).
const SKIPPED: [&str; 4] = ["node_modules", "target", "vendor", "__pycache__"];

/// Folders directly below the home folder that hold no checkouts worth suggesting, or that a scan
/// must not wake up: system and media folders, and cloud-sync folders whose files may only be
/// downloaded on access.
const SKIPPED_IN_HOME: [&str; 22] = [
    "Library",
    "Applications",
    "Pictures",
    "Music",
    "Movies",
    "Videos",
    "Public",
    "AppData",
    "Application Data",
    "Dropbox",
    "OneDrive",
    "Google Drive",
    "GoogleDrive",
    "iCloud Drive",
    "iCloudDrive",
    "Creative Cloud Files",
    "Box",
    "Box Sync",
    "pCloud Drive",
    "MEGA",
    "Nextcloud",
    "Seafile",
];

/// Folders directly below the home folder that macOS guards with a privacy prompt ("Gitoodo would
/// like to access files in your Desktop folder", #1250): listing them is enough to ask. The
/// automatic home scan never opens them, so neither the onboarding nor any start asks for a folder
/// the user did not pick. A folder the user adds with the folder picker is searched like any
/// other; the prompt then belongs to the user's own choice, as it does for the onboarding's
/// explained "search these folders too" ([`scan_guarded`], #1114). iCloud Drive and the other apps' data
/// (also guarded) live below `Library`, which is skipped everywhere.
const GUARDED_ON_MACOS: [&str; 3] = ["Desktop", "Documents", "Downloads"];

/// One repo the orchestrator works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub account: String,
    /// The account's server, matched against `origin`.
    pub base_url: String,
    pub full_name: String,
}

/// A repository found on disk with its `origin` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub path: PathBuf,
    pub origin: String,
    /// Levels below the folder the scan started at.
    pub depth: usize,
}

/// Which folders directly below the starting folder a scan leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopSkip {
    /// A folder the user named: only build output, dependencies and hidden folders.
    None,
    /// The home folder: also system, media and cloud-sync folders.
    Home,
    /// The home folder on macOS: also the folders a privacy prompt guards.
    HomeMacOs,
}

/// Whether a folder of this name is never descended into; `top` applies to the folders directly
/// below the starting folder.
fn skipped(name: &str, top: TopSkip) -> bool {
    name.starts_with('.')
        || SKIPPED.contains(&name)
        || (top != TopSkip::None
            && (SKIPPED_IN_HOME.contains(&name)
                || name.starts_with("OneDrive")
                || name.starts_with("Dropbox")
                || name.starts_with("Google Drive")))
        || (top == TopSkip::HomeMacOs && GUARDED_ON_MACOS.contains(&name))
}

/// Repositories with an `origin` below `root`, at most `max_depth` levels down; the inside of a
/// repository is not searched. Stops early at `deadline`. `top` names the folders directly below
/// `root` that are left out ([`TopSkip`]). Sorted shallowest first, then by path.
fn scan_root(
    root: &Path,
    max_depth: usize,
    deadline: Option<Instant>,
    top: TopSkip,
) -> Vec<Checkout> {
    let mut found = Vec::new();
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), 0usize)]);
    // Breadth first, so a time-out keeps the shallow (likely) copies.
    while let Some((dir, depth)) = queue.pop_front() {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        if depth > 0
            && let Some(origin) = plain_repo_origin(&dir)
        {
            if let Some(origin) = origin {
                found.push(Checkout {
                    path: dir,
                    origin,
                    depth,
                });
            }
            continue;
        }
        if depth >= max_depth {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| {
                let name = e.file_name();
                let top = if depth == 0 { top } else { TopSkip::None };
                !skipped(&name.to_string_lossy(), top)
            })
            // Symbolic links are not followed: no loops, no detours out of the folder.
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        children.sort();
        queue.extend(children.into_iter().map(|c| (c, depth + 1)));
    }
    found.sort_by(|a, b| (a.depth, &a.path).cmp(&(b.depth, &b.path)));
    found
}

/// Repositories in the folders the user named, [`SCAN_DEPTH`] levels deep (a named folder that is
/// itself a repository counts too).
#[must_use]
pub fn scan_folders(folders: &[PathBuf]) -> Vec<Checkout> {
    let mut all = Vec::new();
    for folder in folders {
        if let Some(Some(origin)) = plain_repo_origin(folder) {
            all.push(Checkout {
                path: folder.clone(),
                origin,
                depth: 0,
            });
            continue;
        }
        all.extend(scan_root(folder, SCAN_DEPTH, None, TopSkip::None));
    }
    all
}

/// Repositories below `home` for suggestions: folders [`HOME_SCAN_DEPTH`] levels down are looked
/// into, system, media and cloud-sync folders skipped (on macOS also Desktop, Documents and
/// Downloads, [`GUARDED_ON_MACOS`]), and the scan ends after `budget`.
#[must_use]
pub fn scan_home(home: &Path, budget: Duration) -> Vec<Checkout> {
    scan_home_for(home, budget, cfg!(target_os = "macos"))
}

fn scan_home_for(home: &Path, budget: Duration, macos: bool) -> Vec<Checkout> {
    let top = if macos {
        TopSkip::HomeMacOs
    } else {
        TopSkip::Home
    };
    scan_root(
        home,
        HOME_SCAN_DEPTH + 1,
        Some(Instant::now() + budget),
        top,
    )
}

/// The folders directly below `home` that the home scan leaves out because macOS guards them
/// ([`GUARDED_ON_MACOS`]) and that exist; empty elsewhere. Reading their entries in `home` asks
/// nothing; only listing their contents does.
#[must_use]
pub fn guarded_in_home(home: &Path) -> Vec<PathBuf> {
    guarded_in_home_for(home, cfg!(target_os = "macos"))
}

fn guarded_in_home_for(home: &Path, macos: bool) -> Vec<PathBuf> {
    if !macos {
        return Vec::new();
    }
    GUARDED_ON_MACOS
        .iter()
        .map(|name| home.join(name))
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect()
}

/// What a search of the guarded folders found: the checkouts, and the folders whose contents the
/// system refused to list (the user declined the privacy prompt, or declined it earlier).
#[derive(Debug, Default)]
pub struct GuardedScan {
    pub found: Vec<Checkout>,
    pub denied: Vec<PathBuf>,
    /// The folders whose contents were listed.
    pub listed: Vec<PathBuf>,
}

/// Repositories in `folders` (the guarded folders the user asked to search), [`HOME_SCAN_DEPTH`]
/// levels deep like the rest of the home folder. Opening each folder may ask the user first; the
/// `budget` of each folder starts once that answer is in, so a slow answer costs no results.
#[must_use]
pub fn scan_guarded(folders: &[PathBuf], budget: Duration) -> GuardedScan {
    let mut out = GuardedScan::default();
    for folder in folders {
        match std::fs::read_dir(folder) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                out.denied.push(folder.clone());
            }
            Err(_) => {}
            Ok(_) => {
                out.listed.push(folder.clone());
                out.found.extend(scan_root(
                    folder,
                    HOME_SCAN_DEPTH,
                    Some(Instant::now() + budget),
                    TopSkip::None,
                ));
            }
        }
    }
    out
}

/// The checkout of each target among `found` (the first, i.e. shallowest, match), by index into
/// `targets`.
#[must_use]
pub fn match_targets(found: &[Checkout], targets: &[Target]) -> BTreeMap<usize, PathBuf> {
    let mut out = BTreeMap::new();
    for (i, target) in targets.iter().enumerate() {
        if let Some(c) = found
            .iter()
            .find(|c| same_repo(&c.origin, &target.base_url, &target.full_name))
        {
            out.insert(i, c.path.clone());
        }
    }
    out
}

/// A folder below the home folder that holds copies of some targets: offered, never applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub folder: PathBuf,
    /// How many targets have a copy there.
    pub repos: usize,
}

/// Deepest folder that holds all of `paths`.
fn common_ancestor(paths: &[&Path]) -> Option<PathBuf> {
    let first = paths.first()?;
    let mut common: PathBuf = first.to_path_buf();
    for path in &paths[1..] {
        while !path.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    Some(common)
}

/// Folders to suggest from the home scan: per top-level folder of `home` that holds copies of
/// targets, the deepest folder holding all of them (never `home` itself, never a copy itself), with
/// the number of targets found there. Sorted by count, most first.
#[must_use]
pub fn suggestions(home: &Path, found: &[Checkout], targets: &[Target]) -> Vec<Suggestion> {
    let matched = match_targets(found, targets);
    let mut groups: BTreeMap<PathBuf, Vec<&Path>> = BTreeMap::new();
    for path in matched.values() {
        let Ok(rest) = path.strip_prefix(home) else {
            continue;
        };
        let Some(top) = rest.components().next() else {
            continue;
        };
        let Some(parent) = path.parent() else {
            continue;
        };
        groups.entry(home.join(top)).or_default().push(parent);
    }
    let mut out: Vec<Suggestion> = groups
        .into_iter()
        .filter_map(|(top, parents)| {
            let folder = common_ancestor(&parents).unwrap_or(top);
            (folder != home).then_some(Suggestion {
                repos: parents.len(),
                folder,
            })
        })
        .collect();
    out.sort_by(|a, b| b.repos.cmp(&a.repos).then_with(|| a.folder.cmp(&b.folder)));
    out
}

/// A path for display: below `home` written as `~/...` with `/`.
#[must_use]
pub fn display_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!(
            "~/{}",
            rest.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        ),
        Err(_) => path.display().to_string(),
    }
}

/// Size in bytes of everything below `dir` (symbolic links not followed); 0 when it is missing.
/// Blocking; walks the whole tree.
#[must_use]
pub fn folder_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// The nearest existing folder at or above `path` (the free space of a folder that does not exist
/// yet is that of the volume it will be created on).
#[must_use]
pub fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf)
}

/// Free bytes on the volume of `path` (or its nearest existing parent); `None` when unknown.
/// One system call (`crate::hygiene::disk::space`).
#[must_use]
pub fn free_space(path: &Path) -> Option<u64> {
    crate::hygiene::disk::space(path).map(|s| s.free)
}

/// Above this the clone folder counts as large and the settings say so.
pub const LARGE_CLONE_FOLDER: u64 = 10 * 1024 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const BASE: &str = "https://git.example";

    fn init(dir: &Path, origin: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(dir)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        if let Some(url) = origin {
            git(&["remote", "add", "origin", url]);
        }
    }

    fn target(name: &str) -> Target {
        Target {
            account: "a".into(),
            base_url: BASE.into(),
            full_name: name.into(),
        }
    }

    #[test]
    fn a_guarded_folder_that_fails_otherwise_is_neither_listed_nor_denied() {
        let gone = PathBuf::from("/no/such/folder");
        let scan = scan_guarded(std::slice::from_ref(&gone), HOME_SCAN_BUDGET);
        assert!(scan.listed.is_empty() && scan.denied.is_empty());
    }

    #[test]
    fn named_folders_are_scanned_three_levels_deep_by_origin() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("code");
        init(&p.join("acme/app"), Some("git@git.example:acme/app.git"));
        init(&p.join("x/y/lib"), Some("https://git.example/acme/lib"));
        init(&p.join("x/y/z/deep"), Some("https://git.example/acme/deep"));
        init(
            &p.join("node_modules/app2"),
            Some("https://git.example/acme/app2"),
        );
        init(
            &p.join("other"),
            Some("https://elsewhere.example/acme/other"),
        );
        let found = scan_folders(std::slice::from_ref(&p));
        let targets = [
            target("acme/app"),
            target("acme/lib"),
            target("acme/deep"),
            target("acme/app2"),
            target("acme/other"),
        ];
        let matched = match_targets(&found, &targets);
        assert_eq!(matched.get(&0), Some(&p.join("acme/app")));
        assert_eq!(matched.get(&1), Some(&p.join("x/y/lib")));
        assert!(!matched.contains_key(&2), "four levels down is too deep");
        assert!(!matched.contains_key(&3), "node_modules is skipped");
        assert!(!matched.contains_key(&4), "another server is no match");
    }

    #[test]
    fn a_named_folder_that_is_a_copy_counts() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        init(&app, Some("https://git.example/acme/app.git"));
        let matched = match_targets(
            &scan_folders(std::slice::from_ref(&app)),
            &[target("acme/app")],
        );
        assert_eq!(matched.get(&0), Some(&app));
    }

    #[test]
    fn home_suggestions_name_the_folder_that_holds_the_copies() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        init(
            &h.join("Developer/repos/acme/app"),
            Some("https://git.example/acme/app"),
        );
        init(
            &h.join("Developer/repos/other/lib"),
            Some("git@git.example:other/lib.git"),
        );
        init(&h.join("src/tool"), Some("https://git.example/acme/tool"));
        init(&h.join("Library/x"), Some("https://git.example/acme/x"));
        init(
            &h.join("Dropbox/code/y"),
            Some("https://git.example/acme/y"),
        );
        init(&h.join(".hidden/z"), Some("https://git.example/acme/z"));
        init(
            &h.join("Developer/unrelated"),
            Some("https://x.example/a/b"),
        );
        let found = scan_home(h, HOME_SCAN_BUDGET);
        let targets = [
            target("acme/app"),
            target("other/lib"),
            target("acme/tool"),
            target("acme/x"),
            target("acme/y"),
            target("acme/z"),
        ];
        let got = suggestions(h, &found, &targets);
        assert_eq!(
            got,
            vec![
                Suggestion {
                    folder: h.join("Developer/repos"),
                    repos: 2
                },
                Suggestion {
                    folder: h.join("src"),
                    repos: 1
                },
            ]
        );
        assert_eq!(display_path(&got[0].folder, h), "~/Developer/repos");
    }

    #[test]
    fn the_home_scan_on_macos_never_opens_the_guarded_folders() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        init(&h.join("code/app"), Some("https://git.example/acme/app"));
        for guarded in GUARDED_ON_MACOS {
            init(
                &h.join(guarded).join("lib"),
                Some("https://git.example/acme/lib"),
            );
        }
        let paths = |found: Vec<Checkout>| found.into_iter().map(|c| c.path).collect::<Vec<_>>();
        assert_eq!(
            paths(scan_home_for(h, HOME_SCAN_BUDGET, true)),
            [h.join("code/app")]
        );
        // Elsewhere these are ordinary folders and stay in the scan.
        assert_eq!(
            paths(scan_home_for(h, HOME_SCAN_BUDGET, false)),
            [
                h.join("Desktop/lib"),
                h.join("Documents/lib"),
                h.join("Downloads/lib"),
                h.join("code/app"),
            ]
        );
        // Deeper down, or in a folder the user names, the same names are searched.
        init(
            &h.join("code/Documents/doc"),
            Some("https://git.example/acme/doc"),
        );
        assert!(
            paths(scan_home_for(h, HOME_SCAN_BUDGET, true)).contains(&h.join("code/Documents/doc"))
        );
        assert_eq!(
            paths(scan_folders(&[h.join("Documents")])),
            [h.join("Documents/lib")]
        );
    }

    #[test]
    fn the_guarded_folders_are_searched_only_when_asked() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        init(
            &h.join("Documents/code/acme/app"),
            Some("https://git.example/acme/app"),
        );
        std::fs::create_dir_all(h.join("Desktop")).unwrap();
        assert!(guarded_in_home_for(h, false).is_empty());
        let guarded = guarded_in_home_for(h, true);
        assert_eq!(guarded, [h.join("Desktop"), h.join("Documents")]);
        let scan = scan_guarded(&guarded, HOME_SCAN_BUDGET);
        assert!(scan.denied.is_empty());
        assert_eq!(
            suggestions(h, &scan.found, &[target("acme/app")]),
            [Suggestion {
                folder: h.join("Documents/code/acme"),
                repos: 1
            }]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_guarded_folder_is_reported_as_denied() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let locked = home.path().join("Desktop");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable = std::fs::read_dir(&locked).is_ok(); // root reads anything
        let scan = scan_guarded(std::slice::from_ref(&locked), HOME_SCAN_BUDGET);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !readable {
            assert_eq!(scan.denied, [locked]);
        }
        assert!(scan.found.is_empty());
    }

    #[test]
    fn nothing_found_suggests_nothing_and_the_budget_ends_the_scan() {
        let home = tempfile::tempdir().unwrap();
        init(
            &home.path().join("code/app"),
            Some("https://git.example/acme/app"),
        );
        assert!(suggestions(home.path(), &[], &[target("acme/app")]).is_empty());
        assert!(scan_home(home.path(), Duration::ZERO).is_empty());
    }

    #[test]
    fn folder_size_adds_up_files() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("a/b")).unwrap();
        std::fs::write(root.path().join("a/x"), vec![0u8; 100]).unwrap();
        std::fs::write(root.path().join("a/b/y"), vec![0u8; 50]).unwrap();
        assert_eq!(folder_size(root.path()), 150);
        assert_eq!(folder_size(&root.path().join("none")), 0);
        assert!(free_space(&root.path().join("not/yet")).is_some_and(|f| f > 0));
    }
}
