//! Tool caches, cleaned through the tool's own command where it has one (G9): A1 npm, A2 uv,
//! B7 pnpm, B8 Docker build cache, B10 NuGet, B12 CocoaPods, B14 Go; direct removal where the
//! tool cleans only while it runs (B9 Gradle) or where its own command would remove more than a
//! cache (B11 Homebrew downloads, B21 Playwright browsers).

use super::{env_path, estimate, need, prune_estimate, rested, subdirs, tool_root};
use crate::autoclean::system::{Cmd, Owner};
use crate::autoclean::{Context, DAY, Item, Reason, Step};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TOOL_RUN: Duration = Duration::from_secs(15 * 60);

/// A1: `npm cache verify` cleans unreferenced data offline; never `npm cache clean --force`.
pub fn npm(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let npm = need(ctx, "npm")?;
    let root = tool_root(ctx, &npm, &["config", "get", "cache"], &[])?;
    let store = root.join("_cacache");
    if !store.is_dir() {
        return Ok(Vec::new());
    }
    let cmd = Cmd::new(&npm, &["cache", "verify"], &ctx.home, TOOL_RUN);
    Ok(vec![
        Step::tool(Item::NpmCache, root, cmd, vec![store]).owned_by(&[
            Owner::exe("npm"),
            Owner::exe("npx"),
            Owner::with("node", "npm-cli.js"),
            Owner::with("node", "npx-cli.js"),
        ]),
    ])
}

/// A2: `uv cache prune` (safe to run any time, waits at most a minute for uv's lock).
pub fn uv(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let uv = need(ctx, "uv")?;
    let root = tool_root(ctx, &uv, &["cache", "dir"], &[])?;
    let cmd = Cmd::new(&uv, &["cache", "prune"], &ctx.home, TOOL_RUN).env("UV_LOCK_TIMEOUT", "60");
    Ok(vec![
        Step::tool(Item::UvCache, root.clone(), cmd, vec![root])
            .owned_by(&[Owner::exe("uv"), Owner::exe("uvx")]),
    ])
}

/// B7: `pnpm store prune` drops packages no project references.
pub fn pnpm(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let pnpm = need(ctx, "pnpm")?;
    let root = tool_root(ctx, &pnpm, &["store", "path"], &[])?;
    let cmd = Cmd::new(&pnpm, &["store", "prune"], &ctx.home, TOOL_RUN);
    Ok(vec![
        Step::tool(Item::PnpmStore, root.clone(), cmd, vec![root]).owned_by(&[
            Owner::exe("pnpm"),
            Owner::exe("pnpx"),
            Owner::with("node", "pnpm.cjs"),
            Owner::with("node", "pnpm.mjs"),
        ]),
    ])
}

/// B8: keeps the build cache at most 20 GB; never images, containers or volumes. The daemon
/// must answer and the installed buildx must know `--max-used-space`.
pub fn docker(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let docker = need(ctx, "docker")?;
    let quick = Duration::from_secs(10);
    let info = Cmd::new(
        &docker,
        &["info", "--format", "{{.ServerVersion}}"],
        &ctx.home,
        quick,
    );
    if ctx.sys.run(&info).ok().is_none_or(|v| v.trim().is_empty()) {
        return Err("daemon-not-reachable".into());
    }
    let help = Cmd::new(&docker, &["buildx", "prune", "--help"], &ctx.home, quick);
    if !ctx
        .sys
        .run(&help)
        .ok()
        .is_some_and(|h| h.contains("--max-used-space"))
    {
        return Err("buildx-too-old".into());
    }
    let cmd = Cmd::new(
        &docker,
        &["buildx", "prune", "--force", "--max-used-space", "20gb"],
        &ctx.home,
        TOOL_RUN,
    );
    let mut step = Step::tool(
        Item::DockerBuildCache,
        PathBuf::from("docker"),
        cmd,
        Vec::new(),
    )
    .owned_by(&[
        Owner::with("docker", "build"),
        Owner::with("docker", "compose"),
        Owner::exe("buildkitd"),
    ]);
    step.quiet.clear();
    if let crate::autoclean::Action::Tool { in_vm, .. } = &mut step.action {
        // On macOS and Windows the cache lives in the daemon's disk image, which does not
        // shrink by itself: nothing countable on this disk.
        *in_vm = !cfg!(target_os = "linux");
    }
    Ok(vec![step])
}

