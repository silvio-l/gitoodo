//! Commands for exporting, previewing and importing the settings, plus restoring the automatic
//! backup. The file format and its validation live in `gitoodo_core::store::transfer`; this
//! module adds the keychain check, the audit events and the follow-up (theme, shortcut, sync).
//! Tokens never pass through here: only their presence in the keychain is looked at.

use crate::accounts::Accounts;
use crate::commands::{AppState, StartupErrors, apply_startup};
use crate::error::CmdError;
use crate::sync::SyncHub;
use gitoodo_core::logging;
use gitoodo_core::model::AccountId;
use gitoodo_core::store::transfer::{self, ImportPreview, ParsedImport, TransferError};
use serde::Serialize;
use std::path::Path;
use tauri::{AppHandle, Emitter as _, Manager as _, State};

/// Outcome of an applied import or restore.
#[derive(Debug, Clone, Serialize)]
pub struct ImportResult {
    pub source_version: u32,
    pub migrated: bool,
    /// Accounts without a keychain token; the UI shows "renew token" for them.
    pub accounts_without_token: Vec<AccountId>,
    /// Problems applying shortcut or autostart on this machine; the settings are applied anyway.
    pub warnings: Vec<CmdError>,
}

fn rejected(err: &TransferError, action: &'static str) -> CmdError {
    // Only the stable reason is logged, never the file name or content.
    tracing::warn!(
        target: logging::AUDIT_TARGET,
        event = "settings_import_rejected",
        action,
        reason = err.reason(),
        "settings file rejected"
    );
    CmdError::from(err)
}

/// Writes the settings (without tokens) to `path`.
pub(crate) fn export_to(state: &AppState, path: &Path) -> Result<(), CmdError> {
    let settings = state.snapshot();
    transfer::write_export_file(path, &settings)?;
    tracing::info!(
        target: logging::AUDIT_TARGET,
        event = "settings_exported",
        accounts = settings.accounts.len(),
        schema_version = settings.schema_version,
        "settings exported"
    );
    Ok(())
}

/// Checks the file and describes the effect; changes nothing.
pub(crate) fn preview_file(
    state: &AppState,
    accounts: &Accounts,
    path: &Path,
) -> Result<ImportPreview, CmdError> {
    let parsed = transfer::read_import_file(path).map_err(|err| rejected(&err, "preview"))?;
    Ok(transfer::preview_import(&state.snapshot(), &parsed, |id| {
        accounts.has_token(id)
    }))
}

/// What changed for the app after a replacement; the caller restarts what depends on it.
pub(crate) struct Applied {
    pub result: ImportResult,
    /// Accounts of the old settings that are gone or now point to another identity.
    pub dropped: Vec<AccountId>,
}

/// Backs up the current settings, replaces them with `parsed` and fixes the keychain. The backup
/// is written first under the settings lock; if it fails nothing is replaced.
pub(crate) fn apply_parsed(
    state: &AppState,
    accounts: &Accounts,
    parsed: ParsedImport,
    action: &'static str,
) -> Result<Applied, CmdError> {
    let dir = state.dir().to_path_buf();
    let incoming = parsed.settings.clone();
    let previous = state.update(|current| {
        transfer::write_backup(&dir, current)?;
        Ok(std::mem::replace(current, incoming))
    })?;
    let now = &parsed.settings.accounts;
    let mut dropped = Vec::new();
    for old in &previous.accounts {
        match now.iter().find(|a| a.id == old.id) {
            None => dropped.push(old.id.clone()),
            // Same id, other identity: its token must never be sent to the new address.
            Some(new) if new != old => {
                accounts.delete_token(&old.id, "import_identity_changed")?;
                dropped.push(old.id.clone());
            }
            Some(_) => {}
        }
    }
    let without_token = accounts.missing_tokens(now);
    tracing::info!(
        target: logging::AUDIT_TARGET,
        event = "settings_imported",
        action,
        from_version = parsed.source_version,
        migrated = parsed.migrated(),
        accounts = now.len(),
        accounts_without_token = without_token.len(),
        changed = previous.changed_keys(&parsed.settings).len(),
        "settings imported"
    );
    Ok(Applied {
        result: ImportResult {
            source_version: parsed.source_version,
            migrated: parsed.migrated(),
            accounts_without_token: without_token,
            warnings: Vec::new(),
        },
        dropped,
    })
}

