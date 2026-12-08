//! Account commands: add (with token check), list, remove.
//!
//! The token enters through `add_account`/`check_token`, goes straight into the keychain and the
//! forge request, and is never returned, logged, stored in settings or put into an error text.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::sync::SyncHub;
use crate::token_permissions;
use gitoodo_core::forge::scopes::{self, MissingScope};
use gitoodo_core::forge::{self, ForgeAdapter, ForgeError};
use gitoodo_core::logging;
use gitoodo_core::model::{AccountId, ForgeKind};
use gitoodo_core::secrets::{SecretError, SecretStore, Token, TokenState};
use gitoodo_core::store::AccountConfig;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager as _, State};

/// Builds the forge adapter for `(kind, base_url, token)`. Swapped for a fake in tests.
pub type AdapterFactory =
    Arc<dyn Fn(ForgeKind, &str, &str) -> Result<Box<dyn ForgeAdapter>, ForgeError> + Send + Sync>;

/// Managed Tauri state: where tokens live and how forges are reached.
pub struct Accounts {
    secrets: Arc<dyn SecretStore>,
    factory: AdapterFactory,
    /// Accounts whose keychain prompt the user declined in this session. Their background reads
    /// report "denied" (not "needs approval") until a retry or a later read succeeds.
    denied: Mutex<HashSet<AccountId>>,
}

/// What the token check found out. Contains no token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TokenCheck {
    pub login: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    /// Scopes the app can use but the token lacks (empty when the forge cannot tell): the base
    /// ones first, then the optional extra ones (#978).
    pub missing_scopes: Vec<String>,
    /// The same scopes classified for the forge, so the wizard can tell which ones the chosen
    /// mode cannot do without.
    pub missing: Vec<MissingScope>,
}

/// Live reach of one account for the system check (`/doctor` in the chat): the token as the app
/// reads it in the background (never with a keychain prompt) and one request to the forge.
/// Carries no token and no forge text, only stable categories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForgeReach {
    pub account: AccountId,
    pub label: String,
    pub kind: ForgeKind,
    /// What the silent token read found.
    pub token: TokenState,
    /// `ok` or the forge error category ([`ForgeError::category`], `timeout` when the forge did
    /// not answer in time); `None` when the token could not be read.
    pub reach: Option<&'static str>,
}

/// How long one account's forge gets to answer the system check.
const REACH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

/// Result of `add_account`: the stored account plus the check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddedAccount {
    pub account: AccountConfig,
    pub check: TokenCheck,
}

/// What replacing the token of an account came to. Contains no token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Replacement {
    /// Stored; the old token is gone.
    Saved {
        account: AccountConfig,
        check: TokenCheck,
    },
    /// Not stored: the token belongs to `login`, the account to `expected`.
    OtherUser { login: String, expected: String },
    /// Not stored: without the missing scopes the account cannot sync at all.
    Refused { check: TokenCheck },
    /// Not stored yet: the token works but lacks scopes for answering or working; saving again
    /// with `accept_missing` stores it.
    MissingScopes { check: TokenCheck },
}

/// What [`Accounts::replace`] does with a checked token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Store,
    OtherUser,
    Refused,
    Confirm,
}

impl Decision {
    const fn log_name(self) -> &'static str {
        match self {
            Self::Store => "store",
            Self::OtherUser => "other_user",
            Self::Refused => "refused",
            Self::Confirm => "confirm",
        }
    }
}

/// The rule of [`Accounts::replace`]: another user is never stored, a token the sync cannot run
/// with neither; a token lacking scopes for answering or working waits for the user's "save
/// anyway". Scopes only creating or deleting repositories needs never hold it up. Forge logins
/// compare without case, as the forges treat them.
fn replacement_decision(account: &AccountConfig, check: &TokenCheck, accept: bool) -> Decision {
    use gitoodo_core::forge::scopes::{ScopeFeature, ScopeNeed};
    if !check.login.eq_ignore_ascii_case(&account.login) {
        return Decision::OtherUser;
    }
    if check.missing.iter().any(|m| m.need == ScopeNeed::Required) {
        return Decision::Refused;
    }
    let lacking = check
        .missing
        .iter()
        .any(|m| matches!(m.feature, ScopeFeature::Answer | ScopeFeature::Work));
    if lacking && !accept {
        Decision::Confirm
    } else {
        Decision::Store
    }
}

impl Accounts {
    #[must_use]
    pub fn new(secrets: Arc<dyn SecretStore>, factory: AdapterFactory) -> Self {
        Self {
            secrets,
            factory,
            denied: Mutex::new(HashSet::new()),
        }
    }

    /// OS keychain and the real forge adapters.
    #[must_use]
    /// The token store, for the service access check (#594).
    pub fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    pub fn production() -> Self {
        Self::new(
            Arc::new(crate::keychain::store()),
            Arc::new(forge::adapter_for),
        )
    }

    /// Validates the token against the forge without storing anything.
    ///
    /// # Errors
    /// Empty token, bad address, or the forge error category (401, 403 with scope,
    /// unreachable, TLS, ...).
    pub async fn check_token(
        &self,
        kind: ForgeKind,
        base_url: &str,
        token: &str,
    ) -> Result<TokenCheck, CmdError> {
        let token = token.trim();
        if token.is_empty() {
            return Err(CmdError::EmptyToken);
        }
        let base_url = normalize_url(base_url);
        let host = logging::host_of(base_url);
        let checked = async {
            let adapter = (self.factory)(kind, base_url, token)?;
            let user = adapter.current_user().await?;
            let missing_scopes = all_missing(adapter.as_ref()).await?;
            Ok::<_, ForgeError>(TokenCheck {
                login: user.login,
                display_name: user.display_name,
                avatar_url: user.avatar_url,
                missing: scopes::classify_all(kind, &missing_scopes),
                missing_scopes,
            })
        }
        .await;
        match &checked {
            Ok(check) => tracing::info!(
                event = "token_check",
                host,
                forge = kind.log_name(),
                category = "ok",
                missing_scopes = check.missing_scopes.len(),
                "token accepted"
            ),
            Err(err) => tracing::error!(
                event = "token_check",
                host,
                forge = kind.log_name(),
                category = err.category(),
                status = err.http_status(),
                missing_scope = match err {
                    ForgeError::Forbidden { missing_scope } => missing_scope.as_deref(),
                    _ => None,
                },
                "token check failed"
            ),
        }
        checked.map_err(map_forge)
    }

    /// Deletes the token of `id` from the keychain and records it in the audit trail.
    pub(crate) fn delete_token(&self, id: &str, reason: &'static str) -> Result<(), CmdError> {
        self.secrets
            .delete(id)
            .map_err(|err| CmdError::Keychain(err.to_string()))?;
        tracing::info!(
            target: logging::AUDIT_TARGET,
            event = "token_deleted",
            account = id,
            reason,
            "token deleted"
        );
        Ok(())
    }

