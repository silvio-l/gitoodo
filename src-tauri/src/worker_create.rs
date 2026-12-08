//! Gitoodo creates the worker account itself (#764) where the user's own account may: on
//! Forgejo/Gitea and self-managed GitLab with an administrator's token. The plan and the review
//! only read; each step writes after the user confirmed the summary and is idempotent, so a failed
//! step is simply run again. The forge calls live in `gitoodo_core::forge::worker_setup`.
//!
//! On every forge a connected worker account can also be given access to the repositories from
//! the user's own account (`grant_worker_access`); on GitHub the invitation is then accepted with
//! the worker's token, so nobody has to sign in as the worker.
//!
//! The generated password never leaves the core call that uses it; the created token goes from
//! the forge's answer straight into the system store (`Accounts::add`). Neither reaches the
//! frontend, a log or an error text.
//!
//! When the own account is an administrator but its stored token lacks the admin scope, the run
//! is "elevated" for its duration only: either with the user's Forgejo/Gitea password (and
//! one-time code), from which a short-lived admin token is issued and deleted again right after
//! the run, also when it fails; or with an admin token the user pasted for this run. Password,
//! code and either token live in memory for this one command only ([`Secret`], overwritten when
//! dropped) and never reach the system store, a log, an error text or the frontend.

use crate::accounts::{Accounts, map_forge};
use crate::commands::AppState;
use crate::error::CmdError;
use crate::worker_account::{WorkerOverview, choose_worker, host_people, host_repos};
use gitoodo_core::forge::ForgeError;
use gitoodo_core::forge::http::Secret;
use gitoodo_core::forge::worker_setup::{
    self, ElevationError, LoginState, PasswordSignIn, Provisioner, RepoResult, RepoStatus,
    Unavailable,
};
use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::acting::host_key;
use gitoodo_core::store::AccountConfig;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, State};

/// What the automatic setup would do on one forge host; nothing is written yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatePlan {
    pub host: String,
    pub kind: ForgeKind,
    /// Login of the own account whose token does the setup.
    pub admin: String,
    /// Gitoodo's id of that account (to renew its token).
    pub admin_id: String,
    /// `None`: the worker account can be created automatically.
    pub unavailable: Option<Unavailable>,
    /// Suggested login of the worker account.
    pub login: String,
    /// Suggested e-mail (a plus address of the own one), `None` when there is no safe default.
    pub email: Option<String>,
    /// The repositories the worker account gets write access to.
    pub repos: Vec<String>,
    /// The scopes of the worker's token.
    pub scopes: Vec<&'static str>,
}

/// The chosen login, read from the forge without writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreateReview {
    pub login: LoginState,
    /// An account with this login is connected in Gitoodo already; the token step reuses it.
    pub connected: bool,
}

/// One step of the automatic setup, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CreateStep {
    /// Create the account (or resume the one Gitoodo created).
    User,
    /// Write access to every repository.
    Access,
    /// Create the token, store it in the system store and make the account the host's worker.
    Token,
    /// Allow merging where branch protection restricts it.
    Merge,
}

/// The steps in the order a run takes them: the token last, so the account works once chosen.
const ORDER: [CreateStep; 4] = [
    CreateStep::User,
    CreateStep::Access,
    CreateStep::Merge,
    CreateStep::Token,
];

/// Result of one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepResult {
    /// Per repository (access and merge steps).
    pub repos: Vec<RepoResult>,
    /// The account was created now (user step).
    pub created: bool,
    /// The new worker overview (token step).
    pub overview: Option<WorkerOverview>,
}

/// Progress of a run, one message per step change.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RunEvent {
    Started {
        step: CreateStep,
    },
    Finished {
        step: CreateStep,
        result: StepResult,
    },
    Failed {
        step: CreateStep,
        error: CmdError,
    },
}

