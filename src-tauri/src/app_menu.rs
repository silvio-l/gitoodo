//! "Settings…" with Cmd+Comma in the macOS app menu while the window is detached (#337). The
//! detached window is a regular app with a menu bar, where users expect the standard shortcut;
//! the popover keeps the plain default menu. A click opens the settings the same way as the
//! tray item.
//!
//! "About Gitoodo" opens the app's own About page instead of the system panel, so the same
//! version, commit and build time show on macOS and Windows.
//!
//! "Quit Gitoodo" (Cmd+Q) is the app's own item too: the predefined one terminates the process
//! at once, so it could never ask what happens to the background services (#737).

use tauri::{AppHandle, Runtime};

/// Id of the app menu item; distinct from the tray ids and the `help:` entries.
const SETTINGS_ID: &str = "app:settings";

/// Id of the app's own "About" item, which replaces the predefined one at the top of the app menu.
const ABOUT_ID: &str = "app:about";

/// Id of the app's own "Quit" item, which replaces the predefined one at the end of the app menu.
const QUIT_ID: &str = "app:quit";

/// Accelerator of the own "Quit" item, the standard one.
#[cfg(target_os = "macos")]
const QUIT_ACCELERATOR: &str = "CmdOrCtrl+Q";

/// Accelerator of the item, the platform's standard settings shortcut.
#[cfg(target_os = "macos")]
const SETTINGS_ACCELERATOR: &str = "CmdOrCtrl+,";

/// Position in the app submenu: after "About" and its separator.
#[cfg(target_os = "macos")]
const SETTINGS_POSITION: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    OpenSettings,
    OpenAbout,
    Quit,
}

/// The action of a native menu item id, `None` for items this module does not own.
fn action(menu_id: &str) -> Option<MenuAction> {
    match menu_id {
        SETTINGS_ID => Some(MenuAction::OpenSettings),
        ABOUT_ID => Some(MenuAction::OpenAbout),
        QUIT_ID => Some(MenuAction::Quit),
        _ => None,
    }
}

/// Runs the action of a clicked app menu item; other menu ids are left alone.
pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, menu_id: &str) {
    match action(menu_id) {
        Some(MenuAction::OpenSettings) => crate::tray::open_settings(app),
        Some(MenuAction::OpenAbout) => crate::tray::open_about(app),
        Some(MenuAction::Quit) => crate::quit::request(app),
        None => {}
    }
}

/// Adds the item (detached) or removes it again (popover). Without an app menu nothing happens.
pub fn apply<R: Runtime>(app: &AppHandle<R>, detached: bool) {
    #[cfg(target_os = "macos")]
    if let Err(err) = install_about(app)
        .and_then(|()| install_quit(app))
        .and_then(|()| {
            if detached {
                install(app)
            } else {
                uninstall(app)
            }
        })
    {
        tracing::warn!(event = "app_menu", result = "failed", error = %err, "app menu not updated");
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, detached);
}

