//! Leftovers with a fixed place: A4 orphaned run temp folders, B13 the Dart analysis store, B15
//! old agent CLI versions, B17 browser code-signing clones, B18 temp leftovers, B19 crash
//! reports and logs, B22 the packages `npx` installed for one run, B23 old releases of agent
//! packages.

use super::{env_path, estimate, mac_only, need, newest, prune_estimate, subdirs, tool_root};
use crate::autoclean::system::Owner;
use crate::autoclean::{Context, DAY, Item, Reason, Step, guard, run_tmp};
use std::path::{Path, PathBuf};

fn canonical(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().filter(|p| p.is_dir())
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A4: run temp folders whose run has no lease any more and that rested an hour (a run that
/// ended without removing its folder).
pub fn run_temp(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let Some(root) = canonical(&ctx.run_temp) else {
        return Ok(Vec::new());
    };
    let active: Vec<String> = ctx.active_runs.iter().map(|k| run_tmp::name(k)).collect();
    let mut steps = Vec::new();
    for dir in subdirs(&root) {
        if active.contains(&name_of(&dir)) {
            continue;
        }
        if newest(&dir).is_none_or(|t| ctx.now - t < 3_600) {
            continue;
        }
        let bytes = estimate(&dir, ctx);
        steps.push(Step::remove(Item::RunTemp, dir, root.clone(), bytes));
    }
    Ok(steps)
}

/// B13: files of the Dart analysis server's byte store that rested 30 days (a day under
/// pressure), while no Dart tool runs.
pub fn dart(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let base = if cfg!(windows) {
        env_path("LOCALAPPDATA").ok_or("tool-not-installed")?
    } else {
        ctx.home.clone()
    };
    let Some(store) = canonical(&base.join(".dartServer").join(".analysis-driver")) else {
        return Err("tool-not-installed".into());
    };
    let older = reason.rest_days(30) * DAY;
    let (count, bytes) = prune_estimate(&store, older, ctx);
    if count == 0 {
        return Ok(Vec::new());
    }
    Ok(vec![
        Step::prune(Item::DartAnalysis, store.clone(), store, older, bytes).owned_by(&[
            Owner::exe("dart"),
            Owner::exe("flutter"),
            Owner::exe("dartaotruntime"),
            Owner::with("dart", "language-server"),
        ]),
    ])
}

/// `2.1.30` → comparable parts.
fn version(name: &str) -> Option<Vec<u64>> {
    name.split('.').map(|p| p.parse().ok()).collect()
}

/// Seconds the current version of an agent must be in place before older ones go: a day, an
/// hour while the disk runs low.
const fn settled(reason: Reason) -> i64 {
    if reason.low() { 3600 } else { DAY }
}

/// The versions in `all` (sorted, oldest first) that may go next to `current`: never the
/// current or the newest one, and not the one before the current (a way back) unless the disk
/// runs low.
fn old_versions<T: Ord + Clone>(all: &[(T, PathBuf)], current: &T, reason: Reason) -> Vec<PathBuf> {
    let newest = all.last().map(|(v, _)| v.clone());
    let previous = all
        .iter()
        .map(|(v, _)| v)
        .filter(|v| *v < current)
        .max()
        .cloned();
    all.iter()
        .filter(|(v, _)| {
            v != current
                && Some(v) != newest.as_ref()
                && (reason.low() || Some(v) != previous.as_ref())
        })
        .map(|(_, p)| p.clone())
        .collect()
}

/// B15: old versions of the agent CLI. The current one (where its launcher points), the newest,
/// the one before the current (not while the disk runs low) and any in use stay; only once the
/// current one is a day old (an hour when low). If the launcher cannot be read, nothing goes.
pub fn agent_cli(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let Some(versions) = canonical(&ctx.home.join(".local/share/claude/versions")) else {
        return Err("tool-not-installed".into());
    };
    let launcher = ctx.home.join(".local/bin/claude");
    let current = std::fs::read_link(&launcher).map_err(|_| "launcher-unreadable")?;
    let current = name_of(&current);
    let current_v = version(&current).ok_or("launcher-unreadable")?;
    let switched = crate::autoclean::size::modified(&launcher).ok_or("launcher-unreadable")?;
    if ctx.now - switched < settled(reason) {
        return Err("updated-recently".into());
    }
    let mut all: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(&versions)
        .map_err(|_| "versions-unreadable")?
        .flatten()
        .filter_map(|e| Some((version(&e.file_name().to_string_lossy())?, e.path())))
        .collect();
    all.sort();
    let mut steps = Vec::new();
    for path in old_versions(&all, &current_v, reason) {
        let bytes = estimate(&path, ctx);
        steps.push(Step::remove(
            Item::AgentCliVersions,
            path,
            versions.clone(),
            bytes,
        ));
    }
    Ok(steps)
}

/// `0.170.0-aarch64-apple-darwin` → comparable version parts (the build triple left out).
fn release_version(name: &str) -> Option<Vec<u64>> {
    version(name.split('-').next()?)
}

/// B23: old releases of agent packages (`~/.codex/packages/<package>/releases/<version>`), with
/// the rule of B15: the release `current` points to, the newest one and, unless the disk runs
/// low, the one before stay; only once `current` is a day old (an hour when low). A package
/// whose `current` cannot be read keeps everything.
pub fn agent_packages(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let Some(root) = canonical(&ctx.home.join(".codex/packages")) else {
        return Err("tool-not-installed".into());
    };
    let mut steps = Vec::new();
    for package in subdirs(&root) {
        let releases = package.join("releases");
        let link = package.join("current");
        let Ok(current) = std::fs::read_link(&link) else {
            continue;
        };
        let Some(current_v) = release_version(&name_of(&current)) else {
            continue;
        };
        let switched = std::fs::symlink_metadata(&link)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok());
        let mut all: Vec<(Vec<u64>, PathBuf)> = subdirs(&releases)
            .into_iter()
            .filter_map(|p| Some((release_version(&name_of(&p))?, p)))
            .collect();
        all.sort();
        if all.iter().all(|(v, _)| *v != current_v) {
            continue;
        }
        for path in old_versions(&all, &current_v, reason) {
            if switched.is_none_or(|t| ctx.now - t < settled(reason)) {
                steps.push(Step::keep(Item::AgentPackages, path, "updated-recently"));
                continue;
            }
            let bytes = estimate(&path, ctx);
            steps.push(Step::remove(
                Item::AgentPackages,
                path,
                releases.clone(),
                bytes,
            ));
        }
    }
    Ok(steps)
}

/// Days a package `npx` installed must rest before it goes: 14, 3 while the disk runs low.
const fn npx_days(reason: Reason) -> i64 {
    reason.rest_days(14)
}

/// B22: the packages `npx` installed for single runs (`<npm cache>/_npx/<hash>`), untouched for
/// 14 days (1 when low), nothing open and no process naming them; `npx` installs them again
/// when asked. The cache root comes from npm itself.
pub fn npx(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let npm = need(ctx, "npm")?;
    let root = tool_root(ctx, &npm, &["config", "get", "cache"], &[])?;
    let store = root.join("_npx");
    let Some(store) = canonical(&store) else {
        return Ok(Vec::new());
    };
    let mut steps = Vec::new();
    for dir in subdirs(&store) {
        let used = newest(&dir)
            .into_iter()
            .chain(crate::autoclean::size::modified(&dir))
            .max();
        if used.is_none_or(|t| ctx.now - t < npx_days(reason) * DAY) {
            steps.push(Step::keep(Item::NpxCache, dir, "used-recently"));
            continue;
        }
        let bytes = estimate(&dir, ctx);
        steps.push(Step::remove(Item::NpxCache, dir, store.clone(), bytes));
    }
    Ok(steps)
}

/// B17: code-signing clones a browser update left in the per-user `X` folder, a day old and
/// held by no one. Clones share their blocks, so they often free nothing; the estimate says so.
pub fn code_sign_clones(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    mac_only()?;
    let Some(x) = canonical(&ctx.temp).and_then(|t| t.parent().map(|p| p.join("X"))) else {
        return Ok(Vec::new());
    };
    let mut steps = Vec::new();
    for holder in subdirs(&x)
        .into_iter()
        .filter(|d| name_of(d).ends_with(".code_sign_clone"))
    {
        for clone in subdirs(&holder)
            .into_iter()
            .filter(|d| name_of(d).starts_with("code_sign_clone."))
        {
            if newest(&clone).is_none_or(|t| ctx.now - t < DAY) {
                continue;
            }
            let bytes = estimate(&clone, ctx);
            steps.push(Step::remove(
                Item::CodeSignClones,
                clone,
                holder.clone(),
                bytes,
            ));
        }
    }
    Ok(steps)
}

/// Temp entries that are never leftovers: system and session sockets, live agent sessions,
/// Gitoodo's own folder.
const TEMP_KEEP: &[&str] = &[
    "com.apple",
    "claude-",
    "tmux-",
    "ssh-",
    ".X",
    ".ICE-unix",
    ".font-unix",
    ".XIM-unix",
    ".Test-unix",
    "powerlog",
    "TemporaryItems",
    "gitoodo",
    "systemd-private-",
    "snap-private-tmp",
    "launch-",
];

/// B18: top-level temp entries of this user whose newest file is 7 days old (a day under
/// pressure, `Reason::rest_days`), with nothing open inside; in the younger ones, build output
/// ([`temp_build`], #1917).
pub fn temp(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let places: Vec<PathBuf> = std::iter::once(ctx.temp.clone())
        .chain(ctx.shared_temp.clone())
        .collect();
    let mut seen = Vec::new();
    for place in places {
        let Some(dir) = canonical(&place) else {
            continue;
        };
        if seen.contains(&dir) {
            continue;
        }
        seen.push(dir.clone());
        let Ok(list) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in list.flatten() {
            let path = entry.path();
            let name = name_of(&path);
            if TEMP_KEEP.iter().any(|k| name.starts_with(k))
                || ctx.handled_elsewhere(&path)
                || !own(&path)
            {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !(meta.is_dir() || meta.is_file()) {
                continue;
            }
            if newest(&path).is_none_or(|t| ctx.now - t < reason.rest_days(7) * DAY) {
                if meta.is_dir() && !TEMP_NO_DESCENT.iter().any(|k| name == *k) {
                    steps.extend(temp_build(ctx, &path, &dir, reason));
                }
                continue;
            }
            let bytes = estimate(&path, ctx);
            steps.push(Step::remove(Item::TempLeftovers, path, dir.clone(), bytes));
        }
    }
    Ok(steps)
}

/// Top-level temp folders whose build output stays: the agent CLI's live session folders.
const TEMP_NO_DESCENT: &[&str] = &["claude"];

/// Levels below a top-level temp entry looked into for build output: `cmbuild/issue7/app/
/// node_modules` is three.
const TEMP_BUILD_DEPTH: usize = 4;

/// Seconds build output in the temp folder must rest before it goes: a day, an hour while the
/// disk runs low.
const fn temp_build_rest(reason: Reason) -> i64 {
    if reason.eager() { 3600 } else { DAY }
}

/// Build output in a young top-level temp folder (#1917): checks and builds over ssh that keep
/// their checkouts in one temp folder (`%TEMP%\cmbuild\issue7`) keep that folder young, so the
/// 7-day rule never takes it, while its Rust `target/` folders and `node_modules` grow by
/// gigabytes per run. The temp folder holds nothing to keep, and build output is made again by
/// the next build: each such folder goes once nothing was written in it for a day (an hour while
/// the disk runs low), with nothing open in it, no build tool working in its project and cargo's
/// locks free. Links are never followed; managed repositories and folders handled elsewhere stay.
fn temp_build(ctx: &Context<'_>, top: &Path, scope: &Path, reason: Reason) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut stack = vec![(top.to_path_buf(), 0_usize)];
    let mut visited = 0_u32;
    while let Some((dir, level)) = stack.pop() {
        visited += 1;
        if visited > 20_000 || ctx.cancel.is_cancelled() {
            break;
        }
        if ctx.handled_elsewhere(&dir) || ctx.managed.iter().any(|m| dir.starts_with(m)) {
            continue;
        }
        if let Some(locks) = build_output(&dir) {
            let Some(used) = newest(&dir) else {
                continue;
            };
            if ctx.now - used < temp_build_rest(reason) {
                steps.push(Step::keep(Item::TempLeftovers, dir, "built-recently"));
                continue;
            }
            let bytes = estimate(&dir, ctx);
            let project = dir.parent().unwrap_or(scope).to_path_buf();
            let mut step = Step::remove(Item::TempLeftovers, dir, scope.to_path_buf(), bytes);
            step.builds_in = vec![project];
            step.locks = locks;
            step.last_used = Some(used);
            steps.push(step);
            continue;
        }
        if level >= TEMP_BUILD_DEPTH {
            continue;
        }
        for sub in subdirs(&dir) {
            if name_of(&sub) != ".git" {
                stack.push((sub, level + 1));
            }
        }
    }
    steps
}

/// Whether `dir` is build output, with the lock files its tool holds while it builds: a Rust
/// target folder (cargo's `CACHEDIR.TAG`, or its profile layout with `.fingerprint`, whatever
/// the folder is called) or `node_modules` next to a `package.json`.
fn build_output(dir: &Path) -> Option<Vec<PathBuf>> {
    let profiles: Vec<PathBuf> = subdirs(dir)
        .into_iter()
        .filter(|p| p.join(".fingerprint").is_dir())
        .collect();
    if guard::cachedir_tag(dir) || !profiles.is_empty() || dir.join(".rustc_info.json").is_file() {
        return Some(
            subdirs(dir)
                .into_iter()
                .map(|p| p.join(".cargo-lock"))
                .filter(|l| l.is_file())
                .collect(),
        );
    }
    (name_of(dir) == "node_modules"
        && dir
            .parent()
            .is_some_and(|p| p.join("package.json").is_file()))
    .then(Vec::new)
}

/// Whether this user owns `path` (always on Windows, where the temp folder is per user). The
/// process's own user, not the temp folder's owner: on Linux that folder is `/tmp`, owned by
/// root, so nothing in it ever counted as the user's.
fn own(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.uid() == nix::unistd::getuid().as_raw())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// B19: crash reports and app logs older than 30 days.
pub fn crash_logs(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let mut folders = Vec::new();
    if cfg!(target_os = "macos") {
        let logs = ctx.home.join("Library/Logs");
        folders.extend(
            subdirs(&logs)
                .into_iter()
                .filter(|d| !name_of(d).starts_with("com.apple.")),
        );
    } else if cfg!(windows) {
        folders.extend(env_path("LOCALAPPDATA").map(|l| l.join("CrashDumps")));
    } else {
        return Err("not-on-this-system".into());
    }
    let mut steps = Vec::new();
    for dir in folders.iter().filter_map(|d| canonical(d)) {
        let (count, bytes) = prune_estimate(&dir, 30 * DAY, ctx);
        if count > 0 {
            steps.push(Step::prune(
                Item::CrashLogs,
                dir.clone(),
                dir,
                30 * DAY,
                bytes,
            ));
        }
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(version("2.1.10").unwrap() > version("2.1.9").unwrap());
        assert_eq!(version("latest"), None);
        assert!(TEMP_KEEP.iter().any(|k| "claude-501".starts_with(k)));
    }
}
