//! The guards every item of the automatic cleanup meets (report G2, G5, G7) and the "never"
//! list: agent configuration and memory, credentials, the Yarn Berry cache, system-owned places,
//! browser profiles, mail, photos, the user's documents, installed program versions and
//! anything git keeps. A path that is, or lies inside, one of them is never removed, by any rule.

use std::path::{Path, PathBuf};

/// A file of this name in a folder keeps the folder and everything below it (G7).
pub const KEEP_MARKER: &str = ".gitoodo-keep";

/// The signature cargo, pytest, mypy, ruff and others write into `CACHEDIR.TAG`.
pub const CACHEDIR_SIGNATURE: &str = "Signature: 8a477f597d28d172789f06886806bc55";

/// Below the home folder: never touched, nor anything inside (agent setup, credentials, the
/// user's own files, browser profiles, mail, installed toolchains).
const NEVER_IN_HOME: &[&str] = &[
    // Agent configuration, memory, sessions and logins.
    ".claude",
    ".claude.json",
    ".codex",
    ".agents",
    ".gemini",
    // Credentials.
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".docker/config.json",
    ".npmrc",
    ".netrc",
    ".git-credentials",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/gh",
    ".config/git",
    ".cache/huggingface",
    "Library/Keychains",
    // Yarn Berry: Plug'n'Play reads packages straight from its cache.
    ".yarn/berry",
    // The user's own files and media, cloud folders.
    "Documents",
    "Desktop",
    "Downloads",
    "Pictures",
    "Movies",
    "Music",
    "Library/Mobile Documents",
    "Library/CloudStorage",
    "Library/Mail",
    "Library/Messages",
    "Library/Photos",
    "Library/Application Support/MobileSync",
    // Other apps' containers and system data.
    "Library/Containers",
    "Library/Group Containers",
    "Library/Developer/CoreSimulator/Volumes",
    "Library/Developer/CoreSimulator/Cryptex",
    // Browser profiles.
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Vivaldi",
    "Library/Application Support/Arc",
    "Library/Application Support/Firefox",
    "Library/Safari",
    ".mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    "AppData/Local/Google/Chrome/User Data",
    "AppData/Local/Microsoft/Edge/User Data",
    "AppData/Roaming/Mozilla",
    // Installed program versions and SDKs.
    ".rustup",
    ".nvm",
    ".pyenv",
    ".rbenv",
    ".asdf",
    ".volta",
    ".sdkman",
    "Library/Android/sdk",
];

/// Outside the home folder: never touched.
const NEVER_SYSTEM: &[&str] = &[
    "/System",
    "/Library",
    "/Applications",
    "/usr",
    "/bin",
    "/sbin",
    "/opt/homebrew/Cellar",
    "/usr/local/Cellar",
    "/private/var/db",
    "/etc",
];

/// Names that never go wherever they are: a repository, the keep marker.
const NEVER_NAMES: &[&str] = &[".git", KEEP_MARKER];

/// Folder names under the home folder that macOS guards behind a permission prompt (G5): a walk
/// or a removal there would ask the user, so neither happens.
const PROMPTING_IN_HOME: &[&str] = &[
    "Documents",
    "Desktop",
    "Downloads",
    "Pictures",
    "Movies",
    "Music",
    "Library/Mobile Documents",
    "Library/CloudStorage",
    "Library/Containers",
    "Library/Group Containers",
    "Library/Mail",
    "Library/Messages",
    "Library/Safari",
    "Library/Calendars",
    "Library/Reminders",
    "Library/Photos",
    "Library/Application Support/AddressBook",
    "Library/Application Support/CallHistoryDB",
    "Library/Application Support/MobileSync",
    "Library/Application Support/Knowledge",
    "Library/Application Support/FaceTime",
    "Library/Application Support/com.apple.TCC",
    "Library/Application Support/com.apple.sharedfilelist",
    "Library/Daemon Containers",
    "Library/Biome",
    "Library/HomeKit",
    "Library/IdentityServices",
    "Library/Metadata/CoreSpotlight",
    "Library/Suggestions",
    "Library/Accounts",
    "Library/Cookies",
    "Library/Trial",
    "Library/Autosave Information",
    ".Trash",
];

