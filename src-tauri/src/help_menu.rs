//! Native macOS Help menu (#212). The frontend owns which "Hilfe & Feedback" entries this build
//! shows and their texts; it pushes them here, and a click comes back as the `help-menu` event
//! with the entry id, so menu, "?" button and settings always run the same entry.

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Runtime};

/// Event the frontend listens on; the payload is the clicked entry id.
pub const EVENT: &str = "help-menu";

/// Prefix of the native item ids, so tray and other menu ids never collide.
const ID_PREFIX: &str = "help:";

const MAX_TEXT_CHARS: usize = 200;
const MAX_ID_CHARS: usize = 40;
const MAX_GROUPS: usize = 10;
const MAX_ITEMS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HelpItem {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HelpMenu {
    pub title: String,
    pub groups: Vec<Vec<HelpItem>>,
}

fn is_text(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_TEXT_CHARS
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric())
}

impl HelpMenu {
    /// Bounded, non-empty texts and plain ids; anything else is refused as a whole.
    fn is_valid(&self) -> bool {
        is_text(&self.title)
            && self.groups.len() <= MAX_GROUPS
            && self.groups.iter().map(Vec::len).sum::<usize>() <= MAX_ITEMS
            && self.groups.iter().all(|group| {
                !group.is_empty()
                    && group
                        .iter()
                        .all(|item| is_id(&item.id) && is_text(&item.label))
            })
    }
}

/// The entry id of a native menu item id, `None` for items that are not help entries.
fn entry_id(menu_id: &str) -> Option<&str> {
    menu_id.strip_prefix(ID_PREFIX).filter(|id| is_id(id))
}

/// Forwards a click on a help item to the frontend; other menu ids are left alone.
pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, menu_id: &str) {
    if let Some(id) = entry_id(menu_id)
        && let Err(err) = app.emit(EVENT, id)
    {
        tracing::warn!(event = "help_menu", result = "emit_failed", error = %err, "help menu click not forwarded");
    }
}

/// Replaces the entries of the app's Help menu (macOS; elsewhere there is none to fill).
#[tauri::command]
pub fn set_help_menu<R: Runtime>(app: AppHandle<R>, menu: HelpMenu) {
    if !menu.is_valid() {
        tracing::warn!(event = "help_menu", result = "refused", "help menu refused");
        return;
    }
    #[cfg(target_os = "macos")]
    if let Err(err) = fill(&app, &menu) {
        tracing::warn!(event = "help_menu", result = "failed", error = %err, "help menu not updated");
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, menu);
}

#[cfg(target_os = "macos")]
fn fill<R: Runtime>(app: &AppHandle<R>, menu: &HelpMenu) -> tauri::Result<()> {
    use tauri::menu::{HELP_SUBMENU_ID, MenuItem, PredefinedMenuItem};

    let Some(help) = app
        .menu()
        .and_then(|bar| bar.get(HELP_SUBMENU_ID))
        .and_then(|kind| kind.as_submenu().cloned())
    else {
        return Ok(());
    };
    help.set_text(&menu.title)?;
    for item in help.items()? {
        help.remove(&item)?;
    }
    for (index, group) in menu.groups.iter().enumerate() {
        if index > 0 {
            help.append(&PredefinedMenuItem::separator(app)?)?;
        }
        for item in group {
            let id = format!("{ID_PREFIX}{}", item.id);
            help.append(&MenuItem::with_id(
                app,
                id,
                &item.label,
                true,
                None::<&str>,
            )?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, label: &str) -> HelpItem {
        HelpItem {
            id: id.into(),
            label: label.into(),
        }
    }

    fn menu() -> HelpMenu {
        HelpMenu {
            title: "Help".into(),
            groups: vec![
                vec![
                    item("feedback", "Send feedback"),
                    item("docs", "Documentation ↗"),
                ],
                vec![item("restart", "Restart app")],
            ],
        }
    }

    #[test]
    fn the_frontend_shape_deserializes() {
        let json = serde_json::json!({
            "title": "Ayuda",
            "groups": [[{ "id": "feedback", "label": "Enviar comentarios" }], [{ "id": "restart", "label": "Reiniciar" }]]
        });
        let parsed: HelpMenu = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.groups[1][0].id, "restart");
        assert!(parsed.is_valid());
        let extra = serde_json::json!({ "title": "Help", "groups": [], "url": "x" });
        assert!(serde_json::from_value::<HelpMenu>(extra).is_err());
    }

    #[test]
    fn invalid_menus_are_refused() {
        assert!(menu().is_valid());
        let mut empty_title = menu();
        empty_title.title = " ".into();
        assert!(!empty_title.is_valid());
        let mut long = menu();
        long.groups[0][0].label = "x".repeat(MAX_TEXT_CHARS + 1);
        assert!(!long.is_valid());
        let mut odd_id = menu();
        odd_id.groups[0][0].id = "help:docs".into();
        assert!(!odd_id.is_valid());
        let mut empty_group = menu();
        empty_group.groups.push(vec![]);
        assert!(!empty_group.is_valid());
        let mut many = menu();
        many.groups = vec![vec![item("docs", "Docs")]; MAX_ITEMS + 1];
        assert!(!many.is_valid());
    }

    #[test]
    fn only_help_items_are_forwarded() {
        assert_eq!(entry_id("help:reportBug"), Some("reportBug"));
        assert_eq!(entry_id("settings"), None);
        assert_eq!(entry_id("help:"), None);
        assert_eq!(entry_id("help:a/b"), None);
    }
}