/// End of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunEnd {
    /// Every step finished; `false` when one failed (named by its `Failed` event or by a failed
    /// repository in its result).
    pub complete: bool,
    /// Name of the temporary admin token when it could not be deleted (the user deletes it).
    pub token_left: Option<String>,
    /// The new worker overview once the token step finished (also sent with its event; here
    /// too, so the end does not depend on the order the webview delivers messages in).
    pub overview: Option<WorkerOverview>,
}

/// One-time admin rights for a run whose stored token lacks the admin scope. No `Debug`: it
/// holds a password or a token.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Elevation {
    /// The user's Forgejo/Gitea password (and one-time code) for a short-lived admin token.
    Password {
        password: String,
        otp: Option<String>,
    },
    /// An admin token the user created and pasted for this run; used once, never stored.
    Token { token: String },
}

/// Result of [`grant_worker_access`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrantResult {
    pub repos: Vec<RepoResult>,
}

fn setup_error(reason: &'static str, message: &str) -> CmdError {
    CmdError::WorkerSetup {
        reason,
        message: message.to_owned(),
    }
}

/// A forge failure of the setup with the forge's own reason (scrubbed of credentials).
fn forge_error(err: &ForgeError) -> CmdError {
    let reason = match err {
        ForgeError::Unauthorized => "token_rejected",
        ForgeError::Forbidden { .. } => "forbidden",
        ForgeError::Unreachable | ForgeError::Tls | ForgeError::Redirected => "unreachable",
        _ => "forge",
    };
    setup_error(reason, &err.to_string())
}

/// The own account on `host` that does the setup: the first with activated repos, else the first.
fn admin_account(state: &AppState, host: &str) -> Result<AccountConfig, CmdError> {
    let all = state.snapshot().accounts;
    let config = crate::labels::orchestration(state)?;
    let mut people: Vec<AccountConfig> = all
        .into_iter()
        .filter(|a| host_key(&a.base_url) == host_key(host) && !config.worker_only(&a.id))
        .collect();
    people.sort_by_key(|a| !config.repos.iter().any(|r| r.account_id == a.id));
    people.into_iter().next().ok_or(CmdError::UnknownAccount)
}

fn provisioner(accounts: &Accounts, account: &AccountConfig) -> Result<Provisioner, CmdError> {
    let token = accounts.token(account).map_err(CmdError::Keychain)?;
    Provisioner::new(account.kind, &account.base_url, token.expose()).map_err(map_forge)
}

fn check_input(login: &str, email: &str) -> Result<(), CmdError> {
    if !worker_setup::valid_login(login) {
        return Err(setup_error("invalid_login", "the login is not valid"));
    }
    if !worker_setup::valid_email(email) {
        return Err(setup_error(
            "invalid_email",
            "the e-mail address is not valid",
        ));
    }
    Ok(())
}