    /// Checks the token, stores it in the keychain and the account (without token) in settings.
    /// An account whose token lacks scopes is still added; the missing scopes are reported.
    ///
    /// # Errors
    /// Everything [`Self::check_token`] reports, a duplicate account, keychain or store failure.
    /// If saving settings fails the keychain entry is rolled back.
    pub async fn add(
        &self,
        state: &AppState,
        kind: ForgeKind,
        label: Option<&str>,
        base_url: &str,
        token: &str,
    ) -> Result<AddedAccount, CmdError> {
        let check = self.check_token(kind, base_url, token).await?;
        let base_url = normalize_url(base_url).to_owned();
        let label = label
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map_or_else(|| check.login.clone(), str::to_owned);

        let mut stored_id: Option<AccountId> = None;
        let account = state.update(|settings| {
            let duplicate = settings.accounts.iter().any(|a| {
                a.kind == kind
                    && a.base_url.eq_ignore_ascii_case(&base_url)
                    && a.login == check.login
            });
            if duplicate {
                return Err(CmdError::DuplicateAccount);
            }
            let id = new_id(|candidate| settings.accounts.iter().any(|a| a.id == candidate));
            self.secrets
                .set(&id, &Token::new(token.trim()))
                .map_err(|err| CmdError::Keychain(err.to_string()))?;
            stored_id = Some(id.clone());
            let account = AccountConfig {
                id,
                kind,
                label,
                base_url,
                login: check.login.clone(),
            };
            settings.accounts.push(account.clone());
            Ok(account)
        });
        match account {
            Ok(account) => {
                tracing::info!(
                    target: logging::AUDIT_TARGET,
                    event = "account_added",
                    account = %account.id,
                    host = logging::host_of(&account.base_url),
                    forge = account.kind.log_name(),
                    "account added"
                );
                Ok(AddedAccount { account, check })
            }
            Err(err) => {
                tracing::error!(event = "account_add_failed", error = %err, "adding the account failed");
                if let Some(id) = stored_id {
                    self.delete_token(&id, "add_rolled_back").ok();
                }
                Err(err)
            }
        }
    }

    /// Replaces the keychain token of account `id` without removing the account.
    ///
    /// The new token is checked first: it must reach the account's forge, belong to the
    /// account's user and carry the scopes the sync needs. Until it passed nothing is written, so
    /// the old token stays on every failure. A token that only lacks scopes for answering or
    /// working is stored once `accept_missing` confirms it. A failed keychain write puts the old
    /// token back.
    ///
    /// # Errors
    /// Unknown account, everything [`Self::check_token`] reports, keychain failure.
    pub async fn replace(
        &self,
        state: &AppState,
        id: &str,
        token: &str,
        accept_missing: bool,
    ) -> Result<Replacement, CmdError> {
        let account = state
            .snapshot()
            .accounts
            .into_iter()
            .find(|a| a.id == id)
            .ok_or(CmdError::UnknownAccount)?;
        let token = token.trim();
        let check = self
            .check_token(account.kind, &account.base_url, token)
            .await?;
        let decision = replacement_decision(&account, &check, accept_missing);
        tracing::info!(
            event = "token_replace_checked",
            account = %account.id,
            host = logging::host_of(&account.base_url),
            forge = account.kind.log_name(),
            decision = decision.log_name(),
            missing_scopes = check.missing.len(),
            "replacement token checked"
        );
        match decision {
            Decision::OtherUser => {
                return Ok(Replacement::OtherUser {
                    login: check.login,
                    expected: account.login,
                });
            }
            Decision::Refused => return Ok(Replacement::Refused { check }),
            Decision::Confirm => return Ok(Replacement::MissingScopes { check }),
            Decision::Store => {}
        }
        self.store_replacing(&account.id, &Token::new(token))?;
        tracing::info!(
            target: logging::AUDIT_TARGET,
            event = "account_renewed",
            account = %account.id,
            host = logging::host_of(&account.base_url),
            "token replaced"
        );
        Ok(Replacement::Saved { account, check })
    }

    /// Writes `token` over the stored one. A write the keychain refused halfway (macOS keeps two
    /// copies) is undone with the old token, so the account never ends up with a mix of both.
    fn store_replacing(&self, id: &str, token: &Token) -> Result<(), CmdError> {
        let old = self.secrets.get(id).ok().flatten();
        match self.secrets.set(id, token) {
            Ok(()) => Ok(()),
            Err(err) => {
                if let Some(old) = old {
                    let restored = self.secrets.set(id, &old).is_ok();
                    tracing::error!(
                        event = "token_replace_rolled_back",
                        account = id,
                        restored,
                        "storing the new token failed; the old token was put back"
                    );
                }
                Err(CmdError::Keychain(err.to_string()))
            }
        }
    }

    /// Full names of all repos the account can see, sorted.
    ///
    /// # Errors
    /// Unknown account, missing token, forge error category.
    pub async fn repos(&self, state: &AppState, id: &str) -> Result<Vec<String>, CmdError> {
        let account = state
            .snapshot()
            .accounts
            .into_iter()
            .find(|a| a.id == id)
            .ok_or(CmdError::UnknownAccount)?;
        let adapter = self.cmd_adapter(&account)?;
        let repos = adapter.list_repos().await.map_err(map_forge)?;
        Ok(gitoodo_core::sync::repo_list::sorted_names(&repos))
    }

    /// Scopes the stored token of `account` lacks, classified for its forge. Read-only on the
    /// forge (the adapters only probe).
    ///
    /// # Errors
    /// Missing token or keychain failure, forge error category.
    pub async fn missing_scopes(
        &self,
        account: &AccountConfig,
    ) -> Result<Vec<MissingScope>, CmdError> {
        let adapter = self.cmd_adapter(account)?;
        let scopes = all_missing(adapter.as_ref()).await.map_err(map_forge)?;
        Ok(scopes::classify_all(account.kind, &scopes))
    }

