//! Build output of the repositories Gitoodo manages, their linked worktrees and the agent
//! worktrees inside them (B1 Rust `target/`, B2 `node_modules`, B3 framework caches, B6 SwiftPM).
//! Gitoodo's own run worktrees have their own rule and are left out here. A folder goes only
//! when git ignores it and tracks nothing in it; no process may work in the worktree (B1: no
//! build tool works in it, nothing in the folder is open and cargo's lock is free).

use super::{estimate, need, rested, subdirs};
use crate::autoclean::size::{self, Budget};
use crate::autoclean::system::{Cmd, Owner};
use crate::autoclean::{Context, DAY, Item, REPO_BUILT_RECENTLY_SECS, Reason, Step, guard, stage};
use crate::hygiene::git;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The checkouts and worktrees to look at: every managed checkout, its worktrees that still
/// exist and the worktrees tools keep inside it, without Gitoodo's own run worktrees.
pub fn trees(ctx: &Context<'_>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for checkout in &ctx.managed {
        let listed = git(checkout, &["worktree", "list", "--porcelain"])
            .map(|t| crate::hygiene::scan::parse_worktrees(&t))
            .unwrap_or_default();
        let mut paths: Vec<PathBuf> = listed
            .into_iter()
            .filter(|e| !e.prunable)
            .map(|e| e.path)
            .collect();
        if paths.is_empty() {
            paths.push(checkout.clone());
        }
        paths.extend(inner_worktrees(checkout));
        for p in paths {
            let p = std::fs::canonicalize(&p).unwrap_or(p);
            if p.is_dir() && !ctx.handled_elsewhere(&p) && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Worktrees agents and tools keep inside a checkout (`<checkout>/.<tool>/worktrees/<name>`,
/// #1447), also when git no longer lists them: a folder there whose `.git` is a file naming a
/// git folder.
fn inner_worktrees(checkout: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for hidden in subdirs(checkout) {
        let hidden_name = hidden.file_name().map(|n| n.to_string_lossy().into_owned());
        if hidden_name.is_none_or(|n| !n.starts_with('.') || n == ".git") {
            continue;
        }
        for tree in subdirs(&hidden.join("worktrees")) {
            let link = tree.join(".git");
            let is_file = std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_file());
            if is_file
                && std::fs::read_to_string(&link)
                    .is_ok_and(|t| t.trim_start().starts_with("gitdir:"))
            {
                out.push(tree);
            }
        }
    }
    out
}

/// Unix seconds of the last activity in a worktree: commits, index and checkouts, and the
/// files it changed or added (an agent at work writes there).
pub(crate) fn activity(tree: &Path) -> Option<i64> {
    let mut latest = size::modified(tree)?;
    if let Ok(dir) = git(tree, &["rev-parse", "--absolute-git-dir"]) {
        let dir = PathBuf::from(dir.trim());
        for name in ["index", "HEAD", "logs/HEAD", "ORIG_HEAD"] {
            if let Some(t) = size::modified(&dir.join(name)) {
                latest = latest.max(t);
            }
        }
    } else {
        return None;
    }
    let status = git(
        tree,
        &["status", "--porcelain", "-z", "--untracked-files=normal"],
    )
    .ok()?;
    for entry in status.split('\0').take(5_000) {
        let Some(rel) = entry.get(3..) else { continue };
        if let Some(t) = size::modified(&tree.join(rel)) {
            latest = latest.max(t);
        }
    }
    Some(latest)
}

/// Whether git ignores `rel` (a folder of `tree`) and tracks nothing in it.
pub(crate) fn ignored_untracked(tree: &Path, rel: &str) -> bool {
    git(tree, &["check-ignore", "-q", "--", rel]).is_ok()
        && git(tree, &["ls-files", "-z", "--", rel]).is_ok_and(|t| t.is_empty())
}

/// A real folder (no link) at `path`.
fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Seconds without a write after which a profile counts as not built right now (a build that
/// just ended often goes on with the next command).
const BUILT_JUST_NOW_SECS: i64 = 10 * 60;
/// Seconds without a build after which a whole `target/` may go while the disk runs low.
const LOW_IDLE_SECS: i64 = 3600;
/// Days a tree and its build folder rest before the whole folder goes on the interval; profiles
/// other than the newest go after as many days without a build.
const WHOLE_AFTER_DAYS: i64 = 3;
/// Days a repository rests before its `node_modules` go: 14, 7 while the disk runs low.
const fn modules_days(reason: Reason) -> i64 {
    if reason.eager() { 7 } else { 14 }
}
/// Days framework caches and SwiftPM output rest before they go: 3, 1 while the disk runs low.
const fn cache_days(reason: Reason) -> i64 {
    if reason.eager() { 1 } else { 3 }
}

/// Whether the pass is one for short space in the user's repositories: recently used build
/// output goes too, only a recent build keeps it (`super::super::repo_guard`).
const fn short(reason: Reason) -> bool {
    matches!(reason, Reason::ReposShort { .. })
}

/// B1: Rust `target/`. On its interval: `incremental/` of a profile not built for a day,
/// profiles that are not the newest of their `target/` after 3 days without a build, the whole
/// folder once the tree and the folder rested 3 days. While the disk runs low, in stages and the oldest
/// build first (#1445, #1447): every `incremental/` not written in the last minutes, the profiles
/// that are not the newest of their `target/` and were not built for a day, then the whole
/// folder once nothing was built in it for an hour. A pass for short space in the user's
/// repositories takes the same steps once nothing was built for [`REPO_BUILT_RECENTLY_SECS`].
/// `criterion/` or `package/` keep the folder
/// (only its profiles go). Every step needs cargo's lock free, nothing open in the folder and no
/// build tool working in the tree; a `target/` that is a link, or that cargo does not use
/// (`CARGO_TARGET_DIR` elsewhere), stays.
pub fn rust(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let cargo = need(ctx, "cargo")?;
    let mut steps = Vec::new();
    for tree in trees(ctx) {
        if ctx.cancel.is_cancelled() {
            break;
        }
        if !tree.join("Cargo.toml").is_file() {
            continue;
        }
        match rust_tree(ctx, &cargo, &tree, reason) {
            Ok(mut s) => steps.append(&mut s),
            // What stays is listed with its reason (the report, the Storage page).
            Err(why) => steps.push(Step::keep(Item::RustTarget, tree.join("target"), &why)),
        }
    }
    Ok(steps)
}

fn rust_tree(
    ctx: &Context<'_>,
    cargo: &Path,
    tree: &Path,
    reason: Reason,
) -> Result<Vec<Step>, String> {
    let target = tree.join("target");
    match std::fs::symlink_metadata(&target) {
        Err(_) => return Ok(Vec::new()),
        // A link is never followed: what it points to may be shared or the user's.
        Ok(m) if !m.is_dir() => return Err("target-is-link".into()),
        Ok(_) => {}
    }
    let meta = Cmd::new(
        cargo,
        &[
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
        ],
        tree,
        Duration::from_secs(30),
    )
    .env("RUSTUP_AUTO_INSTALL", "0")
    .env("CARGO_NET_OFFLINE", "true");
    let ran = ctx.sys.run(&meta);
    let text = ran.ok().ok_or("cargo-metadata-failed")?;
    let named = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("target_directory")?.as_str().map(PathBuf::from))
        .ok_or("cargo-metadata-unreadable")?;
    if std::fs::canonicalize(&named).ok() != std::fs::canonicalize(&target).ok() {
        return Err("target-elsewhere".into());
    }
    if !guard::cachedir_tag(&target) {
        return Err("no-cachedir-tag".into());
    }
    if !ignored_untracked(tree, "target") {
        return Err("target-not-ignored-or-tracked".into());
    }
    let (profiles, locks) = profiles(&target);
    let mut built = Vec::new();
    for p in profiles {
        let at = profile_built(&p).ok_or("activity-unknown")?;
        built.push((p, at));
    }
    let keeps_whole = built
        .iter()
        .any(|(p, _)| p.join("criterion").exists() || p.join("package").exists())
        || target.join("criterion").exists()
        || target.join("package").exists();
    let tree_steps = TreeSteps {
        ctx,
        tree,
        target: &target,
        locks: &locks,
        reason,
    };
    let steps = if reason.eager() {
        tree_steps.low(&built, keeps_whole)
    } else {
        let newest = built.iter().map(|(_, t)| *t).max();
        let target_at = size::modified(&target).ok_or("activity-unknown")?;
        let target_idle = ctx.days_since(newest.unwrap_or(target_at).max(target_at));
        let worked = activity(tree).ok_or("activity-unknown")?;
        tree_steps.scheduled(&built, keeps_whole, target_idle, ctx.days_since(worked))
    };
    if steps.is_empty() {
        return Err(if built.is_empty() {
            "no-build-profiles".into()
        } else {
            "built-recently".into()
        });
    }
    Ok(steps)
}

/// The steps of one `target/`.
struct TreeSteps<'c, 'a> {
    ctx: &'c Context<'a>,
    tree: &'c Path,
    target: &'c Path,
    /// Every profile's `.cargo-lock`.
    locks: &'c [PathBuf],
    reason: Reason,
}

impl TreeSteps<'_, '_> {
    /// A removal of `dir` (strictly below `scope`): nothing in it open, no build tool in the
    /// tree, the given locks free.
    fn step(&self, dir: PathBuf, scope: &Path, stage: u8, used: i64, locks: Vec<PathBuf>) -> Step {
        let bytes = estimate(&dir, self.ctx);
        let mut step = Step::remove(Item::RustTarget, dir, scope.to_path_buf(), bytes);
        step.builds_in = vec![self.tree.to_path_buf()];
        step.locks = locks;
        step.stage = stage;
        step.last_used = Some(used);
        step
    }

    fn scheduled(
        &self,
        built: &[(PathBuf, i64)],
        keeps_whole: bool,
        target_idle: i64,
        tree_idle: i64,
    ) -> Vec<Step> {
        let newest = built.iter().map(|(_, t)| *t).max().unwrap_or(0);
        if !keeps_whole && target_idle.min(tree_idle) >= WHOLE_AFTER_DAYS {
            return vec![self.step(
                self.target.to_path_buf(),
                self.tree,
                stage::WHOLE_TARGET,
                newest,
                self.locks.to_vec(),
            )];
        }
        let now = self.ctx.now;
        let mut steps: Vec<Step> = built
            .iter()
            .map(|(p, t)| (p.join("incremental"), p, *t))
            .filter(|(i, _, t)| real_dir(i) && now - t >= DAY)
            .map(|(i, p, t)| self.step(i, p, stage::INCREMENTAL, t, vec![p.join(".cargo-lock")]))
            .collect();
        for (p, t) in built {
            if *t < newest && now - t >= WHOLE_AFTER_DAYS * DAY {
                steps.push(self.step(
                    p.clone(),
                    self.target,
                    stage::STALE_PROFILE,
                    *t,
                    vec![p.join(".cargo-lock")],
                ));
            }
        }
        steps
    }

    fn low(&self, built: &[(PathBuf, i64)], keeps_whole: bool) -> Vec<Step> {
        let now = self.ctx.now;
        let Some(newest) = built.iter().map(|(_, t)| *t).max() else {
            return Vec::new();
        };
        // Space is short in the user's repositories: only a recent build keeps anything.
        let (just_now, stale, idle) = if short(self.reason) {
            (
                REPO_BUILT_RECENTLY_SECS,
                REPO_BUILT_RECENTLY_SECS,
                REPO_BUILT_RECENTLY_SECS,
            )
        } else {
            (BUILT_JUST_NOW_SECS, DAY, LOW_IDLE_SECS)
        };
        let mut steps = Vec::new();
        for (p, t) in built {
            let incremental = p.join("incremental");
            if now - t >= just_now && real_dir(&incremental) {
                steps.push(self.step(
                    incremental,
                    p,
                    stage::INCREMENTAL,
                    *t,
                    vec![p.join(".cargo-lock")],
                ));
            }
        }
        for (p, t) in built {
            if *t < newest && now - t >= stale {
                steps.push(self.step(
                    p.clone(),
                    self.target,
                    stage::STALE_PROFILE,
                    *t,
                    vec![p.join(".cargo-lock")],
                ));
            }
        }
        if now - newest >= idle {
            if keeps_whole {
                for (p, t) in built {
                    steps.push(self.step(
                        p.clone(),
                        self.target,
                        stage::WHOLE_TARGET,
                        *t,
                        vec![p.join(".cargo-lock")],
                    ));
                }
            } else {
                steps.push(self.step(
                    self.target.to_path_buf(),
                    self.tree,
                    stage::WHOLE_TARGET,
                    newest,
                    self.locks.to_vec(),
                ));
            }
        }
        steps
    }
}

/// The profile folders of a `target/` (`debug`, `release`, `<triple>/debug` …): those holding a
/// `.cargo-lock`, with the lock files.
fn profiles(target: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut found = Vec::new();
    for dir in subdirs(target) {
        if dir.join(".cargo-lock").exists() {
            found.push(dir);
        } else {
            found.extend(
                subdirs(&dir)
                    .into_iter()
                    .filter(|d| d.join(".cargo-lock").exists()),
            );
        }
    }
    let locks = found.iter().map(|p| p.join(".cargo-lock")).collect();
    (found, locks)
}

/// The last build of a profile: the newest write in its top two levels (cargo touches
/// `.fingerprint`, `deps` and the lock on every build).
fn profile_built(profile: &Path) -> Option<i64> {
    size::newest_write(profile, 2, Budget::new(Duration::from_secs(20), 500_000))
}

/// B2: `node_modules` of a worktree that rested 14 days (7 while the disk runs low; when space
/// is short in the user's repositories, any not installed or written to within
/// [`REPO_BUILT_RECENTLY_SECS`]); the lockfile installs them again. Needs a manifest, a lockfile
/// and an install marker; never a Plug'n'Play project.
pub fn node_modules(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for tree in trees(ctx) {
        let modules = tree.join("node_modules");
        if !real_dir(&modules) || !tree.join("package.json").is_file() {
            continue;
        }
        let locked = [
            "package-lock.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lock",
            "bun.lockb",
        ]
        .iter()
        .any(|l| tree.join(l).is_file());
        let installed = [
            ".package-lock.json",
            ".modules.yaml",
            ".yarn-integrity",
            ".yarn-state.yml",
        ]
        .iter()
        .any(|m| modules.join(m).is_file());
        let pnp = tree.join(".pnp.cjs").exists() || tree.join(".pnp.js").exists();
        if !locked || !installed || pnp {
            continue;
        }
        if !ignored_untracked(&tree, "node_modules") {
            continue;
        }
        // When space is short, the pass's own check of the last install or write decides.
        let idle_days = if short(reason) {
            Some(i64::MAX)
        } else {
            activity(&tree).map(|t| ctx.days_since(t))
        };
        match idle_days {
            None => {
                steps.push(Step::keep(Item::NodeModules, modules, "activity-unknown"));
                continue;
            }
            Some(d) if d < modules_days(reason) => {
                steps.push(Step::keep(Item::NodeModules, modules, "used-recently"));
                continue;
            }
            Some(_) => {}
        }
        let bytes = estimate(&modules, ctx);
        let mut step = Step::remove(Item::NodeModules, modules, tree.clone(), bytes).owned_by(&[
            Owner::exe("npm"),
            Owner::exe("pnpm"),
            Owner::exe("yarn"),
            Owner::exe("bun"),
        ]);
        step.quiet = vec![tree.clone()];
        steps.push(step);
    }
    Ok(steps)
}

/// Framework caches at the top of a worktree, each with the file that shows its tool is used
/// there. Never generic names (`dist`, `build`, `out`, `coverage`).
const FRAMEWORK: &[(&str, &[&str])] = &[
    (".next/cache", &["package.json"]),
    (".turbo", &["turbo.json", "package.json"]),
    (".parcel-cache", &["package.json"]),
    (".vite", &["package.json"]),
    (".angular/cache", &["angular.json"]),
    (".svelte-kit", &["svelte.config.js", "svelte.config.ts"]),
    (".nuxt", &["nuxt.config.ts", "nuxt.config.js"]),
    (".swc", &["package.json"]),
    (".eslintcache", &["package.json"]),
    (
        ".pytest_cache",
        &["pyproject.toml", "pytest.ini", "setup.cfg", "tox.ini"],
    ),
    (".mypy_cache", &["pyproject.toml", "mypy.ini", "setup.cfg"]),
    (
        ".ruff_cache",
        &["pyproject.toml", "ruff.toml", ".ruff.toml"],
    ),
];

/// Folders never entered while looking for `__pycache__`.
const NOT_ENTERED: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    ".build",
    ".tox",
];

/// B3: framework caches untouched for 3 days (1 while the disk runs low; when space is short in
/// the user's repositories, the pass's own check decides).
pub fn framework(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for tree in trees(ctx) {
        let mut found: Vec<String> = FRAMEWORK
            .iter()
            .filter(|(rel, markers)| {
                tree.join(rel)
                    .symlink_metadata()
                    .is_ok_and(|m| !m.file_type().is_symlink())
                    && markers.iter().any(|m| tree.join(m).is_file())
            })
            .map(|(rel, _)| (*rel).to_owned())
            .collect();
        found.extend(pycaches(&tree));
        for rel in found {
            let path = tree.join(&rel);
            if !ignored_untracked(&tree, &rel) {
                continue;
            }
            if !short(reason) && !rested(&path, cache_days(reason), ctx) {
                steps.push(Step::keep(Item::FrameworkCaches, path, "used-recently"));
                continue;
            }
            let bytes = estimate(&path, ctx);
            steps.push(Step::remove(
                Item::FrameworkCaches,
                path,
                tree.clone(),
                bytes,
            ));
        }
    }
    Ok(steps)
}

/// `__pycache__` folders next to Python files, down to six levels.
fn pycaches(tree: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(tree.to_path_buf(), 0_usize)];
    while let Some((dir, level)) = stack.pop() {
        for sub in subdirs(&dir) {
            let name = sub
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name == "__pycache__" {
                if let Ok(rel) = sub.strip_prefix(tree) {
                    out.push(rel.to_string_lossy().into_owned());
                }
            } else if level < 6 && !NOT_ENTERED.contains(&name.as_str()) {
                stack.push((sub, level + 1));
            }
        }
        if out.len() > 2_000 {
            break;
        }
    }
    out
}