/// Applies the system-facing parts of the new settings and restarts the sync loops.
fn follow_up(app: &AppHandle, state: &AppState, mut applied: Applied) -> ImportResult {
    applied.result.warnings = apply_startup(app, state);
    // The shell names what the imported settings could not apply, like at the start (#1380): an
    // invalid or taken shortcut, a refused autostart entry.
    let kept = app.state::<StartupErrors>();
    kept.forget_shortcut();
    kept.keep(&applied.result.warnings);
    for err in &applied.result.warnings {
        app.emit(crate::EVENT_STARTUP_ERROR, err).ok();
    }
    logging::apply_level_setting(state.snapshot().log_level);
    let hub = app.state::<SyncHub>();
    for id in &applied.dropped {
        hub.forget(app, id);
    }
    hub.start_all(app);
    crate::token_permissions::check_all(app);
    applied.result
}

fn import_file(
    app: &AppHandle,
    state: &AppState,
    accounts: &Accounts,
    path: &Path,
) -> Result<ImportResult, CmdError> {
    let parsed = transfer::read_import_file(path).map_err(|err| rejected(&err, "import"))?;
    let applied = apply_parsed(state, accounts, parsed, "import")?;
    Ok(follow_up(app, state, applied))
}

/// Exports the settings (never tokens) to the file at `path`, chosen by the UI.
#[tauri::command]
pub fn export_settings(state: State<'_, AppState>, path: String) -> Result<(), CmdError> {
    export_to(&state, Path::new(&path))
}

/// Validates the file at `path` and reports what an import would replace; applies nothing.
#[tauri::command]
pub fn preview_settings_import(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    path: String,
) -> Result<ImportPreview, CmdError> {
    preview_file(&state, &accounts, Path::new(&path))
}

/// Validates and applies the file at `path` after backing up the current settings.
#[tauri::command]
pub fn import_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    path: String,
) -> Result<ImportResult, CmdError> {
    import_file(&app, &state, &accounts, Path::new(&path))
}

/// Unix milliseconds of the last automatic backup, `None` when there is none.
#[tauri::command]
pub fn settings_backup_time(state: State<'_, AppState>) -> Option<u64> {
    transfer::backup_time_ms(state.dir())
}

/// Restores the last automatic backup (the current settings are backed up first).
#[tauri::command]
pub fn restore_settings_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
) -> Result<ImportResult, CmdError> {
    let parsed = transfer::read_backup(state.dir()).map_err(|err| rejected(&err, "restore"))?;
    let applied = apply_parsed(&state, &accounts, parsed, "restore")?;
    Ok(follow_up(&app, &state, applied))
}

