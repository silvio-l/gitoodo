//! Tauri commands and the state behind them. Nothing here touches tokens.

use crate::checks::{check_http_url, parse_shortcut};
use crate::error::CmdError;
use crate::tray::toggle_main;
use gitoodo_core::logging::frontend::FrontendReport;
use gitoodo_core::logging::share::LinkShared;
use gitoodo_core::store::{self, Settings, Theme};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager as _, Runtime, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Shortcut};
use tauri_plugin_opener::OpenerExt as _;

/// Default global shortcut offered by the settings UI (the stored default stays "off").
pub const SUGGESTED_SHORTCUT: &str = "CmdOrCtrl+Shift+G";

pub struct AppState {
    dir: PathBuf,
    settings: Mutex<Settings>,
    shortcut: Mutex<ShortcutSlot>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AppState {
    /// Loads settings from `dir` (the app config dir).
    ///
    /// # Errors
    /// I/O failure or a settings file from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, store::StoreError> {
        let outcome = store::load_settings(&dir)?;
        Ok(Self {
            dir,
            settings: Mutex::new(outcome.settings),
            shortcut: Mutex::new(ShortcutSlot::default()),
        })
    }

    pub(crate) fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    pub(crate) fn snapshot(&self) -> Settings {
        lock(&self.settings).clone()
    }

    /// Applies `change` to a copy of the settings, saves it, and only then publishes it. The
    /// lock is held throughout so concurrent changes cannot overwrite each other.
    pub(crate) fn update<T>(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<T, CmdError>,
    ) -> Result<T, CmdError> {
        let mut guard = lock(&self.settings);
        let mut next = guard.clone();
        let value = change(&mut next)?;
        store::save_settings(&self.dir, &next)?;
        *guard = next;
        Ok(value)
    }

    /// Saves settings coming from the app UI. The account list is never taken from the caller:
    /// accounts change only through the account commands, which also manage the keychain token.
    pub(crate) fn save_from_app(&self, mut incoming: Settings) -> Result<Settings, CmdError> {
        self.update(|current| {
            incoming.accounts = current.accounts.clone();
            // The window's resolved language is kept by `usage_language`, not by the page (#980).
            incoming.window_language = current.window_language;
            *current = incoming.clone();
            Ok(())
        })?;
        Ok(incoming)
    }

    fn persist(&self, settings: Settings) -> Result<(), CmdError> {
        store::save_settings(&self.dir, &settings)?;
        *lock(&self.settings) = settings;
        Ok(())
    }
}

/// The OS-level shortcut registry, reduced to what [`ShortcutSlot`] needs (a fake in tests).
trait Registry {
    fn register(&mut self, shortcut: Shortcut) -> Result<(), String>;
    fn unregister(&mut self, shortcut: Shortcut);
}

struct Native<'a, R: Runtime>(&'a AppHandle<R>);

impl<R: Runtime> Registry for Native<'_, R> {
    fn register(&mut self, shortcut: Shortcut) -> Result<(), String> {
        self.0
            .global_shortcut()
            .register(shortcut)
            .map_err(|err| err.to_string())
    }

    fn unregister(&mut self, shortcut: Shortcut) {
        self.0.global_shortcut().unregister(shortcut).ok();
    }
}

/// The active global shortcut and whether it is released while the settings record a new one.
/// While suspended the shortcut is not registered, so pressing it reaches the recorder instead of
/// toggling the popover.
#[derive(Debug, Default)]
struct ShortcutSlot {
    active: Option<Shortcut>,
    suspended: bool,
}

impl ShortcutSlot {
    /// Registers `wanted` and drops the previous shortcut. On failure the previous one stays
    /// active (or stays suspended). Setting a shortcut ends a suspension.
    fn apply(
        &mut self,
        registry: &mut impl Registry,
        wanted: Option<Shortcut>,
    ) -> Result<(), String> {
        if !self.suspended && self.active == wanted {
            return Ok(());
        }
        if let Some(next) = wanted {
            registry.register(next)?;
        }
        // A suspended shortcut is already released.
        if let (false, Some(old)) = (self.suspended, self.active) {
            registry.unregister(old);
        }
        self.active = wanted;
        self.suspended = false;
        Ok(())
    }