async fn repo_names(
    accounts: &Accounts,
    state: &AppState,
    admin: &AccountConfig,
) -> Result<Vec<String>, CmdError> {
    let people = host_people(state, admin.kind, &admin.base_url, None)?;
    let mut names: Vec<String> = Vec::new();
    for (_, name) in host_repos(accounts, state, &people).await? {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    Ok(names)
}

/// What the automatic setup would do on `host`, and whether the own account may. Reads only.
#[tauri::command]
pub async fn worker_create_plan(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    host: String,
) -> Result<CreatePlan, CmdError> {
    let admin = admin_account(&state, &host)?;
    let probe = provisioner(&accounts, &admin)?
        .probe()
        .await
        .map_err(|e| forge_error(&e))?;
    // With a missing admin scope the run is elevated, so the plan names the repos all the same.
    let repos = if matches!(probe.unavailable, None | Some(Unavailable::NoAdminScope)) {
        repo_names(&accounts, &state, &admin).await?
    } else {
        Vec::new()
    };
    Ok(CreatePlan {
        host: host_key(&admin.base_url),
        kind: admin.kind,
        login: worker_setup::DEFAULT_LOGIN.to_owned(),
        email: worker_setup::default_email(probe.email.as_deref()),
        admin: probe.login,
        admin_id: admin.id.clone(),
        unavailable: probe.unavailable,
        repos,
        scopes: worker_setup::worker_token_scopes(admin.kind),
    })
}

/// Checks the chosen login and e-mail and who holds the login. Reads only.
#[tauri::command]
pub async fn worker_create_review(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    host: String,
    login: String,
    email: String,
) -> Result<CreateReview, CmdError> {
    let (login, email) = (login.trim(), email.trim());
    check_input(login, email)?;
    let admin = admin_account(&state, &host)?;
    let held = provisioner(&accounts, &admin)?
        .login_state(login)
        .await
        .map_err(|e| forge_error(&e))?;
    let connected = connected_worker(&state, &admin, login).is_some();
    Ok(CreateReview {
        login: held,
        connected,
    })
}

/// An account with `login` on the admin's host already stored in Gitoodo.
fn connected_worker(state: &AppState, admin: &AccountConfig, login: &str) -> Option<AccountConfig> {
    state.snapshot().accounts.into_iter().find(|a| {
        a.kind == admin.kind
            && host_key(&a.base_url) == host_key(&admin.base_url)
            && a.login.eq_ignore_ascii_case(login)
    })
}

fn count(results: &[RepoResult], status: RepoStatus) -> usize {
    results.iter().filter(|r| r.status == status).count()
}

/// What one run works with: the admin account, the worker's login and e-mail, the stored label.
struct RunContext<'a> {
    app: &'a AppHandle,
    accounts: &'a Accounts,
    state: &'a AppState,
    admin: &'a AccountConfig,
    host: &'a str,
    login: &'a str,
    email: &'a str,
    label: Option<&'a str>,
}

/// Runs one step with `prov` (the admin's own or a temporary admin token).
async fn run_step(
    ctx: &RunContext<'_>,
    prov: &Provisioner,
    step: CreateStep,
) -> Result<StepResult, CmdError> {
    let RunContext {
        app,
        accounts,
        state,
        admin,
        host,
        login,
        email,
        label,
    } = *ctx;
    let mut result = StepResult {
        repos: Vec::new(),
        created: false,
        overview: None,
    };
    match step {
        CreateStep::User => {
            if prov.login_state(login).await.map_err(|e| forge_error(&e))? == LoginState::Taken {
                return Err(setup_error(
                    "login_taken",
                    "the login belongs to an account Gitoodo did not create",
                ));
            }
            result.created = prov
                .ensure_user(login, email)
                .await
                .map_err(|e| forge_error(&e))?;
        }
        CreateStep::Access => {
            let repos = repo_names(accounts, state, admin).await?;
            result.repos = prov.grant_all(&repos, login).await;
        }
        CreateStep::Token => {
            let worker = match connected_worker(state, admin, login) {
                Some(existing) => existing,
                None => {
                    let name = format!("gitoodo-{}", gitoodo_core::hygiene::now_secs());
                    let token = prov
                        .create_token(login, &name)
                        .await
                        .map_err(|e| forge_error(&e))?;
                    // Same path as the token wizard: checked, then into the system store only.
                    let added = accounts
                        .add(state, admin.kind, label, &admin.base_url, token.expose())
                        .await?;
                    crate::token_permissions::record(
                        app,
                        &added.account.id,
                        added.account.kind,
                        &added.check.missing_scopes,
                    );
                    crate::service_access::spawn_grant(
                        accounts.secrets(),
                        vec![added.account.id.clone()],
                    );
                    added.account
                }
            };
            result.overview = Some(choose_worker(app, state, host, Some(&worker.id))?);
        }
        CreateStep::Merge => {
            let repos = repo_names(accounts, state, admin).await?;
            result.repos = prov.allow_merge_all(&repos, login).await;
        }
    }
    tracing::info!(
        event = "worker_create_step",
        host = gitoodo_core::logging::host_of(&admin.base_url),
        forge = admin.kind.log_name(),
        step = ?step,
        created = result.created,
        done = count(&result.repos, RepoStatus::Done),
        failed = count(&result.repos, RepoStatus::Failed),
        manual = count(&result.repos, RepoStatus::Manual),
        "worker account setup step"
    );
    Ok(result)
}

