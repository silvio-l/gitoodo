//! Can the background services read an account's token without a keychain prompt? (#369)
//!
//! The classifier and dispatcher run their own binary, not this app: the service helper copy in a
//! build with the keychain profile, otherwise the plain per-user CLI copy
//! ([`cli_install::service_exe`]). The app therefore asks that binary itself
//! (`gitoodo token-access --account <id>`), which reads the way the services do with the prompt
//! suppressed and prints one state word, never a token.
//!
//! With the helper (#594) the token lives in the data protection keychain under the access group
//! that app and helper share, so the answer is `readable` with no step at all. Builds without the
//! helper (unsigned, dev, ad hoc, no profile) keep the fallback: the same command with `--grant`
//! reads once with the prompt allowed, which adds the CLI to the file-based item's access list.
//! See `docs/permissions.md` ("Background services").

use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::cli_install;
use gitoodo_core::logging;
use gitoodo_core::model::AccountId;
use gitoodo_core::secrets::{SecretStore, ServiceTokenAccess};
use serde::Serialize;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use tauri::State;

/// Service token access of one account, as sent to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountAccess {
    pub account: AccountId,
    pub access: ServiceTokenAccess,
}

/// State from the CLI's exit status and output: a failed run or an unknown word means the state
/// cannot be told (`failed`), never "readable".
#[must_use]
pub fn state_from_output(success: bool, stdout: &str) -> ServiceTokenAccess {
    if !success {
        return ServiceTokenAccess::Failed;
    }
    ServiceTokenAccess::from_word(stdout).unwrap_or(ServiceTokenAccess::Failed)
}

/// Runs `token-access` in the installed CLI; blocking (with `grant` until the prompt is answered).
fn run_cli(cli: &Path, account: &str, grant: bool) -> ServiceTokenAccess {
    let mut command = Command::new(cli);
    command
        .args(["token-access", "--account", account])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if grant {
        command.arg("--grant");
    }
    match command.output() {
        Ok(out) => state_from_output(out.status.success(), &String::from_utf8_lossy(&out.stdout)),
        Err(_) => ServiceTokenAccess::Failed,
    }
}

/// One keychain grant at a time (#735). Installing the services starts a background grant while
/// the onboarding (or the status window) may ask for the same account; two `--grant` runs at once
/// showed two system prompts for the same binary. Whoever waits here checks again first and only
/// prompts when the access is still missing.
static GRANT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What a grant does once it holds [`GRANT`]: nothing when the services already read the token
/// (an earlier grant answered the prompt), otherwise the prompted read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GrantStep {
    AlreadyReadable,
    Prompt,
}

fn grant_step(current: ServiceTokenAccess) -> GrantStep {
    if current == ServiceTokenAccess::Readable {
        GrantStep::AlreadyReadable
    } else {
        GrantStep::Prompt
    }
}

/// Grants one account under [`GRANT`], prompting only when a silent read still fails. Blocking.
fn grant_one(cli: &Path, account: &str) -> ServiceTokenAccess {
    let _one = GRANT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    grant_with(|prompt| run_cli(cli, account, prompt))
}

/// The grant steps over `read` (`true`: prompt allowed). A prompted read that returns the token
/// proves only that this one read passed, not that the services can read later: on 18.11. (#1198)
/// the automatic grant counted such a read as granted while the classifier kept needing approval.
/// So the result is `readable` only when a silent read afterwards works, the way the services read.
fn grant_with(read: impl Fn(bool) -> ServiceTokenAccess) -> ServiceTokenAccess {
    match grant_step(read(false)) {
        GrantStep::AlreadyReadable => ServiceTokenAccess::Readable,
        GrantStep::Prompt => match read(true) {
            ServiceTokenAccess::Readable => match read(false) {
                ServiceTokenAccess::Readable => ServiceTokenAccess::Readable,
                // Read once, but no lasting grant: the services still need the approval.
                ServiceTokenAccess::Missing => ServiceTokenAccess::Missing,
                _ => ServiceTokenAccess::NeedsPrompt,
            },
            other => other,
        },
    }
}

/// The binary the installed services run (service helper or plain CLI copy), when there is one.
fn installed_cli() -> Option<std::path::PathBuf> {
    cli_install::service_exe()
}