/// Whether `path` is or lies inside a "never" place, with the rule; `None`: not on the list.
#[must_use]
pub fn never(path: &Path, home: &Path) -> Option<&'static str> {
    if path
        .components()
        .any(|c| NEVER_NAMES.iter().any(|n| c.as_os_str() == *n))
    {
        return Some("never-git-or-keep");
    }
    if apple_owned(path) {
        return Some("never-system-owned");
    }
    if NEVER_SYSTEM.iter().any(|p| path.starts_with(p)) {
        return Some("never-system");
    }
    if is_var_folders_c(path) {
        return Some("never-system-owned");
    }
    if env_place(path) {
        return Some("never-agent-config");
    }
    if let Ok(rest) = path.strip_prefix(home) {
        if rest.as_os_str().is_empty() {
            return Some("never-home");
        }
        if NEVER_IN_HOME.iter().any(|n| rest.starts_with(n)) && !agent_release(rest) {
            return Some("never-in-home");
        }
    } else if home.starts_with(path) {
        return Some("never-above-home");
    }
    if path.parent().is_none() {
        return Some("never-root");
    }
    None
}

/// `.codex/packages/<package>/releases[/…]`: installed releases of an agent package, which the
/// package manager replaces on update (B23). Its configuration, sessions and logins next to it
/// stay on the never list.
fn agent_release(rest: &Path) -> bool {
    let parts: Vec<_> = rest.components().map(|c| c.as_os_str()).collect();
    parts.len() >= 4
        && parts[0] == ".codex"
        && parts[1] == "packages"
        && parts[3] == "releases"
        && parts.iter().all(|p| *p != "..")
}

/// A `com.apple.*` folder or file anywhere (caches, containers of the system).
fn apple_owned(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with("com.apple."))
}

/// `/var/folders/<x>/<y>/C`: the system's per-user caches.
fn is_var_folders_c(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let start = parts
        .iter()
        .position(|p| p == "folders")
        .filter(|&i| i > 0 && (parts[i - 1] == "var"));
    start.is_some_and(|i| parts.get(i + 3).is_some_and(|p| p == "C"))
}

/// The agents' configuration folders when moved by their variables.
fn env_place(path: &Path) -> bool {
    ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_CLI_HOME"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .any(|p| path.starts_with(&p) || p.starts_with(path))
}

/// Whether macOS would ask before a walk of `path` (G5): don't walk it, show it as personal
/// files.
#[must_use]
pub fn prompting(path: &Path, home: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    path.strip_prefix(home)
        .is_ok_and(|rest| PROMPTING_IN_HOME.iter().any(|p| rest.starts_with(p)))
        || apple_owned(path)
}

/// Whether the user excluded `path` or a folder above it (G7).
#[must_use]
pub fn excluded(path: &Path, exclude: &[PathBuf]) -> bool {
    exclude
        .iter()
        .any(|e| e.is_absolute() && (path.starts_with(e) || e.starts_with(path)))
}

/// Whether a keep marker lies in `path` (a folder) or in a folder between it and `stop`.
#[must_use]
pub fn kept(path: &Path, stop: &Path) -> bool {
    if path.join(KEEP_MARKER).exists() {
        return true;
    }
    path.ancestors()
        .skip(1)
        .take_while(|a| a.starts_with(stop))
        .any(|a| a.join(KEEP_MARKER).exists())
}