    /// The keychain token of a stored account, for a git call in core that hands it to one child
    /// process only (the setup clone, #365). The error text has no token.
    pub(crate) fn token(&self, account: &AccountConfig) -> Result<Token, String> {
        self.read_token(&account.id)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| "no token stored for this account".to_owned())
    }

    /// Adapter for a stored account, using the keychain token. The error text has no token.
    pub(crate) fn adapter(&self, account: &AccountConfig) -> Result<Box<dyn ForgeAdapter>, String> {
        self.adapter_access(account).map_err(|err| err.to_string())
    }

    /// [`Self::adapter`] for a command: a keychain waiting for approval or refused keeps its kind,
    /// so the app names it in the user's language (#1088).
    pub(crate) fn cmd_adapter(
        &self,
        account: &AccountConfig,
    ) -> Result<Box<dyn ForgeAdapter>, CmdError> {
        self.adapter_access(account).map_err(CmdError::from)
    }

    /// [`Self::adapter`] for a poll, with the keychain cause the app shows.
    pub(crate) fn poll_adapter(
        &self,
        account: &AccountConfig,
    ) -> Result<Box<dyn ForgeAdapter>, gitoodo_core::sync::FetchError> {
        use gitoodo_core::sync::FetchError;
        self.adapter_access(account).map_err(|err| match err {
            AccessError::Secret(SecretError::AccessNeeded) => FetchError::KeychainAccess,
            AccessError::Secret(SecretError::Denied) => FetchError::KeychainDenied,
            other => FetchError::Failed(other.to_string()),
        })
    }

    fn adapter_access(
        &self,
        account: &AccountConfig,
    ) -> Result<Box<dyn ForgeAdapter>, AccessError> {
        let token = self.read_token(&account.id)?.ok_or(AccessError::NoToken)?;
        (self.factory)(account.kind, &account.base_url, token.expose())
            .map_err(|err| AccessError::Adapter(err.to_string()))
    }

    fn denied(&self) -> std::sync::MutexGuard<'_, HashSet<AccountId>> {
        self.denied.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Background token read without a system prompt; remembers a declined prompt.
    fn read_token(&self, id: &str) -> Result<Option<Token>, SecretError> {
        match self.secrets.get(id) {
            Err(SecretError::AccessNeeded) if self.denied().contains(id) => {
                Err(SecretError::Denied)
            }
            Ok(token) => {
                self.denied().remove(id);
                Ok(token)
            }
            other => other,
        }
    }

    /// Reads the token of `id` with the system prompt allowed. Called only when the user pressed
    /// the button in the keychain hint.
    pub(crate) fn unlock(&self, id: &str) -> TokenState {
        let result = self.secrets.get_interactive(id);
        let state = TokenState::of(&result);
        if state == TokenState::Denied {
            self.denied().insert(id.to_owned());
        } else {
            self.denied().remove(id);
        }
        tracing::info!(
            target: logging::AUDIT_TARGET,
            event = "keychain_unlock",
            account = id,
            result = ?state,
            "keychain access requested by the user"
        );
        state
    }

    /// Whether the keychain holds a token for `id`. A token that only needs the keychain
    /// approval counts as present (the keychain hint handles it); any other failure counts as
    /// missing, so the account shows "renew token" instead of failing silently.
    pub(crate) fn has_token(&self, id: &str) -> bool {
        TokenState::of(&self.read_token(id)).is_stored()
    }

    /// Ids of the given accounts that have no usable token in the keychain, in order.
    pub(crate) fn missing_tokens(&self, accounts: &[AccountConfig]) -> Vec<AccountId> {
        accounts
            .iter()
            .filter(|a| !self.has_token(&a.id))
            .map(|a| a.id.clone())
            .collect()
    }

    /// Reads the token of `account` silently and asks the forge who it belongs to (system check).
    /// Nothing is stored; the token goes only into the request.
    pub(crate) async fn reach(&self, account: &AccountConfig) -> ForgeReach {
        let read = self.read_token(&account.id);
        let token = TokenState::of(&read);
        let reach = match read {
            Ok(Some(secret)) => Some(
                match (self.factory)(account.kind, &account.base_url, secret.expose()) {
                    Ok(adapter) => {
                        match tokio::time::timeout(REACH_TIMEOUT, adapter.current_user()).await {
                            Ok(Ok(_)) => "ok",
                            Ok(Err(err)) => err.category(),
                            Err(_) => "timeout",
                        }
                    }
                    Err(err) => err.category(),
                },
            ),
            _ => None,
        };
        tracing::info!(
            event = "doctor_forge",
            account = account.id.as_str(),
            host = logging::host_of(&account.base_url),
            token = ?token,
            reach = reach.unwrap_or("-"),
            "system check reached the forge"
        );
        ForgeReach {
            account: account.id.clone(),
            label: account.label.clone(),
            kind: account.kind,
            token,
            reach,
        }
    }

    /// Accounts as stored in settings (never with tokens).
    #[must_use]
    pub fn list(state: &AppState) -> Vec<AccountConfig> {
        state.snapshot().accounts
    }

    /// Deletes the token from the keychain, then the account from settings. When the keychain
    /// refuses, the account stays so the user can retry. Unknown ids are a no-op.
    ///
    /// # Errors
    /// Keychain or store failure.
    pub fn remove(&self, state: &AppState, id: &str) -> Result<(), CmdError> {
        self.delete_token(id, "account_removed")?;
        let existed = state.snapshot().accounts.iter().any(|a| a.id == id);
        state.update(|settings| {
            settings.accounts.retain(|a| a.id != id);
            settings.disabled_repos.retain(|r| r.account_id != id);
            settings.status_mapping.remove(id);
            Ok(())
        })?;
        if existed {
            tracing::info!(
                target: logging::AUDIT_TARGET,
                event = "account_removed",
                account = id,
                "account removed"
            );
        }
        Ok(())
    }
}

/// The base scopes the token lacks, then the optional extra ones (#978). A failure of the extra
/// probes only leaves them out: they never stop a token check.
async fn all_missing(adapter: &dyn ForgeAdapter) -> Result<Vec<String>, ForgeError> {
    let mut missing = adapter.missing_scopes().await?;
    for scope in adapter.missing_extra_scopes().await.unwrap_or_default() {
        if !missing.contains(&scope) {
            missing.push(scope);
        }
    }
    Ok(missing)
}

fn normalize_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

/// Fresh id, unique among existing ones (no extra dependency for a random id).
fn new_id(taken: impl Fn(&str) -> bool) -> AccountId {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!(
            "acc-{nanos:x}-{:x}",
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        if !taken(&id) {
            return id;
        }
    }
}

/// Forge error to a stable category. Free-text parts of the forge error are dropped on purpose.
pub(crate) fn map_forge(err: ForgeError) -> CmdError {
    match err {
        ForgeError::Unauthorized => CmdError::TokenRejected,
        ForgeError::Forbidden { missing_scope } => CmdError::TokenForbidden { missing_scope },
        ForgeError::Unreachable => CmdError::ForgeUnreachable,
        ForgeError::Tls => CmdError::Tls,
        ForgeError::InvalidBaseUrl => CmdError::UnsupportedUrl,
        ForgeError::Redirected => CmdError::ForgeRedirected,
        ForgeError::RateLimited { retry_after } => CmdError::RateLimited {
            retry_after_secs: retry_after.map(|d| d.as_secs()),
        },
        ForgeError::NotFound => CmdError::NotFound,
        ForgeError::Server { status, .. } | ForgeError::Rejected { status, .. } => {
            CmdError::ServerError { status }
        }
        ForgeError::Decode(_) => CmdError::UnexpectedResponse,
    }
}

/// Turns a host typed without scheme into a base URL: https first, http as fallback. An explicit
/// scheme stays unchanged. Only the bare server address is requested; no token is involved.
#[tauri::command]
pub async fn resolve_base_url(base_url: String) -> Result<String, CmdError> {
    gitoodo_core::forge::resolve::resolve_base_url(&base_url)
        .await
        .map_err(map_forge)
}

#[tauri::command]
pub async fn check_token(
    accounts: State<'_, Accounts>,
    kind: ForgeKind,
    base_url: String,
    token: String,
) -> Result<TokenCheck, CmdError> {
    accounts.check_token(kind, &base_url, &token).await
}