/// B6: SwiftPM build output (`.build/<triple>`, `.build/out`) after 3 idle days (1 while the
/// disk runs low; when space is short in the user's repositories, the pass's own check
/// decides); never `checkouts`, `repositories` or `artifacts`.
pub fn swift(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for tree in trees(ctx) {
        let build = tree.join(".build");
        if !tree.join("Package.swift").is_file() || !real_dir(&build) {
            continue;
        }
        if !ignored_untracked(&tree, ".build") {
            continue;
        }
        for dir in subdirs(&build) {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let output = name == "out" || name.matches('-').count() >= 2;
            if !output {
                continue;
            }
            if !short(reason) && !rested(&dir, cache_days(reason), ctx) {
                steps.push(Step::keep(Item::SwiftBuild, dir, "used-recently"));
                continue;
            }
            let bytes = estimate(&dir, ctx);
            steps.push(
                Step::remove(Item::SwiftBuild, dir, build.clone(), bytes).owned_by(&[
                    Owner::exe("swift-build"),
                    Owner::exe("swift-frontend"),
                    Owner::exe("sourcekit-lsp"),
                ]),
            );
        }
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_triples_and_framework_names_are_told_apart() {
        assert!("arm64-apple-macosx".matches('-').count() >= 2);
        assert!("checkouts".matches('-').count() < 2);
        assert!(
            !FRAMEWORK
                .iter()
                .any(|(n, _)| ["dist", "build", "out", "coverage"].contains(n))
        );
    }
}
