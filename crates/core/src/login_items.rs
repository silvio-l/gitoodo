//! macOS: the background services as login items of the app (#594 step 2b).
//!
//! Apple's current way to run a per-user agent for an app is `SMAppService.agent(plistName:)`
//! (macOS 13+): the agent's property list lives inside the signed app bundle
//! (`Contents/Library/LaunchAgents/<label>.plist`) and names its program relative to the bundle
//! (`BundleProgram`). Registering it from the app makes launchd start it at once and at every
//! login; the user sees and controls it under System Settings › General › Login Items as part of
//! Gitoodo. Nothing is written to `~/Library/LaunchAgents` and nothing is copied: the agents run
//! the service helper (or the plain CLI) inside the app, so an app update is an agent update and
//! the signature, entitlements and profile stay exactly as signed.
//!
//! Older installs registered plists in `~/Library/LaunchAgents` that ran a copy of the helper in
//! `Application Support/…/bin` ([`crate::cli_install`]); [`migration_plan`] moves them over once.
//! Builds without the bundled plists (dev runs from a build folder, Linux, Windows, macOS 11
//! and 12, where the API does not exist) keep that `launchctl` way unchanged.
//!
//! Everything that decides is pure and tested on every platform; only [`system`] calls the API.

use crate::service_install::{Registration, Service};
use std::path::{Path, PathBuf};

/// Program of the agents in a build without the service helper: the CLI beside the app.
pub const BUNDLE_PROGRAM_CLI: &str = "Contents/MacOS/gitoodo";

/// Program of the agents in a build with the service helper (keychain group, #594). Set by
/// `scripts/mac-service-helper.sh` when it adds the helper.
pub const BUNDLE_PROGRAM_HELPER: &str =
    "Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo";

/// Asks a service to send its stderr to `<log dir>/<service>.stderr.log` itself: a property list
/// sealed in the bundle cannot name a per-user `StandardErrorPath`.
pub const STDERR_ENV: &str = "GITOODO_SERVICE_STDERR";

/// The app's bundle identifier, shown as the agents' owner under Login Items.
pub const APP_ID: &str = crate::paths::IDENTIFIER;

/// File name of the agent's property list in `Contents/Library/LaunchAgents` (also the name
/// `SMAppService.agent(plistName:)` takes).
#[must_use]
pub fn plist_name(service: Service) -> String {
    format!("{}.plist", service.label())
}

/// Where the property list of `service` sits inside `app`.
#[must_use]
pub fn plist_in(app: &Path, service: Service) -> PathBuf {
    app.join("Contents")
        .join("Library")
        .join("LaunchAgents")
        .join(plist_name(service))
}

/// The agent's property list as shipped in the bundle (`src-tauri/macos/LaunchAgents`).
/// `program` is relative to the bundle ([`BUNDLE_PROGRAM_CLI`] or [`BUNDLE_PROGRAM_HELPER`]).
/// No absolute path and no secret: the file is the same for every user and sealed by the
/// signature.
#[must_use]
pub fn bundled_plist(service: Service, program: &str) -> String {
    let label = service.label();
    let arg = service.arg();
    // A launchd file: the Mac CLI's name, whatever system generates it (#1682).
    let cli = "gitoodo";
    // The dispatcher's workers outlive a restart or an update of the service (#965).
    let abandon = if matches!(service, Service::Dispatcher) {
        "\n  <key>AbandonProcessGroup</key>\n  <true/>"
    } else {
        ""
    };
    let env = crate::service_rpc::SERVICE_ENV;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>BundleProgram</key>
  <string>{program}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{cli}</string>
    <string>{arg}</string>
  </array>
  <key>AssociatedBundleIdentifiers</key>
  <array>
    <string>{APP_ID}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>5</integer>
  <key>ProcessType</key>
  <string>Background</string>{abandon}
  <key>EnvironmentVariables</key>
  <dict>
    <key>{env}</key>
    <string>1</string>
    <key>{STDERR_ENV}</key>
    <string>1</string>
  </dict>
</dict>
</plist>
"#
    )
}

/// The app bundle an executable belongs to: `<X>.app` for `<X>.app/Contents/MacOS/<exe>`.
/// Pure; `None` outside a bundle (build folder, PATH, the stable copy) and for the helper's own
/// executable (`GitoodoService.app/Contents/MacOS/…` is no app with agents; the caller checks the
/// plists).
#[must_use]
pub fn app_bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension().is_some_and(|ext| ext == "app"))
    .then(|| app.to_path_buf())
}

