//! The stable per-user copy of the `gitoodo` CLI that the system services run (#355).
//!
//! The CLI ships as a sidecar inside the app bundle. A service must never point there (or into a
//! build folder): moving, updating or deleting the app would break it. Installing copies the CLI
//! to [`crate::paths::bin_dir`] first; updating the app and reinstalling replaces that copy.
//! [`compare`] tells whether app, installed CLI and running classifier belong together.
//!
//! macOS (#594): a signed build with the keychain profile also ships the CLI as the service
//! helper, an app-like bundle (`Contents/Helpers/GitoodoService.app`) whose executable carries the
//! shared keychain access group and the provisioning profile that authorizes it. Installing copies
//! that whole bundle beside the plain CLI ([`install_service`]); the services run its executable
//! ([`service_exe`]) and read the tokens from the data protection keychain without any prompt.
//! A bundle copy keeps its signature, entitlements and profile; only the plain CLI copy (no
//! profile possible for a bare executable) stays for the terminal. See `docs/permissions.md`
//! ("Background services").
//!
//! macOS 13+ with an app that ships the agents ([`crate::login_items`]): the services are login
//! items of the app and run the helper (or CLI) inside the bundle, so no helper copy is made and
//! an old one is removed once no old agent runs it. The plain CLI copy stays for the terminal.

use std::path::{Path, PathBuf};

use crate::service_rpc::CLI_NAME;

/// Location of the stable CLI copy.
///
/// # Errors
/// The per-user folders cannot be determined.
pub fn stable_path() -> Result<PathBuf, String> {
    crate::paths::bin_dir()
        .map(|dir| dir.join(CLI_NAME))
        .map_err(|e| e.to_string())
}

/// File name of the macOS service helper bundle, in the app (`Contents/Helpers`) and beside the
/// stable CLI copy.
pub const HELPER_BUNDLE: &str = "GitoodoService.app";

/// Executable inside a helper bundle.
#[must_use]
pub fn helper_exe(bundle: &Path) -> PathBuf {
    bundle.join("Contents").join("MacOS").join(CLI_NAME)
}

/// The helper bundle an app ships beside its CLI: for `<App>.app/Contents/MacOS/gitoodo` that is
/// `<App>.app/Contents/Helpers/GitoodoService.app`. `None` when `cli` does not sit in an app
/// bundle (cargo build folder, PATH, the stable copy). Pure; the bundle may not exist.
#[must_use]
pub fn bundled_helper_for(cli: &Path) -> Option<PathBuf> {
    let macos = cli.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let in_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension().is_some_and(|ext| ext == "app");
    in_bundle.then(|| contents.join("Helpers").join(HELPER_BUNDLE))
}

/// The CLI a child of the app runs when it reads tokens (#990): the bundled service helper, which
/// is in the app's keychain access group, when the bundle ships one; else `cli` itself. The plain
/// CLI beside the app carries no entitlements, so it may not read the app's keychain item without
/// a prompt that a background command never shows.
#[must_use]
pub fn token_reading_cli(cli: &Path) -> PathBuf {
    bundled_helper_for(cli)
        .map(|bundle| helper_exe(&bundle))
        .filter(|exe| exe.is_file())
        .unwrap_or_else(|| cli.to_path_buf())
}

/// Location of the installed helper bundle copy.
///
/// # Errors
/// The per-user folders cannot be determined.
pub fn stable_helper_path() -> Result<PathBuf, String> {
    crate::paths::bin_dir()
        .map(|dir| dir.join(HELPER_BUNDLE))
        .map_err(|e| e.to_string())
}

/// What installing does with the helper bundle copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperPlan {
    /// Copy this bundled helper; the services run its executable.
    Install(PathBuf),
    /// The source app ships no helper (unsigned, dev or ad hoc build, or a build without the
    /// keychain profile): remove an old copy, the services run the plain CLI.
    Remove,
    /// Installing from somewhere that cannot tell (the stable copy itself): leave it as it is.
    Keep,
}

