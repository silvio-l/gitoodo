//! Release planning from the app (spec 10, release management rules 2 and 6): create releases,
//! put issues into a release, move them between releases or take them out, close a finished
//! release, remove an unwanted one (#1476), and choose the release the autopilot works on (#1442). The app writes with the account's own token
//! like the label dialog, through the write log (`activity/forge-writes.jsonl`); afterwards the
//! classifier is asked to poll, so the release view and the board catch up without waiting for
//! the next interval. Nothing here creates a release unasked: only [`release_create`] (a dialog
//! the person confirmed) and [`release_cut`] with a `next` the person ticked do.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::audit::AuditedAdapter;
use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::acting;
use gitoodo_core::orchestration::config::{Config, ReleaseFocus};
use gitoodo_core::orchestration::release::{self, Created, CutOutcome, Destination, Trigger};
use gitoodo_core::orchestration::release_edit;
use gitoodo_core::orchestration::release_remove::{self, Preview, Progress, Removal, Request};
use std::path::PathBuf;
use tauri::State;
use tauri::ipc::Channel;

/// The classifier's read model still shows the old scope until its next poll; ask for one now.
/// A classifier that is not running needs none.
async fn repoll(hub: &SyncHub, account: &str) {
    hub.changed(account).await;
}

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// The logins whose split parts count as dependencies of their parent when issues go into a
/// release (#2061): the user's and the worker accounts of the forge host of `account`, current
/// and earlier.
fn part_writers(state: &AppState, config: &Config, account: &str) -> Vec<String> {
    let connected = state.snapshot().accounts;
    connected
        .iter()
        .find(|a| a.id == account)
        .map(|own| acting::own_and_worker_logins(config, &connected, own))
        .unwrap_or_default()
}

/// The account's adapter with every write in the write log, `reason` naming the app action.
fn audited(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    reason: &str,
) -> Result<Box<dyn ForgeAdapter>, CmdError> {
    let adapter = adapter_of(accounts, state, account)?;
    Ok(Box::new(AuditedAdapter::new(adapter, state_dir()?, reason)))
}

/// The forge kind of `account`.
fn kind_of(state: &AppState, account: &str) -> Result<ForgeKind, CmdError> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.kind)
        .ok_or(CmdError::UnknownAccount)
}

/// Puts the issues `numbers` of `repo` into the next release (`include`) or takes them out.
/// Writes only `release:next` (the configured name); legacy names are read and removed, never
/// written. Returns the issues that changed.
#[tauri::command]
pub async fn release_membership(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    numbers: Vec<u64>,
    include: bool,
) -> Result<Vec<u64>, CmdError> {
    let config = orchestration(&state)?;
    let adapter = audited(&accounts, &state, &account, "app: release membership")?;
    let writers = part_writers(&state, &config, &account);
    let changed = release::set_membership(
        adapter.as_ref(),
        &config.profile,
        &repo,
        &numbers,
        include,
        &writers,
        &config.version_config(&account, &repo).tag_prefix,
    )
    .await?;
    if !changed.is_empty() {
        repoll(&hub, &account).await;
    }
    Ok(changed)
}

/// Closes the finished release of `repo`: `release:next` leaves the closed issues, the milestone
/// is closed when `close_milestone` is set, and `next` (only when the person ticked "create the
/// next release") names the next release. This is the label-only completion; a release with a
/// version runs its steps (`release_run`).
#[tauri::command]
pub async fn release_cut(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    close_milestone: bool,
    next: Option<String>,
) -> Result<CutOutcome, CmdError> {
    let config = orchestration(&state)?;
    let prefix = config.version_config(&account, &repo).tag_prefix;
    let adapter = audited(&accounts, &state, &account, "app: release cut")?;
    let outcome = release::cut(
        adapter.as_ref(),
        &config.profile,
        &repo,
        &prefix,
        close_milestone,
        next.as_deref(),
    )
    .await?;
    repoll(&hub, &account).await;
    Ok(outcome)
}

/// Creates the release `title` of `repo` (an open milestone named with a version). When it is
/// the next release, the `release:next` issues move into it and lose the label. Other open
/// releases and sprints never stand in the way. `trigger` names the dialog the person confirmed
/// (`next_dialog` or `new_dialog`) for the log.
#[tauri::command]
pub async fn release_create(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    title: String,
    trigger: Trigger,
) -> Result<Created, CmdError> {
    if !matches!(trigger, Trigger::NextDialog | Trigger::NewDialog) {
        return Err(CmdError::InvalidAnswer(
            "a release is created from its dialog".into(),
        ));
    }
    let config = orchestration(&state)?;
    let adapter = audited(&accounts, &state, &account, "app: release create")?;
    let created = release::create_release(
        adapter.as_ref(),
        &config.profile,
        &repo,
        &title,
        trigger,
        &config.version_config(&account, &repo).tag_prefix,
    )
    .await?;
    repoll(&hub, &account).await;
    Ok(created)
}

/// Puts the issues `numbers` of `repo` into the release `to`, moves them between releases or
/// takes them out of every release. Returns the issues that changed.
#[tauri::command]
pub async fn release_assign(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    numbers: Vec<u64>,
    to: Destination,
) -> Result<Vec<u64>, CmdError> {
    let config = orchestration(&state)?;
    let adapter = audited(&accounts, &state, &account, "app: release assign")?;
    let writers = part_writers(&state, &config, &account);
    let changed = release::assign(
        adapter.as_ref(),
        &config.profile,
        &repo,
        &numbers,
        to,
        &writers,
        &config.version_config(&account, &repo).tag_prefix,
    )
    .await?;
    if !changed.is_empty() {
        repoll(&hub, &account).await;
    }
    Ok(changed)
}

