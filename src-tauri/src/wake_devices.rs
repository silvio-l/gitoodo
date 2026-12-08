//! Wake-on-LAN devices in the settings: the list, the network scan and waking one now. The
//! decisions live in `gitoodo_core::wake_devices`; the devices marked for the start are woken
//! once when the app starts ([`wake_at_start`]).

use gitoodo_core::wake_devices::{self, Config, Found, SaveError};
use tauri::State;

use crate::commands::AppState;

/// The saved list.
#[tauri::command]
pub fn wake_devices(state: State<'_, AppState>) -> Config {
    wake_devices::load(state.dir())
}

/// Saves the list and returns it as saved.
#[tauri::command]
pub fn wake_devices_save(state: State<'_, AppState>, config: Config) -> Result<Config, SaveError> {
    wake_devices::save(state.dir(), config)
}

/// Scans this computer's networks for devices (a few seconds).
#[tauri::command]
pub async fn wake_devices_scan() -> Vec<Found> {
    tauri::async_runtime::spawn_blocking(wake_devices::scan)
        .await
        .unwrap_or_default()
}

/// Sends the magic packet to `mac` now; how many networks it went out on.
#[tauri::command]
pub fn wake_device(mac: String) -> Result<usize, String> {
    let parsed = wake_devices::parse_mac_loose(&mac)
        .filter(|m| gitoodo_core::wake_on_lan::usable_mac(*m))
        .ok_or_else(|| "mac".to_owned())?;
    let sent = wake_devices::wake(parsed).map_err(|e| e.to_string())?;
    tracing::info!(event = "wake_devices.sent", mac = %mac, nets = sent, "sent Wake-on-LAN by hand");
    Ok(sent)
}

/// Wakes the devices marked for the start, on a thread of its own.
pub fn wake_at_start(dir: std::path::PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("wake-devices".into())
        .spawn(move || wake_devices::wake_at_start(&dir));
    if let Err(e) = spawned {
        tracing::warn!(event = "wake_devices.thread_failed", error = %e, "cannot start Wake-on-LAN at start");
    }
}