/// B9: Gradle cleans its home only while it runs; here old version caches go after 30 days,
/// wrapper distributions after 90 (both after a day under pressure, `Reason::rest_days`). Never
/// `modules-2` (downloaded dependencies) or `jdks`.
pub fn gradle(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let root = env_path("GRADLE_USER_HOME").unwrap_or_else(|| ctx.home.join(".gradle"));
    if !root.is_dir() {
        return Err("tool-not-installed".into());
    }
    crate::autoclean::guard::valid_root(&root, &ctx.home)?;
    let owners = [
        Owner::with("java", "GradleDaemon"),
        Owner::with("java", "KotlinCompileDaemon"),
        Owner::with("java", "GradleWrapperMain"),
        Owner::exe("gradle"),
    ];
    let mut steps = Vec::new();
    let caches = root.join("caches");
    for dir in subdirs(&caches) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let versioned = name.chars().next().is_some_and(|c| c.is_ascii_digit());
        let generic = ["build-cache-", "transforms-", "jars-"]
            .iter()
            .any(|p| name.starts_with(p));
        if name == "modules-2" || name == "jdks" || !(versioned || generic) {
            continue;
        }
        if rested(&dir, reason.rest_days(30), ctx) {
            let bytes = estimate(&dir, ctx);
            steps.push(Step::remove(Item::Gradle, dir, root.clone(), bytes).owned_by(&owners));
        }
    }
    for dir in subdirs(&root.join("wrapper").join("dists")) {
        if rested(&dir, reason.rest_days(90), ctx) {
            let bytes = estimate(&dir, ctx);
            steps.push(Step::remove(Item::Gradle, dir, root.clone(), bytes).owned_by(&owners));
        }
    }
    Ok(steps)
}

/// B10: `dotnet nuget locals <name> --clear` for the HTTP cache, temp and plugin cache after 30
/// quiet days (one under pressure), never when one of them overlaps the package folder.
pub fn nuget(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let dotnet = need(ctx, "dotnet")?;
    let list = Cmd::new(
        &dotnet,
        &["nuget", "locals", "all", "--list"],
        &ctx.home,
        Duration::from_secs(20),
    )
    .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
    .env("DOTNET_NOLOGO", "1");
    let out = ctx.sys.run(&list);
    let text = out.ok().ok_or("root-query-failed")?;
    let places = parse_nuget_locals(text);
    let packages = places
        .iter()
        .find(|(n, _)| n == "global-packages")
        .map(|(_, p)| p.clone())
        .ok_or("root-query-empty")?;
    let owners = [
        Owner::exe("dotnet"),
        Owner::exe("msbuild"),
        Owner::exe("nuget"),
        Owner::exe("VBCSCompiler"),
        Owner::exe("testhost"),
        Owner::exe("devenv"),
        Owner::exe("rider"),
    ];
    let mut steps = Vec::new();
    for (name, path) in &places {
        if !["http-cache", "temp", "plugins-cache"].contains(&name.as_str()) {
            continue;
        }
        if path.starts_with(&packages) || packages.starts_with(path) {
            tracing::info!(event = "autoclean.skipped", item = "B10", target = %path.display(), reason = "overlaps-packages", "skipped");
            continue;
        }
        if crate::autoclean::guard::valid_root(path, &ctx.home).is_err()
            || !rested(path, reason.rest_days(30), ctx)
        {
            continue;
        }
        let cmd = Cmd::new(
            &dotnet,
            &["nuget", "locals", name, "--clear"],
            &ctx.home,
            TOOL_RUN,
        )
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1");
        let mut step =
            Step::tool(Item::Nuget, path.clone(), cmd, vec![path.clone()]).owned_by(&owners);
        step.estimate = Some(estimate(path, ctx));
        steps.push(step);
    }
    Ok(steps)
}

/// `http-cache: /path` lines of `dotnet nuget locals all --list` (older versions prefix
/// `info : `).
fn parse_nuget_locals(text: &str) -> Vec<(String, PathBuf)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim().strip_prefix("info :").map_or(l.trim(), str::trim);
            let (name, path) = l.split_once(": ")?;
            let path = PathBuf::from(path.trim());
            path.is_absolute().then(|| (name.trim().to_owned(), path))
        })
        .collect()
}