/// What removing the release `milestone` of `repo` would do ("Release entfernen …"): its open
/// and closed issues, the other releases, refusals and a tag that can go with it. Only reads.
#[tauri::command]
pub async fn release_remove_preview(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    milestone: u64,
) -> Result<Preview, CmdError> {
    let kind = kind_of(&state, &account)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let dir = state_dir()?;
    let version = orchestration(&state)?.version_config(&account, &repo);
    Ok(release_remove::preview(
        adapter.as_ref(),
        kind,
        &version.tag_prefix,
        &dir,
        &account,
        &repo,
        milestone,
    )
    .await?)
}

/// Removes the release of `repo` as the person chose in the dialog: open issues move, the
/// milestone is deleted or closed, an own unpublished tag goes when asked.
/// Each step arrives at `on_progress` (#1512), so the row shows how far it is.
#[tauri::command]
pub async fn release_remove(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    request: Request,
    on_progress: Channel<Progress>,
) -> Result<Removal, CmdError> {
    let config = orchestration(&state)?;
    let version = config.version_config(&account, &repo);
    let kind = kind_of(&state, &account)?;
    let adapter = audited(&accounts, &state, &account, "app: release remove")?;
    let dir = state_dir()?;
    let removal = release_remove::remove(
        adapter.as_ref(),
        kind,
        &version.tag_prefix,
        &config.profile,
        &dir,
        &account,
        &repo,
        request,
        &|step| {
            on_progress.send(step).ok();
        },
    )
    .await?;
    if matches!(removal, Removal::Done(_)) {
        repoll(&hub, &account).await;
    }
    Ok(removal)
}

/// The release `milestone` of `repo` as "Bearbeiten …" starts from (#1499): version, due date,
/// description, and what the forge allows. Only reads; `None` when it is gone.
#[tauri::command]
pub async fn release_edit_view(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    milestone: u64,
) -> Result<Option<release_edit::View>, CmdError> {
    let kind = kind_of(&state, &account)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let dir = state_dir()?;
    Ok(release_edit::view(adapter.as_ref(), kind, &dir, &account, &repo, milestone).await?)
}

/// Saves what the person changed about a release (#1499): refused or asked to confirm before
/// anything is written, else one edit of the milestone through the write log.
#[tauri::command]
pub async fn release_edit(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    request: release_edit::Request,
) -> Result<release_edit::Edited, CmdError> {
    let version = orchestration(&state)?.version_config(&account, &repo);
    let kind = kind_of(&state, &account)?;
    let adapter = audited(&accounts, &state, &account, "app: release edit")?;
    let dir = state_dir()?;
    let edited = release_edit::edit(
        adapter.as_ref(),
        kind,
        &version,
        &dir,
        &account,
        &repo,
        &request,
    )
    .await?;
    if matches!(edited, release_edit::Edited::Done(_)) {
        repoll(&hub, &account).await;
    }
    Ok(edited)
}

/// Stores which release the autopilot of `repo` works on (#1442): `{"kind":"next"}`,
/// `{"kind":"release","id":n,"title":"v1.5.0"}` or `{"kind":"all"}`. Only new worker starts follow
/// it; triage, the resolver and running work go on. The classifier reads it on its next poll,
/// which is asked for at once.
#[tauri::command]
pub async fn set_release_focus(
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    focus: ReleaseFocus,
) -> Result<ReleaseFocus, CmdError> {
    let stored = {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        config.set_release_focus(&account, &repo, focus);
        config.save(state.dir()).map_err(CmdError::Store)?;
        config.release_focus(&account, &repo)
    };
    // The showcase's read model is no classifier's: it reads the focus from here (#1552).
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        show.set_focus(&repo, stored.clone());
    }
    let (kind, release) = match &stored {
        ReleaseFocus::Next => ("next", ""),
        ReleaseFocus::Release { title, .. } => ("release", title.as_str()),
        ReleaseFocus::All => ("all", ""),
    };
    tracing::info!(event = "release_focus_set", repo = %repo, focus = kind, release, "release focus set");
    repoll(&hub, &account).await;
    Ok(stored)
}

/// Lets exactly the issues `numbers` of `repo` start without a release while the release focus
/// holds (`docs/orchestrator/release.md`, "Release focus"); the focus stays for every other one.
#[tauri::command]
pub async fn release_focus_admit(
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    numbers: Vec<u64>,
) -> Result<(), CmdError> {
    {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        config.admit_release_focus(&account, &repo, &numbers);
        config.save(state.dir()).map_err(CmdError::Store)?;
    }
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        show.admit(&repo, &numbers);
    }
    tracing::info!(event = "release_focus_admitted", repo = %repo, issues = ?numbers, "issues start without a release");
    repoll(&hub, &account).await;
    Ok(())
}

/// Stores whether the autopilot of `repo` may take ready issues in no release while nothing in
/// its release focus can start (`docs/orchestrator/release.md`, "Release focus"); off by
/// default. Never an issue of another release. Returns the stored value.
#[tauri::command]
pub async fn set_release_focus_overflow(
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    allowed: bool,
) -> Result<bool, CmdError> {
    let stored = {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        config.set_release_focus_overflow(&account, &repo, allowed);
        config.save(state.dir()).map_err(CmdError::Store)?;
        config.release_focus_overflow(&account, &repo)
    };
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        show.set_overflow(&repo, stored);
    }
    tracing::info!(event = "release_focus_overflow_set", repo = %repo, allowed = stored, "release focus overflow set");
    repoll(&hub, &account).await;
    Ok(stored)
}
