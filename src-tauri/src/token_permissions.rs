//! Token permissions per account: which scopes each stored token lacks, classified as required
//! (the account cannot sync) or optional (one feature is unavailable). Checked read-only on start
//! (which includes the first start after an app update), after every token change, when the
//! accounts in the settings open and whenever the forge refuses a call for a named scope. Holds scope names only, never tokens.

use crate::accounts::Accounts;
use crate::commands::AppState;
use gitoodo_core::forge::scopes::{self, MissingScope};
use gitoodo_core::model::{AccountId, ForgeKind};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime, State};

/// Emitted with the full [`AccountPermissions`] list whenever it changes.
pub const EVENT_PERMISSIONS: &str = "permissions-changed";

/// Missing scopes of one account; only accounts that lack something are listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountPermissions {
    pub account: AccountId,
    pub missing: Vec<MissingScope>,
    /// A required scope is missing: the account cannot sync.
    pub blocks_sync: bool,
}

#[derive(Default)]
pub struct Permissions {
    missing: Mutex<BTreeMap<AccountId, Vec<MissingScope>>>,
}

impl Permissions {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<AccountId, Vec<MissingScope>>> {
        self.missing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces what is known for `id`; returns whether anything changed.
    pub fn set(&self, id: &str, missing: Vec<MissingScope>) -> bool {
        let mut map = self.lock();
        if missing.is_empty() {
            return map.remove(id).is_some();
        }
        if map.get(id) == Some(&missing) {
            return false;
        }
        map.insert(id.to_owned(), missing);
        true
    }

    /// Drops everything known for a removed account; returns whether anything changed.
    pub fn forget(&self, id: &str) -> bool {
        self.lock().remove(id).is_some()
    }

    #[must_use]
    pub fn list(&self) -> Vec<AccountPermissions> {
        self.lock()
            .iter()
            .map(|(account, missing)| AccountPermissions {
                account: account.clone(),
                blocks_sync: scopes::blocks_sync(missing),
                missing: missing.clone(),
            })
            .collect()
    }
}

/// Sends the current list to the frontend.
pub fn publish<R: Runtime>(app: &AppHandle<R>) {
    let list = app.state::<Permissions>().list();
    app.emit(EVENT_PERMISSIONS, list).ok();
}

/// Records the result of a token check (add or renew) and publishes a change.
pub fn record<R: Runtime>(app: &AppHandle<R>, id: &str, kind: ForgeKind, missing: &[String]) {
    if app
        .state::<Permissions>()
        .set(id, scopes::classify_all(kind, missing))
    {
        publish(app);
    }
}

/// Drops a removed account and publishes a change.
pub fn forget<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if app.state::<Permissions>().forget(id) {
        publish(app);
    }
}

/// Checks every account that has a token, in the background. Network or keychain failures keep
/// the previous state: an offline start must not mark or clear anything.
pub fn check_all<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let configured = app.state::<AppState>().snapshot().accounts;
        let accounts = app.state::<Accounts>();
        let mut changed = false;
        for account in configured {
            if !accounts.has_token(&account.id) {
                continue;
            }
            match accounts.missing_scopes(&account).await {
                Ok(missing) => changed |= app.state::<Permissions>().set(&account.id, missing),
                Err(err) => tracing::warn!(
                    account = %account.id,
                    kind = err.kind(),
                    "token permission check failed"
                ),
            }
        }
        if changed {
            publish(&app);
        }
    });
}

/// Checks every account again in the background (#978): the accounts in the settings ask when
/// they open, so a token changed on the forge shows its gaps before an action fails. The result
/// arrives as [`EVENT_PERMISSIONS`].
#[tauri::command]
pub fn recheck_permissions(app: AppHandle) {
    check_all(&app);
}

/// Missing permissions of all accounts, for the frontend's first render.
#[tauri::command]
pub fn get_permissions(permissions: State<'_, Permissions>) -> Vec<AccountPermissions> {
    permissions.list()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::forge::scopes::ScopeNeed;

    fn names(list: &[AccountPermissions]) -> Vec<(String, Vec<String>, bool)> {
        list.iter()
            .map(|p| {
                let scopes = p.missing.iter().map(|m| m.scope.clone()).collect();
                (p.account.clone(), scopes, p.blocks_sync)
            })
            .collect()
    }

    #[test]
    fn set_lists_only_accounts_that_lack_something() {
        let p = Permissions::default();
        assert!(p.set(
            "a",
            scopes::classify_all(ForgeKind::GitHub, &["gist".into()])
        ));
        assert!(!p.set(
            "a",
            scopes::classify_all(ForgeKind::GitHub, &["gist".into()])
        ));
        assert!(!p.set("b", vec![]));
        assert_eq!(
            names(&p.list()),
            [("a".to_owned(), vec!["gist".to_owned()], false)]
        );
        // A renewed token with every scope clears the mark.
        assert!(p.set("a", vec![]));
        assert!(p.list().is_empty());
    }

    #[test]
    fn required_scope_blocks_sync() {
        let p = Permissions::default();
        p.set(
            "g",
            scopes::classify_all(ForgeKind::GitLab, &["read_api".into(), "api".into()]),
        );
        assert!(p.list()[0].blocks_sync);
    }

    #[test]
    fn forget_clears_an_account() {
        let p = Permissions::default();
        p.set(
            "f",
            scopes::classify_all(ForgeKind::Gitea, &["write:package".into()]),
        );
        let list = p.list();
        assert_eq!(list[0].missing[0].need, ScopeNeed::Optional);
        assert!(!list[0].blocks_sync);
        assert!(p.forget("f"));
        assert!(!p.forget("f"));
        assert!(p.list().is_empty());
    }

    #[test]
    fn serialized_list_carries_scope_names_and_needs() {
        let p = Permissions::default();
        p.set(
            "f",
            scopes::classify_all(ForgeKind::Gitea, &["write:package".into()]),
        );
        let json = serde_json::to_value(p.list()).unwrap();
        assert_eq!(json[0]["missing"][0]["scope"], "write:package");
        assert_eq!(json[0]["missing"][0]["need"], "optional");
        assert_eq!(json[0]["missing"][0]["feature"], "answer");
        assert_eq!(json[0]["blocks_sync"], false);
    }
}