/// Whether a folder anywhere below `dir` is a repository (`.git` folder or file); links are not
/// followed. A clone a cargo build script made in its output folder ([`cargo_build_out`]) is
/// build output, not a repository of the user (#1446).
#[must_use]
pub fn holds_repo(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name() == ".git" && !cargo_build_out(&entry.path()) {
                return true;
            }
            if entry
                .file_type()
                .is_ok_and(|t| t.is_dir() && !t.is_symlink())
            {
                stack.push(entry.path());
            }
        }
    }
    false
}

/// Whether `path` lies inside the output folder of a cargo build script:
/// `<target>/[<triple>/]<profile>/build/<package>[/<hash>]/out/…`, where the profile holds
/// cargo's `.cargo-lock` and the target folder carries cargo's `CACHEDIR.TAG`. Build scripts clone
/// sources there (`…/out/build/libvpx/.git`); cargo makes them again on the next build.
#[must_use]
pub fn cargo_build_out(path: &Path) -> bool {
    let named = |p: &Path, n: &str| p.file_name().is_some_and(|f| f == n);
    path.ancestors().skip(1).any(|out| {
        if !named(out, "out") {
            return false;
        }
        let Some(above) = out.parent().and_then(Path::parent) else {
            return false;
        };
        let build = if named(above, "build") {
            Some(above)
        } else {
            above.parent().filter(|b| named(b, "build"))
        };
        let Some(profile) = build.and_then(Path::parent) else {
            return false;
        };
        profile.join(".cargo-lock").is_file()
            && profile.ancestors().skip(1).take(2).any(cachedir_tag)
    })
}

/// Whether `dir` carries a `CACHEDIR.TAG` with the standard signature.
#[must_use]
pub fn cachedir_tag(dir: &Path) -> bool {
    std::fs::read(dir.join("CACHEDIR.TAG"))
        .is_ok_and(|b| b.starts_with(CACHEDIR_SIGNATURE.as_bytes()))
}

/// Checks a cache root a tool named (G2): absolute, an existing real folder (no link), not the
/// file system root, not the home folder or above it, and not a "never" place.
///
/// # Errors
/// Why the root is refused.
pub fn valid_root(root: &Path, home: &Path) -> Result<(), &'static str> {
    if !root.is_absolute() || root.parent().is_none() {
        return Err("root-not-absolute");
    }
    if home.starts_with(root) {
        return Err("root-is-home-or-above");
    }
    let meta = std::fs::symlink_metadata(root).map_err(|_| "root-missing")?;
    if meta.file_type().is_symlink() {
        return Err("root-is-link");
    }
    if !meta.is_dir() {
        return Err("root-not-folder");
    }
    if let Some(why) = never(root, home) {
        return Err(why);
    }
    Ok(())
}