/// Access state of the given accounts, as the services see it. Empty while the stable CLI copy is
/// not installed (no service can exist then); `unsupported` for every account in the store build.
/// Blocking: spawns the CLI once per account.
#[must_use]
pub fn status_of(accounts: &[AccountId]) -> Vec<AccountAccess> {
    if cfg!(feature = "store") {
        return accounts
            .iter()
            .map(|id| AccountAccess {
                account: id.clone(),
                access: ServiceTokenAccess::Unsupported,
            })
            .collect();
    }
    let Some(cli) = installed_cli() else {
        return Vec::new();
    };
    accounts
        .iter()
        .map(|id| AccountAccess {
            account: id.clone(),
            access: run_cli(&cli, id, false),
        })
        .collect()
}

/// Accounts whose token the services could only read after a prompt (#594).
fn to_grant(states: &[AccountAccess]) -> Vec<AccountId> {
    states
        .iter()
        .filter(|a| a.access == ServiceTokenAccess::NeedsPrompt)
        .map(|a| a.account.clone())
        .collect()
}

/// Grants the services access to the tokens of `accounts` that need it, without the user doing
/// anything (#594). With the service helper nothing is pending (shared access group); this is the
/// fallback for builds without it: the app owns the file-based item and the service CLI is signed
/// by the same team, so the grant normally passes without a dialog. Runs after a token is stored, after the
/// service CLI is installed and once at launch; restarts the registered services when a grant
/// changed something. Blocking.
pub fn grant_where_needed(secrets: &dyn SecretStore, accounts: &[AccountId]) {
    if cfg!(feature = "store") {
        return;
    }
    let Some(cli) = installed_cli() else {
        return;
    };
    // The app's own silent read moves a token that is still only in the file-based keychain into
    // the data protection keychain (shared access group), where the service helper reads it. A
    // service helper started before that would otherwise be sent to the prompting fallback.
    for id in accounts {
        let _ = secrets.get(id);
    }
    let pending = to_grant(&status_of(accounts));
    if pending.is_empty() {
        return;
    }
    let granted: Vec<&AccountId> = pending
        .iter()
        .filter(|id| grant_one(&cli, id) == ServiceTokenAccess::Readable)
        .collect();
    // `granted` counts only accounts the services' binary then reads silently; `program` names
    // that binary, so a log shows whether it is the one the services run (#1198).
    tracing::info!(
        target: logging::AUDIT_TARGET,
        event = "service_token_auto_grant",
        pending = pending.len(),
        granted = granted.len(),
        program = %cli.display(),
        "service token access set up after storing or installing"
    );
    if !granted.is_empty() {
        let _ = crate::setup::restart_registered();
    }
}

/// [`grant_where_needed`] in the background.
pub fn spawn_grant(secrets: Arc<dyn SecretStore>, accounts: Vec<AccountId>) {
    if accounts.is_empty() {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || grant_where_needed(secrets.as_ref(), &accounts));
}

/// After the user unlocked the token of an account in the app (#337): grants the services the
/// same access where they still need it, then asks the running classifier to poll at once, so an
/// account that waited for approval is read again without waiting for the next cycle.
pub fn spawn_grant_and_poll(secrets: Arc<dyn SecretStore>, accounts: Vec<AccountId>) {
    tauri::async_runtime::spawn(async move {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            grant_where_needed(secrets.as_ref(), &accounts);
        })
        .await;
        poll_classifier_now().await;
    });
}

/// "Retry" at a repo whose last poll failed (#337): asks the classifier to poll now.
#[tauri::command]
pub async fn classifier_poll_now() {
    poll_classifier_now().await;
}

/// How far the classifier's running poll is (#1421); `None` without a classifier that answers
/// (direct mode, store build, an older classifier).
#[tauri::command]
pub async fn classifier_pass() -> Option<gitoodo_core::service_rpc::PassProgress> {
    gitoodo_core::service_rpc::pass_progress().await.ok()
}

/// The classifier's poll clock for the status bar's next sync; `None` when the classifier does
/// not answer or is older than the request.
#[tauri::command]
pub async fn classifier_poll_times() -> Option<gitoodo_core::service_rpc::PollTimes> {
    gitoodo_core::service_rpc::poll_times().await.ok()
}

