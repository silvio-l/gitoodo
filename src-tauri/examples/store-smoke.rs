//! Run only inside a disposable local MSIX package.
#![cfg_attr(not(windows), allow(dead_code, reason = "Windows-only package probe"))]

#[cfg(windows)]
#[path = "../src/autostart.rs"]
mod autostart;
#[cfg(windows)]
#[path = "../src/notify_windows.rs"]
mod notify_windows;

#[cfg(windows)]
fn probe(app: &tauri::AppHandle) -> Result<String, Box<dyn std::error::Error>> {
    use windows::ApplicationModel::{Package, StartupTask, StartupTaskState};
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;
    let identity = Package::Current()?.Id()?.FullName()?;
    let task = StartupTask::GetAsync(&HSTRING::from("GitoodoStartup"))?.join()?;
    let initial = task.State()?;
    // Never change an existing enabled/user-disabled task: use a fresh test identity.
    if initial != StartupTaskState::Disabled {
        return Err("Use a fresh package with a disabled startup task".into());
    }
    let enabled = autostart::apply(app, true);
    let state = task.State()?;
    let restored = autostart::apply(app, false);
    enabled?;
    restored?;
    if state != StartupTaskState::Enabled || task.State()? != initial {
        return Err("StartupTask enable/restore failed".into());
    }
    let entry = keyring::Entry::new("Gitoodo.StoreSmoke", "disposable-probe")?;
    entry.set_password("non-secret-probe")?;
    let matches = entry.get_password()? == "non-secret-probe";
    entry.delete_credential()?;
    if !matches || !matches!(entry.get_password(), Err(keyring::Error::NoEntry)) {
        return Err("Credential Manager round trip failed".into());
    }
    notify_windows::show(
        "Gitoodo package check",
        "Disposable MSIX notification & XML <check>",
    )?;
    std::thread::sleep(std::time::Duration::from_secs(3));
    let history = ToastNotificationManager::History()?.GetHistory()?;
    if history.Size()? == 0 {
        return Err("Toast was submitted but package notification history is empty".into());
    }
    ToastNotificationManager::History()?.Clear()?;
    Ok(format!(
        "Package: {identity}\nStartupTask: enable/disable restored OK\nCredential Manager: write/read/delete OK\nNotifications: package history contains toast OK\n"
    ))
}

#[cfg(windows)]
fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .setup(|app| {
            let result = probe(app.handle()).unwrap_or_else(|err| format!("FAILED: {err}"));
            let output = std::path::PathBuf::from(std::env::var("LOCALAPPDATA")?)
                .join("gitoodo-store-smoke.txt");
            std::fs::write(output, result)?;
            app.handle().exit(0);
            Ok(())
        })
        .run(tauri::generate_context!())
}

#[cfg(not(windows))]
fn main() {}