/// Sets the item's label and the standard menus to the current UI language.
pub fn apply_texts<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "macos")]
    {
        let texts = crate::texts::current(app);
        if let Err(err) = install_about(app) {
            tracing::warn!(event = "app_menu", result = "about_failed", error = %err, "about item not installed");
        }
        if let Err(err) = install_quit(app) {
            tracing::warn!(event = "app_menu", result = "quit_failed", error = %err, "quit item not installed");
        }
        let submenu = app_submenu(app);
        if let Some(item) = submenu
            .as_ref()
            .and_then(|submenu| submenu.get(SETTINGS_ID))
            .and_then(|kind| kind.as_menuitem().cloned())
        {
            item.set_text(&texts.menu_app_settings).ok();
        }
        if let Some(item) = submenu
            .as_ref()
            .and_then(|submenu| submenu.get(ABOUT_ID))
            .and_then(|kind| kind.as_menuitem().cloned())
        {
            item.set_text(about_label(&texts.menu_bar, &app.package_info().name))
                .ok();
        }
        if let Some(item) = submenu
            .as_ref()
            .and_then(|submenu| submenu.get(QUIT_ID))
            .and_then(|kind| kind.as_menuitem().cloned())
        {
            item.set_text(quit_label(&texts.menu_bar, &app.package_info().name))
                .ok();
        }
        if let Err(err) = relabel(app, &texts.menu_bar) {
            tracing::warn!(event = "app_menu", result = "relabel_failed", error = %err, "menu bar not relabelled");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Label of the own "About" item, e.g. "Über Gitoodo".
#[cfg(any(target_os = "macos", test))]
fn about_label(texts: &crate::texts::MenuBarTexts, app_name: &str) -> String {
    texts.about.replace("{app}", app_name)
}

/// Label of the own "Quit" item, e.g. "Gitoodo beenden".
#[cfg(any(target_os = "macos", test))]
fn quit_label(texts: &crate::texts::MenuBarTexts, app_name: &str) -> String {
    texts.quit.replace("{app}", app_name)
}

/// Labels of the default menu bar (Tauri's `Menu::default` on macOS), in its order: the app menu,
/// then File, Edit, View and Window; Help is filled by `help_menu`. Each entry is the submenu
/// title (`None` for the app menu, which macOS names itself) and its built-in items without
/// separators (#337). The app menu's "About" and "Quit" are own items (`install_about`,
/// `install_quit`), labelled apart.
#[cfg(any(target_os = "macos", test))]
fn menu_plan(
    texts: &crate::texts::MenuBarTexts,
    app_name: &str,
) -> Vec<(Option<String>, Vec<String>)> {
    let named = |text: &str| text.replace("{app}", app_name);
    vec![
        (
            None,
            vec![
                texts.services.clone(),
                named(&texts.hide),
                texts.hide_others.clone(),
            ],
        ),
        (Some(texts.file.clone()), vec![texts.close_window.clone()]),
        (
            Some(texts.edit.clone()),
            vec![
                texts.undo.clone(),
                texts.redo.clone(),
                texts.cut.clone(),
                texts.copy.clone(),
                texts.paste.clone(),
                texts.select_all.clone(),
            ],
        ),
        (Some(texts.view.clone()), vec![texts.fullscreen.clone()]),
        (
            Some(texts.window.clone()),
            vec![
                texts.minimize.clone(),
                texts.zoom.clone(),
                texts.close_window.clone(),
            ],
        ),
    ]
}

/// Relabels the default menu bar. A menu that does not have the expected shape (another Tauri
/// layout) is left as it is, submenu by submenu, rather than labelled wrongly.
#[cfg(target_os = "macos")]
fn relabel<R: Runtime>(
    app: &AppHandle<R>,
    texts: &crate::texts::MenuBarTexts,
) -> tauri::Result<()> {
    use tauri::menu::{HELP_SUBMENU_ID, MenuItemKind};

    let Some(bar) = app.menu() else {
        return Ok(());
    };
    let submenus: Vec<_> = bar
        .items()?
        .into_iter()
        .filter_map(|kind| kind.as_submenu().cloned())
        .filter(|submenu| submenu.id().as_ref() != HELP_SUBMENU_ID)
        .collect();
    let plan = menu_plan(texts, &app.package_info().name);
    if submenus.len() != plan.len() {
        return Ok(());
    }
    for (submenu, (title, labels)) in submenus.iter().zip(plan) {
        let items: Vec<_> = submenu
            .items()?
            .into_iter()
            .filter_map(|kind| match kind {
                MenuItemKind::Predefined(item) => Some(item),
                _ => None,
            })
            .filter(|item| item.text().is_ok_and(|text| !text.is_empty()))
            .collect();
        if items.len() != labels.len() {
            continue;
        }
        if let Some(title) = title {
            submenu.set_text(title)?;
        }
        for (item, label) in items.iter().zip(labels) {
            item.set_text(label)?;
        }
    }
    Ok(())
}

/// The first submenu of the menu bar, which macOS shows under the app name.
#[cfg(target_os = "macos")]
fn app_submenu<R: Runtime>(app: &AppHandle<R>) -> Option<tauri::menu::Submenu<R>> {
    app.menu()?
        .items()
        .ok()?
        .into_iter()
        .next()?
        .as_submenu()
        .cloned()
}

/// Replaces the predefined "About" (the system panel) at the top of the app menu with the item
/// that opens the About page. Runs once; a menu without that item is left alone.
#[cfg(target_os = "macos")]
fn install_about<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind};

    let Some(submenu) = app_submenu(app) else {
        return Ok(());
    };
    if submenu.get(ABOUT_ID).is_some() {
        return Ok(());
    }
    let items = submenu.items()?;
    if !matches!(items.first(), Some(MenuItemKind::Predefined(_))) {
        return Ok(());
    }
    let texts = crate::texts::current(app);
    let label = about_label(&texts.menu_bar, &app.package_info().name);
    let item = MenuItem::with_id(app, ABOUT_ID, label, true, None::<&str>)?;
    submenu.remove_at(0)?;
    submenu.insert(&item, 0)
}

