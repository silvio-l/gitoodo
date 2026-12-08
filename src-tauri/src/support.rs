//! Commands for the voluntary support ask. The state is a handful of local counters; the rules
//! live in the frontend. Nothing here talks to the network or knows about payments.

use crate::error::CmdError;
use gitoodo_core::store::{SupportState, load_support, save_support};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::State;

/// Managed state: the loaded support counters and where they are stored.
pub struct SupportStore {
    dir: PathBuf,
    state: Mutex<SupportState>,
}

impl SupportStore {
    /// # Errors
    /// I/O failure or a state file from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, gitoodo_core::store::StoreError> {
        let state = load_support(&dir)?;
        Ok(Self {
            dir,
            state: Mutex::new(state),
        })
    }
}

#[tauri::command]
pub fn get_support_state(store: State<'_, SupportStore>) -> SupportState {
    store
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Saves the state computed by the frontend and returns the normalized, stored version.
#[tauri::command]
pub fn save_support_state(
    store: State<'_, SupportStore>,
    state: SupportState,
) -> Result<SupportState, CmdError> {
    let mut guard = store.state.lock().unwrap_or_else(PoisonError::into_inner);
    let saved = save_support(&store.dir, state)?;
    guard.clone_from(&saved);
    Ok(saved)
}