/// Runs the steps from `from` on, in order, reporting each; stops at the first that fails.
/// `token_left` is filled in by the caller.
async fn run_steps(
    ctx: &RunContext<'_>,
    prov: &Provisioner,
    from: CreateStep,
    progress: &Channel<RunEvent>,
) -> RunEnd {
    let mut end = RunEnd {
        complete: false,
        token_left: None,
        overview: None,
    };
    let start = ORDER.iter().position(|s| *s == from).unwrap_or(0);
    for step in ORDER.iter().skip(start).copied() {
        progress.send(RunEvent::Started { step }).ok();
        match run_step(ctx, prov, step).await {
            Ok(result) => {
                let failed = result.repos.iter().any(|r| r.status == RepoStatus::Failed);
                if result.overview.is_some() {
                    end.overview.clone_from(&result.overview);
                }
                progress.send(RunEvent::Finished { step, result }).ok();
                if failed {
                    return end;
                }
            }
            Err(error) => {
                progress.send(RunEvent::Failed { step, error }).ok();
                return end;
            }
        }
    }
    end.complete = true;
    end
}

/// A refused one-time elevation in the setup's words; never contains the password or code.
fn elevation_error(err: &ElevationError) -> CmdError {
    let reason = match err {
        ElevationError::OtpRequired => "otp_required",
        ElevationError::OtpInvalid => "otp_invalid",
        ElevationError::WrongPassword => "wrong_password",
        ElevationError::PasswordBlocked => "password_blocked",
        ElevationError::Forge(forge) => return forge_error(forge),
    };
    setup_error(reason, &err.to_string())
}

/// Runs the automatic setup on `host` for the worker `login` with `email` from step `from` on,
/// reporting every step through `on_progress`; every step may be run again. `label` names the
/// stored account (translated by the frontend). `elevation` lends one-time admin rights when the
/// stored token lacks them; the temporary token it creates is deleted before this returns.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn worker_create_run(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    host: String,
    login: String,
    email: String,
    from: CreateStep,
    label: Option<String>,
    elevation: Option<Elevation>,
    on_progress: Channel<RunEvent>,
) -> Result<RunEnd, CmdError> {
    let (login, email) = (login.trim(), email.trim());
    check_input(login, email)?;
    let admin = admin_account(&state, &host)?;
    let ctx = RunContext {
        app: &app,
        accounts: &accounts,
        state: &state,
        admin: &admin,
        host: &host,
        login,
        email,
        label: label.as_deref(),
    };
    match elevation {
        None => {
            let prov = provisioner(&accounts, &admin)?;
            Ok(run_steps(&ctx, &prov, from, &on_progress).await)
        }
        Some(Elevation::Token { token }) => {
            let token = Secret::new(token);
            let prov =
                Provisioner::new(admin.kind, &admin.base_url, token.expose()).map_err(map_forge)?;
            // A pasted token must itself be allowed to create accounts.
            let probe = prov.probe().await.map_err(|e| forge_error(&e))?;
            if probe.unavailable.is_some() {
                return Err(setup_error(
                    "token_not_admin",
                    "the pasted token has no admin rights",
                ));
            }
            tracing::info!(
                event = "worker_create_elevated",
                via = "token",
                "one-time admin token"
            );
            Ok(run_steps(&ctx, &prov, from, &on_progress).await)
        }
        Some(Elevation::Password { password, otp }) => {
            if admin.kind != ForgeKind::Gitea {
                return Err(setup_error(
                    "password_blocked",
                    "a password confirms admin rights only on Forgejo/Gitea",
                ));
            }
            let sign_in = PasswordSignIn::new(
                &admin.base_url,
                &admin.login,
                Secret::new(password),
                otp.map(Secret::new),
            );
            let name = format!("gitoodo-setup-{}", gitoodo_core::hygiene::now_secs());
            let done = sign_in
                .with_temporary_token(&name, |token| {
                    let (ctx, on_progress, admin) = (&ctx, &on_progress, &admin);
                    async move {
                        let prov = Provisioner::new(admin.kind, &admin.base_url, token.expose())
                            .map_err(map_forge)?;
                        Ok::<RunEnd, CmdError>(run_steps(ctx, &prov, from, on_progress).await)
                    }
                })
                .await
                .map_err(|e| elevation_error(&e))?;
            tracing::info!(
                event = "worker_create_elevated",
                via = "password",
                deleted = done.left.is_none(),
                "temporary admin token"
            );
            Ok(RunEnd {
                token_left: done.left,
                ..done.value?
            })
        }
    }
}