#[tauri::command]
pub async fn add_account(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    kind: ForgeKind,
    label: Option<String>,
    base_url: String,
    token: String,
) -> Result<AddedAccount, CmdError> {
    let added = accounts
        .add(&state, kind, label.as_deref(), &base_url, &token)
        .await?;
    let account = &added.account;
    token_permissions::record(&app, &account.id, account.kind, &added.check.missing_scopes);
    app.state::<SyncHub>().start(&app, added.account.clone());
    // The services read the new token without a keychain step (#594).
    crate::service_access::spawn_grant(accounts.secrets(), vec![account.id.clone()]);
    Ok(added)
}

/// Replaces the token of an existing account. Once stored, the scope marks follow the new
/// token, the account's token error is cleared and its sync restarts; the background services
/// get access to the new keychain item where they need it and the classifier polls at once. The
/// services read the keychain on every cycle, so none of them needs a restart.
#[tauri::command]
pub async fn replace_token(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    id: String,
    token: String,
    accept_missing: bool,
) -> Result<Replacement, CmdError> {
    let replaced = accounts
        .replace(&state, &id, &token, accept_missing)
        .await?;
    if let Replacement::Saved { account, check } = &replaced {
        token_permissions::record(&app, &account.id, account.kind, &check.missing_scopes);
        // A pure worker account (#764) has no sync loop of its own.
        let config =
            gitoodo_core::orchestration::config::Config::load(state.dir()).unwrap_or_default();
        if !config.worker_only(&account.id) {
            let hub = app.state::<SyncHub>();
            hub.clear_error(&app, &account.id);
            hub.start(&app, account.clone());
        }
        crate::service_access::spawn_grant_and_poll(accounts.secrets(), vec![account.id.clone()]);
    }
    Ok(replaced)
}

/// Repos of one account for the repo switches in the settings.
#[tauri::command]
pub async fn list_repos(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<String>, CmdError> {
    let names = accounts.repos(&state, &id).await?;
    // The fresh listing also updates what the sync knows: sidebar, filters and the
    // header hear about a new or removed repo at once.
    app.state::<crate::sync::SyncHub>()
        .note_listing(&app, &id, names.clone(), true);
    Ok(names)
}

/// Reads the token of `id` with the keychain prompt allowed (user pressed "allow" in the hint),
/// then syncs the account so the hint disappears or turns into "denied".
#[tauri::command]
pub async fn unlock_keychain(app: tauri::AppHandle, id: String) -> Result<TokenState, CmdError> {
    let handle = app.clone();
    let account = id.clone();
    // The prompt blocks until the user answers; keep it off the main and async threads.
    let state =
        tauri::async_runtime::spawn_blocking(move || handle.state::<Accounts>().unlock(&account))
            .await
            .map_err(|_| CmdError::Keychain("keychain request was interrupted".into()))?;
    app.state::<SyncHub>().wake(&id);
    if state == TokenState::Available {
        // The classifier may still wait for the same approval (#337).
        crate::service_access::spawn_grant_and_poll(app.state::<Accounts>().secrets(), vec![id]);
    }
    Ok(state)
}

/// System check (`/doctor`): per account, whether the app reads the token without a prompt and
/// whether the forge answers with it. Network runs here only; the reply has no token.
#[tauri::command]
pub async fn doctor_forges(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
) -> Result<Vec<ForgeReach>, CmdError> {
    let mut out = Vec::new();
    for account in Accounts::list(&state) {
        out.push(accounts.reach(&account).await);
    }
    Ok(out)
}

/// Who the agents' questions of one account go to (#1511), for Settings → Konten and the
/// onboarding step.
#[derive(serde::Serialize, Debug, PartialEq, Eq)]
pub struct AskTo {
    account_id: String,
    /// The login the questions go to now ([`gitoodo_core::addressee::asked_login`]).
    login: String,
    /// The account's own login, the default.
    own: String,
    /// The user chose the login (`ask_to`); otherwise it is the default.
    chosen: bool,
    /// The default is no person (a system or worker account): the app asks instead of assuming.
    unsure: bool,
}

/// [`AskTo`] of every account that holds repositories (a pure worker account asks nobody).
fn ask_to_of(
    settings: &gitoodo_core::store::Settings,
    config: &gitoodo_core::orchestration::config::Config,
) -> Vec<AskTo> {
    settings
        .accounts
        .iter()
        .filter(|a| !config.worker_only(&a.id))
        .map(|a| {
            let chosen = settings
                .ask_to
                .get(&a.id)
                .is_some_and(|l| !gitoodo_core::addressee::clean(l).is_empty());
            AskTo {
                account_id: a.id.clone(),
                login: gitoodo_core::addressee::asked_login(settings, a),
                own: a.login.clone(),
                chosen,
                unsure: !chosen
                    && (gitoodo_core::forge::system_accounts::is_system_login(&a.login)
                        || is_other_worker(config, settings, a)),
            }
        })
        .collect()
}

/// Whether `account`'s login is the worker account another repo account writes with.
fn is_other_worker(
    config: &gitoodo_core::orchestration::config::Config,
    settings: &gitoodo_core::store::Settings,
    account: &AccountConfig,
) -> bool {
    settings
        .accounts
        .iter()
        .filter(|o| o.id != account.id)
        .any(|o| {
            gitoodo_core::orchestration::acting::write_account(config, &settings.accounts, &o.id)
                .is_some_and(|w| w.id != o.id && w.login.eq_ignore_ascii_case(&account.login))
        })
}

#[tauri::command]
pub fn ask_to_list(state: State<'_, AppState>) -> Vec<AskTo> {
    let config = gitoodo_core::orchestration::config::Config::load(state.dir()).unwrap_or_default();
    ask_to_of(&state.snapshot(), &config)
}

/// Sets who the agents' questions of `account_id` go to; `None`, blank or the account's own login
/// return to the default. Refuses a placeholder or a system account (#1511).
#[tauri::command]
pub fn set_ask_to(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    login: Option<String>,
) -> Result<Vec<AskTo>, CmdError> {
    let login = login
        .map(|l| gitoodo_core::addressee::clean(&l))
        .unwrap_or_default();
    if !login.is_empty() && !askable(&login) {
        return Err(CmdError::InvalidLogin);
    }
    state.update(|settings| {
        let account = settings
            .accounts
            .iter()
            .find(|a| a.id == account_id)
            .ok_or(CmdError::UnknownAccount)?;
        if login.is_empty() || login.eq_ignore_ascii_case(&account.login) {
            settings.ask_to.remove(&account_id);
        } else {
            settings.ask_to.insert(account_id.clone(), login.clone());
        }
        Ok(())
    })?;
    tracing::info!(
        event = "settings_changed",
        keys = "ask_to",
        "settings changed"
    );
    app.state::<SyncHub>().settings_saved(&app, false);
    Ok(ask_to_list(state))
}

/// Whether `login` (cleaned) can be the person a question goes to.
fn askable(login: &str) -> bool {
    !login.chars().any(|c| c.is_whitespace() || c.is_control())
        && login.chars().count() <= 100
        && !gitoodo_core::addressee::is_placeholder(login)
        && !gitoodo_core::forge::system_accounts::is_system_login(login)
}

#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> Vec<AccountConfig> {
    // A pure worker account (#764) is no source of repos: Settings → Orchestrator shows it.
    let config = gitoodo_core::orchestration::config::Config::load(state.dir()).unwrap_or_default();
    Accounts::list(&state)
        .into_iter()
        .filter(|a| !config.worker_only(&a.id))
        .collect()
}