/// The program the agents run in `app`: the helper when the app ships it, otherwise the CLI.
/// Matches what `scripts/mac-service-helper.sh` writes into the bundled plists.
#[must_use]
pub fn program_in(app: &Path, helper_present: bool) -> PathBuf {
    app.join(if helper_present {
        BUNDLE_PROGRAM_HELPER
    } else {
        BUNDLE_PROGRAM_CLI
    })
}

/// `SMAppService.Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Not registered (never, or unregistered).
    NotRegistered,
    /// Registered and allowed to run.
    Enabled,
    /// Registered, but the user has to allow it under Login Items (or switched it off there).
    RequiresApproval,
    /// The framework cannot find the agent (no plist in the calling app's bundle).
    NotFound,
}

/// Registration as the rest of the app sees it, from what is known on this Mac:
/// `login_item` is the API's answer (`None` when this process cannot ask: no bundle with the
/// plists, macOS before 13), `legacy_plist` whether `~/Library/LaunchAgents/<label>.plist`
/// exists, `managed_job` whether launchd runs the label as a job of the Service Management
/// framework (seen with `launchctl print`, for a CLI outside the app).
///
/// A login item waiting for approval counts as installed: it is registered and runs as soon as
/// the user allows it; [`awaiting_approval`] tells the setup to show the way there.
#[must_use]
pub fn registration_of(
    login_item: Option<AgentStatus>,
    legacy_plist: bool,
    managed_job: bool,
) -> Registration {
    match login_item {
        Some(AgentStatus::Enabled | AgentStatus::RequiresApproval) => Registration::Installed,
        _ if legacy_plist || managed_job => Registration::Installed,
        _ => Registration::Missing,
    }
}

/// Whether the user still has to allow the agent under Login Items.
#[must_use]
pub const fn awaiting_approval(login_item: Option<AgentStatus>) -> bool {
    matches!(login_item, Some(AgentStatus::RequiresApproval))
}

/// How a service is registered, in words (`gitoodo doctor`); same inputs as [`registration_of`].
#[must_use]
pub const fn describe(
    login_item: Option<AgentStatus>,
    legacy_plist: bool,
    managed_job: bool,
) -> &'static str {
    match (login_item, legacy_plist, managed_job) {
        (_, true, _) => "launchd agent in ~/Library/LaunchAgents",
        (Some(AgentStatus::Enabled), _, _) => "login item of the app, enabled",
        (Some(AgentStatus::RequiresApproval), _, _) => {
            "login item of the app, waiting for approval in System Settings › General › Login Items"
        }
        (_, _, true) => "login item of the Gitoodo app (seen in launchd)",
        _ => "not installed",
    }
}

/// Text of the error when registering left the agent waiting for the user; the UI shows it with
/// the button that opens Login Items.
pub const APPROVAL_NEEDED: &str =
    "waiting for approval in System Settings › General › Login Items (allow Gitoodo)";

/// Whether `launchctl print gui/<uid>/<label>` describes a job the Service Management framework
/// submitted (a login item of some app), not one loaded from a plist file.
#[must_use]
pub fn managed_by_service_management(print: &str) -> bool {
    print.lines().any(|line| {
        line.trim()
            .strip_prefix("managed_by = ")
            .is_some_and(|by| by.trim() == "com.apple.xpc.ServiceManagement")
    })
}

/// What an old launchd agent looks like before the move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyAgent {
    pub service: Service,
    /// `~/Library/LaunchAgents/<label>.plist` exists.
    pub plist: bool,
    /// The user switched it off ("Quit everything", #737): it stays off after the move.
    pub off: bool,
}

/// One step of moving the old agents to login items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationStep {
    /// `launchctl bootout` the old agent and wait until launchd removed it: the login item has
    /// the same label.
    Bootout(Service),
    /// Delete `~/Library/LaunchAgents/<label>.plist` (its content is kept in memory for a
    /// rollback).
    RemovePlist(Service),
    /// `SMAppService.register()`.
    Register(Service),
    /// Switch it off again (`launchctl disable` + `bootout`): registering lifts the switch-off.
    SwitchOffAgain(Service),
    /// Delete the helper copy in `bin/` (only the old agents ran it). The plain CLI copy stays
    /// for the terminal; logs, settings and state stay as they are.
    RemoveHelperCopy,
}

