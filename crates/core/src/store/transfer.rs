//! Export and import of the settings as a versioned JSON file, plus the automatic backup taken
//! before an import replaces the current settings.
//!
//! File layout: `{"app": "gitoodo", "schema_version": N, "settings": {...}}`. `settings` is the
//! normal [`Settings`] document of schema version `N`, so older exports go through the same
//! migration steps as `settings.json`. Accounts are exported without token; tokens exist only in
//! the OS keychain and never reach this module.
//!
//! Importing is two-phase: [`parse_import`] validates and migrates in memory and touches nothing;
//! only the caller applies the result (after [`write_backup`]).

use super::StoreError;
use super::fsutil::write_atomic;
use super::settings::{SCHEMA_VERSION, Settings, migrate_value};
use crate::model::AccountId;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Marker in every export file; files of other apps are refused.
pub const APP_ID: &str = "gitoodo";
/// Backup of the settings taken right before an import (same format as an export).
pub const BACKUP_FILE: &str = "settings.backup.json";
/// Larger files are refused unread; real exports are a few kilobytes.
pub const MAX_IMPORT_BYTES: u64 = 1024 * 1024;
/// Longest part of a parser message handed to the caller.
const MAX_DETAIL_CHARS: usize = 200;

/// Why an export, import or backup failed. Messages never contain file content beyond a short,
/// capped parser hint in [`TransferError::Invalid`].
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("file access failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not encode the settings: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("the file is larger than {limit} bytes")]
    TooLarge { limit: u64 },
    #[error("the file is not valid JSON")]
    NotJson,
    #[error("the file is not a Gitoodo settings export")]
    Foreign,
    #[error(
        "the file was written by a newer version (schema {found}, supported up to {supported})"
    )]
    NewerVersion { found: u64, supported: u64 },
    #[error("the file content is invalid: {0}")]
    Invalid(String),
    #[error("there is no backup")]
    NoBackup,
}

impl TransferError {
    /// Stable machine-readable cause for the UI and the log.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Io(_) | Self::Encode(_) => "io",
            Self::TooLarge { .. } => "too_large",
            Self::NotJson => "not_json",
            Self::Foreign => "foreign_file",
            Self::NewerVersion { .. } => "newer_version",
            Self::Invalid(_) => "invalid_content",
            Self::NoBackup => "no_backup",
        }
    }
}

fn invalid(detail: impl Into<String>) -> TransferError {
    TransferError::Invalid(detail.into().chars().take(MAX_DETAIL_CHARS).collect())
}

#[derive(Serialize)]
struct ExportDocument<'a> {
    app: &'static str,
    schema_version: u32,
    settings: &'a Settings,
}

/// Validated, migrated and normalized content of an import file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedImport {
    pub settings: Settings,
    /// Schema version the file was written with.
    pub source_version: u32,
}

impl ParsedImport {
    /// `true` when the file was older than this build and went through migration.
    #[must_use]
    pub const fn migrated(&self) -> bool {
        self.source_version < SCHEMA_VERSION
    }
}

/// What importing would change; produced without applying anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportPreview {
    pub source_version: u32,
    pub migrated: bool,
    /// Names of the settings that differ from the current ones (never their values).
    pub changed_settings: Vec<&'static str>,
    /// Accounts the import adds and would replace/remove, as they are stored (no tokens).
    pub accounts_added: Vec<crate::store::AccountConfig>,
    pub accounts_removed: Vec<crate::store::AccountConfig>,
    /// Accounts of the file without a token in the keychain; they show "renew token" afterwards.
    pub accounts_without_token: Vec<AccountId>,
}

/// Serializes `settings` into the export format.
///
/// # Errors
/// Encoding failure.
pub fn export_settings(settings: &Settings) -> Result<Vec<u8>, TransferError> {
    let mut current = settings.clone();
    current.schema_version = SCHEMA_VERSION;
    Ok(serde_json::to_vec_pretty(&ExportDocument {
        app: APP_ID,
        schema_version: SCHEMA_VERSION,
        settings: &current,
    })?)
}