    /// Releases the active shortcut; repeated calls do nothing.
    fn suspend(&mut self, registry: &mut impl Registry) {
        if self.suspended {
            return;
        }
        if let Some(active) = self.active {
            registry.unregister(active);
        }
        self.suspended = true;
    }

    /// Registers the active shortcut again; repeated calls do nothing. When another app took the
    /// combination meanwhile, the shortcut stays off and the error is returned.
    fn resume(&mut self, registry: &mut impl Registry) -> Result<(), String> {
        if !self.suspended {
            return Ok(());
        }
        self.suspended = false;
        match self.active {
            Some(active) => registry.register(active).inspect_err(|_| {
                self.active = None;
            }),
            None => Ok(()),
        }
    }
}

fn conflict(err: String) -> CmdError {
    tracing::warn!(event = "integration_error", integration = "shortcut", error = %err, "registering the global shortcut failed");
    CmdError::ShortcutConflict(err)
}

/// Registers `wanted` and drops the previous shortcut. On failure the previous one stays active.
fn apply_shortcut<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    wanted: Option<Shortcut>,
) -> Result<(), CmdError> {
    lock(&state.shortcut)
        .apply(&mut Native(app), wanted)
        .map_err(conflict)
}

/// Sets the native appearance of the app (all windows and their webviews). The webview's
/// `prefers-color-scheme` follows it, so the first paint already uses the chosen theme.
fn apply_theme<R: Runtime>(app: &AppHandle<R>, theme: Theme) {
    app.set_theme(match theme {
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::System => None,
    });
}

/// Zooms every app window's page to the text size (#1079, WCAG 1.4.4). A page zoom, not a font
/// size: spacing and widths grow with the text and the layout reflows to the narrower page, so
/// nothing needs horizontal scrolling. The webview keeps the zoom across reloads.
fn apply_text_size<R: Runtime>(app: &AppHandle<R>, percent: u16) {
    let factor = f64::from(percent) / 100.0;
    for (label, window) in app.webview_windows() {
        if let Err(err) = window.set_zoom(factor) {
            tracing::warn!(event = "text_size", window = %label, error = %err, "zoom not applied");
        }
    }
}

fn apply_autostart<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<(), CmdError> {
    let result = set_autostart_state(app, enabled);
    if let Err(err) = &result {
        tracing::warn!(event = "integration_error", integration = "autostart", error = %err, "changing autostart failed");
    }
    result
}

fn set_autostart_state<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<(), CmdError> {
    crate::autostart::apply(app, enabled).map_err(CmdError::Autostart)
}

/// Applies stored settings at startup. Errors are returned for the caller to surface; they do
/// not stop the app.
pub fn apply_startup<R: Runtime>(app: &AppHandle<R>, state: &AppState) -> Vec<CmdError> {
    let settings = state.snapshot();
    // Before any window is shown: the hidden main window gets its theme ahead of the first paint.
    apply_theme(app, settings.theme);
    apply_text_size(app, settings.text_size);
    let mut errors = Vec::new();
    match parse_shortcut(settings.global_shortcut.as_deref()) {
        Ok(wanted) => {
            if let Err(err) = apply_shortcut(app, state, wanted) {
                errors.push(err);
            }
        }
        Err(err) => errors.push(err),
    }
    if let Err(err) = apply_autostart(app, settings.autostart) {
        errors.push(err);
    }
    errors
}

/// The start-up errors, kept for a window that loads after they were reported: the event goes out
/// while the page may still be loading and would be lost (#1218).
#[derive(Default)]
pub struct StartupErrors(Mutex<Vec<CmdError>>);

impl StartupErrors {
    pub fn keep(&self, errors: &[CmdError]) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(errors);
    }

    /// Drops the shortcut's errors once a new shortcut (or none) is in place (#1380), so a window
    /// that loads later does not report the old one.
    pub fn forget_shortcut(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|err| !is_shortcut_error(err));
    }
}

fn is_shortcut_error(err: &CmdError) -> bool {
    matches!(
        err,
        CmdError::InvalidShortcut(_) | CmdError::ShortcutConflict(_)
    )
}

#[tauri::command]
pub fn get_startup_errors(errors: State<'_, StartupErrors>) -> Vec<CmdError> {
    errors
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[tauri::command]
pub fn core_version() -> &'static str {
    gitoodo_core::version()
}