#[tauri::command]
pub fn remove_account(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CmdError> {
    accounts.remove(&state, &id)?;
    app.state::<SyncHub>().forget(&app, &id);
    app.state::<gitoodo_core::done::DoneCache>().forget(&id);
    app.state::<crate::chat::ChatState>().forget_account(&id);
    token_permissions::forget(&app, &id);
    Ok(())
}

/// Why the keychain token or the adapter of an account is not available; never holds a token.
#[derive(Debug, thiserror::Error)]
pub(crate) enum AccessError {
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("no token stored for this account")]
    NoToken,
    #[error("{0}")]
    Adapter(String),
}

impl From<AccessError> for CmdError {
    fn from(err: AccessError) -> Self {
        match err {
            AccessError::Secret(SecretError::AccessNeeded) => {
                Self::KeychainLocked { denied: false }
            }
            AccessError::Secret(SecretError::Denied) => Self::KeychainLocked { denied: true },
            AccessError::Adapter(text) => Self::ForgeFailure(text),
            other => Self::ForgeFailure(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use gitoodo_core::forge::scopes::ScopeNeed;
    use gitoodo_core::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, Repo, User};
    use gitoodo_core::secrets::MemoryStore;

    type Case = (fn() -> ForgeError, &'static str, Option<&'static str>);

    const SECRET: &str = "s3cr3t-token-value";

    /// #1511: the questions go to the account's own login unless the user chose another; a
    /// login that is another account's worker account or a system account is not assumed, and
    /// a placeholder or system login is never accepted.
    #[test]
    fn questions_go_to_the_own_login_and_a_worker_login_is_not_assumed() {
        let account = |id: &str, login: &str| AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: id.into(),
            base_url: "http://forge".into(),
            login: login.into(),
        };
        let mut settings = gitoodo_core::store::Settings {
            accounts: vec![
                account("me", "silvio"),
                account("bot", "claude-code-agent"),
                account("w", "gitoodo-worker"),
            ],
            ..Default::default()
        };
        let mut config = gitoodo_core::orchestration::config::Config::default();
        config
            .orchestrator_accounts
            .insert("http://forge".into(), "w".into());
        config.repos = vec![
            serde_json::from_value(serde_json::json!({"account_id": "me", "full_name": "o/a"}))
                .unwrap(),
            serde_json::from_value(serde_json::json!({"account_id": "bot", "full_name": "o/b"}))
                .unwrap(),
        ];
        let list = ask_to_of(&settings, &config);
        let of = |id: &str| list.iter().find(|a| a.account_id == id).unwrap();
        assert_eq!(
            (of("me").login.as_str(), of("me").chosen, of("me").unsure),
            ("silvio", false, false)
        );
        assert_eq!(of("bot").login, "claude-code-agent");
        assert!(
            list.iter().all(|a| a.account_id != "w"),
            "a worker-only account asks nobody"
        );
        settings.ask_to.insert("bot".into(), "silvio".into());
        let list = ask_to_of(&settings, &config);
        let bot = list.iter().find(|a| a.account_id == "bot").unwrap();
        assert_eq!((bot.login.as_str(), bot.chosen), ("silvio", true));
        // An account whose login is another account's worker login: ask, do not assume.
        settings.accounts.push(account("w2", "gitoodo-worker"));
        config.repos.push(
            serde_json::from_value(serde_json::json!({"account_id": "w2", "full_name": "o/c"}))
                .unwrap(),
        );
        let list = ask_to_of(&settings, &config);
        assert!(list.iter().find(|a| a.account_id == "w2").unwrap().unsure);
        for bad in ["human", "@x", "two words", "ghost", "renovate[bot]", ""] {
            assert!(!askable(&gitoodo_core::addressee::clean(bad)), "{bad}");
        }
        assert!(askable("maik"));
    }

    /// Forge error -> command error -> wire kind: every cause keeps its own category.
    #[test]
    fn forge_errors_map_to_distinct_kinds() {
        use std::time::Duration;
        let cases: Vec<(ForgeError, &str)> = vec![
            (ForgeError::Unauthorized, "token_rejected"),
            (
                ForgeError::Forbidden {
                    missing_scope: None,
                },
                "token_forbidden",
            ),
            (ForgeError::Unreachable, "forge_unreachable"),
            (ForgeError::Tls, "tls"),
            (ForgeError::InvalidBaseUrl, "unsupported_url"),
            (ForgeError::Redirected, "forge_redirected"),
            (ForgeError::NotFound, "not_found"),
            (ForgeError::server(502), "server_error"),
            (ForgeError::Decode("html".into()), "unexpected_response"),
            (
                ForgeError::RateLimited { retry_after: None },
                "rate_limited",
            ),
        ];
        for (err, kind) in cases {
            let json = serde_json::to_value(map_forge(err)).unwrap();
            assert_eq!(json["kind"], kind);
        }
        let limited = map_forge(ForgeError::RateLimited {
            retry_after: Some(Duration::from_secs(30)),
        });
        assert!(matches!(
            limited,
            CmdError::RateLimited {
                retry_after_secs: Some(30)
            }
        ));
        let json = serde_json::to_value(map_forge(ForgeError::Decode(SECRET.into()))).unwrap();
        assert!(!json.to_string().contains(SECRET));
    }

    /// Fake forge: answers `current_user`/`missing_scopes` from a canned outcome.
    struct Fake {
        user: Result<User, fn() -> ForgeError>,
        scopes: Result<Vec<String>, fn() -> ForgeError>,
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn current_user(&self) -> Result<User, ForgeError> {
            self.user.clone().map_err(|e| e())
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            self.scopes.clone().map_err(|e| e())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            unreachable!()
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            unreachable!()
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            unreachable!()
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            unreachable!()
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    fn user() -> User {
        User {
            login: "silvio".into(),
            display_name: Some("Silvio".into()),
            avatar_url: Some("https://example.org/a.png".into()),
        }
    }

    fn setup(
        user: Result<User, fn() -> ForgeError>,
        scopes: Result<Vec<String>, fn() -> ForgeError>,
    ) -> (Accounts, Arc<MemoryStore>, AppState, tempfile::TempDir) {
        let secrets = Arc::new(MemoryStore::new());
        let factory: AdapterFactory = Arc::new(move |_, _, _| {
            Ok(Box::new(Fake {
                user: user.clone(),
                scopes: scopes.clone(),
            }))
        });
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(dir.path().to_path_buf()).unwrap();
        (Accounts::new(secrets.clone(), factory), secrets, state, dir)
    }

    #[tokio::test]
    async fn add_list_remove_roundtrip_with_keychain() {
        let (acc, secrets, state, dir) = setup(Ok(user()), Ok(vec!["read:issue".into()]));
        let added = acc
            .add(&state, ForgeKind::Gitea, None, " http://nas:3000/ ", SECRET)
            .await
            .unwrap();
        assert_eq!(
            added.check.avatar_url.as_deref(),
            Some("https://example.org/a.png")
        );
        assert_eq!(added.check.missing_scopes, ["read:issue"]);
        assert_eq!(added.account.label, "silvio");
        assert_eq!(added.account.base_url, "http://nas:3000");
        let id = added.account.id.clone();
        assert_eq!(secrets.get(&id).unwrap().unwrap().expose(), SECRET);
        assert_eq!(Accounts::list(&state), [added.account]);

        // Token must not be in settings.json, in the reply, or in the debug output.
        let file = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!file.contains(SECRET));
        assert!(
            !serde_json::to_string(&Accounts::list(&state))
                .unwrap()
                .contains(SECRET)
        );

        acc.remove(&state, &id).unwrap();
        assert!(Accounts::list(&state).is_empty());
        assert!(secrets.get(&id).unwrap().is_none());
        acc.remove(&state, &id).unwrap();
    }

    #[tokio::test]
    async fn duplicate_account_is_refused_and_keeps_one_token() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let first = acc
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap();
        let again = acc
            .add(&state, ForgeKind::Gitea, None, "http://NAS:3000/", SECRET)
            .await;
        assert!(matches!(again, Err(CmdError::DuplicateAccount)));
        assert_eq!(Accounts::list(&state).len(), 1);
        assert!(secrets.get(&first.account.id).unwrap().is_some());
    }

    #[tokio::test]
    async fn failed_checks_report_category_and_store_nothing() {
        let cases: [Case; 4] = [
            (|| ForgeError::Unauthorized, "token_rejected", None),
            (
                || ForgeError::Forbidden {
                    missing_scope: Some("read:user".into()),
                },
                "token_forbidden",
                Some("read:user"),
            ),
            (|| ForgeError::Unreachable, "forge_unreachable", None),
            (|| ForgeError::Tls, "tls", None),
        ];
        for (make, kind, scope) in cases {
            let (acc, _secrets, state, _dir) = setup(Err(make), Ok(vec![]));
            let err = acc
                .add(
                    &state,
                    ForgeKind::GitHub,
                    None,
                    "https://api.github.com",
                    SECRET,
                )
                .await
                .unwrap_err();
            let json = serde_json::to_value(&err).unwrap();
            assert_eq!(json["kind"], kind);
            assert_eq!(json["missing_scope"].as_str(), scope);
            assert!(!json.to_string().contains(SECRET));
            assert!(Accounts::list(&state).is_empty());
        }
    }

    #[tokio::test]
    async fn rate_limit_carries_the_wait_to_the_ui() {
        let (acc, _secrets, state, _dir) = setup(
            Err(|| ForgeError::RateLimited {
                retry_after: Some(std::time::Duration::from_secs(120)),
            }),
            Ok(vec![]),
        );
        let err = acc
            .check_token(ForgeKind::Gitea, "http://127.0.0.1:3000", SECRET)
            .await
            .unwrap_err();
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["kind"], "rate_limited");
        assert_eq!(json["retry_after_secs"], 120);
        let plain = serde_json::to_value(CmdError::Tls).unwrap();
        assert!(plain.get("retry_after_secs").is_none());
        drop(state);
    }