/// Checks and migrates an export file in memory.
///
/// # Errors
/// Not JSON, not a Gitoodo export, written by a newer version, or invalid content.
pub fn parse_import(bytes: &[u8]) -> Result<ParsedImport, TransferError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_IMPORT_BYTES {
        return Err(TransferError::TooLarge {
            limit: MAX_IMPORT_BYTES,
        });
    }
    let root: Value = serde_json::from_slice(bytes).map_err(|_| TransferError::NotJson)?;
    let Some(root) = root.as_object() else {
        return Err(TransferError::Foreign);
    };
    if root.get("app").and_then(Value::as_str) != Some(APP_ID) {
        return Err(TransferError::Foreign);
    }
    let found = root
        .get("schema_version")
        .and_then(Value::as_u64)
        .filter(|v| *v >= 1)
        .ok_or_else(|| invalid("schema_version is missing or not a positive number"))?;
    let supported = u64::from(SCHEMA_VERSION);
    if found > supported {
        return Err(TransferError::NewerVersion { found, supported });
    }
    let mut document = match root.get("settings") {
        Some(value @ Value::Object(_)) => value.clone(),
        _ => return Err(invalid("settings is missing or not an object")),
    };
    if let Some(object) = document.as_object_mut() {
        object.insert("schema_version".into(), Value::from(found));
    }
    let migrated = migrate_value(document).map_err(|err| match err {
        StoreError::UnsupportedVersion { found, supported } => {
            TransferError::NewerVersion { found, supported }
        }
        other => invalid(other.to_string()),
    })?;
    let mut settings: Settings =
        serde_json::from_value(migrated).map_err(|err| invalid(err.to_string()))?;
    settings.schema_version = SCHEMA_VERSION;
    settings.normalize();
    validate(&settings)?;
    Ok(ParsedImport {
        settings,
        source_version: u32::try_from(found).unwrap_or(SCHEMA_VERSION),
    })
}

/// Rules beyond the field types: what the rest of the app relies on.
fn validate(settings: &Settings) -> Result<(), TransferError> {
    let mut ids = BTreeSet::new();
    for account in &settings.accounts {
        if account.id.trim().is_empty() {
            return Err(invalid("an account has no id"));
        }
        if !ids.insert(account.id.as_str()) {
            return Err(invalid("two accounts share the same id"));
        }
        if account.login.trim().is_empty() {
            return Err(invalid("an account has no login"));
        }
        let url = account.base_url.to_ascii_lowercase();
        let has_host = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .is_some_and(|rest| !rest.is_empty());
        if !has_host {
            return Err(invalid("an account address is not an http(s) URL"));
        }
    }
    Ok(())
}

/// Describes what importing `parsed` into `current` would do. `has_token` tells whether the
/// keychain holds a token for an account id.
#[must_use]
pub fn preview_import(
    current: &Settings,
    parsed: &ParsedImport,
    has_token: impl Fn(&str) -> bool,
) -> ImportPreview {
    let incoming = &parsed.settings;
    let known = |list: &Settings, id: &str| list.accounts.iter().any(|a| a.id == id);
    ImportPreview {
        source_version: parsed.source_version,
        migrated: parsed.migrated(),
        changed_settings: current.changed_keys(incoming),
        accounts_added: incoming
            .accounts
            .iter()
            .filter(|a| !known(current, &a.id))
            .cloned()
            .collect(),
        accounts_removed: current
            .accounts
            .iter()
            .filter(|a| !known(incoming, &a.id))
            .cloned()
            .collect(),
        accounts_without_token: accounts_without_token(incoming, has_token),
    }
}

/// Ids of the accounts that have no token in the keychain, in settings order.
#[must_use]
pub fn accounts_without_token(
    settings: &Settings,
    has_token: impl Fn(&str) -> bool,
) -> Vec<AccountId> {
    settings
        .accounts
        .iter()
        .filter(|a| !has_token(&a.id))
        .map(|a| a.id.clone())
        .collect()
}

/// Reads and checks an import file without changing anything.
///
/// # Errors
/// Everything [`parse_import`] reports, plus I/O failure and files over [`MAX_IMPORT_BYTES`]
/// (refused before reading).
pub fn read_import_file(path: &Path) -> Result<ParsedImport, TransferError> {
    if fs::metadata(path)?.len() > MAX_IMPORT_BYTES {
        return Err(TransferError::TooLarge {
            limit: MAX_IMPORT_BYTES,
        });
    }
    parse_import(&fs::read(path)?)
}

/// Writes the export file atomically.
///
/// # Errors
/// Encoding or I/O failure.
pub fn write_export_file(path: &Path, settings: &Settings) -> Result<(), TransferError> {
    let bytes = export_settings(settings)?;
    write_atomic(path, &bytes).map_err(|err| match err {
        StoreError::Io(io) => TransferError::Io(io),
        StoreError::Encode(enc) => TransferError::Encode(enc),
        StoreError::UnsupportedVersion { .. } => invalid("unexpected store error"),
    })
}