/// Asks the running classifier to poll now; a classifier that is not running (or restarts and
/// polls at its start anyway) is no error.
pub(crate) async fn poll_classifier_now() {
    if let Err(err) = gitoodo_core::service_rpc::poll_now().await {
        tracing::debug!(error = %err, "classifier not asked to poll now");
    }
}

/// [`poll_classifier_now`] from a command that does not wait (the autopilot switch).
pub(crate) fn nudge_classifier() {
    tauri::async_runtime::spawn(poll_classifier_now());
}

fn configured(state: &AppState, id: &str) -> Result<(), CmdError> {
    if state.snapshot().accounts.iter().any(|a| a.id == id) {
        Ok(())
    } else {
        Err(CmdError::Keychain(format!("unknown account {id}")))
    }
}

/// Whether the services can read the token of `id` without a prompt.
#[tauri::command]
pub async fn service_token_access(
    state: State<'_, AppState>,
    id: String,
) -> Result<ServiceTokenAccess, CmdError> {
    configured(&state, &id)?;
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return Ok(ServiceTokenAccess::Readable);
    }
    let found = tokio::task::spawn_blocking(move || status_of(&[id]))
        .await
        .map_err(|_| CmdError::Keychain("service token check was interrupted".into()))?;
    Ok(found
        .first()
        .map_or(ServiceTokenAccess::Unsupported, |a| a.access))
}