/// Decides [`HelperPlan`] for installing from `source` (the CLI that is copied). `helper_ok`
/// tells whether a bundled helper exists and has its executable. A source outside an app bundle
/// other than the stable copy (cargo build folder, PATH) is a development CLI: the services must
/// run that build, so an old helper copy goes.
#[must_use]
pub fn helper_plan(source: &Path, stable: &Path, helper_ok: &dyn Fn(&Path) -> bool) -> HelperPlan {
    if same_file(source, stable) {
        return HelperPlan::Keep;
    }
    match bundled_helper_for(source) {
        Some(helper) if helper_ok(&helper) => HelperPlan::Install(helper),
        _ => HelperPlan::Remove,
    }
}

fn helper_complete(bundle: &Path) -> bool {
    helper_exe(bundle).is_file()
}

/// Copies the helper bundle `source` to `dest` (to a temporary folder first, then renamed over
/// the old copy). Files are copied byte for byte and keep their permissions, so the code
/// signature, entitlements and embedded profile stay valid; extended attributes (quarantine) are
/// not copied. Returns the executable of the copy.
///
/// # Errors
/// Reading the source or writing the copy failed.
pub fn install_helper_to(source: &Path, dest: &Path) -> Result<PathBuf, String> {
    if !helper_complete(source) {
        return Err(format!("{}: no helper executable", source.display()));
    }
    let tmp = dest.with_extension("app.new");
    remove_dir(&tmp)?;
    copy_tree(source, &tmp).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&tmp);
    })?;
    remove_dir(dest)?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp);
        format!("{}: {e}", dest.display())
    })?;
    Ok(helper_exe(dest))
}

fn remove_dir(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// Recursive copy keeping file permissions and symbolic links.
pub(crate) fn copy_tree(source: &Path, dest: &Path) -> Result<(), String> {
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(dest).map_err(|e| at(dest, e))?;
    for entry in std::fs::read_dir(source).map_err(|e| at(source, e))? {
        let entry = entry.map_err(|e| at(source, e))?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| at(&from, e))?;
        if kind.is_dir() {
            copy_tree(&from, &to)?;
        } else if kind.is_symlink() {
            let target = std::fs::read_link(&from).map_err(|e| at(&from, e))?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to).map_err(|e| at(&to, e))?;
            #[cfg(not(unix))]
            {
                let _ = target;
                return Err(format!(
                    "{}: symbolic link in a helper bundle",
                    from.display()
                ));
            }
        } else {
            // `fs::copy` keeps the permission bits (the executable stays executable).
            std::fs::copy(&from, &to).map_err(|e| at(&to, e))?;
        }
    }
    Ok(())
}

/// Where the services run from after an install, plus what was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceBinary {
    /// Executable the service definitions start: the helper copy's or the plain CLI copy.
    pub exe: PathBuf,
    /// Human-readable notes for the setup log.
    pub notes: Vec<String>,
}

/// [`install`] the plain CLI copy, then bring the helper bundle copy in line with `source`
/// ([`helper_plan`]). The services should run [`ServiceBinary::exe`]. A helper that cannot be
/// copied or whose copy fails the signature check is no error: the services run the plain CLI
/// and the token approval fallback stays (noted).
///
/// # Errors
/// The plain CLI copy failed (see [`install`]).
pub fn install_service(source: &Path) -> Result<ServiceBinary, String> {
    let stable = install(source)?;
    let mut notes = vec![format!("cli installed at {}", stable.display())];
    let helper = stable_helper_path()?;
    if let Some(exe) = bundle_program_here() {
        // Login items run the program inside the app; the copy only served the old agents.
        if helper.exists() && !old_agents_present() {
            remove_dir(&helper)?;
            notes.push(format!(
                "old service helper copy removed from {}",
                helper.display()
            ));
        }
        return Ok(ServiceBinary { exe, notes });
    }
    let exe = match helper_plan(source, &stable, &helper_complete) {
        HelperPlan::Install(bundled) => match install_helper_to(&bundled, &helper)
            .and_then(|exe| verify_signature(&helper).map(|()| exe))
        {
            Ok(exe) => {
                notes.push(format!("service helper installed at {}", helper.display()));
                exe
            }
            Err(err) => {
                let _ = remove_dir(&helper);
                notes.push(format!("warning: service helper not installed: {err}"));
                stable.clone()
            }
        },
        HelperPlan::Remove => {
            if helper.exists() {
                remove_dir(&helper)?;
                notes.push(format!(
                    "old service helper removed from {}",
                    helper.display()
                ));
            }
            stable.clone()
        }
        HelperPlan::Keep => service_exe().unwrap_or_else(|| stable.clone()),
    };
    Ok(ServiceBinary { exe, notes })
}