/// Replaces the predefined "Quit" (which terminates at once) at the end of the app menu with the
/// item that asks about the background services first. Runs once; a menu without a predefined
/// last item is left alone.
#[cfg(target_os = "macos")]
fn install_quit<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind};

    let Some(submenu) = app_submenu(app) else {
        return Ok(());
    };
    if submenu.get(QUIT_ID).is_some() {
        return Ok(());
    }
    let items = submenu.items()?;
    let Some(last) = items.len().checked_sub(1) else {
        return Ok(());
    };
    if !matches!(items.get(last), Some(MenuItemKind::Predefined(_))) {
        return Ok(());
    }
    let texts = crate::texts::current(app);
    let label = quit_label(&texts.menu_bar, &app.package_info().name);
    let item = MenuItem::with_id(app, QUIT_ID, label, true, Some(QUIT_ACCELERATOR))?;
    submenu.remove_at(last)?;
    submenu.append(&item)
}

#[cfg(target_os = "macos")]
fn install<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, PredefinedMenuItem};

    let Some(submenu) = app_submenu(app) else {
        return Ok(());
    };
    if submenu.get(SETTINGS_ID).is_some() {
        return Ok(());
    }
    let label = crate::texts::current(app).menu_app_settings;
    let item = MenuItem::with_id(app, SETTINGS_ID, label, true, Some(SETTINGS_ACCELERATOR))?;
    let separator = PredefinedMenuItem::separator(app)?;
    let position = SETTINGS_POSITION.min(submenu.items()?.len());
    submenu.insert_items(&[&item, &separator], position)
}

/// Removes the item and the separator installed after it, restoring the default app menu.
#[cfg(target_os = "macos")]
fn uninstall<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::MenuItemKind;

    let Some(submenu) = app_submenu(app) else {
        return Ok(());
    };
    let items = submenu.items()?;
    let Some(position) = items.iter().position(|item| item.id() == SETTINGS_ID) else {
        return Ok(());
    };
    if matches!(items.get(position + 1), Some(MenuItemKind::Predefined(_))) {
        submenu.remove_at(position + 1)?;
    }
    submenu.remove_at(position)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_plan_names_the_app_and_skips_separators() {
        let plan = menu_plan(&crate::texts::MenuBarTexts::default(), "Gitoodo");
        assert_eq!(plan.len(), 5);
        assert_eq!(plan[0].0, None);
        assert_eq!(plan[0].1[0], "Services");
        assert_eq!(plan[0].1.len(), 3, "Quit is the own item, labelled apart");
        assert_eq!(plan[2].1.len(), 6);
        assert_eq!(plan[4].0.as_deref(), Some("Window"));
    }

    #[test]
    fn the_settings_item_opens_the_settings() {
        assert_eq!(action(SETTINGS_ID), Some(MenuAction::OpenSettings));
        assert_eq!(action("app:settings"), Some(MenuAction::OpenSettings));
        assert_eq!(action("settings"), None);
        assert_eq!(action("help:settings"), None);
        assert_eq!(action(""), None);
    }

    #[test]
    fn the_quit_item_asks_before_quitting() {
        assert_eq!(action("app:quit"), Some(MenuAction::Quit));
        assert_eq!(action("quit"), None, "the tray item is handled by the tray");
        assert_eq!(
            quit_label(&crate::texts::MenuBarTexts::default(), "Gitoodo"),
            "Quit Gitoodo"
        );
    }

    #[test]
    fn the_about_item_opens_the_about_page() {
        assert_eq!(action("app:about"), Some(MenuAction::OpenAbout));
        assert_eq!(action("about"), None);
        assert_eq!(action("help:about"), None);
        assert_eq!(
            about_label(&crate::texts::MenuBarTexts::default(), "Gitoodo"),
            "About Gitoodo"
        );
    }
}