    #[tokio::test]
    async fn scope_failure_in_second_call_is_reported() {
        let (acc, _s, state, _dir) = setup(
            Ok(user()),
            Err(|| ForgeError::Forbidden {
                missing_scope: Some("read:org".into()),
            }),
        );
        let err = acc
            .check_token(ForgeKind::GitLab, "https://gitlab.com", SECRET)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            CmdError::TokenForbidden { missing_scope: Some(ref s) } if s == "read:org"
        ));
        assert!(Accounts::list(&state).is_empty());
    }

    #[tokio::test]
    async fn empty_token_and_bad_url_are_refused() {
        let (acc, _s, _state, _dir) = setup(Ok(user()), Ok(vec![]));
        assert!(matches!(
            acc.check_token(ForgeKind::Gitea, "http://x", "  ").await,
            Err(CmdError::EmptyToken)
        ));
        let factory: AdapterFactory = Arc::new(|_, _, _| Err(ForgeError::InvalidBaseUrl));
        let acc = Accounts::new(Arc::new(MemoryStore::new()), factory);
        assert!(matches!(
            acc.check_token(ForgeKind::Gitea, "nope", SECRET).await,
            Err(CmdError::UnsupportedUrl)
        ));
    }

    #[tokio::test]
    async fn system_check_reports_token_and_reach_without_the_token() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let added = acc
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap();
        let reach = acc.reach(&added.account).await;
        assert_eq!(reach.token, TokenState::Available);
        assert_eq!(reach.reach, Some("ok"));
        assert!(!serde_json::to_string(&reach).unwrap().contains(SECRET));

        let offline = with_forge(&secrets, Err(|| ForgeError::Unreachable));
        assert_eq!(
            offline.reach(&added.account).await.reach,
            Some("unreachable")
        );
        let rejected = with_forge(&secrets, Err(|| ForgeError::Unauthorized));
        assert_eq!(
            rejected.reach(&added.account).await.reach,
            Some("unauthorized")
        );

        secrets.delete(&added.account.id).unwrap();
        let missing = acc.reach(&added.account).await;
        assert_eq!(missing.token, TokenState::Missing);
        assert_eq!(missing.reach, None);
    }

    /// Same keychain and settings, but a forge that answers with `user`.
    fn with_forge(secrets: &Arc<MemoryStore>, user: Result<User, fn() -> ForgeError>) -> Accounts {
        let factory: AdapterFactory = Arc::new(move |_, _, _| {
            Ok(Box::new(Fake {
                user: user.clone(),
                scopes: Ok(vec![]),
            }))
        });
        Accounts::new(secrets.clone(), factory)
    }

    /// Same keychain and settings, a forge that knows the account's user and reports `scopes`
    /// missing.
    fn with_scopes(secrets: &Arc<dyn SecretStore>, scopes: &[&str]) -> Accounts {
        let scopes: Vec<String> = scopes.iter().map(|s| (*s).to_owned()).collect();
        let factory: AdapterFactory = Arc::new(move |_, _, _| {
            Ok(Box::new(Fake {
                user: Ok(user()),
                scopes: Ok(scopes.clone()),
            }))
        });
        Accounts::new(secrets.clone(), factory)
    }

    /// An account of `kind` with [`SECRET`] stored, in `state`.
    async fn stored(acc: &Accounts, state: &AppState, kind: ForgeKind) -> AccountConfig {
        acc.add(state, kind, None, "https://forge.example", SECRET)
            .await
            .unwrap()
            .account
    }

    fn state_of(replaced: &Replacement) -> String {
        serde_json::to_value(replaced).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn replace_swaps_the_token_and_keeps_the_account() {
        let (acc, secrets, state, dir) = setup(Ok(user()), Ok(vec![]));
        let added = acc
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap();
        let id = added.account.id.clone();
        state
            .update(|s| {
                s.disabled_repos.push(gitoodo_core::store::WatchedRepo {
                    account_id: id.clone(),
                    full_name: "o/r".into(),
                });
                Ok(())
            })
            .unwrap();
        let before = state.snapshot();
        // Pasted with a line break and blanks: stored trimmed.
        let replaced = acc
            .replace(&state, &id, " \tfresh-token-value\n", false)
            .await
            .unwrap();
        let Replacement::Saved { account, .. } = &replaced else {
            panic!("not saved: {replaced:?}");
        };
        assert_eq!(account, &added.account);
        // Same id, untouched settings: repos, views, filters, notifications, reminders stay.
        assert_eq!(state.snapshot(), before);
        assert_eq!(
            secrets.get(&id).unwrap().unwrap().expose(),
            "fresh-token-value"
        );
        assert_eq!(Accounts::list(&state), [added.account]);
        // Neither the reply nor the settings file holds a token.
        let wire = serde_json::to_string(&replaced).unwrap();
        assert!(!wire.contains("fresh-token-value") && !wire.contains(SECRET));
        let file = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!file.contains("fresh-token-value"));
    }

    #[tokio::test]
    async fn replace_refuses_an_empty_token_another_user_and_a_failed_check() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let id = stored(&acc, &state, ForgeKind::Gitea).await.id;

        assert!(matches!(
            acc.replace(&state, &id, " \n\t ", false).await,
            Err(CmdError::EmptyToken)
        ));

        let rejecting = with_forge(&secrets, Err(|| ForgeError::Unauthorized));
        assert!(matches!(
            rejecting.replace(&state, &id, "bad", true).await,
            Err(CmdError::TokenRejected)
        ));

        // Network failure: the old token stays and the error names only the category.
        let offline = with_forge(&secrets, Err(|| ForgeError::Unreachable));
        let err = offline
            .replace(&state, &id, "fresh-token-value", true)
            .await
            .unwrap_err();
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["kind"], "forge_unreachable");
        assert!(!json.to_string().contains("fresh-token-value"));

        let other = with_forge(
            &secrets,
            Ok(User {
                login: "someone-else".into(),
                display_name: None,
                avatar_url: None,
            }),
        );
        let replaced = other.replace(&state, &id, "theirs", true).await.unwrap();
        assert_eq!(
            replaced,
            Replacement::OtherUser {
                login: "someone-else".into(),
                expected: "silvio".into(),
            }
        );

        assert!(matches!(
            acc.replace(&state, "missing", "x", true).await,
            Err(CmdError::UnknownAccount)
        ));
        assert_eq!(secrets.get(&id).unwrap().unwrap().expose(), SECRET);
        assert_eq!(Accounts::list(&state).len(), 1);
    }

    /// Forge logins are case-insensitive: `Silvio` is the account of `silvio`.
    #[tokio::test]
    async fn replace_accepts_the_same_login_in_other_case() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let id = stored(&acc, &state, ForgeKind::GitHub).await.id;
        let upper = with_forge(
            &secrets,
            Ok(User {
                login: "Silvio".into(),
                display_name: None,
                avatar_url: None,
            }),
        );
        let replaced = upper.replace(&state, &id, "next", false).await.unwrap();
        assert_eq!(state_of(&replaced), "saved");
    }

    /// The scope rule per forge: what the sync needs refuses, answering and working wait for
    /// "save anyway", repository management never stops the replacement.
    #[tokio::test]
    async fn replace_judges_missing_scopes_per_forge() {
        let cases: [(ForgeKind, &[&str], &str); 8] = [
            (ForgeKind::Gitea, &["read:issue"], "refused"),
            (ForgeKind::Gitea, &["write:issue"], "missing_scopes"),
            (ForgeKind::Gitea, &["write:repository"], "missing_scopes"),
            (ForgeKind::Gitea, &["write:organization"], "saved"),
            (ForgeKind::GitHub, &["repo"], "refused"),
            (ForgeKind::GitHub, &["delete_repo"], "saved"),
            (ForgeKind::GitLab, &["read_api"], "refused"),
            (ForgeKind::GitLab, &["api"], "missing_scopes"),
        ];
        for (kind, scopes, expected) in cases {
            let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
            let id = stored(&acc, &state, kind).await.id;
            let store: Arc<dyn SecretStore> = secrets.clone();
            let lacking = with_scopes(&store, scopes);
            let replaced = lacking
                .replace(&state, &id, "fresh-token-value", false)
                .await
                .unwrap();
            assert_eq!(state_of(&replaced), expected, "{kind:?} {scopes:?}");
            let now = secrets.get(&id).unwrap().unwrap();
            if expected == "saved" {
                assert_eq!(now.expose(), "fresh-token-value", "{kind:?} {scopes:?}");
            } else {
                // Refused or waiting for confirmation: the old token is untouched.
                assert_eq!(now.expose(), SECRET, "{kind:?} {scopes:?}");
            }
            if let Replacement::Refused { check } | Replacement::MissingScopes { check } = &replaced
            {
                assert_eq!(check.missing_scopes, scopes, "{kind:?}");
            }
        }
    }

    #[tokio::test]
    async fn save_anyway_stores_a_token_without_answer_or_work_scopes_but_never_one_without_sync() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let id = stored(&acc, &state, ForgeKind::Gitea).await.id;
        let store: Arc<dyn SecretStore> = secrets.clone();

        let no_sync = with_scopes(&store, &["read:repository", "write:issue"]);
        let refused = no_sync.replace(&state, &id, "weak", true).await.unwrap();
        assert_eq!(state_of(&refused), "refused");
        assert_eq!(secrets.get(&id).unwrap().unwrap().expose(), SECRET);

        let no_work = with_scopes(&store, &["write:repository"]);
        let saved = no_work.replace(&state, &id, "limited", true).await.unwrap();
        assert_eq!(state_of(&saved), "saved");
        assert_eq!(secrets.get(&id).unwrap().unwrap().expose(), "limited");
    }

    /// Keychain whose next write goes through halfway and then fails, like a macOS write that
    /// reached the shared copy but not the app's own.
    struct HalfStore {
        inner: MemoryStore,
        fail_next: Mutex<bool>,
    }
    impl SecretStore for HalfStore {
        fn get(&self, id: &str) -> Result<Option<Token>, SecretError> {
            self.inner.get(id)
        }
        fn set(&self, id: &str, token: &Token) -> Result<(), SecretError> {
            self.inner.set(id, token)?;
            if std::mem::take(&mut *self.fail_next.lock().unwrap()) {
                return Err(SecretError::Keychain("second copy refused".into()));
            }
            Ok(())
        }
        fn delete(&self, id: &str) -> Result<(), SecretError> {
            self.inner.delete(id)
        }
    }

    #[tokio::test]
    async fn a_failed_keychain_write_puts_the_old_token_back() {
        let (healthy, _s, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let store = Arc::new(HalfStore {
            inner: MemoryStore::new(),
            fail_next: Mutex::new(false),
        });
        let acc = Accounts::new(store.clone(), healthy.factory.clone());
        let id = stored(&acc, &state, ForgeKind::Gitea).await.id;
        *store.fail_next.lock().unwrap() = true;
        let err = acc
            .replace(&state, &id, "fresh-token-value", false)
            .await
            .unwrap_err();
        assert!(matches!(err, CmdError::Keychain(_)));
        assert!(!err.to_string().contains("fresh-token-value"));
        assert_eq!(store.get(&id).unwrap().unwrap().expose(), SECRET);
    }

    /// Several repositories of one account share its one keychain item: one replacement serves
    /// them all, and their settings stay as they were.
    #[tokio::test]
    async fn one_replacement_serves_every_repository_of_the_account() {
        let (acc, secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let id = stored(&acc, &state, ForgeKind::Gitea).await.id;
        state
            .update(|s| {
                for repo in ["o/a", "o/b", "o/c"] {
                    s.disabled_repos.push(gitoodo_core::store::WatchedRepo {
                        account_id: id.clone(),
                        full_name: repo.into(),
                    });
                }
                Ok(())
            })
            .unwrap();
        let before = state.snapshot();
        acc.replace(&state, &id, "shared-next", false)
            .await
            .unwrap();
        assert_eq!(state.snapshot(), before);
        assert_eq!(secrets.get(&id).unwrap().unwrap().expose(), "shared-next");
        let account = Accounts::list(&state).remove(0);
        assert_eq!(acc.token(&account).unwrap().expose(), "shared-next");
    }

    #[tokio::test]
    async fn missing_scopes_of_a_stored_account_are_classified() {
        let (acc, secrets, state, _dir) = setup(
            Ok(user()),
            Ok(vec!["write:package".into(), "read:issue".into()]),
        );
        let account = acc
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap()
            .account;
        let missing = acc.missing_scopes(&account).await.unwrap();
        assert_eq!(missing.len(), 2);
        assert_eq!(missing[0].need, ScopeNeed::Optional);
        assert_eq!(missing[1].need, ScopeNeed::Required);
        assert!(scopes::blocks_sync(&missing));
        // Without a stored token nothing is probed.
        secrets.delete(&account.id).unwrap();
        assert!(acc.missing_scopes(&account).await.is_err());
    }

    #[tokio::test]
    async fn remove_drops_disabled_repos_of_the_account() {
        let (acc, _secrets, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let id = acc
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap()
            .account
            .id;
        state
            .update(|s| {
                s.disabled_repos.push(gitoodo_core::store::WatchedRepo {
                    account_id: id.clone(),
                    full_name: "o/r".into(),
                });
                Ok(())
            })
            .unwrap();
        acc.remove(&state, &id).unwrap();
        assert!(state.snapshot().disabled_repos.is_empty());
    }

    /// Keychain that refuses everything.
    struct BrokenStore;
    impl SecretStore for BrokenStore {
        fn get(&self, _: &str) -> Result<Option<Token>, gitoodo_core::secrets::SecretError> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), gitoodo_core::secrets::SecretError> {
            Err(gitoodo_core::secrets::SecretError::Keychain(
                "locked".into(),
            ))
        }
        fn delete(&self, _: &str) -> Result<(), gitoodo_core::secrets::SecretError> {
            Err(gitoodo_core::secrets::SecretError::Keychain(
                "locked".into(),
            ))
        }
    }

    /// Keychain whose item needs the user's approval; the prompt answer is `answer`.
    struct GuardedStore {
        answer: Mutex<Result<Option<Token>, SecretError>>,
    }
    impl GuardedStore {
        fn answering(answer: Result<Option<Token>, SecretError>) -> Self {
            Self {
                answer: Mutex::new(answer),
            }
        }
        fn answer(&self, answer: Result<Option<Token>, SecretError>) {
            *self.answer.lock().unwrap() = answer;
        }
    }
    impl SecretStore for GuardedStore {
        fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
            match &*self.answer.lock().unwrap() {
                Ok(Some(token)) => Ok(Some(token.clone())),
                _ => Err(SecretError::AccessNeeded),
            }
        }
        fn get_interactive(&self, _: &str) -> Result<Option<Token>, SecretError> {
            match &*self.answer.lock().unwrap() {
                Ok(token) => Ok(token.clone()),
                Err(SecretError::Denied) => Err(SecretError::Denied),
                Err(_) => Err(SecretError::Keychain("other".into())),
            }
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    fn guarded(answer: Result<Option<Token>, SecretError>) -> (Accounts, Arc<GuardedStore>) {
        let (healthy, _s, _state, _dir) = setup(Ok(user()), Ok(vec![]));
        let store = Arc::new(GuardedStore::answering(answer));
        (Accounts::new(store.clone(), healthy.factory.clone()), store)
    }

    fn gitea(id: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: "NAS".into(),
            base_url: "http://nas:3000".into(),
            login: "silvio".into(),
        }
    }

    /// Background read: "needs approval" without a prompt; the token is not reported missing.
    #[test]
    fn keychain_approval_is_reported_not_missing() {
        let (acc, _store) = guarded(Err(SecretError::Denied));
        let err = acc.adapter(&gitea("a")).err().unwrap();
        assert_eq!(err, "keychain access needs approval");
        assert!(acc.has_token("a"));
        assert!(acc.missing_tokens(&[gitea("a")]).is_empty());
    }

    /// Declined prompt: background reads say "denied" until a retry succeeds.
    #[test]
    fn denied_prompt_is_remembered_until_a_retry_succeeds() {
        let (acc, store) = guarded(Err(SecretError::Denied));
        assert_eq!(acc.unlock("a"), TokenState::Denied);
        assert_eq!(
            acc.adapter(&gitea("a")).err().unwrap(),
            "keychain access was denied"
        );
        assert!(acc.has_token("a"));

        store.answer(Ok(Some(Token::new(SECRET))));
        assert_eq!(acc.unlock("a"), TokenState::Available);
        assert!(acc.adapter(&gitea("a")).is_ok());
    }

    /// Allowed prompt with no item behind it: the account needs a new token.
    #[test]
    fn unlock_without_item_reports_missing() {
        let (acc, _store) = guarded(Ok(None));
        assert_eq!(acc.unlock("a"), TokenState::Missing);
    }

    #[tokio::test]
    async fn keychain_failure_keeps_settings_consistent() {
        let (healthy, _s, state, _dir) = setup(Ok(user()), Ok(vec![]));
        let factory = healthy.factory.clone();
        let broken = Accounts::new(Arc::new(BrokenStore), factory);
        let err = broken
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap_err();
        assert!(matches!(err, CmdError::Keychain(_)));
        assert!(Accounts::list(&state).is_empty());

        // Account added with a working keychain stays when removal is refused.
        let added = healthy
            .add(&state, ForgeKind::Gitea, None, "http://nas:3000", SECRET)
            .await
            .unwrap();
        assert!(broken.remove(&state, &added.account.id).is_err());
        assert_eq!(Accounts::list(&state).len(), 1);
    }
}