/// Whether `path` lies on the home folder's volume (G5: no network, removable or other drives);
/// unknown counts as another volume. The system temp folders are on it on every usual setup.
#[must_use]
pub fn on_home_volume(path: &Path, home: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        match (std::fs::symlink_metadata(path), std::fs::metadata(home)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        crate::hygiene::disk::same_volume(path, home)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_never_list_covers_agent_setup_credentials_and_the_users_files() {
        let home = Path::new("/Users/u");
        for p in [
            "/Users/u/.claude/projects/x",
            "/Users/u/.claude.json",
            "/Users/u/.codex/sessions",
            "/Users/u/.ssh/id_ed25519",
            "/Users/u/.docker/config.json",
            "/Users/u/.yarn/berry/cache",
            "/Users/u/Documents/a",
            "/Users/u/Library/Caches/com.apple.Safari",
            "/Users/u/Library/Containers/x",
            "/Users/u/Library/Application Support/Google/Chrome/Default/Cache",
            "/var/folders/ab/cd/C/x",
            "/Users/u/repo/.git",
            "/Users/u/repo/sub/.git/objects",
            "/Users/u",
            "/Users",
            "/",
            "/Applications/X.app",
            "/opt/homebrew/Cellar/x",
            "/Users/u/.rustup/toolchains/x",
            "/Users/u/.codex/sessions/x",
            "/Users/u/.codex/packages",
            "/Users/u/.codex/packages/x",
            "/Users/u/.codex/packages/x/current",
            "/Users/u/.codex/auth.json",
        ] {
            assert!(never(Path::new(p), home).is_some(), "{p}");
        }
        for p in [
            "/Users/u/repo/target",
            "/Users/u/.npm/_cacache",
            "/Users/u/Library/Caches/Homebrew/downloads/x",
            "/var/folders/ab/cd/X/com_code_sign_clone",
            "/Users/u/.dartServer/.analysis-driver",
            "/private/tmp/old",
            "/Users/u/.codex/packages/x/releases/0.1.0-arm64",
        ] {
            assert_eq!(never(Path::new(p), home), None, "{p}");
        }
    }

    #[test]
    fn roots_from_tools_must_be_real_folders_below_home() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let cache = home.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        assert_eq!(valid_root(&cache, &home), Ok(()));
        assert!(valid_root(&home, &home).is_err());
        assert!(valid_root(Path::new("/"), &home).is_err());
        assert!(valid_root(Path::new("relative"), &home).is_err());
        assert!(valid_root(&home.join("missing"), &home).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&cache, home.join("link")).unwrap();
            assert_eq!(valid_root(&home.join("link"), &home), Err("root-is-link"));
        }
    }

    #[test]
    fn markers_exclusions_and_tags() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let deep = root.join("a/b/c");
        std::fs::create_dir_all(&deep).unwrap();
        assert!(!kept(&deep, root));
        std::fs::write(root.join("a").join(KEEP_MARKER), "").unwrap();
        assert!(kept(&deep, root));
        assert!(excluded(&deep, &[root.join("a")]));
        assert!(!excluded(&deep, &[root.join("z")]));
        assert!(!cachedir_tag(&deep));
        std::fs::write(
            deep.join("CACHEDIR.TAG"),
            format!("{CACHEDIR_SIGNATURE}\n# x"),
        )
        .unwrap();
        assert!(cachedir_tag(&deep));
        assert!(!holds_repo(&root.join("a")));
        std::fs::create_dir_all(deep.join("nested/.git")).unwrap();
        assert!(holds_repo(&root.join("a")));
    }

    #[test]
    fn clones_of_cargo_build_scripts_are_build_output() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let profile = target.join("debug");
        // Both layouts: `build/<package>-<hash>/out` and `build/<package>/<hash>/out`.
        let old = profile.join("build/vpx-0a1b/out/build/libvpx/.git");
        let new = profile.join("build/vpx/0a1b/out/build/libvpx/.git");
        let triple = target.join("aarch64-apple-darwin/release/build/vpx-1/out/v/.git");
        for p in [&old, &new, &triple] {
            std::fs::create_dir_all(p).unwrap();
        }
        // Without cargo's markers it is a repository like any other.
        assert!(!cargo_build_out(&old));
        assert!(holds_repo(&target));
        std::fs::write(profile.join(".cargo-lock"), "").unwrap();
        assert!(!cargo_build_out(&old), "no CACHEDIR.TAG");
        std::fs::write(target.join("CACHEDIR.TAG"), CACHEDIR_SIGNATURE).unwrap();
        std::fs::write(target.join("aarch64-apple-darwin/release/.cargo-lock"), "").unwrap();
        assert!(cargo_build_out(&old));
        assert!(cargo_build_out(&new));
        assert!(cargo_build_out(&triple));
        assert!(!holds_repo(&target));
        // A repository anywhere else in the target still protects it.
        std::fs::create_dir_all(profile.join("deps/x/.git")).unwrap();
        assert!(holds_repo(&target));
        assert!(!cargo_build_out(&profile.join("deps/x/.git")));
        assert!(
            !cargo_build_out(&profile.join("build/vpx-0a1b/.git")),
            "not inside out/"
        );
    }
}