/// Ids of the accounts whose keychain token is missing ("renew token").
#[tauri::command]
pub fn accounts_needing_token(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
) -> Vec<AccountId> {
    accounts.missing_tokens(&state.snapshot().accounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::model::ForgeKind;
    use gitoodo_core::secrets::{MemoryStore, SecretStore as _, Token};
    use gitoodo_core::store::{self, AccountConfig, Settings};
    use std::sync::Arc;

    const SECRET: &str = "s3cr3t-token-value-0451";

    fn account(id: &str, url: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: id.into(),
            base_url: url.into(),
            login: "silvio".into(),
        }
    }

    fn setup() -> (AppState, Accounts, Arc<MemoryStore>, tempfile::TempDir) {
        let secrets = Arc::new(MemoryStore::new());
        let accounts = Accounts::new(
            secrets.clone(),
            Arc::new(|_, _, _| Err(gitoodo_core::forge::ForgeError::Unreachable)),
        );
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(dir.path().to_path_buf()).unwrap();
        (state, accounts, secrets, dir)
    }

    fn with_accounts(state: &AppState, list: Vec<AccountConfig>) {
        state
            .update(|s| {
                s.accounts = list;
                Ok(())
            })
            .unwrap();
    }

    fn export_file(settings: &Settings, dir: &Path) -> std::path::PathBuf {
        let path = dir.join("export.json");
        transfer::write_export_file(&path, settings).unwrap();
        path
    }

    #[test]
    fn export_file_contains_no_token_even_with_one_in_the_keychain() {
        let (state, _accounts, secrets, dir) = setup();
        with_accounts(&state, vec![account("a1", "http://nas:3000")]);
        secrets.set("a1", &Token::new(SECRET)).unwrap();
        let path = dir.path().join("out.json");
        export_to(&state, &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(SECRET));
        assert!(text.contains("\"a1\""));
    }

    #[test]
    fn imported_account_without_keychain_token_is_marked_for_renewal() {
        let (state, accounts, secrets, dir) = setup();
        let source = Settings {
            accounts: vec![account("a1", "http://nas:3000"), account("a2", "http://b")],
            ..Settings::default()
        };
        let path = export_file(&source, dir.path());
        // Only a1 has a token on this machine.
        secrets.set("a1", &Token::new(SECRET)).unwrap();

        let preview = preview_file(&state, &accounts, &path).unwrap();
        assert_eq!(preview.accounts_without_token, ["a2"]);
        assert!(
            state.snapshot().accounts.is_empty(),
            "preview must not apply"
        );

        let parsed = transfer::read_import_file(&path).unwrap();
        let applied = apply_parsed(&state, &accounts, parsed, "import").unwrap();
        assert_eq!(applied.result.accounts_without_token, ["a2"]);
        assert_eq!(accounts.missing_tokens(&state.snapshot().accounts), ["a2"]);
        assert_eq!(state.snapshot().accounts.len(), 2);
        // The token that exists is untouched.
        assert_eq!(secrets.get("a1").unwrap().unwrap().expose(), SECRET);
    }

    #[test]
    fn rejected_file_changes_nothing_and_makes_no_backup() {
        let (state, accounts, _secrets, dir) = setup();
        with_accounts(&state, vec![account("a1", "http://nas:3000")]);
        let path = dir.path().join("bad.json");
        std::fs::write(&path, r#"{"app":"other","schema_version":2,"settings":{}}"#).unwrap();
        let err = preview_file(&state, &accounts, &path).unwrap_err();
        assert!(matches!(err, CmdError::ImportRejected { reason, .. } if reason == "foreign_file"));
        assert_eq!(state.snapshot().accounts.len(), 1);
        assert!(transfer::backup_time_ms(dir.path()).is_none());
    }

    #[test]
    fn apply_backs_up_first_and_backup_is_restorable() {
        let (state, accounts, _secrets, dir) = setup();
        with_accounts(&state, vec![account("old", "http://nas:3000")]);
        let before = state.snapshot();
        let source = Settings {
            accounts: vec![account("new", "http://b")],
            poll_interval_secs: 900,
            ..Settings::default()
        };
        let parsed = transfer::read_import_file(&export_file(&source, dir.path())).unwrap();
        let applied = apply_parsed(&state, &accounts, parsed, "import").unwrap();
        assert_eq!(applied.dropped, ["old"]);
        assert_eq!(state.snapshot().poll_interval_secs, 900);
        assert_eq!(
            store::load_settings(dir.path()).unwrap().settings.accounts,
            [account("new", "http://b")]
        );

        let backup = transfer::read_backup(dir.path()).unwrap();
        assert_eq!(backup.settings, before);
        apply_parsed(&state, &accounts, backup, "restore").unwrap();
        assert_eq!(state.snapshot(), before);
    }

    #[test]
    fn token_is_dropped_when_an_import_points_the_account_elsewhere() {
        let (state, accounts, secrets, dir) = setup();
        with_accounts(&state, vec![account("a1", "http://nas:3000")]);
        secrets.set("a1", &Token::new(SECRET)).unwrap();
        let source = Settings {
            accounts: vec![account("a1", "http://evil.example")],
            ..Settings::default()
        };
        let parsed = transfer::read_import_file(&export_file(&source, dir.path())).unwrap();
        let applied = apply_parsed(&state, &accounts, parsed, "import").unwrap();
        assert!(secrets.get("a1").unwrap().is_none());
        assert_eq!(applied.result.accounts_without_token, ["a1"]);
        assert_eq!(applied.dropped, ["a1"]);
    }

    #[test]
    fn unchanged_account_keeps_its_token() {
        let (state, accounts, secrets, dir) = setup();
        with_accounts(&state, vec![account("a1", "http://nas:3000")]);
        secrets.set("a1", &Token::new(SECRET)).unwrap();
        let path = dir.path().join("e.json");
        export_to(&state, &path).unwrap();
        let parsed = transfer::read_import_file(&path).unwrap();
        let applied = apply_parsed(&state, &accounts, parsed, "import").unwrap();
        assert!(applied.result.accounts_without_token.is_empty());
        assert!(applied.dropped.is_empty());
    }
}