/// Grants the services access to the token of `id` once: the keychain prompt appears and the user
/// picks "Always Allow". Returns the state afterwards (`needsPrompt` when declined).
#[tauri::command]
pub async fn service_token_grant(
    state: State<'_, AppState>,
    id: String,
) -> Result<ServiceTokenAccess, CmdError> {
    configured(&state, &id)?;
    if cfg!(feature = "store") {
        return Ok(ServiceTokenAccess::Unsupported);
    }
    let cli = installed_cli()
        .ok_or_else(|| CmdError::Keychain("the background service CLI is not installed".into()))?;
    let account = id.clone();
    // The prompt blocks until the user answers; keep it off the async threads.
    // Waits for a background grant still asking, so the user sees one prompt (#735).
    let access = tokio::task::spawn_blocking(move || grant_one(&cli, &account))
        .await
        .map_err(|_| CmdError::Keychain("keychain request was interrupted".into()))?;
    tracing::info!(
        target: logging::AUDIT_TARGET,
        event = "service_token_grant",
        account = id,
        result = ?access,
        "service token access requested by the user"
    );
    if access == ServiceTokenAccess::Readable {
        // The running services hold the old denial: restart them so they use the grant (#529).
        let _ = tokio::task::spawn_blocking(crate::setup::restart_registered).await;
        // A classifier the app started itself is not restarted; it polls at once instead.
        poll_classifier_now().await;
    }
    Ok(access)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_after_another_one_answered_does_not_prompt_again() {
        assert_eq!(
            grant_step(ServiceTokenAccess::Readable),
            GrantStep::AlreadyReadable
        );
        for state in [
            ServiceTokenAccess::NeedsPrompt,
            ServiceTokenAccess::Missing,
            ServiceTokenAccess::Failed,
        ] {
            assert_eq!(grant_step(state), GrantStep::Prompt, "{state:?}");
        }
    }

    /// #1198: a grant counts only when the services' silent read works afterwards.
    #[test]
    fn a_grant_is_readable_only_when_a_silent_read_works_afterwards() {
        use ServiceTokenAccess::{Failed, Missing, NeedsPrompt, Readable};
        // (silent before, prompted, silent after) -> result
        let cases = [
            ((Readable, Failed, Failed), Readable),
            ((NeedsPrompt, Readable, Readable), Readable),
            ((NeedsPrompt, Readable, NeedsPrompt), NeedsPrompt),
            ((NeedsPrompt, Readable, Failed), NeedsPrompt),
            ((NeedsPrompt, Readable, Missing), Missing),
            ((NeedsPrompt, NeedsPrompt, Readable), NeedsPrompt),
            ((Failed, Failed, Readable), Failed),
        ];
        for ((before, prompted, after), expected) in cases {
            let silent = std::cell::Cell::new(0);
            let result = grant_with(|prompt| {
                if prompt {
                    prompted
                } else {
                    silent.set(silent.get() + 1);
                    if silent.get() == 1 { before } else { after }
                }
            });
            assert_eq!(result, expected, "{before:?} {prompted:?} {after:?}");
        }
    }

    #[test]
    fn only_tokens_that_need_a_prompt_are_granted() {
        let row = |account: &str, access| AccountAccess {
            account: account.to_owned(),
            access,
        };
        let states = [
            row("a", ServiceTokenAccess::Readable),
            row("b", ServiceTokenAccess::NeedsPrompt),
            row("c", ServiceTokenAccess::Missing),
            row("d", ServiceTokenAccess::Failed),
            row("e", ServiceTokenAccess::NeedsPrompt),
        ];
        assert_eq!(to_grant(&states), vec!["b".to_owned(), "e".to_owned()]);
    }

    #[test]
    fn output_maps_to_the_state_and_never_to_readable_by_accident() {
        assert_eq!(
            state_from_output(true, "readable\n"),
            ServiceTokenAccess::Readable
        );
        assert_eq!(
            state_from_output(true, "needsPrompt\n"),
            ServiceTokenAccess::NeedsPrompt
        );
        assert_eq!(
            state_from_output(true, "missing"),
            ServiceTokenAccess::Missing
        );
        assert_eq!(
            state_from_output(false, "readable"),
            ServiceTokenAccess::Failed
        );
        assert_eq!(state_from_output(true, ""), ServiceTokenAccess::Failed);
        assert_eq!(
            state_from_output(true, "something else"),
            ServiceTokenAccess::Failed
        );
    }

    /// Text of the first `<string>` after `<key>{key}</key>` in a plist (enough for these files).
    fn plist_string(text: &str, key: &str) -> String {
        let after = text
            .split(&format!("<key>{key}</key>"))
            .nth(1)
            .unwrap_or_else(|| panic!("{key} missing"));
        let start = after.find("<string>").unwrap() + "<string>".len();
        after[start..start + after[start..].find("</string>").unwrap()].to_owned()
    }

    /// #594: app and service helper must share the keychain group, the helper's identity must
    /// match its App ID, and build script and installer must agree on the bundle layout.
    #[test]
    fn the_service_helper_shares_the_apps_keychain_group() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        let app = read("Entitlements.direct.keychain.plist");
        let helper = read("Entitlements.service.plist");
        let info = read("macos/GitoodoService.Info.plist");
        let group = plist_string(&app, "keychain-access-groups");
        assert_eq!(plist_string(&helper, "keychain-access-groups"), group);
        let team = plist_string(&helper, "com.apple.developer.team-identifier");
        assert_eq!(
            team,
            plist_string(&app, "com.apple.developer.team-identifier")
        );
        assert_eq!(
            plist_string(&helper, "com.apple.application-identifier"),
            format!("{team}.{}", plist_string(&info, "CFBundleIdentifier"))
        );
        // The helper is a macOS bundle, so compare without the Windows `.exe` suffix.
        assert_eq!(
            plist_string(&info, "CFBundleExecutable"),
            gitoodo_core::service_rpc::CLI_NAME.trim_end_matches(".exe")
        );
        let script = std::fs::read_to_string(dir.join("../scripts/mac-service-helper.sh")).unwrap();
        assert!(script.contains(&format!("Contents/Helpers/{}", cli_install::HELPER_BUNDLE)));
        assert!(script.contains("src-tauri/macos/GitoodoService.Info.plist"));
        assert_eq!(
            plist_string(&info, "CFBundleIdentifier"),
            gitoodo_core::paths::SERVICE_HELPER_IDENTIFIER
        );
        assert_eq!(group, gitoodo_core::paths::KEYCHAIN_GROUP);
        let uninstall = std::fs::read_to_string(dir.join("../scripts/uninstall.sh")).unwrap();
        assert!(uninstall.contains(&format!("bin/{}", cli_install::HELPER_BUNDLE)));
    }

    #[test]
    fn serialized_access_names_account_and_state() {
        let json = serde_json::to_value(AccountAccess {
            account: "a".into(),
            access: ServiceTokenAccess::NeedsPrompt,
        })
        .unwrap();
        assert_eq!(json["account"], "a");
        assert_eq!(json["access"], "needsPrompt");
    }
}