/// Stores `settings` as the backup in `dir`, replacing the previous backup.
///
/// # Errors
/// Encoding or I/O failure; the previous backup stays intact then.
pub fn write_backup(dir: &Path, settings: &Settings) -> Result<(), TransferError> {
    write_export_file(&dir.join(BACKUP_FILE), settings)
}

/// Reads the last backup.
///
/// # Errors
/// No backup, or the file is damaged.
pub fn read_backup(dir: &Path) -> Result<ParsedImport, TransferError> {
    match read_import_file(&dir.join(BACKUP_FILE)) {
        Err(TransferError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            Err(TransferError::NoBackup)
        }
        other => other,
    }
}

/// Unix milliseconds when the last backup was written; `None` without backup.
#[must_use]
pub fn backup_time_ms(dir: &Path) -> Option<u64> {
    let modified = fs::metadata(dir.join(BACKUP_FILE)).ok()?.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ForgeKind;
    use crate::store::AccountConfig;
    use crate::store::settings::{Language, MAX_POLL_SECS, MIN_POLL_SECS, Theme};

    const SECRET: &str = "s3cr3t-token-value-0451";

    fn account(id: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: "NAS".into(),
            base_url: "http://nas:3000".into(),
            login: "silvio".into(),
        }
    }

    fn sample() -> Settings {
        Settings {
            accounts: vec![account("a1"), account("a2")],
            language: Language::De,
            theme: Theme::Dark,
            poll_interval_secs: 120,
            global_shortcut: Some("CmdOrCtrl+Shift+G".into()),
            ..Settings::default()
        }
    }

    fn parse_err(text: &str) -> TransferError {
        parse_import(text.as_bytes()).unwrap_err()
    }

    #[test]
    fn round_trip_keeps_every_setting() {
        let original = sample();
        let parsed = parse_import(&export_settings(&original).unwrap()).unwrap();
        assert_eq!(parsed.settings, original);
        assert_eq!(parsed.source_version, SCHEMA_VERSION);
        assert!(!parsed.migrated());
    }

    #[test]
    fn export_never_contains_the_chat_webhook_url() {
        use crate::chat::{ChatConfig, ChatKind, save_webhook};
        use crate::secrets::MemoryStore;

        const WEBHOOK: &str = "https://hooks.test/services/T000/B000/WEBHOOKSECRET";
        let store = MemoryStore::new();
        save_webhook(&store, WEBHOOK).unwrap();
        let settings = Settings {
            chat: ChatConfig {
                enabled: true,
                kind: ChatKind::Teams,
                include_text: true,
                ..ChatConfig::default()
            },
            ..sample()
        };
        let bytes = export_settings(&settings).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!text.contains("WEBHOOKSECRET"));
        assert!(!text.contains("hooks.test"));
        // The options travel with the export; the secret stays in the keychain.
        let parsed = parse_import(&bytes).unwrap();
        assert_eq!(parsed.settings.chat, settings.chat);
    }

    #[test]
    fn export_captures_every_settings_field_generically() {
        // The export serializes the whole `Settings` struct, so any field added later (filter,
        // sort, ...) is in the backup without a format change. Compare against the struct's own
        // field set and prove a non-default value of each field survives the round trip.
        let defaults = serde_json::to_value(Settings::default()).unwrap();
        let exported: Value = serde_json::from_slice(&export_settings(&sample()).unwrap()).unwrap();
        let keys =
            |v: &Value| -> BTreeSet<String> { v.as_object().unwrap().keys().cloned().collect() };
        assert_eq!(keys(&exported["settings"]), keys(&defaults));

        let full = serde_json::to_value(sample()).unwrap();
        let parsed = parse_import(&export_settings(&sample()).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&parsed.settings).unwrap(), full);
    }

    #[test]
    fn export_never_contains_a_token() {
        // A token sits in the keychain for account a1; the export is built from settings alone.
        let keychain = crate::secrets::MemoryStore::new();
        crate::secrets::SecretStore::set(&keychain, "a1", &crate::secrets::Token::new(SECRET))
            .unwrap();
        let text = String::from_utf8(export_settings(&sample()).unwrap()).unwrap();
        assert!(!text.contains(SECRET));
        // Guard: an account carries exactly these fields; adding a secret-like field fails here.
        let value: Value = serde_json::from_str(&text).unwrap();
        let keys: BTreeSet<&str> = value["settings"]["accounts"][0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from(["id", "kind", "label", "base_url", "login"])
        );
    }

    #[test]
    fn token_in_a_foreign_file_is_dropped_on_import() {
        let file = format!(
            r#"{{"app":"gitoodo","schema_version":{SCHEMA_VERSION},"settings":{{"accounts":[
            {{"id":"a1","kind":"gitea","label":"x","base_url":"http://nas:3000","login":"s","token":"{SECRET}"}}]}}}}"#
        );
        let parsed = parse_import(file.as_bytes()).unwrap();
        let again = String::from_utf8(export_settings(&parsed.settings).unwrap()).unwrap();
        assert!(!again.contains(SECRET));
    }

    #[test]
    fn invalid_files_are_rejected_with_a_reason() {
        let ok_settings = r#""settings":{}"#;
        let cases: Vec<(String, &str)> = vec![
            ("not json at all".into(), "not_json"),
            ("[1,2]".into(), "foreign_file"),
            (r#"{"settings":{}}"#.into(), "foreign_file"),
            (
                format!(r#"{{"app":"other","schema_version":1,{ok_settings}}}"#),
                "foreign_file",
            ),
            (
                format!(r#"{{"app":"gitoodo",{ok_settings}}}"#),
                "invalid_content",
            ),
            (
                format!(r#"{{"app":"gitoodo","schema_version":"2",{ok_settings}}}"#),
                "invalid_content",
            ),
            (
                format!(r#"{{"app":"gitoodo","schema_version":0,{ok_settings}}}"#),
                "invalid_content",
            ),
            (
                format!(r#"{{"app":"gitoodo","schema_version":{}}}"#, SCHEMA_VERSION),
                "invalid_content",
            ),
            (
                format!(
                    r#"{{"app":"gitoodo","schema_version":{},"settings":{{"poll_interval_secs":"fast"}}}}"#,
                    SCHEMA_VERSION
                ),
                "invalid_content",
            ),
            (
                format!(
                    r#"{{"app":"gitoodo","schema_version":{},"settings":{{"language":"klingon"}}}}"#,
                    SCHEMA_VERSION
                ),
                "invalid_content",
            ),
        ];
        for (text, reason) in cases {
            assert_eq!(parse_err(&text).reason(), reason, "{text}");
        }
    }

    #[test]
    fn newer_version_is_refused() {
        let text = format!(
            r#"{{"app":"gitoodo","schema_version":{},"settings":{{}}}}"#,
            SCHEMA_VERSION + 1
        );
        assert!(matches!(
            parse_err(&text),
            TransferError::NewerVersion { found, supported }
                if found == u64::from(SCHEMA_VERSION) + 1 && supported == u64::from(SCHEMA_VERSION)
        ));
    }

    #[test]
    fn broken_accounts_are_refused() {
        let wrap = |accounts: &str| {
            format!(
                r#"{{"app":"gitoodo","schema_version":{SCHEMA_VERSION},"settings":{{"accounts":{accounts}}}}}"#
            )
        };
        let one = |id: &str, url: &str, login: &str| {
            format!(
                r#"{{"id":"{id}","kind":"gitea","label":"l","base_url":"{url}","login":"{login}"}}"#
            )
        };
        let bad = [
            wrap(&format!("[{}]", one("", "http://h", "u"))),
            wrap(&format!("[{}]", one("a", "ftp://h", "u"))),
            wrap(&format!("[{}]", one("a", "http://", "u"))),
            wrap(&format!("[{}]", one("a", "http://h", " "))),
            wrap(&format!(
                "[{},{}]",
                one("a", "http://h", "u"),
                one("a", "http://g", "v")
            )),
        ];
        for text in bad {
            assert_eq!(parse_err(&text).reason(), "invalid_content", "{text}");
        }
    }

    #[test]
    fn oversized_input_is_refused() {
        let big = vec![b' '; usize::try_from(MAX_IMPORT_BYTES).unwrap() + 1];
        assert_eq!(parse_import(&big).unwrap_err().reason(), "too_large");
    }

    #[test]
    fn older_version_is_migrated() {
        // Artificial v1 export: single `dashboard` block, no `views`.
        let text = r#"{"app":"gitoodo","schema_version":1,"settings":{
            "accounts":[{"id":"a1","kind":"gitea","label":"NAS","base_url":"http://nas:3000/","login":"s"}],
            "poll_interval_secs":300,
            "dashboard":{"repos":[{"account_id":"a1","full_name":"o/r"}]}}}"#;
        let parsed = parse_import(text.as_bytes()).unwrap();
        assert_eq!(parsed.source_version, 1);
        assert!(parsed.migrated());
        assert_eq!(parsed.settings.schema_version, SCHEMA_VERSION);
        assert_eq!(parsed.settings.accounts[0].base_url, "http://nas:3000");
        assert_eq!(parsed.settings.poll_interval_secs, 300);
        assert!(parsed.settings.views.len() > crate::store::default_views().len());
    }

    #[test]
    fn out_of_range_interval_is_clamped_before_the_preview() {
        // The preview compares (and the import applies) the normalized value: an interval far
        // outside 30..=900 s shows as the clamped bound, never as the raw number (#337).
        let file = |secs: u64| {
            format!(
                r#"{{"app":"gitoodo","schema_version":{SCHEMA_VERSION},"settings":{{"poll_interval_secs":{secs}}}}}"#
            )
        };
        for (raw, clamped) in [(5, MIN_POLL_SECS), (5000, MAX_POLL_SECS)] {
            let parsed = parse_import(file(raw).as_bytes()).unwrap();
            assert_eq!(parsed.settings.poll_interval_secs, clamped, "{raw}");
            let at_bound = Settings {
                poll_interval_secs: clamped,
                ..Settings::default()
            };
            let preview = preview_import(&at_bound, &parsed, |_| true);
            assert!(
                !preview.changed_settings.contains(&"poll_interval_secs"),
                "{raw}"
            );
            let preview = preview_import(&Settings::default(), &parsed, |_| true);
            assert!(
                preview.changed_settings.contains(&"poll_interval_secs"),
                "{raw}"
            );
        }
    }

    #[test]
    fn preview_reports_replacements_and_missing_tokens() {
        let current = Settings {
            accounts: vec![account("a1"), account("old")],
            ..Settings::default()
        };
        let parsed = parse_import(&export_settings(&sample()).unwrap()).unwrap();
        let preview = preview_import(&current, &parsed, |id| id == "a1");
        assert_eq!(preview.accounts_added, [account("a2")]);
        assert_eq!(preview.accounts_removed, [account("old")]);
        assert_eq!(preview.accounts_without_token, ["a2"]);
        assert!(preview.changed_settings.contains(&"language"));
        assert!(!preview.migrated);
    }

    #[test]
    fn backup_round_trips_and_missing_backup_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_backup(dir.path()),
            Err(TransferError::NoBackup)
        ));
        assert!(backup_time_ms(dir.path()).is_none());
        write_backup(dir.path(), &sample()).unwrap();
        assert_eq!(read_backup(dir.path()).unwrap().settings, sample());
        assert!(backup_time_ms(dir.path()).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn export_and_import_follow_links_and_refuse_broken_ones() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("real")).unwrap();
        symlink("real", dir.path().join("folder")).unwrap();
        symlink("real/out.json", dir.path().join("file.json")).unwrap();
        fs::write(dir.path().join("real/out.json"), "old").unwrap();
        write_export_file(&dir.path().join("file.json"), &sample()).unwrap();
        write_export_file(&dir.path().join("folder/e2.json"), &sample()).unwrap();
        assert!(
            fs::symlink_metadata(dir.path().join("file.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(read_import_file(&dir.path().join("file.json")).is_ok());
        assert!(read_import_file(&dir.path().join("folder/e2.json")).is_ok());
        symlink("nowhere.json", dir.path().join("dangling.json")).unwrap();
        assert!(write_export_file(&dir.path().join("dangling.json"), &sample()).is_err());
        assert!(read_import_file(&dir.path().join("dangling.json")).is_err());
        assert!(!dir.path().join("nowhere.json").exists());
        symlink("l2", dir.path().join("l1")).unwrap();
        symlink("l1", dir.path().join("l2")).unwrap();
        assert!(write_export_file(&dir.path().join("l1"), &sample()).is_err());
        assert!(read_import_file(&dir.path().join("l1")).is_err());
    }

    #[test]
    fn rejected_file_leaves_no_trace() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("in.json");
        fs::write(&file, "garbage").unwrap();
        assert!(read_import_file(&file).is_err());
        assert!(matches!(
            read_import_file(&dir.path().join("missing.json")),
            Err(TransferError::Io(_))
        ));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
