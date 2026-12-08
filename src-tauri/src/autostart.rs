//! Start at sign-in per build type (#75). macOS uses the system's own mechanism,
//! `SMAppService.mainApp` (macOS 13+), in every app bundle: the store build must (the App Sandbox
//! forbids writing `~/Library/LaunchAgents`), and the direct build does too (#1250), because a
//! plist agent in `~/Library/LaunchAgents` is listed and announced ("background items added")
//! under the developer's name instead of the app's. Earlier direct builds wrote that plist; it goes
//! once the login item is in place ([`apply`]). A run outside an app bundle (a build folder) and
//! macOS 11/12 keep the autostart plugin's plist agent. Windows: the store build uses the
//! manifest's `windows.startupTask` (an MSIX package's `HKCU` writes are virtualized); the direct
//! Windows build picks at run time: installed from the release's MSIX it has package identity and
//! uses the startup task too (a `Run` entry would name a versioned folder below `WindowsApps` that
//! the next update removes); installed by the setup it uses the plugin's `Run` entry.
//!
//! The decision what to do is pure ([`plan`]); only the small adapters touch the system.

use tauri::{AppHandle, Runtime};

/// System state of the start-at-sign-in entry, independent of the mechanism.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "each mechanism reports only some of the states")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemState {
    Off,
    On,
    /// Registered, but the user still has to approve it (macOS Login Items).
    PendingApproval,
    /// Switched off by the user in the system settings; only the user can switch it on again.
    DeniedByUser,
    /// Switched off by an administrator policy.
    DeniedByPolicy,
}

/// What to do to reach the wanted state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Enable,
    Disable,
    /// Cannot be reached from the app; the message is shown with the system settings action.
    Fail(&'static str),
}

/// Maps the wanted setting and the current system state to one action.
pub fn plan(wanted: bool, state: SystemState) -> Action {
    match (wanted, state) {
        (true, SystemState::On)
        | (false, SystemState::Off | SystemState::DeniedByUser | SystemState::DeniedByPolicy) => {
            Action::Nothing
        }
        (true, SystemState::Off) => Action::Enable,
        (true, SystemState::PendingApproval) => {
            Action::Fail("waiting for approval in the system settings (Login Items)")
        }
        (true, SystemState::DeniedByUser) => {
            Action::Fail("switched off in the system settings (startup apps)")
        }
        (true, SystemState::DeniedByPolicy) => Action::Fail("switched off by a system policy"),
        (false, SystemState::On | SystemState::PendingApproval) => Action::Disable,
    }
}

/// Brings start at sign-in to the wanted state. The error text names no path or secret.
pub fn apply<R: Runtime>(app: &AppHandle<R>, wanted: bool) -> Result<(), String> {
    let state = system::state(app)?;
    let result = match plan(wanted, state) {
        Action::Nothing => {
            if wanted {
                // An entry from an earlier build may lack the start-at-login argument.
                system::refresh(app);
            }
            Ok(())
        }
        Action::Enable => system::enable(app),
        Action::Disable => system::disable(app),
        Action::Fail(reason) => Err(reason.to_owned()),
    };
    // The plist agent of an earlier direct build: gone once the login item does its job (or start
    // at sign-in is off), kept while the login item failed, so the app still starts at sign-in.
    #[cfg(all(not(feature = "store"), target_os = "macos"))]
    if result.is_ok() {
        system::retire_launch_agent(app);
    }
    result
}

/// Direct builds and every non-store platform: the autostart plugin.
#[cfg(not(all(feature = "store", any(target_os = "macos", windows))))]
mod plugin {
    use super::SystemState;
    use tauri::{AppHandle, Runtime};
    use tauri_plugin_autostart::ManagerExt as _;

    pub fn state<R: Runtime>(app: &AppHandle<R>) -> Result<SystemState, String> {
        match app.autolaunch().is_enabled() {
            Ok(true) => Ok(SystemState::On),
            // On Windows the plugin reports an entry switched off under the startup apps as off;
            // enabling it again would undo the user's choice at every start (#1218).
            #[cfg(windows)]
            Ok(false) if registered(&app.package_info().name) => Ok(SystemState::DeniedByUser),
            Ok(false) => Ok(SystemState::Off),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Whether the plugin's `Run` entry exists. It does while the startup apps switch it off: the
    /// system keeps that choice in a separate key, which the plugin's check reads.
    #[cfg(windows)]
    fn registered(name: &str) -> bool {
        const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
        [
            windows_registry::CURRENT_USER,
            windows_registry::LOCAL_MACHINE,
        ]
        .iter()
        .any(|root| root.open(RUN).and_then(|key| key.get_string(name)).is_ok())
    }

    pub fn enable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        app.autolaunch().enable().map_err(|err| err.to_string())
    }

    pub fn disable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        app.autolaunch().disable().map_err(|err| err.to_string())
    }