/// The steps that move the old agents to login items: every old agent is booted out and its plist
/// removed before the login item with the same label is registered; a switched-off one is
/// switched off again; the helper copy goes last, once nothing runs it. Nothing at all when
/// there is no old plist and no copy: the move runs once.
#[must_use]
pub fn migration_plan(legacy: &[LegacyAgent], helper_copy: bool) -> Vec<MigrationStep> {
    let mut steps = Vec::new();
    for agent in legacy.iter().filter(|a| a.plist) {
        steps.push(MigrationStep::Bootout(agent.service));
        steps.push(MigrationStep::RemovePlist(agent.service));
        steps.push(MigrationStep::Register(agent.service));
        if agent.off {
            steps.push(MigrationStep::SwitchOffAgain(agent.service));
        }
    }
    if helper_copy {
        steps.push(MigrationStep::RemoveHelperCopy);
    }
    steps
}

/// Identity of the program file the agents run (device, inode, size, modification time): an
/// app update replaces the file, so a different value means the running agents still execute
/// the old build. `None` when the file cannot be read.
#[must_use]
pub fn program_fingerprint(program: &Path) -> Option<String> {
    let meta = std::fs::metadata(program).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0u64, 0u64);
    Some(format!("{dev}:{ino}:{}:{modified}", meta.len()))
}

/// Whether the running agents need a restart onto the program now in the bundle: the recorded
/// fingerprint (written after the last start from this app) differs, or none was recorded yet.
#[must_use]
pub fn restart_needed(recorded: Option<&str>, current: Option<&str>) -> bool {
    match (recorded, current) {
        (_, None) => false,
        (Some(old), Some(now)) => old != now,
        (None, Some(_)) => true,
    }
}

/// File in the state folder that records [`program_fingerprint`] after the agents were started.
///
/// # Errors
/// The per-user folders cannot be determined.
pub fn stamp_path() -> Result<PathBuf, String> {
    crate::paths::state_dir()
        .map(|dir| dir.join("service-program.stamp"))
        .map_err(|e| e.to_string())
}

/// The system side: the Service Management framework and the bundle this process runs from.
#[cfg(target_os = "macos")]
pub mod system {
    use super::{AgentStatus, plist_in};
    use crate::service_install::Service;
    use smappservice_rs::{AppService, ServiceManagementError, ServiceStatus, ServiceType};
    use std::path::PathBuf;

    /// Forces the `launchctl` way (`GITOODO_SERVICE_MANAGER=launchd`), e.g. to compare both
    /// on one Mac. Documented in `docs/daemon.md`.
    pub const MANAGER_ENV: &str = "GITOODO_SERVICE_MANAGER";

    /// Whether the framework has `SMAppService` (macOS 13+). Asking the runtime instead of the
    /// OS version: calling a missing class would abort.
    fn api_available() -> bool {
        objc2::runtime::AnyClass::get(c"SMAppService").is_some()
    }

    /// The app bundle whose login items this process manages: the bundle of the running
    /// executable (symlinks resolved, so `~/.local/bin/gitoodo` counts) when it ships the plists
    /// of both services and the API exists. `None` for a build folder, the stable CLI copy, the
    /// service helper itself, macOS 11/12 and with `GITOODO_SERVICE_MANAGER=launchd`.
    /// Decided once per process: the executable and the bundle do not change while it runs.
    #[must_use]
    pub fn app_here() -> Option<PathBuf> {
        static APP: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        APP.get_or_init(|| {
            if std::env::var(MANAGER_ENV).is_ok_and(|v| v == "launchd") {
                return None;
            }
            let exe = std::env::current_exe().ok()?;
            let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
            let app = super::app_bundle_of(&exe)?;
            let ships = Service::ALL
                .iter()
                .all(|service| plist_in(&app, *service).is_file());
            (ships && api_available()).then_some(app)
        })
        .clone()
    }

    fn agent(service: Service) -> AppService {
        let name = super::plist_name(service);
        // The name is copied into an NSString at once; the borrow ends with the call.
        AppService::new(ServiceType::Agent { plist_name: &name })
    }