/// Gives the connected worker `account` write access to every repository of its host from the
/// user's own account(s), and on GitHub accepts the invitations with the worker's token. Needs the
/// own account to administer the repositories; each repository reports its own outcome. With
/// `repo` (`owner/name`) only that repository: the way out when the worker cannot reach a
/// repository created after its setup (the repo's poll names the missing access).
#[tauri::command]
pub async fn grant_worker_access(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: Option<String>,
) -> Result<GrantResult, CmdError> {
    let worker = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let people = host_people(&state, worker.kind, &worker.base_url, Some(&worker.id))?;
    let repos = only_repo(
        host_repos(&accounts, &state, &people).await?,
        repo.as_deref(),
    );
    if let Some(name) = repo.as_deref() {
        // One repository: the same path as switching the autopilot on there, which checks the
        // admin right first and names its absence instead of letting the forge refuse.
        let mut out = Vec::new();
        if let Some((id, full)) = repos.first()
            && let Some(person) = people.iter().find(|p| p.id == *id)
        {
            let access =
                crate::repo_prepare::worker_access(&accounts, &state, person, &worker, full)
                    .await?;
            out.push(crate::repo_prepare::as_result(name, &access));
        }
        return Ok(GrantResult { repos: out });
    }
    let mut out: Vec<RepoResult> = Vec::new();
    for person in &people {
        let mine: Vec<String> = repos
            .iter()
            .filter(|(id, _)| *id == person.id)
            .map(|(_, name)| name.clone())
            .collect();
        if mine.is_empty() {
            continue;
        }
        out.extend(
            provisioner(&accounts, person)?
                .grant_all(&mine, &worker.login)
                .await,
        );
    }
    if worker.kind == ForgeKind::GitHub {
        accept(&accounts, &worker, &mut out).await?;
    }
    tracing::info!(
        event = "worker_access_granted",
        host = gitoodo_core::logging::host_of(&worker.base_url),
        forge = worker.kind.log_name(),
        done = count(&out, RepoStatus::Done),
        failed = count(&out, RepoStatus::Failed),
        manual = count(&out, RepoStatus::Manual),
        "worker account access"
    );
    Ok(GrantResult { repos: out })
}

/// `repos` (account id, `owner/name`), or only `repo` when one is named (case-insensitive).
fn only_repo(repos: Vec<(String, String)>, repo: Option<&str>) -> Vec<(String, String)> {
    match repo {
        Some(repo) => repos
            .into_iter()
            .filter(|(_, name)| name.eq_ignore_ascii_case(repo))
            .collect(),
        None => repos,
    }
}