    /// Writes the entry again, so it carries the current arguments (`login_start::AUTOSTART_ARG`).
    pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
        if let Err(err) = enable(app) {
            tracing::warn!(event = "integration_error", integration = "autostart", error = %err, "refreshing the start-at-sign-in entry failed");
        }
    }
}

/// `SMAppService.mainApp` (macOS 13+), allowed in the sandbox; the entry shows up in System
/// Settings > General > Login Items under the app's own name.
#[cfg(target_os = "macos")]
mod main_app {
    use super::SystemState;
    use smappservice_rs::{AppService, ServiceStatus, ServiceType};
    use tauri::{AppHandle, Runtime};

    fn service() -> AppService {
        AppService::new(ServiceType::MainApp)
    }

    pub fn state<R: Runtime>(_app: &AppHandle<R>) -> Result<SystemState, String> {
        Ok(match service().status() {
            ServiceStatus::Enabled => SystemState::On,
            ServiceStatus::RequiresApproval => SystemState::PendingApproval,
            ServiceStatus::NotRegistered | ServiceStatus::NotFound => SystemState::Off,
        })
    }

    pub fn enable<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
        let service = service();
        service
            .register()
            .map_err(|err| format!("SMAppService register failed ({})", err.code()))?;
        // Registering can leave the entry waiting for the user's approval.
        match service.status() {
            ServiceStatus::RequiresApproval => {
                Err("waiting for approval in the system settings (Login Items)".to_owned())
            }
            _ => Ok(()),
        }
    }

    pub fn disable<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
        service()
            .unregister()
            .map_err(|err| format!("SMAppService unregister failed ({})", err.code()))
    }

    /// The login item carries no arguments: nothing to refresh.
    #[cfg_attr(
        not(feature = "store"),
        expect(
            dead_code,
            reason = "the direct build refreshes only the plugin's entry"
        )
    )]
    pub const fn refresh<R: Runtime>(_app: &AppHandle<R>) {}
}

/// MSIX (the Microsoft Store build, and the direct build installed from the MSIX): the
/// `windows.startupTask` declared in the package manifest (`src-tauri/windows/AppxManifest*.xml`).
/// Needs package identity.
#[cfg(windows)]
mod startup_task {
    use super::SystemState;
    use tauri::{AppHandle, Runtime};
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows::core::HSTRING;

    /// `TaskId` of the startup task in the package manifest.
    const TASK_ID: &str = "GitoodoStartup";

    fn task() -> Result<StartupTask, String> {
        StartupTask::GetAsync(&HSTRING::from(TASK_ID))
            .and_then(|op| op.join())
            .map_err(|err| format!("startup task unavailable ({})", err.code()))
    }

    fn map(state: StartupTaskState) -> SystemState {
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => SystemState::On,
            StartupTaskState::DisabledByUser => SystemState::DeniedByUser,
            StartupTaskState::DisabledByPolicy => SystemState::DeniedByPolicy,
            _ => SystemState::Off,
        }
    }

    pub fn state<R: Runtime>(_app: &AppHandle<R>) -> Result<SystemState, String> {
        let state = task()?
            .State()
            .map_err(|err| format!("startup task state unreadable ({})", err.code()))?;
        Ok(map(state))
    }

    pub fn enable<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
        let result = task()?
            .RequestEnableAsync()
            .and_then(|op| op.join())
            .map_err(|err| format!("startup task not enabled ({})", err.code()))?;
        match map(result) {
            SystemState::On => Ok(()),
            _ => Err("switched off in the system settings (startup apps)".to_owned()),
        }
    }

    pub fn disable<R: Runtime>(_app: &AppHandle<R>) -> Result<(), String> {
        task()?
            .Disable()
            .map_err(|err| format!("startup task not disabled ({})", err.code()))
    }

    /// The startup task carries no arguments: nothing to refresh.
    #[cfg_attr(
        not(feature = "store"),
        expect(
            dead_code,
            reason = "the direct build refreshes only the plugin's entry"
        )
    )]
    pub const fn refresh<R: Runtime>(_app: &AppHandle<R>) {}
}