/// B11: only downloads older than 30 days (a day under pressure); never `brew cleanup` (it
/// removes installed versions).
pub fn brew(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let brew = need(ctx, "brew")?;
    let root = tool_root(
        ctx,
        &brew,
        &["--cache"],
        &[
            ("HOMEBREW_NO_AUTO_UPDATE", "1"),
            ("HOMEBREW_NO_ANALYTICS", "1"),
        ],
    )?;
    let downloads = root.join("downloads");
    if !downloads.is_dir() {
        return Ok(Vec::new());
    }
    let older = reason.rest_days(30) * DAY;
    let (count, bytes) = prune_estimate(&downloads, older, ctx);
    if count == 0 {
        return Ok(Vec::new());
    }
    Ok(vec![
        Step::prune(Item::BrewDownloads, downloads, root, older, bytes).owned_by(&[
            Owner::exe("brew"),
            Owner::with("bash", "brew.sh"),
            Owner::with("ruby", "brew.rb"),
        ]),
    ])
}

/// B12: `pod cache clean --all` once the cache rested 30 days (a day under pressure).
pub fn cocoapods(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let pod = need(ctx, "pod")?;
    let root = env_path("CP_CACHE_DIR").unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            ctx.home.join("Library/Caches/CocoaPods")
        } else {
            ctx.home.join(".cache/CocoaPods")
        }
    });
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    crate::autoclean::guard::valid_root(&root, &ctx.home)?;
    if !rested(&root, reason.rest_days(30), ctx) {
        return Err("used-recently".into());
    }
    let cmd = Cmd::new(&pod, &["cache", "clean", "--all"], &ctx.home, TOOL_RUN);
    let mut step = Step::tool(Item::CocoaPods, root.clone(), cmd, vec![root.clone()])
        .owned_by(&[Owner::exe("pod"), Owner::with("ruby", "pod")]);
    step.estimate = Some(estimate(&root, ctx));
    Ok(vec![step])
}

/// B14: `go clean -cache`, only while the disk runs low (Go trims entries unused for five days
/// by itself).
pub fn go(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    let go = need(ctx, "go")?;
    let root = tool_root(ctx, &go, &["env", "GOCACHE"], &[])?;
    let cmd = Cmd::new(&go, &["clean", "-cache"], &ctx.home, TOOL_RUN);
    let mut step = Step::tool(Item::GoCache, root.clone(), cmd, vec![root.clone()])
        .owned_by(&[Owner::exe("go"), Owner::exe("gopls")]);
    step.estimate = Some(estimate(&root, ctx));
    Ok(vec![step])
}

/// The Playwright browser folder: `PLAYWRIGHT_BROWSERS_PATH`, else the platform default.
fn playwright_root(ctx: &Context<'_>) -> Option<PathBuf> {
    if let Some(p) = env_path("PLAYWRIGHT_BROWSERS_PATH") {
        return Some(p);
    }
    if cfg!(target_os = "macos") {
        Some(ctx.home.join("Library/Caches/ms-playwright"))
    } else if cfg!(windows) {
        env_path("LOCALAPPDATA").map(|l| l.join("ms-playwright"))
    } else {
        Some(ctx.home.join(".cache/ms-playwright"))
    }
}

/// B21: browser revisions no installed Playwright package names. Every package is found
/// through `.links`; if one cannot be read, everything stays. Folders that are not
/// `<browser>-<revision>` (the daemon and MCP profiles with their logins) always stay.
pub fn playwright(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let root = playwright_root(ctx).ok_or("tool-not-installed")?;
    if !root.is_dir() {
        return Err("tool-not-installed".into());
    }
    crate::autoclean::guard::valid_root(&root, &ctx.home)?;
    let keep = wanted_revisions(&root.join(".links"))?;
    let mut steps = Vec::new();
    for dir in subdirs(&root) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !is_revision(&name) || keep.contains(&name) || !rested(&dir, reason.rest_days(7), ctx) {
            continue;
        }
        let bytes = estimate(&dir, ctx);
        steps.push(
            Step::remove(Item::PlaywrightBrowsers, dir, root.clone(), bytes)
                .owned_by(&[Owner::with("node", "playwright")]),
        );
    }
    Ok(steps)
}