/// Accepts the invitations just sent with the worker's token; where that is impossible
/// (fine-grained token) the repository is left for the user to accept.
async fn accept(
    accounts: &Accounts,
    worker: &AccountConfig,
    out: &mut [RepoResult],
) -> Result<(), CmdError> {
    let invited: Vec<String> = out
        .iter()
        .filter(|r| r.status == RepoStatus::Done && r.detail.as_deref() == Some("invited"))
        .map(|r| r.repo.clone())
        .collect();
    if invited.is_empty() {
        return Ok(());
    }
    let token = accounts.token(worker).map_err(CmdError::Keychain)?;
    let accepted =
        match worker_setup::accept_invitations(&worker.base_url, token.expose(), &invited).await {
            Ok(accepted) => accepted,
            Err(err) => {
                tracing::warn!(
                    event = "worker_invitation_accept_failed",
                    error = err.category(),
                    "the worker could not accept its invitations"
                );
                Vec::new()
            }
        };
    for r in out.iter_mut().filter(|r| invited.contains(&r.repo)) {
        if accepted.iter().any(|a| a.eq_ignore_ascii_case(&r.repo)) {
            r.detail = Some("write".to_owned());
        } else {
            r.status = RepoStatus::Manual;
            r.detail = Some("accept_invitation".to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_errors_keep_the_forge_reason_but_no_credential() {
        let err = forge_error(&ForgeError::Rejected {
            status: 422,
            message: "email already in use".into(),
        });
        let wire = serde_json::to_value(&err).unwrap();
        assert_eq!(wire["kind"], "worker_setup");
        assert_eq!(wire["reason"], "forge");
        assert!(wire["message"].as_str().unwrap().contains("email already"));
        let wire = serde_json::to_value(forge_error(&ForgeError::Forbidden {
            missing_scope: Some("write:admin".into()),
        }))
        .unwrap();
        assert_eq!(wire["reason"], "forbidden");
    }

    #[test]
    fn a_named_repo_limits_the_grant_to_that_repo() {
        let all = vec![
            ("me".to_owned(), "o/Market".to_owned()),
            ("me".to_owned(), "o/other".to_owned()),
        ];
        assert_eq!(
            only_repo(all.clone(), Some("o/market")),
            [("me".to_owned(), "o/Market".to_owned())]
        );
        assert_eq!(only_repo(all.clone(), None), all);
        assert!(only_repo(all, Some("o/gone")).is_empty());
    }

    #[test]
    fn invalid_input_is_refused_before_any_call() {
        assert!(check_input("alice-gitoodo", "a+gitoodo@example.org").is_ok());
        let wire = serde_json::to_value(check_input("-x", "a@example.org").unwrap_err()).unwrap();
        assert_eq!(wire["reason"], "invalid_login");
        let wire = serde_json::to_value(check_input("x", "nope").unwrap_err()).unwrap();
        assert_eq!(wire["reason"], "invalid_email");
    }

    #[test]
    fn elevation_errors_name_the_reason_without_the_secret() {
        for (err, reason) in [
            (ElevationError::OtpRequired, "otp_required"),
            (ElevationError::OtpInvalid, "otp_invalid"),
            (ElevationError::WrongPassword, "wrong_password"),
            (ElevationError::PasswordBlocked, "password_blocked"),
        ] {
            let wire = serde_json::to_value(elevation_error(&err)).unwrap();
            assert_eq!(wire["reason"], reason);
        }
        let wire = serde_json::to_value(elevation_error(&ElevationError::Forge(
            ForgeError::Unreachable,
        )))
        .unwrap();
        assert_eq!(wire["reason"], "unreachable");
    }

    #[test]
    fn elevation_travels_tagged_and_runs_start_anywhere() {
        let e: Elevation = serde_json::from_value(serde_json::json!({
            "kind": "password", "password": "pw", "otp": null
        }))
        .unwrap();
        assert!(matches!(e, Elevation::Password { otp: None, .. }));
        let e: Elevation =
            serde_json::from_value(serde_json::json!({"kind": "token", "token": "t"})).unwrap();
        assert!(matches!(e, Elevation::Token { .. }));
        assert_eq!(ORDER.last(), Some(&CreateStep::Token));
        let wire = serde_json::to_value(RunEvent::Started {
            step: CreateStep::Access,
        })
        .unwrap();
        assert_eq!(
            wire,
            serde_json::json!({"event": "started", "step": "access"})
        );
    }

    #[test]
    fn steps_travel_as_snake_case() {
        let step: CreateStep = serde_json::from_value(serde_json::json!("merge")).unwrap();
        assert_eq!(step, CreateStep::Merge);
    }
}
