//! Ready-made release setups, version schemes and rule templates for the release settings
//! (#1147). Read only: the app copies a template into the settings sheet, and saving goes
//! through the version, rule and step commands as for any edit.

use gitoodo_core::orchestration::release_templates::{self, Templates};

/// Every setup, version scheme and assignment rule template.
#[tauri::command]
#[must_use]
pub fn release_templates() -> Templates {
    release_templates::templates()
}