/// `chromium-1124`, `chromium_headless_shell-1124`, `ffmpeg-1010`.
fn is_revision(name: &str) -> bool {
    name.rsplit_once('-').is_some_and(|(browser, rev)| {
        !browser.is_empty()
            && browser.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            && !rev.is_empty()
            && rev.chars().all(|c| c.is_ascii_digit())
    })
}

/// The folder names every linked package wants.
///
/// # Errors
/// A link or a package cannot be read: nothing may go.
fn wanted_revisions(links: &Path) -> Result<HashSet<String>, String> {
    let list = std::fs::read_dir(links).map_err(|_| "package-list-unreadable")?;
    let mut keep = HashSet::new();
    for link in list.flatten() {
        let package =
            std::fs::read_to_string(link.path()).map_err(|_| "package-list-unreadable")?;
        let package = PathBuf::from(package.trim());
        if !package.exists() {
            // A package that is gone wants nothing any more.
            continue;
        }
        let json = std::fs::read_to_string(package.join("browsers.json"))
            .map_err(|_| "package-unreadable")?;
        keep.extend(parse_browsers(&json).ok_or("package-unreadable")?);
    }
    Ok(keep)
}

/// `{"browsers":[{"name":"chromium-headless-shell","revision":"1124"}]}` → folder names.
fn parse_browsers(json: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let browsers = value.get("browsers")?.as_array()?;
    let mut out = Vec::new();
    for b in browsers {
        let name = b.get("name")?.as_str()?.replace('-', "_");
        let mut revisions = vec![b.get("revision")?.as_str()?.to_owned()];
        if let Some(overrides) = b.get("revisionOverrides").and_then(|o| o.as_object()) {
            revisions.extend(
                overrides
                    .values()
                    .filter_map(|v| v.as_str().map(str::to_owned)),
            );
        }
        out.extend(revisions.into_iter().map(|r| format!("{name}-{r}")));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nuget_places_and_playwright_revisions_are_read() {
        // What `dotnet nuget locals all --list` prints on this system (a drive path on Windows).
        let (cache, packages, temp) = if cfg!(windows) {
            (
                r"C:\Users\h\AppData\Local\NuGet\v3-cache",
                r"C:\Users\h\.nuget\packages\",
                r"C:\Users\h\AppData\Local\Temp\NuGetScratch",
            )
        } else {
            (
                "/h/.local/share/NuGet/http-cache",
                "/h/.nuget/packages/",
                "/tmp/NuGetScratch",
            )
        };
        let text = format!(
            "http-cache: {cache}\nglobal-packages: {packages}\ninfo : temp: {temp}\nplugins-cache: relative\n"
        );
        let places = parse_nuget_locals(&text);
        assert_eq!(places.len(), 3);
        assert_eq!(places[2], ("temp".into(), PathBuf::from(temp)));
        assert!(is_revision("chromium_headless_shell-1124"));
        assert!(!is_revision("mcp-chrome-profile"));
        assert!(!is_revision("daemon"));
        let wanted = parse_browsers(
            r#"{"browsers":[{"name":"chromium-headless-shell","revision":"1124","revisionOverrides":{"mac12":"1100"}}]}"#,
        )
        .unwrap();
        assert!(wanted.contains(&"chromium_headless_shell-1124".to_owned()));
        assert!(wanted.contains(&"chromium_headless_shell-1100".to_owned()));
        assert_eq!(parse_browsers("{}"), None);
    }

    #[test]
    fn an_unreadable_package_keeps_every_browser() {
        let dir = tempfile::tempdir().unwrap();
        let links = dir.path().join(".links");
        std::fs::create_dir_all(&links).unwrap();
        let package = dir.path().join("pkg");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(links.join("a"), package.display().to_string()).unwrap();
        assert!(wanted_revisions(&links).is_err(), "browsers.json missing");
        std::fs::write(
            package.join("browsers.json"),
            r#"{"browsers":[{"name":"ffmpeg","revision":"1010"}]}"#,
        )
        .unwrap();
        assert!(wanted_revisions(&links).unwrap().contains("ffmpeg-1010"));
    }
}