#[tauri::command]
pub fn suggested_shortcut() -> &'static str {
    SUGGESTED_SHORTCUT
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.snapshot()
}

/// The effective global table, including the defaults of settings from before #2319.
#[tauri::command]
pub fn get_worker_model_rules(
    state: State<'_, AppState>,
) -> gitoodo_core::agent::issue_model::Table {
    state.snapshot().ai.worker_model_rules()
}

/// Save only the table under the settings lock; no other settings are overwritten.
#[tauri::command]
pub fn set_worker_model_rules(
    state: State<'_, AppState>,
    rules: gitoodo_core::agent::issue_model::Table,
) -> Result<(), CmdError> {
    state.update(|settings| {
        settings.ai.worker_model_rules = Some(rules);
        Ok(())
    })
}

/// Factory settings for "Restore defaults" (#337): the frontend copies only the fields of one
/// settings page from them. Holds no account and no secret.
#[tauri::command]
pub fn default_settings() -> Settings {
    Settings::default()
}

/// Persists the full settings after applying shortcut and autostart. Both are applied only when
/// the save changes them: the system may refuse the autostart entry behind the app's back
/// (startup apps, Login Items, #1334), and a stored shortcut may be invalid or taken by another
/// app since the start (#1380); neither may stop a theme or language change. The start-up error
/// bar and the shortcut page report them. A changed shortcut that is invalid or taken rejects the
/// save. The account list in `settings` is ignored.
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    mut settings: Settings,
) -> Result<Settings, CmdError> {
    settings.normalize();
    let before = state.snapshot();
    if let Some(accelerator) = shortcut_change(&before, &settings) {
        let wanted = parse_shortcut(accelerator)?;
        apply_shortcut(&app, &state, wanted)?;
        app.state::<StartupErrors>().forget_shortcut();
    }
    if let Some(enabled) = autostart_change(&before, &settings) {
        apply_autostart(&app, enabled)?;
    }
    let saved = state.save_from_app(settings)?;
    log_settings_changed(&before, &saved);
    apply_theme(&app, saved.theme);
    if before.text_size != saved.text_size {
        apply_text_size(&app, saved.text_size);
    }
    if before.docked != saved.docked {
        crate::window_mode::set_docked(&app, saved.docked);
    }
    gitoodo_core::logging::apply_level_setting(saved.log_level);
    // A changed label mapping or stale threshold rebuilds the Leitstand on the next poll (#196).
    let hub = app.state::<crate::sync::SyncHub>();
    if before.status_mapping != saved.status_mapping || before.stale != saved.stale {
        hub.outdate_dashboards();
    }
    // Saves are bundled into one sync per account (#755), and only changes a poll reads ask for
    // one; interval and notification types are read when a loop starts, so only they restart it.
    if needs_sync(&before.changed_keys(&saved)) {
        let restart = before.poll_interval() != saved.poll_interval()
            || before.notifications != saved.notifications;
        hub.settings_saved(&app, restart);
    }
    Ok(saved)
}

#[tauri::command]
pub fn set_autostart(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), CmdError> {
    apply_autostart(&app, enabled)?;
    let mut settings = state.snapshot();
    let before = settings.clone();
    settings.autostart = enabled;
    log_settings_changed(&before, &settings);
    state.persist(settings)
}

/// The autostart state a save has to apply, `None` when the save leaves it as it is (#1334).
fn autostart_change(before: &Settings, after: &Settings) -> Option<bool> {
    (before.autostart != after.autostart).then_some(after.autostart)
}

/// The shortcut a save has to apply (`Some(None)`: none), `None` when the save leaves it as it is
/// (#1380). Blank and surrounding spaces count as unchanged.
fn shortcut_change<'a>(before: &Settings, after: &'a Settings) -> Option<Option<&'a str>> {
    let text = |s: &Settings| {
        s.global_shortcut
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    (text(before) != text(after)).then_some(after.global_shortcut.as_deref())
}

/// Settings no poll reads: changing only these starts no sync (#755).
const LOCAL_ONLY: [&str; 22] = [
    "language",
    "autostart",
    "autostart_hidden",
    "docked",
    "global_shortcut",
    "log_level",
    "theme",
    "accent",
    "high_contrast",
    "reduce_motion",
    "terminal_screen_reader",
    "first_weekday",
    "text_size",
    "single_key_shortcuts",
    "list_prefs",
    "onboarding",
    "tour",
    "rating_prompt",
    "weekly_review",
    "auto_update",
    "auto_update_explained",
    "quit_services",
];