/// `codesign --verify --strict` of the copied helper (macOS): a copy that lost its seal would be
/// killed at launch for its restricted entitlement.
#[cfg(target_os = "macos")]
pub(crate) fn verify_signature(bundle: &Path) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(bundle)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("codesign: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "signature check failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn verify_signature(_bundle: &Path) -> Result<(), String> {
    Ok(())
}

/// The program the login items run in the app this process belongs to ([`crate::login_items`]):
/// the bundled helper when the app ships it, otherwise the bundled CLI. `None` where the
/// services are no login items (other systems, no bundle with the agents, macOS before 13).
#[must_use]
pub fn bundle_program_here() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let app = crate::login_items::system::app_here()?;
        let helper = app.join("Contents").join("Helpers").join(HELPER_BUNDLE);
        Some(crate::login_items::program_in(
            &app,
            helper_complete(&helper),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Whether an old plist agent (`~/Library/LaunchAgents`) of a service is still there; it runs
/// the copies in `bin/` until it is moved ([`crate::service_install::migrate_to_login_items`]).
fn old_agents_present() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::service_install::Service::ALL.iter().any(|service| {
            crate::service_install::plist_path(*service).is_ok_and(|path| path.is_file())
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// The executable the services run: the program inside the app for login items (macOS 13+,
/// installed and no old agent left), else the installed helper's when there is one, otherwise the plain CLI
/// copy; `None` when neither is installed.
#[must_use]
pub fn service_exe() -> Option<PathBuf> {
    // Installing always lays down the plain copy too: without it nothing was installed yet.
    let installed = stable_path().is_ok_and(|path| path.is_file());
    if installed
        && !old_agents_present()
        && let Some(program) = bundle_program_here().filter(|p| p.is_file())
    {
        return Some(program);
    }
    let helper = stable_helper_path().ok().map(|bundle| helper_exe(&bundle));
    let plain = stable_path().ok();
    helper.into_iter().chain(plain).find(|path| path.is_file())
}

/// Whether the helper copy differs from the one `source`'s app ships (after an app update).
/// `false` when the app ships none.
#[must_use]
pub fn helper_differs(source: &Path) -> bool {
    let Some(bundled) = bundled_helper_for(source).filter(|b| helper_complete(b)) else {
        return false;
    };
    let Ok(installed) = stable_helper_path() else {
        return false;
    };
    differs(&helper_exe(&bundled), &helper_exe(&installed))
        || differs(
            &bundled.join("Contents").join("embedded.provisionprofile"),
            &installed.join("Contents").join("embedded.provisionprofile"),
        )
}

/// Copies `source` to `dest` (atomically via a temporary file, executable on Unix) unless it is
/// already `dest`. Returns the path services should run. On Windows the running copy is locked:
/// stop the services before calling this.
///
/// # Errors
/// The folder, the copy or the rename failed.
pub fn install_to(source: &Path, dest: &Path) -> Result<PathBuf, String> {
    if same_file(source, dest) {
        return Ok(dest.to_path_buf());
    }
    let dir = dest
        .parent()
        .ok_or_else(|| format!("{}: no parent folder", dest.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dest.with_extension("new");
    std::fs::copy(source, &tmp)
        .map_err(|e| format!("copy {} to {}: {e}", source.display(), tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", dest.display())
    })?;
    Ok(dest.to_path_buf())
}

/// [`install_to`] the stable location.
///
/// # Errors
/// See [`stable_path`] and [`install_to`].
pub fn install(source: &Path) -> Result<PathBuf, String> {
    install_to(source, &stable_path()?)
}

/// Whether `dest` holds a different build than `source`: its content differs or it is missing.
/// Catches rebuilds that keep the version number, which [`compare`] cannot see (#529).
/// `false` when `source` cannot be read or both paths are the same file.
#[must_use]
pub fn differs(source: &Path, dest: &Path) -> bool {
    if same_file(source, dest) {
        return false;
    }
    match (std::fs::read(source), std::fs::read(dest)) {
        (Ok(a), Ok(b)) => a != b,
        (Ok(_), Err(_)) => true,
        (Err(_), _) => false,
    }
}

/// Deletes the stable copy; a missing file is fine.
///
/// # Errors
/// Deleting failed.
pub fn remove() -> Result<(), String> {
    let path = stable_path()?;
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    remove_dir(&stable_helper_path()?)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Version reported by `gitoodo --version` (`gitoodo 0.1.0`), `None` for anything else.
#[must_use]
pub fn parse_version_line(output: &str) -> Option<String> {
    let line = output.lines().next()?.trim();
    let version = line.strip_prefix("gitoodo ")?.trim();
    (!version.is_empty() && !version.contains(char::is_whitespace)).then(|| version.to_owned())
}

/// Runs `cli --version`. `None` when it cannot be run or answers something else.
#[must_use]
pub fn installed_version(cli: &Path) -> Option<String> {
    let out = std::process::Command::new(cli)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| parse_version_line(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

/// Whether the parts of an installation run the same version as the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionState {
    /// Every known version equals the app's.
    Match,
    /// At least one known version differs: the app offers a reinstall.
    Mismatch,
    /// Nothing is installed or running, so there is nothing to compare.
    Unknown,
}

/// Compares the app version with the installed CLI copy and the running classifier.
#[must_use]
pub fn compare(app: &str, installed_cli: Option<&str>, running: Option<&str>) -> VersionState {
    let known: Vec<&str> = installed_cli.into_iter().chain(running).collect();
    if known.is_empty() {
        VersionState::Unknown
    } else if known.iter().all(|v| *v == app) {
        VersionState::Match
    } else {
        VersionState::Mismatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_reading_cli_prefers_the_bundled_helper() {
        let dir = tempfile::tempdir().unwrap();
        let macos = dir
            .path()
            .join("Gitoodo.app")
            .join("Contents")
            .join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let cli = macos.join(CLI_NAME);
        std::fs::write(&cli, "").unwrap();
        // No helper in the bundle: the plain CLI.
        assert_eq!(token_reading_cli(&cli), cli);
        let helper = helper_exe(&bundled_helper_for(&cli).unwrap());
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "").unwrap();
        assert_eq!(token_reading_cli(&cli), helper);
        // Outside a bundle (cargo build folder, PATH): unchanged.
        let loose = dir.path().join(CLI_NAME);
        assert_eq!(token_reading_cli(&loose), loose);
    }

    #[test]
    fn install_copies_once_and_replaces_on_update() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let source = src.path().join(CLI_NAME);
        let dest = dst.path().join("bin").join(CLI_NAME);
        std::fs::write(&source, b"v1").unwrap();
        assert_eq!(install_to(&source, &dest).unwrap(), dest);
        assert_eq!(std::fs::read(&dest).unwrap(), b"v1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dest).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "the copy is executable");
        }
        std::fs::write(&source, b"v2").unwrap();
        install_to(&source, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"v2");
        assert!(
            !dest.with_extension("new").exists(),
            "no temporary file stays"
        );
        // Installing from the stable copy itself is a no-op, not a self-overwrite.
        assert_eq!(install_to(&dest, &dest).unwrap(), dest);
        assert_eq!(std::fs::read(&dest).unwrap(), b"v2");
    }

    #[test]
    fn differs_detects_a_rebuild_with_the_same_version() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a");
        let dest = dir.path().join("b");
        std::fs::write(&source, b"build 1").unwrap();
        assert!(differs(&source, &dest), "a missing copy differs");
        install_to(&source, &dest).unwrap();
        assert!(!differs(&source, &dest));
        std::fs::write(&source, b"build 2").unwrap();
        assert!(differs(&source, &dest));
        assert!(!differs(&dest, &dest), "same file never differs");
        assert!(
            !differs(&dir.path().join("none"), &dest),
            "unreadable source"
        );
    }

    #[test]
    fn the_helper_is_found_only_beside_a_cli_inside_an_app_bundle() {
        assert_eq!(
            bundled_helper_for(Path::new(
                "/Applications/Gitoodo.app/Contents/MacOS/gitoodo"
            )),
            Some(PathBuf::from(
                "/Applications/Gitoodo.app/Contents/Helpers/GitoodoService.app"
            ))
        );
        for outside in [
            "/Users/a/Library/Application Support/de.gitoodo.app/bin/gitoodo",
            "/repo/target/release/gitoodo",
            "/opt/homebrew/bin/gitoodo",
            "/Gitoodo/Contents/MacOS/gitoodo",
            "gitoodo",
        ] {
            assert_eq!(bundled_helper_for(Path::new(outside)), None, "{outside}");
        }
        assert_eq!(
            helper_exe(Path::new("/b/GitoodoService.app")),
            PathBuf::from(format!("/b/GitoodoService.app/Contents/MacOS/{CLI_NAME}"))
        );
    }

    #[test]
    fn the_helper_plan_follows_the_source_app() {
        let dir = tempfile::tempdir().unwrap();
        let stable = dir.path().join(CLI_NAME);
        std::fs::write(&stable, b"cli").unwrap();
        let app_cli = Path::new("/A/Gitoodo.app/Contents/MacOS/gitoodo");
        let helper = PathBuf::from("/A/Gitoodo.app/Contents/Helpers/GitoodoService.app");
        assert_eq!(
            helper_plan(app_cli, &stable, &|_| true),
            HelperPlan::Install(helper)
        );
        // A signed build without the profile, a dev or ad hoc bundle: no helper, old copy goes.
        assert_eq!(
            helper_plan(app_cli, &stable, &|_| false),
            HelperPlan::Remove
        );
        // A development CLI must be what the services run.
        assert_eq!(
            helper_plan(Path::new("/repo/target/debug/gitoodo"), &stable, &|_| true),
            HelperPlan::Remove
        );
        // Reinstalling from the stable copy itself cannot tell: keep the helper.
        assert_eq!(helper_plan(&stable, &stable, &|_| true), HelperPlan::Keep);
    }

    #[test]
    fn the_helper_copy_replaces_the_old_bundle_and_keeps_permissions() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let bundle = src.path().join(HELPER_BUNDLE);
        let exe = helper_exe(&bundle);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"v1").unwrap();
        std::fs::create_dir_all(bundle.join("Contents/_CodeSignature")).unwrap();
        std::fs::write(
            bundle.join("Contents/_CodeSignature/CodeResources"),
            b"seal",
        )
        .unwrap();
        std::fs::write(bundle.join("Contents/embedded.provisionprofile"), b"p1").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dest = dst.path().join(HELPER_BUNDLE);
        // An old copy with a file the new bundle no longer has.
        std::fs::create_dir_all(dest.join("Contents")).unwrap();
        std::fs::write(dest.join("Contents/stale"), b"x").unwrap();

        let copied = install_helper_to(&bundle, &dest).unwrap();
        assert_eq!(copied, helper_exe(&dest));
        assert_eq!(std::fs::read(&copied).unwrap(), b"v1");
        assert_eq!(
            std::fs::read(dest.join("Contents/_CodeSignature/CodeResources")).unwrap(),
            b"seal"
        );
        assert!(
            !dest.join("Contents/stale").exists(),
            "the old bundle is replaced"
        );
        assert!(
            !dest.with_extension("app.new").exists(),
            "no temporary copy stays"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&copied).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "the copy stays executable");
        }
        // A bundle without its executable is refused and the copy stays as it was.
        std::fs::remove_file(&exe).unwrap();
        assert!(install_helper_to(&bundle, &dest).is_err());
        assert_eq!(std::fs::read(helper_exe(&dest)).unwrap(), b"v1");
    }

    #[test]
    fn version_line_is_parsed_strictly() {
        assert_eq!(
            parse_version_line("gitoodo 0.1.0\n"),
            Some("0.1.0".to_owned())
        );
        assert_eq!(parse_version_line("unknown command --version\nusage"), None);
        assert_eq!(parse_version_line("gitoodo \n"), None);
        assert_eq!(parse_version_line(""), None);
    }

    #[test]
    fn versions_compare_against_the_app() {
        assert_eq!(compare("1.0.0", None, None), VersionState::Unknown);
        assert_eq!(
            compare("1.0.0", Some("1.0.0"), Some("1.0.0")),
            VersionState::Match
        );
        assert_eq!(compare("1.0.0", Some("1.0.0"), None), VersionState::Match);
        assert_eq!(
            compare("1.0.1", Some("1.0.0"), Some("1.0.1")),
            VersionState::Mismatch
        );
        assert_eq!(
            compare("1.0.1", None, Some("1.0.0")),
            VersionState::Mismatch
        );
    }
}