    /// The API's status of the agent; only meaningful when [`app_here`] is `Some`.
    #[must_use]
    pub fn status(service: Service) -> AgentStatus {
        match agent(service).status() {
            ServiceStatus::NotRegistered => AgentStatus::NotRegistered,
            ServiceStatus::Enabled => AgentStatus::Enabled,
            ServiceStatus::RequiresApproval => AgentStatus::RequiresApproval,
            ServiceStatus::NotFound => AgentStatus::NotFound,
        }
    }

    /// Why registering failed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum RegisterError {
        /// The user has to allow it under Login Items (or refused it there).
        NeedsApproval,
        /// The framework cannot use this build (signature, plist, service unavailable): the
        /// `launchctl` way still can.
        Unusable(String),
        /// Anything else, as the framework worded it.
        Failed(String),
    }

    impl std::fmt::Display for RegisterError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::NeedsApproval => f.write_str(super::APPROVAL_NEEDED),
                Self::Unusable(text) | Self::Failed(text) => f.write_str(text),
            }
        }
    }

    fn describe(err: &ServiceManagementError) -> String {
        format!("SMAppService: {err} (error {})", err.code())
    }

    /// Registers the agent: launchd starts it now and at every login. Also lifts a
    /// `launchctl disable` of the label. Already registered is fine.
    ///
    /// # Errors
    /// See [`RegisterError`]; registered but not approved is [`RegisterError::NeedsApproval`].
    pub fn register(service: Service) -> Result<(), RegisterError> {
        let agent = agent(service);
        // Right after an unregister the framework can still be removing the job and answers
        // with a bare error code (seen on macOS 27): a few more tries, a little later each.
        let mut result = agent.register();
        for wait in [1, 2, 4] {
            if !matches!(result, Err(ServiceManagementError::Unknown(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(wait));
            result = agent.register();
        }
        match result {
            Ok(()) | Err(ServiceManagementError::AlreadyRegistered) => {}
            Err(ServiceManagementError::LaunchDeniedByUser) => {
                return Err(RegisterError::NeedsApproval);
            }
            Err(
                err @ (ServiceManagementError::InvalidSignature
                | ServiceManagementError::JobPlistNotFound
                | ServiceManagementError::InvalidPlist
                | ServiceManagementError::ServiceUnavailable
                | ServiceManagementError::ToolNotValid),
            ) => return Err(RegisterError::Unusable(describe(&err))),
            Err(err) => return Err(RegisterError::Failed(describe(&err))),
        }
        match agent.status() {
            ServiceStatus::RequiresApproval => Err(RegisterError::NeedsApproval),
            _ => Ok(()),
        }
    }

    /// Unregisters the agent: launchd stops it and no longer starts it at login; it leaves
    /// Login Items. Not registered is fine (macOS 27 answers that with a bare error code 1, so
    /// the status after the call decides).
    ///
    /// # Errors
    /// The framework refused and the agent is still registered.
    pub fn unregister(service: Service) -> Result<(), String> {
        let agent = agent(service);
        match agent.unregister() {
            Ok(()) | Err(ServiceManagementError::JobNotFound) => Ok(()),
            Err(err) => match agent.status() {
                ServiceStatus::NotRegistered | ServiceStatus::NotFound => Ok(()),
                _ => Err(describe(&err)),
            },
        }
    }

    /// Unregisters a login item by its plist name, also one the bundle no longer ships (the
    /// former identifier's, #595). Best effort: the framework may no longer find it, which is
    /// what the caller's `launchctl bootout` covers.
    pub fn unregister_named(plist_name: &str) {
        if api_available() {
            let _ = AppService::new(ServiceType::Agent { plist_name }).unregister();
        }
    }

    /// Opens System Settings › General › Login Items.
    pub fn open_settings() {
        if api_available() {
            AppService::open_system_settings_login_items();
        } else {
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
                .status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_plist_names_its_program_relative_to_the_bundle() {
        for service in Service::ALL {
            let plist = bundled_plist(service, BUNDLE_PROGRAM_HELPER);
            assert!(plist.contains(&format!(
                "<key>Label</key>\n  <string>{}</string>",
                service.label()
            )));
            assert!(plist.contains(&format!(
                "<key>BundleProgram</key>\n  <string>{BUNDLE_PROGRAM_HELPER}</string>"
            )));
            assert!(plist.contains(&format!(
                "<string>gitoodo</string>\n    <string>{}</string>",
                service.arg()
            )));
            assert!(plist.contains("<key>KeepAlive</key>\n  <true/>"));
            assert!(plist.contains("<key>RunAtLoad</key>\n  <true/>"));
            assert!(plist.contains(&format!("<string>{APP_ID}</string>")));
            assert!(plist.contains("<key>GITOODO_SERVICE</key>\n    <string>1</string>"));
            assert!(plist.contains("<key>GITOODO_SERVICE_STDERR</key>"));
            // Sealed in the bundle and the same for every user: no absolute path, no home.
            assert!(!plist.contains("<string>/"), "{plist}");
            assert!(!plist.contains("StandardErrorPath"));
            assert!(!plist.contains("Program</key>\n  <string>/"));
            assert!(!plist.contains("TOKEN"));
        }
    }

    /// The plists in the bundle are exactly what [`bundled_plist`] generates with the plain CLI;
    /// `scripts/mac-service-helper.sh` switches `BundleProgram` to the helper.
    #[test]
    fn the_shipped_plists_match_the_generator() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/macos/LaunchAgents");
        for service in Service::ALL {
            let shipped = std::fs::read_to_string(dir.join(plist_name(service))).unwrap();
            assert_eq!(
                shipped,
                bundled_plist(service, BUNDLE_PROGRAM_CLI),
                "{service:?}"
            );
        }
        let conf = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/tauri.sidecar.conf.json"),
        )
        .unwrap();
        let script = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/mac-service-helper.sh"),
        )
        .unwrap();
        for service in Service::ALL {
            let name = plist_name(service);
            assert!(
                conf.contains(&format!(
                    "\"Library/LaunchAgents/{name}\": \"macos/LaunchAgents/{name}\""
                )),
                "the sidecar build ships {name}"
            );
        }
        assert!(script.contains(BUNDLE_PROGRAM_HELPER));
        assert!(script.contains("Contents/Library/LaunchAgents"));
    }

    #[test]
    fn the_app_is_found_only_for_an_executable_in_contents_macos() {
        assert_eq!(
            app_bundle_of(Path::new(
                "/Applications/Gitoodo.app/Contents/MacOS/gitoodo"
            )),
            Some(PathBuf::from("/Applications/Gitoodo.app"))
        );
        assert_eq!(
            app_bundle_of(Path::new(
                "/A/Gitoodo.app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo"
            )),
            Some(PathBuf::from(
                "/A/Gitoodo.app/Contents/Helpers/GitoodoService.app"
            )),
            "the helper's own bundle; it ships no plists, so it manages nothing"
        );
        for outside in [
            "/repo/target/debug/gitoodo",
            "/Users/a/Library/Application Support/de.gitoodo.app/bin/gitoodo",
            "/X/Contents/MacOS/gitoodo",
            "gitoodo",
        ] {
            assert_eq!(app_bundle_of(Path::new(outside)), None, "{outside}");
        }
        assert_eq!(
            plist_in(Path::new("/A/Gitoodo.app"), Service::Dispatcher),
            PathBuf::from(
                "/A/Gitoodo.app/Contents/Library/LaunchAgents/de.gitoodo.app.dispatcher.plist"
            )
        );
        assert_eq!(
            program_in(Path::new("/A/G.app"), true),
            PathBuf::from("/A/G.app/Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo")
        );
        assert_eq!(
            program_in(Path::new("/A/G.app"), false),
            PathBuf::from("/A/G.app/Contents/MacOS/gitoodo")
        );
    }

    #[test]
    fn status_maps_to_registration_and_approval() {
        use AgentStatus::*;
        assert_eq!(
            registration_of(Some(Enabled), false, false),
            Registration::Installed
        );
        assert_eq!(
            registration_of(Some(RequiresApproval), false, false),
            Registration::Installed,
            "registered; it runs once allowed"
        );
        assert_eq!(
            registration_of(Some(NotRegistered), false, false),
            Registration::Missing
        );
        assert_eq!(
            registration_of(Some(NotFound), false, false),
            Registration::Missing
        );
        // Not moved yet: the old agent still counts.
        assert_eq!(
            registration_of(Some(NotRegistered), true, false),
            Registration::Installed
        );
        // A CLI outside the app cannot ask the API but sees the job in launchd.
        assert_eq!(registration_of(None, false, true), Registration::Installed);
        assert_eq!(registration_of(None, false, false), Registration::Missing);
        assert_eq!(
            describe(Some(Enabled), false, false),
            "login item of the app, enabled"
        );
        assert!(describe(Some(RequiresApproval), false, false).contains("Login Items"));
        assert!(describe(Some(NotRegistered), true, false).contains("LaunchAgents"));
        assert!(describe(None, false, true).contains("seen in launchd"));
        assert_eq!(describe(Some(NotFound), false, false), "not installed");
        assert!(awaiting_approval(Some(RequiresApproval)));
        for other in [None, Some(Enabled), Some(NotRegistered), Some(NotFound)] {
            assert!(!awaiting_approval(other), "{other:?}");
        }
    }

    /// From `launchctl print` on macOS 27 for an agent registered with SMAppService.
    const PRINT_LOGIN_ITEM: &str = "gui/501/de.gitoodo.app.daemon = {\n\
        \tactive count = 1\n\
        \tpath = (submitted by smd.346)\n\
        \ttype = Submitted\n\
        \tmanaged_by = com.apple.xpc.ServiceManagement\n\
        \tstate = running\n\
        \tprogram identifier = Contents/Helpers/GitoodoService.app/Contents/MacOS/gitoodo (mode: 2)\n\
        \tparent bundle identifier = de.gitoodo.app\n}\n";

    #[test]
    fn a_login_item_job_is_told_from_a_plist_agent() {
        assert!(managed_by_service_management(PRINT_LOGIN_ITEM));
        let plist_agent = "gui/501/x = {\n\tpath = /Users/x/Library/LaunchAgents/x.plist\n\
                           \ttype = LaunchAgent\n\tstate = running\n}\n";
        assert!(!managed_by_service_management(plist_agent));
        assert!(!managed_by_service_management(""));
    }

    fn legacy(service: Service, plist: bool, off: bool) -> LegacyAgent {
        LegacyAgent {
            service,
            plist,
            off,
        }
    }

    #[test]
    fn migration_moves_each_old_agent_once_and_keeps_a_switch_off() {
        use MigrationStep::*;
        let plan = migration_plan(
            &[
                legacy(Service::Classifier, true, false),
                legacy(Service::Dispatcher, true, true),
            ],
            true,
        );
        assert_eq!(
            plan,
            [
                Bootout(Service::Classifier),
                RemovePlist(Service::Classifier),
                Register(Service::Classifier),
                Bootout(Service::Dispatcher),
                RemovePlist(Service::Dispatcher),
                Register(Service::Dispatcher),
                SwitchOffAgain(Service::Dispatcher),
                RemoveHelperCopy,
            ]
        );
        // Only the classifier was installed: the dispatcher stays unregistered.
        assert_eq!(
            migration_plan(
                &[
                    legacy(Service::Classifier, true, false),
                    legacy(Service::Dispatcher, false, false)
                ],
                false
            ),
            [
                Bootout(Service::Classifier),
                RemovePlist(Service::Classifier),
                Register(Service::Classifier)
            ]
        );
        // A helper copy without agents (an aborted earlier install) still goes.
        assert_eq!(migration_plan(&[], true), [RemoveHelperCopy]);
        // Moved already: nothing to do, every time after.
        assert!(
            migration_plan(
                &[
                    legacy(Service::Classifier, false, false),
                    legacy(Service::Dispatcher, false, true)
                ],
                false
            )
            .is_empty()
        );
    }

    #[test]
    fn a_new_program_file_asks_for_a_restart() {
        assert!(restart_needed(None, Some("1:2:3:4")), "never recorded");
        assert!(restart_needed(Some("1:2:3:4"), Some("1:9:3:5")), "replaced");
        assert!(!restart_needed(Some("1:2:3:4"), Some("1:2:3:4")));
        assert!(!restart_needed(Some("x"), None), "no program to run");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gitoodo");
        assert_eq!(program_fingerprint(&file), None);
        std::fs::write(&file, b"v1").unwrap();
        let first = program_fingerprint(&file).unwrap();
        assert_eq!(program_fingerprint(&file).as_deref(), Some(first.as_str()));
        // An update replaces the file (a new inode), as copying a new app bundle does.
        std::fs::remove_file(&file).unwrap();
        std::fs::write(dir.path().join("other"), b"keep the inode busy").unwrap();
        std::fs::write(&file, b"v2 longer").unwrap();
        assert_ne!(program_fingerprint(&file).unwrap(), first);
    }
}