/// Whether a save that changed `keys` needs the account loops to poll again.
fn needs_sync(keys: &[&str]) -> bool {
    keys.iter().any(|key| !LOCAL_ONLY.contains(key))
}

/// Logs which settings changed (names only, never values).
fn log_settings_changed(before: &Settings, after: &Settings) {
    let keys = before.changed_keys(after);
    if !keys.is_empty() {
        tracing::info!(
            event = "settings_changed",
            keys = keys.join(","),
            "settings changed"
        );
    }
}

/// Changes the global shortcut (`None` or blank turns it off). Conflicts are reported and the
/// previous shortcut stays active.
#[tauri::command]
pub fn set_shortcut(
    app: AppHandle,
    state: State<'_, AppState>,
    accelerator: Option<String>,
) -> Result<(), CmdError> {
    let wanted = parse_shortcut(accelerator.as_deref())?;
    apply_shortcut(&app, &state, wanted)?;
    app.state::<StartupErrors>().forget_shortcut();
    let mut settings = state.snapshot();
    let before = settings.clone();
    settings.global_shortcut = accelerator.filter(|s| !s.trim().is_empty());
    log_settings_changed(&before, &settings);
    state.persist(settings)
}

/// Releases the global shortcut while the settings record a new one, so pressing the current
/// combination reaches the recorder. `resume_shortcut` (or `set_shortcut`) registers it again.
#[tauri::command]
pub fn suspend_shortcut(app: AppHandle, state: State<'_, AppState>) {
    lock(&state.shortcut).suspend(&mut Native(&app));
}

/// Registers the suspended global shortcut again. Fails with `shortcut_conflict` when another
/// app took the combination meanwhile; the shortcut then stays off until it is set again.
#[tauri::command]
pub fn resume_shortcut(app: AppHandle, state: State<'_, AppState>) -> Result<(), CmdError> {
    lock(&state.shortcut)
        .resume(&mut Native(&app))
        .map_err(conflict)
}

/// Opens an `http`/`https` URL in the default browser.
#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> Result<(), CmdError> {
    let parsed = check_http_url(&url).inspect_err(|err| {
        tracing::warn!(event = "integration_error", integration = "open_url", error = %err, "refused to open a URL");
    })?;
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|err| {
            tracing::warn!(
                event = "integration_error",
                integration = "open_url",
                host = gitoodo_core::logging::host_of(parsed.as_str()),
                error = %err,
                "opening a URL failed"
            );
            CmdError::Window(err.to_string())
        })
}

/// Restarts the app from the help menu (#203): the same clean exit as "Quit", then a new start.
#[tauri::command]
pub fn restart_app(app: AppHandle) {
    tracing::info!(
        event = "app_restart",
        "restart requested from the help menu"
    );
    app.restart();
}

/// Writes an error reported by the frontend into the app log. The payload is untrusted; the core
/// rejects unknown fields, caps, redacts and rate-limits it.
#[tauri::command]
pub fn log_frontend_error(report: FrontendReport) {
    gitoodo_core::logging::frontend::record(&report);
}

/// Records that the user copied or shared an issue link; the core logs only the host class.
#[tauri::command]
pub fn log_link_shared(report: LinkShared) {
    gitoodo_core::logging::share::record(&report);
}

/// Log directory (created if missing) and the current log file in it, after a flush.
fn log_paths<R: Runtime>(app: &AppHandle<R>) -> Result<(PathBuf, PathBuf), CmdError> {
    let dir = crate::build_identity::log_dir(app).map_err(CmdError::Window)?;
    gitoodo_core::logging::flush();
    std::fs::create_dir_all(&dir).map_err(|err| CmdError::Window(err.to_string()))?;
    let file = dir.join(gitoodo_core::logging::LOG_FILE_NAME);
    Ok((dir, file))
}

fn open_path<R: Runtime>(app: &AppHandle<R>, path: &std::path::Path) -> Result<(), CmdError> {
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|err| CmdError::Window(err.to_string()))
}

/// Opens the current log file in the system viewer; the folder when nothing was logged yet.
#[tauri::command]
pub fn open_log(app: AppHandle) -> Result<(), CmdError> {
    let (dir, file) = log_paths(&app)?;
    open_path(&app, if file.is_file() { &file } else { &dir })
}

