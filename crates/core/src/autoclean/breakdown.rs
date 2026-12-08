//! What "other programs" on the Storage page are made of (report section 8): named parts,
//! measured clone-aware and each inode once, each within a time and entry budget ("at least"
//! when it ran out). Gitoodo's own worktrees, its data and the agents' data of its runs are
//! counted on the page already and left out here; the permission-protected folders are never
//! walked and stay in the remainder with the system, the apps' data and personal files.

use super::size::{Budget, Meter, Size};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One named part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// `build`, `projects`, `temp`, `caches`, `xcode`, `agents`, `apps`.
    pub key: String,
    pub bytes: u64,
    /// `false`: at least this much.
    pub complete: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakdown {
    pub at: i64,
    pub parts: Vec<Part>,
}

/// Where to look.
pub struct Places {
    pub home: PathBuf,
    /// Managed checkouts and their worktrees (not Gitoodo's run worktrees).
    pub trees: Vec<PathBuf>,
    pub temp: Vec<PathBuf>,
    /// Counted elsewhere on the page (Gitoodo's worktree root, its data, the agents' data of
    /// its runs): never counted here.
    pub counted: Vec<PathBuf>,
    /// The agents' data of Gitoodo's runs, already counted on the page; taken off `agents`.
    pub agent_bytes: u64,
}

/// Build output folders at the top of a worktree.
const BUILD: &[&str] = &[
    "target",
    "node_modules",
    ".build",
    ".next",
    ".turbo",
    ".gradle",
    "build",
    "dist",
];

fn existing(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect()
}

fn part(meter: &mut Meter, key: &str, roots: &[PathBuf]) -> Part {
    let mut size = Size::zero();
    for root in roots {
        size = size.plus(meter.measure(root, Budget::new(Duration::from_secs(90), 4_000_000)));
    }
    // What was measured is not measured again by a later part.
    meter.skip.extend(roots.iter().cloned());
    Part {
        key: key.to_owned(),
        bytes: size.bytes,
        complete: size.complete,
    }
}

/// Measures the parts (minutes on a full disk: runs on a background thread). Once `cancel`
/// fired, the walks end at once and the parts read "at least".
#[must_use]
pub fn measure(places: &Places, now: i64, cancel: &super::Cancel) -> Breakdown {
    let home = &places.home;
    let mut meter = Meter::new(home);
    meter.stop = Some(cancel.clone());
    meter.skip.extend(places.counted.iter().cloned());
    let build = existing(
        places
            .trees
            .iter()
            .flat_map(|t| BUILD.iter().map(move |b| t.join(b))),
    );
    let mut parts = vec![part(&mut meter, "build", &build)];
    parts.push(part(
        &mut meter,
        "projects",
        &existing(places.trees.iter().cloned()),
    ));
    parts.push(part(
        &mut meter,
        "temp",
        &existing(places.temp.iter().cloned()),
    ));
    let caches: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![
            home.join("Library/Caches"),
            home.join(".cache"),
            home.join(".npm"),
            home.join(".cargo"),
            home.join(".rustup"),
            home.join(".gradle"),
            home.join("go/pkg"),
            home.join(".pub-cache"),
            home.join(".dartServer"),
            home.join(".m2"),
            home.join(".nuget"),
        ]
    } else if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join("AppData/Local"));
        vec![
            local.join("npm-cache"),
            local.join("pnpm"),
            local.join("ms-playwright"),
            home.join(".cargo"),
            home.join(".rustup"),
            home.join(".gradle"),
            home.join(".nuget"),
            home.join("go/pkg"),
        ]
    } else {
        vec![
            home.join(".cache"),
            home.join(".npm"),
            home.join(".cargo"),
            home.join(".rustup"),
            home.join(".gradle"),
            home.join("go/pkg"),
            home.join(".pub-cache"),
            home.join(".dartServer"),
            home.join(".m2"),
            home.join(".nuget"),
        ]
    };
    parts.push(part(&mut meter, "caches", &existing(caches)));
    if cfg!(target_os = "macos") {
        parts.push(part(
            &mut meter,
            "xcode",
            &existing([home.join("Library/Developer")]),
        ));
    }
    let mut agents = part(
        &mut meter,
        "agents",
        &existing([
            home.join(".claude"),
            home.join(".codex"),
            home.join(".gemini"),
            home.join(".local/share/claude"),
        ]),
    );
    agents.bytes = agents.bytes.saturating_sub(places.agent_bytes);
    parts.push(agents);
    if cfg!(target_os = "macos") {
        let apps: Vec<PathBuf> =
            existing([PathBuf::from("/Applications"), home.join("Applications")])
                .into_iter()
                .filter(|p| super::guard::on_home_volume(p, home))
                .collect();
        parts.push(part(&mut meter, "apps", &apps));
    }
    parts.retain(|p| p.bytes > 0);
    Breakdown { at: now, parts }
}

/// Whether `path` lies in one of `roots`.
#[must_use]
pub fn inside(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|r| path.starts_with(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoclean::tests::write_synced;

    #[test]
    fn parts_never_count_a_folder_twice() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let tree = home.join("dev/repo");
        std::fs::create_dir_all(tree.join("target/debug")).unwrap();
        write_synced(&tree.join("target/debug/a"), 1, 200_000);
        write_synced(&tree.join("main.rs"), 1, 50_000);
        let counted = home.join("dev/gitoodo-worktrees");
        std::fs::create_dir_all(&counted).unwrap();
        write_synced(&counted.join("big"), 1, 900_000);
        let places = Places {
            home: home.clone(),
            trees: vec![tree.clone(), counted.clone()],
            temp: Vec::new(),
            counted: vec![counted],
            agent_bytes: 0,
        };
        let b = measure(&places, 1, &crate::autoclean::Cancel::new());
        let get = |k: &str| b.parts.iter().find(|p| p.key == k).map_or(0, |p| p.bytes);
        assert!(
            get("build") >= 200_000 && get("build") < 300_000,
            "{}",
            get("build")
        );
        assert!(
            get("projects") >= 50_000 && get("projects") < 150_000,
            "{}",
            get("projects")
        );
        assert!(inside(&tree, &[home]));
    }
}
