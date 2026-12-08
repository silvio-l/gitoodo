//! A remote machine as CI runner (Settings → Machines): preview, install on explicit
//! confirmation, status and removal. The work is `gitoodo_core::ci_runner` (the same code as
//! `gitoodo host runner`); the app keeps the result in the machine's entry and names every
//! failure with a stable `reason`. The forge token stays in the app: it is read here and handed
//! to the core, which asks the forge for a registration token and sends that to the machine on
//! the ssh session's standard input.

use gitoodo_core::ci_runner::{
    self, CiRunnerConfig, CiRunnerError, CiRunnerPlan, CiRunnerStatus, Forge, Installed,
};
use gitoodo_core::forge::runner_api::{RunnerApi, RunnerScope};
use gitoodo_core::orchestration::config::HostConfig;
use gitoodo_core::satellite_host::Tools;
use gitoodo_core::store::AccountConfig;
use tauri::State;

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::hosts::{ensure_supported, error};
use crate::labels::{CONFIG_WRITE, orchestration};

impl From<CiRunnerError> for CmdError {
    fn from(err: CiRunnerError) -> Self {
        error(err.kind.as_str(), err.message)
    }
}

fn host_of(state: &AppState, name: &str) -> Result<HostConfig, CmdError> {
    orchestration(state)?
        .hosts
        .into_iter()
        .find(|h| h.name == name)
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))
}

/// The account and a runner API with its token.
fn api_of(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
) -> Result<(AccountConfig, RunnerApi), CmdError> {
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let token = accounts.token(&found).map_err(CmdError::ForgeFailure)?;
    let api = RunnerApi::new(found.kind, &found.base_url, token.expose())
        .map_err(|e| CmdError::ForgeFailure(e.to_string()))?;
    Ok((found, api))
}

/// Keeps `runner` as the machine's CI runner, under the configuration lock.
fn save(state: &AppState, name: &str, runner: Option<CiRunnerConfig>) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    let host = config
        .hosts
        .iter_mut()
        .find(|h| h.name == name)
        .ok_or_else(|| error("unknown_host", format!("unknown host {name}")))?;
    host.ci_runner = runner;
    config.save(state.dir()).map_err(CmdError::Store)
}

/// The preview; changes nothing on the machine or at the forge.
#[tauri::command]
pub async fn host_ci_runner_plan(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    name: String,
    account: String,
    scope: RunnerScope,
) -> Result<CiRunnerPlan, CmdError> {
    ensure_supported()?;
    let host = host_of(&state, &name)?;
    let (found, api) = api_of(&accounts, &state, &account)?;
    let forge = Forge {
        account: &found.id,
        kind: found.kind,
        base_url: &found.base_url,
        api: &api,
    };
    let (plan, _) = ci_runner::plan(&Tools::from_env(), &host, &forge, &scope).await?;
    Ok(plan)
}

/// Installs and registers the runner the user confirmed; `sha256` is the checksum of the
/// preview they saw (a changed plan is refused).
#[tauri::command]
pub async fn host_ci_runner_install(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    name: String,
    account: String,
    scope: RunnerScope,
    sha256: String,
) -> Result<Installed, CmdError> {
    ensure_supported()?;
    let host = host_of(&state, &name)?;
    let (found, api) = api_of(&accounts, &state, &account)?;
    let forge = Forge {
        account: &found.id,
        kind: found.kind,
        base_url: &found.base_url,
        api: &api,
    };
    let done = ci_runner::install(&Tools::from_env(), &host, &forge, &scope, &sha256).await?;
    save(&state, &name, Some(done.config.clone()))?;
    Ok(done)
}

/// The runner's state on the machine and at the forge.
#[tauri::command]
pub async fn host_ci_runner_status(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    name: String,
) -> Result<CiRunnerStatus, CmdError> {
    ensure_supported()?;
    let host = host_of(&state, &name)?;
    let account = host
        .ci_runner
        .as_ref()
        .map(|c| c.account.clone())
        .unwrap_or_default();
    // Without its account the machine side still answers.
    let api = api_of(&accounts, &state, &account).ok();
    let base = api
        .as_ref()
        .map_or_else(String::new, |(a, _)| a.base_url.clone());
    Ok(ci_runner::status(
        &Tools::from_env(),
        &host,
        &base,
        api.as_ref().map(|(_, api)| api),
    )
    .await?)
}

/// Stops the service, deletes the files, unregisters the runner at the forge and only then
/// drops it from the machine's entry.
#[tauri::command]
pub async fn host_ci_runner_remove(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    name: String,
) -> Result<(), CmdError> {
    ensure_supported()?;
    let host = host_of(&state, &name)?;
    let Some(runner) = &host.ci_runner else {
        return Ok(());
    };
    let (found, api) = api_of(&accounts, &state, &runner.account)?;
    let forge = Forge {
        account: &found.id,
        kind: found.kind,
        base_url: &found.base_url,
        api: &api,
    };
    ci_runner::remove(&Tools::from_env(), &host, &forge).await?;
    save(&state, &name, None)
}