/// Shows the log file selected in the file manager; the folder when nothing was logged yet.
#[tauri::command]
pub fn reveal_log(app: AppHandle) -> Result<(), CmdError> {
    let (dir, file) = log_paths(&app)?;
    if file.is_file() {
        app.opener()
            .reveal_item_in_dir(&file)
            .map_err(|err| CmdError::Window(err.to_string()))
    } else {
        open_path(&app, &dir)
    }
}

/// Shortcut handler: toggles the popover.
pub fn on_shortcut<R: Runtime>(app: &AppHandle<R>) {
    toggle_main(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::model::ForgeKind;
    use gitoodo_core::store::AccountConfig;

    fn account(id: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: id.into(),
            base_url: "http://nas:3000".into(),
            login: "silvio".into(),
        }
    }

    #[test]
    fn only_settings_a_poll_reads_start_a_sync() {
        // The onboarding's progress, language or theme saves start no sync (#755).
        assert!(!needs_sync(&["onboarding", "language", "theme"]));
        assert!(!needs_sync(&["single_key_shortcuts"]));
        assert!(!needs_sync(&["text_size"]));
        assert!(!needs_sync(&["terminal_screen_reader"]));
        assert!(!needs_sync(&[]));
        assert!(needs_sync(&["onboarding", "disabled_repos"]));
        assert!(needs_sync(&["views"]));
        // A key added to the settings later polls again unless it is listed as local.
        assert!(needs_sync(&["something_new"]));
    }

    #[test]
    fn a_save_applies_autostart_only_when_it_changes_it() {
        // Start at sign-in denied by the system: a theme change must still save (#1334).
        let before = Settings {
            autostart: true,
            ..Settings::default()
        };
        let theme_only = Settings {
            theme: Theme::Light,
            ..before.clone()
        };
        assert_eq!(autostart_change(&before, &theme_only), None);
        let off = Settings {
            autostart: false,
            ..before.clone()
        };
        assert_eq!(autostart_change(&before, &off), Some(false));
        assert_eq!(autostart_change(&off, &before), Some(true));
    }

    #[test]
    fn a_save_applies_the_shortcut_only_when_it_changes_it() {
        // An invalid or taken stored shortcut must not stop a language change (#1380).
        let before = Settings {
            global_shortcut: Some("Cmd+Nope+Q".into()),
            ..Settings::default()
        };
        let language_only = Settings {
            theme: Theme::Light,
            ..before.clone()
        };
        assert_eq!(shortcut_change(&before, &language_only), None);
        let padded = Settings {
            global_shortcut: Some(" Cmd+Nope+Q ".into()),
            ..before.clone()
        };
        assert_eq!(shortcut_change(&before, &padded), None);
        let other = Settings {
            global_shortcut: Some("Alt+Super+J".into()),
            ..before.clone()
        };
        assert_eq!(shortcut_change(&before, &other), Some(Some("Alt+Super+J")));
        let none = Settings {
            global_shortcut: None,
            ..before.clone()
        };
        assert_eq!(shortcut_change(&before, &none), Some(None));
        let blank = Settings {
            global_shortcut: Some(String::new()),
            ..Settings::default()
        };
        assert_eq!(shortcut_change(&none, &blank), None);
    }

    #[test]
    fn a_new_shortcut_drops_only_the_shortcut_start_errors() {
        let errors = StartupErrors::default();
        errors.keep(&[
            CmdError::InvalidShortcut("bad".into()),
            CmdError::Autostart("denied".into()),
            CmdError::ShortcutConflict("taken".into()),
        ]);
        errors.forget_shortcut();
        let left = errors.0.lock().unwrap().clone();
        assert_eq!(left.len(), 1);
        assert!(matches!(left[0], CmdError::Autostart(_)));
    }

    /// Records the calls and keeps the set of registered shortcuts like the OS does.
    #[derive(Default)]
    struct FakeRegistry {
        calls: Vec<String>,
        held: Vec<Shortcut>,
        taken: Vec<Shortcut>,
    }

    impl Registry for FakeRegistry {
        fn register(&mut self, shortcut: Shortcut) -> Result<(), String> {
            self.calls
                .push(format!("register {}", shortcut.into_string()));
            if self.taken.contains(&shortcut) || self.held.contains(&shortcut) {
                return Err("taken".into());
            }
            self.held.push(shortcut);
            Ok(())
        }

        fn unregister(&mut self, shortcut: Shortcut) {
            self.calls
                .push(format!("unregister {}", shortcut.into_string()));
            self.held.retain(|s| *s != shortcut);
        }
    }

    fn shortcut(raw: &str) -> Shortcut {
        parse_shortcut(Some(raw)).unwrap().unwrap()
    }

    fn active(raw: &str, registry: &mut FakeRegistry) -> ShortcutSlot {
        let mut slot = ShortcutSlot::default();
        slot.apply(registry, Some(shortcut(raw))).unwrap();
        registry.calls.clear();
        slot
    }

    #[test]
    fn suspend_and_resume_release_and_restore_the_shortcut() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);
        let g = shortcut("CmdOrCtrl+Shift+G");

        slot.suspend(&mut registry);
        slot.suspend(&mut registry);
        assert!(registry.held.is_empty());
        slot.resume(&mut registry).unwrap();
        slot.resume(&mut registry).unwrap();

        assert_eq!(registry.held, vec![g]);
        assert_eq!(registry.calls.len(), 2, "{:?}", registry.calls);
        assert!(registry.calls[0].starts_with("unregister"));
        assert!(registry.calls[1].starts_with("register"));
    }

    #[test]
    fn setting_while_suspended_registers_only_the_new_shortcut() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);
        let j = shortcut("CmdOrCtrl+Alt+J");

        slot.suspend(&mut registry);
        slot.apply(&mut registry, Some(j)).unwrap();
        // The page resumes after saving; nothing is left to restore.
        slot.resume(&mut registry).unwrap();

        assert_eq!(registry.held, vec![j]);
        assert_eq!(registry.calls.len(), 2, "{:?}", registry.calls);
    }

    #[test]
    fn setting_the_same_shortcut_while_suspended_registers_it_again() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);
        let g = shortcut("CmdOrCtrl+Shift+G");

        slot.suspend(&mut registry);
        slot.apply(&mut registry, Some(g)).unwrap();

        assert_eq!(registry.held, vec![g]);
    }

    #[test]
    fn a_conflict_while_suspended_keeps_the_old_shortcut_for_resume() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);
        let k = shortcut("CmdOrCtrl+Alt+K");
        registry.taken.push(k);

        slot.suspend(&mut registry);
        assert!(slot.apply(&mut registry, Some(k)).is_err());
        slot.resume(&mut registry).unwrap();

        assert_eq!(registry.held, vec![shortcut("CmdOrCtrl+Shift+G")]);
    }

    #[test]
    fn removing_while_suspended_leaves_nothing_to_resume() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);

        slot.suspend(&mut registry);
        slot.apply(&mut registry, None).unwrap();
        slot.resume(&mut registry).unwrap();

        assert!(registry.held.is_empty());
        assert_eq!(registry.calls.len(), 1, "{:?}", registry.calls);
    }

    #[test]
    fn a_taken_combination_on_resume_turns_the_shortcut_off() {
        let mut registry = FakeRegistry::default();
        let mut slot = active("CmdOrCtrl+Shift+G", &mut registry);

        slot.suspend(&mut registry);
        registry.taken.push(shortcut("CmdOrCtrl+Shift+G"));
        assert!(slot.resume(&mut registry).is_err());

        assert!(registry.held.is_empty());
        assert_eq!(slot.active, None);
        slot.resume(&mut registry).unwrap();
    }

    #[test]
    fn app_save_cannot_add_or_remove_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(dir.path().to_path_buf()).unwrap();
        state
            .update(|s| {
                s.accounts.push(account("a1"));
                Ok(())
            })
            .unwrap();

        let mut incoming = state.snapshot();
        incoming.accounts = vec![account("evil")];
        let saved = state.save_from_app(incoming).unwrap();
        assert_eq!(saved.accounts, [account("a1")]);
        assert_eq!(state.snapshot().accounts, [account("a1")]);

        let mut incoming = state.snapshot();
        incoming.accounts.clear();
        state.save_from_app(incoming).unwrap();
        let reloaded = store::load_settings(dir.path()).unwrap().settings;
        assert_eq!(reloaded.accounts, [account("a1")]);
    }
}