/// Linux: the plugin.
#[cfg(not(any(windows, target_os = "macos")))]
use plugin as system;

/// Mac App Store: always an app bundle on macOS 13+.
#[cfg(all(feature = "store", target_os = "macos"))]
use main_app as system;

/// Direct macOS build: the login item in an app bundle on macOS 13+, else the plugin's plist agent.
#[cfg(all(not(feature = "store"), target_os = "macos"))]
mod system {
    use super::SystemState;
    use tauri::{AppHandle, Runtime};

    /// The same test as for the services' login items: an executable in an app bundle that ships
    /// them, on macOS 13+ (`GITOODO_SERVICE_MANAGER=launchd` keeps the plist agents for both).
    fn bundled() -> bool {
        gitoodo_core::login_items::system::app_here().is_some()
    }

    pub fn state<R: Runtime>(app: &AppHandle<R>) -> Result<SystemState, String> {
        if bundled() {
            super::main_app::state(app)
        } else {
            super::plugin::state(app)
        }
    }

    pub fn enable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if bundled() {
            super::main_app::enable(app)
        } else {
            super::plugin::enable(app)
        }
    }

    pub fn disable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if bundled() {
            super::main_app::disable(app)
        } else {
            super::plugin::disable(app)
        }
    }

    pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
        if !bundled() {
            super::plugin::refresh(app);
        }
    }

    /// Removes the plugin's `~/Library/LaunchAgents/<app name>.plist` of an earlier build when the
    /// login item is in use; nothing to do when there is none. The file only: launchd reads it at
    /// the next sign-in, and unloading its job now would end an app it started.
    pub fn retire_launch_agent<R: Runtime>(app: &AppHandle<R>) {
        if bundled()
            && matches!(super::plugin::state(app), Ok(SystemState::On))
            && let Err(err) = super::plugin::disable(app)
        {
            tracing::warn!(event = "integration_error", integration = "autostart", error = %err, "removing the old start-at-sign-in agent failed");
        }
    }
}

/// Microsoft Store build: always packaged.
#[cfg(all(feature = "store", windows))]
use startup_task as system;

/// Direct Windows build: the startup task when installed from the MSIX, else the plugin.
#[cfg(all(not(feature = "store"), windows))]
mod system {
    use super::SystemState;
    use crate::packaged::is_packaged;
    use tauri::{AppHandle, Runtime};

    pub fn state<R: Runtime>(app: &AppHandle<R>) -> Result<SystemState, String> {
        if is_packaged() {
            super::startup_task::state(app)
        } else {
            super::plugin::state(app)
        }
    }

    pub fn enable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if is_packaged() {
            super::startup_task::enable(app)
        } else {
            super::plugin::enable(app)
        }
    }

    pub fn disable<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if is_packaged() {
            super::startup_task::disable(app)
        } else {
            super::plugin::disable(app)
        }
    }

    pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
        if !is_packaged() {
            super::plugin::refresh(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, SystemState, plan};

    #[test]
    fn enables_only_when_off() {
        assert_eq!(plan(true, SystemState::Off), Action::Enable);
        assert_eq!(plan(true, SystemState::On), Action::Nothing);
    }

    #[test]
    fn disables_also_a_pending_entry() {
        assert_eq!(plan(false, SystemState::On), Action::Disable);
        assert_eq!(plan(false, SystemState::PendingApproval), Action::Disable);
        assert_eq!(plan(false, SystemState::Off), Action::Nothing);
    }

    #[test]
    fn user_or_policy_decision_is_reported_not_overridden() {
        for state in [
            SystemState::PendingApproval,
            SystemState::DeniedByUser,
            SystemState::DeniedByPolicy,
        ] {
            assert!(matches!(plan(true, state), Action::Fail(_)), "{state:?}");
        }
        assert_eq!(plan(false, SystemState::DeniedByUser), Action::Nothing);
        assert_eq!(plan(false, SystemState::DeniedByPolicy), Action::Nothing);
    }
}
