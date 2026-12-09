//! Human control over the orchestrator (#568): the emergency stop (`halted` in
//! `orchestration.json`, `gitoodo_core::orchestration::halt`) and its start mode, holding or vetoing the
//! merge of a pull request, the activity log of every forge write and the alerts that become
//! desktop notifications. State lives in files of the shared state folder (`gitoodo_core::control`,
//! `forge_log`, `alerts`), so the switches work whether or not the dispatcher is running; the
//! classifier and the dispatcher read them on every pass.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::CONFIG_WRITE;
use crate::notify_target::NotifyTarget;
use crate::sync::SyncHub;
use gitoodo_core::alerts::{self, Alert, AlertKind};
use gitoodo_core::control::{self, ControlState, MergeGate};
use gitoodo_core::forge_log::{self, WriteRecord};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::halt;
use gitoodo_core::sync::QuestionEntry;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Emitted with the new [`ControlState`] whenever the switches change.
pub const EVENT_CONTROL_CHANGED: &str = "control-changed";

/// Most entries one read of the activity log returns.
const MAX_LOG_ENTRIES: usize = 500;

/// Seconds between two looks at the alert queue.
const ALERT_POLL_SECS: u64 = 5;

fn state_dir() -> Result<PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// The configuration folder (`orchestration.json`) of the running app.
fn config_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.try_state::<AppState>().map(|s| s.dir().to_path_buf())
}

/// Whether all orchestration is halted (the emergency stop, or the older pause); a missing
/// folder or an unreadable config reads as the control file alone.
pub fn is_paused<R: Runtime>(app: &AppHandle<R>) -> bool {
    let Ok(state_dir) = state_dir() else {
        return false;
    };
    match config_dir(app).map(|dir| Config::load(&dir)) {
        Some(Ok(config)) => halt::is_halted(&config, &state_dir),
        _ => ControlState::load(&state_dir).paused,
    }
}

/// The switches as the window sees them: `paused` is the emergency stop.
#[derive(Debug, Clone, Serialize)]
pub struct ControlView {
    pub paused: bool,
    pub held: std::collections::BTreeSet<String>,
    pub vetoed: std::collections::BTreeSet<String>,
    /// Workers over all hosts, for the bulk activation question.
    pub max_workers: u32,
}

fn view<R: Runtime>(app: &AppHandle<R>) -> Result<ControlView, CmdError> {
    let state_dir = state_dir()?;
    let control = ControlState::load(&state_dir);
    let config = config_dir(app)
        .and_then(|dir| Config::load(&dir).ok())
        .unwrap_or_default();
    Ok(ControlView {
        paused: halt::is_halted(&config, &state_dir),
        held: control.held,
        vetoed: control.vetoed,
        max_workers: config.dispatch.max_workers,
    })
}

fn announce<R: Runtime>(app: &AppHandle<R>) -> Result<ControlView, CmdError> {
    let view = view(app)?;
    app.emit(EVENT_CONTROL_CHANGED, &view).ok();
    crate::tray::apply_texts(app);
    Ok(view)
}

fn change<R: Runtime>(
    app: &AppHandle<R>,
    edit: impl FnOnce(&mut ControlState),
) -> Result<ControlView, CmdError> {
    control::update(&state_dir()?, edit).map_err(|err| CmdError::Store(err.to_string()))?;
    announce(app)
}

/// Prepares the configuration at app launch (before the services are started): the emergency
/// stop keeps the state it had when the app ended (#925).
pub fn apply_on_start(config_dir: &std::path::Path) {
    let Ok(state_dir) = state_dir() else {
        return;
    };
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Err(err) = halt::apply_on_start(config_dir, &state_dir) {
        tracing::warn!(event = "orchestration.start_mode_failed", error = %err, "start mode not applied");
    }
}

/// Halts (`true`) or resumes all orchestration; the answer is the state after the change. The
/// repos keep their own states, so resuming restores them.
pub fn set_paused<R: Runtime>(app: &AppHandle<R>, paused: bool) -> Result<ControlView, CmdError> {
    let dir = config_dir(app).ok_or_else(|| CmdError::Store("no configuration".into()))?;
    {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        halt::set_halted(&dir, &state_dir()?, paused).map_err(CmdError::Store)?;
    }
    announce(app)
}

/// The switches: `{ paused, held: ["account/owner/name#n"], vetoed: [...], max_workers }`.
#[tauri::command]
pub fn control_get<R: Runtime>(app: AppHandle<R>) -> Result<ControlView, CmdError> {
    view(&app)
}

/// Emergency stop (`true`) or resume (`false`): no classifier write, no new assignment, no
/// merge; running workers are stopped and released by the dispatcher.
#[tauri::command]
pub fn control_set_paused<R: Runtime>(
    app: AppHandle<R>,
    paused: bool,
) -> Result<ControlView, CmdError> {
    set_paused(&app, paused)
}

/// Holds (`"held"`), vetoes (`"vetoed"`) or releases (`"open"`) the merge of one pull request.
#[tauri::command]
pub fn control_set_merge_gate<R: Runtime>(
    app: AppHandle<R>,
    account_id: String,
    repo: String,
    number: u64,
    gate: MergeGate,
) -> Result<ControlView, CmdError> {
    let key = control::pull_key(&account_id, &repo, number);
    change(&app, |state| state.set_gate(&key, gate))
}

/// The newest forge writes of the orchestrator, newest first (`max` is capped at 500).
#[tauri::command]
pub fn activity_forge_writes(max: Option<usize>) -> Result<Vec<WriteRecord>, CmdError> {
    let max = max.unwrap_or(100).min(MAX_LOG_ENTRIES);
    Ok(forge_log::read_recent(&state_dir()?, max))
}

/// Alerts with an id above `after` (oldest first), for a UI that wants more than the system
/// notification.
#[tauri::command]
pub fn control_alerts(after: Option<u64>) -> Result<Vec<Alert>, CmdError> {
    Ok(alerts::read_after(&state_dir()?, after.unwrap_or(0)))
}

/// Title of the system notification for one alert, in the UI language.
fn title(texts: &crate::texts::ControlTexts, alert: &Alert) -> String {
    match alert.kind {
        AlertKind::Question => texts.alert_question.clone(),
        AlertKind::Stalled => texts.alert_stalled.clone(),
        AlertKind::MergeFailed => texts.alert_merge_failed.clone(),
        // A wait that became a lasting blockade (#2532) says so in its title.
        AlertKind::HostWait if alert.target.as_ref().is_some_and(|t| t.escalated) => {
            texts.alert_wait_escalated.clone()
        }
        AlertKind::HostWait => texts.alert_host_wait.clone(),
        AlertKind::ConfigInvalid => texts.alert_config_invalid.clone(),
        AlertKind::MachineFault => machine_title(texts, alert),
        AlertKind::CheckoutMissing => texts.alert_checkout_missing.clone(),
    }
}

/// Title of a machine fault (#982): what is wrong on this computer, or which machine it is.
fn machine_title(texts: &crate::texts::ControlTexts, alert: &Alert) -> String {
    use gitoodo_core::orchestration::dispatch::fault::FaultKind;
    match alert.machine.as_ref() {
        Some(m) if !m.local => texts.alert_machine_remote.replace("{host}", &m.host),
        Some(m) => match m.kind {
            FaultKind::AgentMissing => texts.alert_machine_agent.clone(),
            FaultKind::AgentLogin => texts.alert_machine_login.clone(),
            FaultKind::StartFailed
            | FaultKind::NoCheckout
            | FaultKind::Unreachable
            | FaultKind::Outdated => texts.alert_machine_start.clone(),
        },
        None => texts.alert_machine_start.clone(),
    }
}

/// Body of a machine fault (#982): that new workers wait, and the next step.
fn machine_body(texts: &crate::texts::ControlTexts, alert: &Alert) -> String {
    use gitoodo_core::orchestration::dispatch::fault::FaultKind;
    use gitoodo_core::orchestration::dispatch::fault::{CAUSE_LOCAL_GIT_NETWORK, cause_of};
    match alert.machine.as_ref() {
        // The copy failed here first, as git on this computer cannot reach the forge (#2068):
        // the fix is here, not on the worker machine.
        Some(m)
            if !m.local
                && m.kind == FaultKind::NoCheckout
                && cause_of(&alert.message) == Some(CAUSE_LOCAL_GIT_NETWORK) =>
        {
            texts
                .alert_machine_local_git_body
                .replace("{host}", &m.host)
                .replace("{repo}", &alert.repo)
        }
        // The copy of a repository the machine could not make: its git needs forge access.
        Some(m) if !m.local && m.kind == FaultKind::NoCheckout => texts
            .alert_machine_checkout_body
            .replace("{host}", &m.host)
            .replace("{repo}", &alert.repo),
        // Gitoodo updates worker machines by itself (#1181); a notice comes only when that
        // failed again and again, or no build exists for the machine.
        Some(m) if !m.local && m.kind == FaultKind::Outdated => match m.update.as_deref() {
            Some("no_build") => texts.alert_machine_no_build_body.replace("{host}", &m.host),
            reason => {
                let reason = reason.unwrap_or(gitoodo_core::satellite_update::STILL_OUTDATED);
                let said = texts.alert_update_reasons.get(reason).map_or_else(
                    || gitoodo_core::satellite_update::plain(reason).to_owned(),
                    Clone::clone,
                );
                texts
                    .alert_machine_outdated_body
                    .replace("{host}", &m.host)
                    .replace("{reason}", &said)
            }
        },
        Some(m) if !m.local => texts.alert_machine_remote_body.replace("{host}", &m.host),
        Some(m) => match m.kind {
            FaultKind::AgentMissing => texts.alert_machine_agent_body.clone(),
            FaultKind::AgentLogin => texts.alert_machine_login_body.clone(),
            FaultKind::StartFailed
            | FaultKind::NoCheckout
            | FaultKind::Unreachable
            | FaultKind::Outdated => texts.alert_machine_start_body.clone(),
        },
        None => texts.alert_machine_start_body.clone(),
    }
}

/// Longest question line a notification names; the rest is cut with an ellipsis.
const QUESTION_MAX: usize = 120;

/// How long a question's notification waits for its issue to be read again (#939): it comes once
/// the list has the question, at the latest after this.
const QUESTION_WAIT: Duration = Duration::from_secs(5);

/// `template` with the short repository name (`name` of `owner/name`) and the issue number.
fn fill_item(template: &str, repo: &str, number: u64) -> String {
    let repo = repo.rsplit('/').next().unwrap_or(repo);
    template
        .replace("{repo}", repo)
        .replace("{number}", &number.to_string())
}

/// The first line of the newest question card of `entry`, or its title when it has none.
fn question_line(entry: &QuestionEntry) -> String {
    let text = entry
        .blocks
        .last()
        .and_then(|block| block.questions.first())
        .and_then(|q| q.text.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or(&entry.title);
    let text = text.trim();
    if text.chars().count() <= QUESTION_MAX {
        return text.to_owned();
    }
    let cut: String = text.chars().take(QUESTION_MAX - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// Body of a question's notification: the question's first line, else the issue's title, else
/// that the issue waits for an answer.
fn question_body(
    texts: &crate::texts::ControlTexts,
    repo: &str,
    number: u64,
    question: Option<&str>,
) -> String {
    match question.map(str::trim).filter(|q| !q.is_empty()) {
        Some(question) => {
            fill_item(&texts.alert_question_body, repo, number).replace("{question}", question)
        }
        None => fill_item(&texts.alert_question_waiting, repo, number),
    }
}

/// Body of the notification in the UI language: what happened to which item, and what to do
/// where there is something to do (#735, #750, #939). The dispatcher's English log text never
/// shows.
fn body(texts: &crate::texts::ControlTexts, alert: &Alert) -> String {
    use gitoodo_core::host_wait::WaitReason;
    // An unusable orchestration.json names the file and the position (M9).
    if alert.kind == AlertKind::MachineFault {
        return machine_body(texts, alert);
    }
    if alert.kind == AlertKind::CheckoutMissing {
        let repo = alert.repo.rsplit('/').next().unwrap_or(&alert.repo);
        return texts
            .alert_checkout_missing_body
            .replace("{repo}", repo)
            .replace("{files}", &alert.files.join(", "));
    }
    if alert.kind == AlertKind::ConfigInvalid {
        let Some(problem) = alert.config.as_ref() else {
            return texts
                .alert_config_invalid_body
                .replace("{path}", gitoodo_core::orchestration::config::FILE_NAME);
        };
        let path = problem.path.display().to_string();
        return match (problem.line, problem.column) {
            (Some(line), Some(column)) => texts
                .alert_config_invalid_at
                .replace("{path}", &path)
                .replace("{line}", &line.to_string())
                .replace("{column}", &column.to_string()),
            _ => texts.alert_config_invalid_body.replace("{path}", &path),
        };
    }
    let Some(number) = alert.item else {
        return alert.repo.clone();
    };
    let repo = alert.repo.as_str();
    if let Some(block) = alert.block.as_ref() {
        return block_body(texts, repo, number, block);
    }
    let template = match alert.kind {
        AlertKind::Question => return question_body(texts, repo, number, None),
        AlertKind::Stalled => &texts.alert_stalled_body,
        // A refused access is the one merge cause that notifies (`MergeCause::needs_person`);
        // other causes only come from files written before, and name the item.
        AlertKind::MergeFailed => match alert.cause {
            Some(gitoodo_core::alerts::MergeCause::Auth) => &texts.alert_merge_auth,
            _ => &texts.alert_item,
        },
        AlertKind::HostWait => {
            let Some(target) = alert.target.as_ref() else {
                return fill_item(&texts.alert_item, repo, number);
            };
            let template = match target.reason {
                Some(WaitReason::UnknownHost) => &texts.alert_host_wait_missing,
                Some(WaitReason::OsMismatch | WaitReason::NoPlatform) => &texts.alert_host_wait_os,
                // A dead login reads like a signed-out agent: sign in there (#994).
                Some(WaitReason::AgentMissing | WaitReason::LoginExpired) => {
                    &texts.alert_host_wait_agent
                }
                // A machine that answers but is out of space is no offline one (#1643).
                Some(WaitReason::DiskLow) => &texts.alert_host_wait_disk,
                // A full build budget is no full disk (#1804).
                Some(WaitReason::BuildBudget) => &texts.alert_host_wait_build,
                // A command no machine has: name it and point to checkout files.
                Some(WaitReason::ToolMissing) if !target.tools.is_empty() => {
                    return fill_item(&texts.alert_host_wait_tool, repo, number)
                        .replace("{host}", &target.tools.join(", "));
                }
                Some(_) => &texts.alert_host_wait_offline,
                None if target.known => &texts.alert_host_wait_offline,
                None => &texts.alert_host_wait_missing,
            };
            // The machine itself when the wait names it (#1643), else the labels.
            let host = match (&target.host, &target.os) {
                _ if !target.machines.is_empty() => target.machines.join(", "),
                (Some(host), Some(os)) => format!("{host} / {os}"),
                (Some(host), None) => host.clone(),
                (None, Some(os)) => os.clone(),
                (None, None) => String::new(),
            };
            // An offline machine whose cause is known names the step for it (#2538).
            if target.reason == Some(WaitReason::Offline)
                && let Some(cause) = target.cause.and_then(|cause| cause_text(texts, cause))
            {
                return fill_item(&texts.alert_host_wait_cause, repo, number)
                    .replace("{host}", &host)
                    .replace("{cause}", cause);
            }
            return fill_item(template, repo, number).replace("{host}", &host);
        }
        AlertKind::ConfigInvalid | AlertKind::MachineFault | AlertKind::CheckoutMissing => {
            &texts.alert_item
        }
    };
    fill_item(template, repo, number)
}

/// The sentence that names the step for why a worker machine is not reached (#2538); none for
/// a cause without one, which keeps the general offline text.
fn cause_text(
    texts: &crate::texts::ControlTexts,
    cause: gitoodo_core::ssh_failure::Cause,
) -> Option<&str> {
    use gitoodo_core::ssh_failure::Cause;
    let text = match cause {
        Cause::NameUnresolved => &texts.cause_name_unresolved,
        Cause::NoAnswer => &texts.cause_no_answer,
        Cause::SshClosed => &texts.cause_ssh_closed,
        Cause::LoginRefused => &texts.cause_login_refused,
        Cause::HostKeyChanged => &texts.cause_host_key_changed,
        Cause::SatelliteFailed => &texts.cause_satellite_failed,
        // A missing program has its own note on the machine; an unnamed cause has no step.
        Cause::NotInstalled | Cause::Unknown => return None,
    };
    Some(text)
}

/// Body of a merge a repository setting refuses (#942): the cause with its entry, and where the
/// card waits.
fn block_body(
    texts: &crate::texts::ControlTexts,
    repo: &str,
    number: u64,
    block: &gitoodo_core::merge_block::Block,
) -> String {
    use gitoodo_core::merge_block::BlockCause;
    let template = match block.cause {
        BlockCause::MergeAllowlist => &texts.alert_block_allowlist,
        BlockCause::CheckMissing => &texts.alert_block_check_missing,
        BlockCause::CheckNotRun => &texts.alert_block_check_not_run,
        BlockCause::Approvals => &texts.alert_block_approvals,
        BlockCause::Promise => &texts.alert_block_promise,
        // Gitoodo ends these by itself, so they never notify (`BlockCause::notifies`).
        BlockCause::Unknown
        | BlockCause::Unreadable
        | BlockCause::CheckFailing
        | BlockCause::Outdated
        | BlockCause::Server => &texts.alert_block_unknown,
    };
    let count = |n: Option<u32>| n.unwrap_or(0).to_string();
    fill_item(template, repo, number)
        .replace("{login}", &block.login)
        .replace("{branch}", &block.branch)
        .replace("{checks}", &block.checks.join(", "))
        .replace("{approvals}", &count(block.approvals))
        .replace("{required}", &count(block.required_approvals))
}

/// Where a click on the notification of `alert` leads (#939); `account` is the alert's account,
/// or the one that lists its repository for alerts written before they carried it.
fn target(alert: &Alert, account: Option<&str>) -> Option<NotifyTarget> {
    let place = account
        .zip(alert.item)
        .map(|(a, n)| (a.to_owned(), alert.repo.clone(), n));
    match alert.kind {
        AlertKind::Question => Some(place.map_or(
            NotifyTarget::Questions,
            |(account, repo, number)| NotifyTarget::Question {
                account,
                repo,
                number,
            },
        )),
        // A refusing setting waits as a card in "Asked of me" (#942).
        AlertKind::MergeFailed if alert.block.is_some() => Some(NotifyTarget::Questions),
        AlertKind::Stalled | AlertKind::MergeFailed => {
            place.map(|(account, repo, number)| NotifyTarget::Item {
                account,
                repo,
                number,
            })
        }
        // A lasting blockade is listed with its ways out in "Asked of me" (#2532).
        AlertKind::HostWait if alert.target.as_ref().is_some_and(|t| t.escalated) => {
            Some(NotifyTarget::Questions)
        }
        AlertKind::HostWait => Some(NotifyTarget::Hosts),
        // A worker machine Gitoodo could not update (#1181): its row there has "Update".
        AlertKind::MachineFault if alert.machine.as_ref().is_some_and(|m| m.update.is_some()) => {
            Some(NotifyTarget::Hosts)
        }
        AlertKind::ConfigInvalid | AlertKind::MachineFault => Some(NotifyTarget::Status),
        // The issue whose worker started without the file; its repository has the setting.
        AlertKind::CheckoutMissing => Some(place.map_or(
            NotifyTarget::Status,
            |(account, repo, number)| NotifyTarget::Item {
                account,
                repo,
                number,
            },
        )),
    }
}

/// The account of `alert`: its own, or the one whose repositories include its repository.
fn account_of<R: Runtime>(app: &AppHandle<R>, alert: &Alert) -> Option<String> {
    alert.account.clone().or_else(|| {
        app.try_state::<SyncHub>()
            .and_then(|hub| hub.account_listing(&alert.repo))
    })
}

/// Waits for `work`, at most `wait`; `None` when it took longer or found nothing.
async fn within<T>(wait: Duration, work: impl Future<Output = Option<T>>) -> Option<T> {
    tokio::time::timeout(wait, work).await.ok().flatten()
}

/// A question from the dispatcher (#939): reads its issue again at once, so "Fragen an mich"
/// has it before or with the notification, then names the question and lets a click open its
/// card. The notification waits for that read, at most [`QUESTION_WAIT`]; a read that fails or
/// takes longer leaves it to the next poll, which is started right away.
async fn announce_question<R: Runtime>(app: AppHandle<R>, alert: Alert, enabled: bool) {
    let texts = || crate::texts::current(&app).control;
    let account = account_of(&app, &alert);
    let (Some(account), Some(number), Some(hub)) =
        (account, alert.item, app.try_state::<SyncHub>())
    else {
        if enabled {
            let texts = texts();
            let target = target(&alert, None);
            crate::notify::show(&app, title(&texts, &alert), body(&texts, &alert), target);
        }
        return;
    };
    // Before the read: a poll that finds the question meanwhile leaves the notification to us.
    hub.announced(&account, &alert.repo, number);
    let read = within(
        QUESTION_WAIT,
        hub.refresh_issue(&app, &account, &alert.repo, number),
    )
    .await;
    if read.is_none() {
        hub.wake(&account);
    }
    if !enabled {
        return;
    }
    let listed = hub.visible_entry(&account, &alert.repo, number);
    let question = listed
        .as_ref()
        .map(question_line)
        .or_else(|| read.map(|r| r.title));
    let texts = texts();
    let body = question_body(&texts, &alert.repo, number, question.as_deref());
    // The card opens only when the list has it; otherwise the issue on its repository's page.
    let target = if listed.is_some() {
        target(&alert, Some(&account))
    } else {
        Some(NotifyTarget::Item {
            account,
            repo: alert.repo.clone(),
            number,
        })
    };
    crate::notify::show(&app, title(&texts, &alert), body, target);
}

/// Posts every new alert as a system notification. Alerts that were queued before this start
/// are not repeated.
pub fn spawn_alert_notifier<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut cursor = state_dir()
            .ok()
            .and_then(|dir| alerts::read_after(&dir, 0).last().map(|a| a.id))
            .unwrap_or(0);
        loop {
            tokio::time::sleep(Duration::from_secs(ALERT_POLL_SECS)).await;
            let Ok(dir) = state_dir() else { continue };
            // The user's notification switch applies here too; the cursor still moves, so turning
            // notifications back on does not replay what happened while they were off.
            let enabled = app
                .try_state::<crate::commands::AppState>()
                .is_some_and(|state| !state.snapshot().notifications.is_empty());
            let ui = crate::texts::current(&app);
            let fresh = alerts::read_after(&dir, cursor);
            cursor = fresh.iter().map(|a| a.id).fold(cursor, u64::max);
            let (questions, others): (Vec<_>, Vec<_>) = fresh
                .into_iter()
                .partition(|a| a.kind == AlertKind::Question);
            // Several questions at once: each is read again, one notification names them all.
            let several = enabled && questions.len() > 1;
            if several {
                crate::notify::show(
                    &app,
                    ui.fill(&ui.toast_summary, &[("questions", questions.len() as u64)]),
                    items_line(&ui.control.alert_item, &questions),
                    Some(NotifyTarget::Questions),
                );
            }
            for alert in questions {
                // The list learns of the question even with notifications off.
                tauri::async_runtime::spawn(announce_question(
                    app.clone(),
                    alert,
                    enabled && !several,
                ));
            }
            if !enabled {
                continue;
            }
            for group in bursts(others) {
                let accounts: Vec<_> = group.iter().map(|a| account_of(&app, a)).collect();
                let (title, body, target) = group_notice(&ui, &group, &accounts);
                crate::notify::show(&app, title, body, target);
            }
        }
    });
}

/// What makes two alerts alike enough for one notification: the same kind, and the same cause,
/// waiting reason or machine. Only the item differs.
fn burst_key(alert: &Alert) -> String {
    let target = alert
        .target
        .as_ref()
        .map(|t| (t.reason, &t.host, &t.os, &t.machines));
    let machine = alert
        .machine
        .as_ref()
        .map(|m| (&m.host, m.local, m.kind, &m.update));
    let block = alert.block.as_ref().map(|b| b.cause);
    format!(
        "{:?}|{:?}|{block:?}|{target:?}|{machine:?}|{}",
        alert.kind,
        alert.cause,
        if alert.kind == AlertKind::MachineFault {
            alert.repo.as_str()
        } else {
            ""
        }
    )
}

/// Groups alike alerts read in one look ([`burst_key`]), in the order of their first alert: a
/// burst (ten issues waiting for the same machine, several stalls of one pass) becomes one
/// notification instead of ten.
fn bursts(alerts: Vec<Alert>) -> Vec<Vec<Alert>> {
    let mut groups: Vec<(String, Vec<Alert>)> = Vec::new();
    for alert in alerts {
        let key = burst_key(&alert);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(alert),
            None => groups.push((key, vec![alert])),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// The items of `alerts` as one line, each worded by `item` (`#7 in garden, #9 in shop`).
fn items_line(item: &str, alerts: &[Alert]) -> String {
    alerts
        .iter()
        .filter_map(|a| a.item.map(|n| fill_item(item, &a.repo, n)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Title, body and click target of one group of alike alerts (`accounts` in the same order): the
/// first alert's words, and for several how many more there are. A click opens the one item, or
/// for several items the list that has them all ("Asked of me" lists stuck issues and refused
/// merges).
fn group_notice(
    ui: &crate::texts::UiTexts,
    group: &[Alert],
    accounts: &[Option<String>],
) -> (String, String, Option<NotifyTarget>) {
    let texts = &ui.control;
    let first = &group[0];
    let first_target = target(first, accounts.first().cloned().flatten().as_deref());
    if group.len() == 1 {
        return (title(texts, first), body(texts, first), first_target);
    }
    let more = ui.fill(&texts.alert_more, &[("count", group.len() as u64 - 1)]);
    let body = format!("{} {more}", body(texts, first));
    let targets: Vec<_> = group
        .iter()
        .zip(accounts)
        .map(|(a, account)| target(a, account.as_deref()))
        .collect();
    let same = targets.iter().all(|t| *t == first_target);
    let target = match first.kind {
        _ if same => first_target,
        AlertKind::Stalled => Some(NotifyTarget::Questions),
        AlertKind::MergeFailed if first.block.is_some() => Some(NotifyTarget::Questions),
        _ => first_target,
    };
    (title(texts, first), body, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A catalogue that differs from the defaults, so a test sees which template each kind picks.
    fn ui() -> crate::texts::ControlTexts {
        crate::texts::ControlTexts {
            alert_question: "[ui] question".into(),
            alert_stalled: "[ui] stalled".into(),
            alert_merge_failed: "[ui] merge failed".into(),
            alert_host_wait: "[ui] host wait".into(),
            alert_wait_escalated: "[ui] escalated".into(),
            alert_host_wait_offline: "#{number} in {repo}: [ui] {host} offline".into(),
            alert_merge_auth: "#{number} in {repo}: [ui] access refused".into(),
            alert_config_invalid: "[ui] config".into(),
            alert_config_invalid_body: "[ui] {path} broken".into(),
            alert_question_body: "#{number} in {repo}: {question}".into(),
            alert_question_waiting: "#{number} in {repo} [ui] waits".into(),
            alert_stalled_body: "#{number} in {repo}: [ui] stalled body".into(),
            alert_item: "#{number} in {repo}".into(),
            alert_more: "[ui] +{count}".into(),
            ..Default::default()
        }
    }

    fn alert(kind: AlertKind, message: &str) -> Alert {
        Alert {
            id: 1,
            account: Some("acc".into()),
            kind,
            repo: "acme/garden".into(),
            item: Some(7),
            message: message.into(),
            target: None,
            cause: None,
            config: None,
            machine: None,
            block: None,
            files: Vec::new(),
        }
    }

    /// #939: every kind is worded in the UI language; the dispatcher's English text never shows.
    #[test]
    fn every_alert_kind_is_worded_in_the_ui_language() {
        use gitoodo_core::alerts::MergeCause;
        let texts = ui();
        let with_cause = |cause| Alert {
            cause: Some(cause),
            ..alert(AlertKind::MergeFailed, cause.describe())
        };
        let host_wait = Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                host: Some("ubu".into()),
                os: None,
                known: true,
                reason: None,
                machines: Vec::new(),
                escalated: false,
                cause: None,
                tools: Vec::new(),
            }),
            ..alert(AlertKind::HostWait, "the matching host is offline")
        };
        let config = Alert {
            account: None,
            repo: String::new(),
            item: None,
            ..alert(AlertKind::ConfigInvalid, "the config cannot be parsed")
        };
        let cases = [
            (
                alert(AlertKind::Question, "the worker asks a question"),
                "[ui] question",
                "#7 in garden [ui] waits",
            ),
            (
                alert(AlertKind::Stalled, "the worker stalled"),
                "[ui] stalled",
                "#7 in garden: [ui] stalled body",
            ),
            (
                with_cause(MergeCause::Auth),
                "[ui] merge failed",
                "#7 in garden: [ui] access refused",
            ),
            (
                // Written before only a refused access notified.
                alert(AlertKind::MergeFailed, "checks failed on the pull request"),
                "[ui] merge failed",
                "#7 in garden",
            ),
            (
                host_wait,
                "[ui] host wait",
                "#7 in garden: [ui] ubu offline",
            ),
            (config, "[ui] config", "[ui] orchestration.json broken"),
        ];
        for (alert, want_title, want_body) in cases {
            assert_eq!(title(&texts, &alert), want_title, "{:?}", alert.kind);
            let text = body(&texts, &alert);
            assert_eq!(text, want_body, "{:?}", alert.kind);
            assert!(!text.contains(&alert.message), "{:?}", alert.kind);
        }
    }

    /// #982: a machine fault says what is wrong on which machine and the next step, in the UI
    /// language, never the dispatcher's error text.
    #[test]
    fn a_machine_fault_names_the_problem_and_the_next_step() {
        use gitoodo_core::alerts::MachineTarget;
        use gitoodo_core::orchestration::dispatch::fault::FaultKind;
        let texts = crate::texts::ControlTexts {
            alert_machine_agent: "[ui] agent".into(),
            alert_machine_login: "[ui] login".into(),
            alert_machine_start: "[ui] start".into(),
            alert_machine_remote: "[ui] on {host}".into(),
            alert_machine_agent_body: "[ui] install".into(),
            alert_machine_login_body: "[ui] sign in".into(),
            alert_machine_start_body: "[ui] see status".into(),
            alert_machine_remote_body: "[ui] check {host}".into(),
            ..Default::default()
        };
        let fault = |local: bool, kind| Alert {
            account: None,
            repo: String::new(),
            item: None,
            machine: Some(MachineTarget {
                host: "mini".into(),
                local,
                kind,
                update: None,
            }),
            ..alert(AlertKind::MachineFault, "claude was not found in PATH")
        };
        let cases = [
            (
                fault(true, FaultKind::AgentMissing),
                "[ui] agent",
                "[ui] install",
            ),
            (
                fault(true, FaultKind::AgentLogin),
                "[ui] login",
                "[ui] sign in",
            ),
            (
                fault(true, FaultKind::StartFailed),
                "[ui] start",
                "[ui] see status",
            ),
            (
                fault(false, FaultKind::AgentMissing),
                "[ui] on mini",
                "[ui] check mini",
            ),
        ];
        for (alert, want_title, want_body) in cases {
            assert_eq!(title(&texts, &alert), want_title);
            assert_eq!(body(&texts, &alert), want_body);
            assert_eq!(target(&alert, None), Some(NotifyTarget::Status));
        }
        // The English defaults are complete.
        let english = crate::texts::ControlTexts::default();
        assert_eq!(
            title(&english, &fault(true, FaultKind::AgentMissing)),
            "Coding agent not found on this computer"
        );
    }

    /// #2068: a worker machine's copy that failed because git here cannot reach the forge names
    /// this computer, not the worker machine.
    #[test]
    fn a_copy_lost_to_this_computers_network_names_this_computer() {
        use gitoodo_core::alerts::MachineTarget;
        use gitoodo_core::orchestration::dispatch::fault::{FaultKind, this_computer_offline};
        let texts = crate::texts::ControlTexts {
            alert_machine_checkout_body: "[ui] check git on {host}".into(),
            alert_machine_local_git_body: "[ui] this computer, not {host}".into(),
            ..Default::default()
        };
        let copy = |message: &str| Alert {
            account: None,
            item: None,
            machine: Some(MachineTarget {
                host: "hpbox".into(),
                local: false,
                kind: FaultKind::NoCheckout,
                update: None,
            }),
            ..alert(AlertKind::MachineFault, message)
        };
        let local = format!(
            "no copy of the repository on hpbox: {}",
            this_computer_offline("hpbox", "No route to host", "could not read Username")
        );
        assert_eq!(body(&texts, &copy(&local)), "[ui] this computer, not hpbox");
        assert_eq!(
            body(
                &texts,
                &copy("no copy of the repository on hpbox: checkout: denied")
            ),
            "[ui] check git on hpbox"
        );
        let english = crate::texts::ControlTexts::default();
        assert!(body(&english, &copy(&local)).contains("This computer"));
    }

    /// #1181: a worker machine Gitoodo could not update names what failed in the UI language
    /// (English when the reason is not translated), and one without a build says so; both open
    /// Settings → Worker machines, where "Update" retries.
    #[test]
    fn a_failed_machine_update_says_what_failed() {
        use gitoodo_core::alerts::MachineTarget;
        use gitoodo_core::orchestration::dispatch::fault::FaultKind;
        let texts = crate::texts::ControlTexts {
            alert_machine_outdated_body: "[ui] {host}: {reason}".into(),
            alert_machine_no_build_body: "[ui] no build for {host}".into(),
            alert_update_reasons: [("download_failed".to_owned(), "[ui] download".to_owned())]
                .into(),
            ..Default::default()
        };
        let notice = |update: &str| Alert {
            account: None,
            repo: String::new(),
            item: None,
            machine: Some(MachineTarget {
                host: "nas".into(),
                local: false,
                kind: FaultKind::Outdated,
                update: Some(update.into()),
            }),
            ..alert(AlertKind::MachineFault, "Gitoodo could not update nas")
        };
        assert_eq!(
            body(&texts, &notice("download_failed")),
            "[ui] nas: [ui] download"
        );
        assert_eq!(
            body(&texts, &notice("upload_failed")),
            "[ui] nas: the build could not be copied to the machine"
        );
        assert_eq!(body(&texts, &notice("no_build")), "[ui] no build for nas");
        assert_eq!(target(&notice("no_build"), None), Some(NotifyTarget::Hosts));
        let english = crate::texts::ControlTexts::default();
        assert!(body(&english, &notice("download_failed")).contains("could not update nas"));
    }

    /// #939: a click opens what the notification is about.
    #[test]
    fn every_alert_kind_carries_its_target() {
        let item = || NotifyTarget::Item {
            account: "acc".into(),
            repo: "acme/garden".into(),
            number: 7,
        };
        let question = NotifyTarget::Question {
            account: "acc".into(),
            repo: "acme/garden".into(),
            number: 7,
        };
        let cases = [
            (AlertKind::Question, Some(question)),
            (AlertKind::Stalled, Some(item())),
            (AlertKind::MergeFailed, Some(item())),
            (AlertKind::HostWait, Some(NotifyTarget::Hosts)),
            (AlertKind::ConfigInvalid, Some(NotifyTarget::Status)),
            (AlertKind::MachineFault, Some(NotifyTarget::Status)),
        ];
        for (kind, want) in cases {
            assert_eq!(target(&alert(kind, ""), Some("acc")), want, "{kind:?}");
        }
        // Without a known account a question still leads to "Fragen an mich"; an item has no
        // place to open.
        assert_eq!(
            target(&alert(AlertKind::Question, ""), None),
            Some(NotifyTarget::Questions)
        );
        assert_eq!(target(&alert(AlertKind::Stalled, ""), None), None);
    }

    /// #2532: a wait that became a lasting blockade says so and leads to "Asked of me", where
    /// its ways out are; its body stays the wait's own.
    #[test]
    fn an_escalated_wait_says_it_stays_blocked_and_opens_the_questions() {
        let texts = ui();
        let wait = |escalated| Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                host: Some("ubu".into()),
                os: None,
                known: true,
                reason: Some(gitoodo_core::host_wait::WaitReason::Offline),
                machines: Vec::new(),
                escalated,
                cause: None,
                tools: Vec::new(),
            }),
            ..alert(AlertKind::HostWait, "the matching host does not answer")
        };
        assert_eq!(title(&texts, &wait(true)), "[ui] escalated");
        assert_eq!(title(&texts, &wait(false)), "[ui] host wait");
        assert_eq!(body(&texts, &wait(true)), body(&texts, &wait(false)));
        assert_eq!(
            target(&wait(true), Some("acc")),
            Some(NotifyTarget::Questions)
        );
        assert_eq!(target(&wait(false), Some("acc")), Some(NotifyTarget::Hosts));
    }

    /// #939: a question names its first line, else the issue title, never the log text.
    #[test]
    fn a_question_names_its_first_line_or_the_title() {
        let texts = ui();
        assert_eq!(
            question_body(&texts, "acme/garden", 7, Some("Which colour?")),
            "#7 in garden: Which colour?"
        );
        assert_eq!(
            question_body(&texts, "acme/garden", 7, Some("  ")),
            "#7 in garden [ui] waits"
        );
        let block = |text: &str| {
            use gitoodo_core::question::{
                BlockKind, Origin, Question, QuestionBlock, QuestionKind,
            };
            vec![QuestionBlock {
                version: 2,
                id: "q1".into(),
                kind: BlockKind::Worker,
                origin: Origin::Strict,
                mention: None,
                addressee: None,
                context: Vec::new(),
                deadline: None,
                questions: vec![Question {
                    number: 1,
                    kind: QuestionKind::Text,
                    text: text.into(),
                    recommended: Vec::new(),
                    options: None,
                }],
            }]
        };
        let mut entry = QuestionEntry {
            repo: "acme/garden".into(),
            number: 7,
            title: "Paint the fence".into(),
            author: String::new(),
            url: String::new(),
            last_commenter: String::new(),
            waiting_since: time::OffsetDateTime::UNIX_EPOCH,
            blocks: Vec::new(),
            kind: gitoodo_core::model::IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        };
        assert_eq!(question_line(&entry), "Paint the fence");
        entry.blocks = block("\nWhich colour should the fence get?\nGreen fits the garden.");
        assert_eq!(question_line(&entry), "Which colour should the fence get?");
        entry.blocks = block(&"x".repeat(300));
        let line = question_line(&entry);
        assert_eq!(line.chars().count(), QUESTION_MAX);
        assert!(line.ends_with('\u{2026}'));
    }

    /// #939: the notification waits for the refresh, but never longer than the limit.
    #[tokio::test]
    async fn the_notification_waits_for_the_refresh_at_most_the_limit() {
        let started = std::time::Instant::now();
        assert_eq!(within(QUESTION_WAIT, async { Some(3) }).await, Some(3));
        assert!(
            started.elapsed() < QUESTION_WAIT,
            "a done refresh does not wait"
        );
        let late = within(Duration::from_millis(30), async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Some(1)
        });
        let started = std::time::Instant::now();
        assert_eq!(late.await, None);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            within(QUESTION_WAIT, std::future::ready(None::<u8>)).await,
            None
        );
    }

    #[test]
    fn an_invalid_configuration_names_file_and_position() {
        use gitoodo_core::orchestration::config::{ConfigProblem, ProblemKind};
        let problem = ConfigProblem {
            path: "/c/orchestration.json".into(),
            kind: ProblemKind::Syntax,
            line: Some(3),
            column: Some(9),
        };
        let mut alert = Alert {
            id: 1,
            account: None,
            kind: AlertKind::ConfigInvalid,
            repo: String::new(),
            item: None,
            message: problem.to_string(),
            target: None,
            cause: None,
            config: Some(problem),
            machine: None,
            block: None,
            files: Vec::new(),
        };
        let texts = crate::texts::ControlTexts {
            alert_config_invalid_at: "{path} {line}:{column}".into(),
            alert_config_invalid_body: "{path} broken".into(),
            ..Default::default()
        };
        assert_eq!(body(&texts, &alert), "/c/orchestration.json 3:9");
        if let Some(c) = alert.config.as_mut() {
            c.line = None;
            c.column = None;
        }
        assert_eq!(body(&texts, &alert), "/c/orchestration.json broken");
        assert_eq!(title(&texts, &alert), texts.alert_config_invalid);
    }

    #[test]
    fn a_failed_merge_names_its_cause_in_the_ui_language() {
        use gitoodo_core::alerts::MergeCause;
        let texts = crate::texts::ControlTexts {
            alert_merge_auth: "#{number} in {repo}: Zugriff verweigert".into(),
            ..Default::default()
        };
        let alert = |cause| Alert {
            id: 1,
            account: None,
            kind: AlertKind::MergeFailed,
            repo: "acme/garden".into(),
            item: Some(9),
            message: MergeCause::Auth.describe().into(),
            target: None,
            cause: Some(cause),
            config: None,
            machine: None,
            block: None,
            files: Vec::new(),
        };
        assert_eq!(
            body(&texts, &alert(MergeCause::Auth)),
            "#9 in garden: Zugriff verweigert"
        );
        // Other causes no longer notify; one from an older file names only the item.
        assert_eq!(
            body(&texts, &alert(MergeCause::NotAcceptable)),
            "#9 in garden"
        );
    }

    #[test]
    fn a_refusing_setting_names_its_entry_and_leads_to_the_card() {
        use gitoodo_core::merge_block::{Block, BlockCause};
        let texts = crate::texts::ControlTexts::default();
        let block = |cause| Block {
            cause,
            forge: gitoodo_core::model::ForgeKind::Gitea,
            branch: "dev".into(),
            rule: Some("dev".into()),
            login: "gitoodo-bot".into(),
            checks: vec!["ci / test".into()],
            looked_elsewhere: true,
            reruns: 2,
            rerun_failed: false,
            behind: false,
            required_approvals: Some(2),
            approvals: Some(1),
            fixable: true,
            settings_url: "https://forge.example/acme/garden/settings/branches".into(),
            message: Some("Please try again later".into()),
            fine: Vec::new(),
            pull_url: "https://forge.example/acme/garden/pulls/9".into(),
            promises: Vec::new(),
            head: String::new(),
        };
        let alert = |cause| Alert {
            id: 1,
            account: Some("acc".into()),
            kind: AlertKind::MergeFailed,
            repo: "acme/garden".into(),
            item: Some(9),
            message: String::new(),
            target: None,
            cause: Some(gitoodo_core::alerts::MergeCause::Protection),
            config: None,
            machine: None,
            block: Some(block(cause)),
            files: Vec::new(),
        };
        let allow = body(&texts, &alert(BlockCause::MergeAllowlist));
        assert!(allow.starts_with("#9 in garden"), "{allow}");
        assert!(
            allow.contains("gitoodo-bot") && allow.contains("dev"),
            "{allow}"
        );
        assert!(body(&texts, &alert(BlockCause::CheckMissing)).contains("ci / test"));
        // A check that did not run for the head never reads as one that never reports.
        let not_run = body(&texts, &alert(BlockCause::CheckNotRun));
        assert!(
            not_run.contains("ci / test") && not_run.contains("started it again"),
            "{not_run}"
        );
        assert!(body(&texts, &alert(BlockCause::Approvals)).contains("1 of 2"));
        // #2349: a merge held for a promise names it.
        let promise = body(&texts, &alert(BlockCause::Promise));
        assert!(
            promise.contains("ci / test") && promise.contains("promise"),
            "{promise}"
        );
        assert!(body(&texts, &alert(BlockCause::Unreadable)).contains("dev"));
        assert!(matches!(
            target(&alert(BlockCause::MergeAllowlist), Some("acc")),
            Some(NotifyTarget::Questions)
        ));
    }

    /// Alike alerts of one look become one notification that says how many more there are; a
    /// click on several stuck issues opens "Asked of me", which lists them all.
    #[test]
    fn a_burst_of_alike_alerts_is_one_notification() {
        use gitoodo_core::host_wait::WaitReason;
        let ui = crate::texts::UiTexts {
            control: ui(),
            ..Default::default()
        };
        let stalled = |id, number| Alert {
            id,
            item: Some(number),
            ..alert(AlertKind::Stalled, "the worker stalled")
        };
        let waits = |id, number, host: &str| Alert {
            id,
            item: Some(number),
            target: Some(gitoodo_core::alerts::HostTarget {
                host: Some(host.into()),
                os: None,
                known: true,
                reason: Some(WaitReason::Offline),
                machines: Vec::new(),
                escalated: false,
                cause: None,
                tools: Vec::new(),
            }),
            ..alert(AlertKind::HostWait, "the matching host is offline")
        };
        let groups = bursts(vec![
            stalled(1, 7),
            waits(2, 8, "ubu"),
            stalled(3, 9),
            waits(4, 10, "ubu"),
            waits(5, 11, "mini"),
            stalled(6, 12),
        ]);
        let sizes: Vec<_> = groups.iter().map(Vec::len).collect();
        assert_eq!(sizes, [3, 2, 1], "stalls, waits for ubu, the wait for mini");

        let accounts = vec![Some("acc".to_owned()); 3];
        let (title, body, target) = group_notice(&ui, &groups[0], &accounts);
        assert_eq!(title, "[ui] stalled");
        assert_eq!(body, "#7 in garden: [ui] stalled body [ui] +2");
        assert_eq!(target, Some(NotifyTarget::Questions));
        // Waits for the same machine share their target, Settings → Worker machines.
        let (_, body, target) = group_notice(&ui, &groups[1], &accounts);
        assert_eq!(body, "#8 in garden: [ui] ubu offline [ui] +1");
        assert_eq!(target, Some(NotifyTarget::Hosts));
        // One alone reads as before and opens its item.
        let (_, body, target) = group_notice(&ui, &[stalled(1, 7)], &accounts);
        assert_eq!(body, "#7 in garden: [ui] stalled body");
        assert!(matches!(target, Some(NotifyTarget::Item { number: 7, .. })));
        assert_eq!(
            items_line(&ui.control.alert_item, &[stalled(1, 7), stalled(2, 9)]),
            "#7 in garden, #9 in garden"
        );
    }

    /// The English defaults say what happened and what to do, without the log's words.
    #[test]
    fn the_kept_notifications_say_what_to_do() {
        let texts = crate::texts::ControlTexts::default();
        let stalled = body(&texts, &alert(AlertKind::Stalled, "the worker stalled"));
        assert!(
            stalled.contains("#7 in garden") && stalled.contains("Open it"),
            "{stalled}"
        );
        let auth = body(
            &texts,
            &Alert {
                cause: Some(gitoodo_core::alerts::MergeCause::Auth),
                ..alert(AlertKind::MergeFailed, "")
            },
        );
        assert!(auth.contains("token") && !auth.contains("401"), "{auth}");
    }

    #[test]
    fn a_host_wait_names_the_host_in_the_ui_language() {
        let texts = crate::texts::ControlTexts {
            alert_host_wait_missing:
                "#{number} in {repo} wartet auf den Host \u{201e}{host}\u{201c}, der hier fehlt."
                    .into(),
            ..Default::default()
        };
        let alert = Alert {
            id: 1,
            account: None,
            kind: AlertKind::HostWait,
            repo: "acme/garden".into(),
            item: Some(62),
            message: "no matching host is set up on this device".into(),
            target: Some(gitoodo_core::alerts::HostTarget {
                host: Some("ubu".into()),
                os: None,
                known: false,
                reason: None,
                machines: Vec::new(),
                escalated: false,
                cause: None,
                tools: Vec::new(),
            }),
            cause: None,
            config: None,
            machine: None,
            block: None,
            files: Vec::new(),
        };
        assert_eq!(
            body(&texts, &alert),
            "#62 in garden wartet auf den Host \u{201e}ubu\u{201c}, der hier fehlt."
        );
    }

    #[test]
    fn each_host_wait_reason_picks_its_own_text() {
        use gitoodo_core::host_wait::WaitReason;
        let texts = crate::texts::ControlTexts {
            alert_host_wait_missing: "missing {host}".into(),
            alert_host_wait_offline: "offline {host}".into(),
            alert_host_wait_os: "os {host}".into(),
            alert_host_wait_agent: "agent {host}".into(),
            alert_host_wait_disk: "disk {host}".into(),
            alert_host_wait_build: "build {host}".into(),
            alert_host_wait_tool: "tool {host}".into(),
            alert_host_wait_cause: "cause {host}: {cause}".into(),
            cause_no_answer: "wake it".into(),
            ..Default::default()
        };
        let alert = |reason, host: Option<&str>, os: Option<&str>| Alert {
            id: 1,
            account: None,
            kind: AlertKind::HostWait,
            repo: "o/r".into(),
            item: Some(1),
            message: String::new(),
            target: Some(gitoodo_core::alerts::HostTarget {
                host: host.map(Into::into),
                os: os.map(Into::into),
                known: reason != Some(WaitReason::UnknownHost),
                reason,
                machines: Vec::new(),
                escalated: false,
                cause: None,
                tools: Vec::new(),
            }),
            cause: None,
            config: None,
            machine: None,
            block: None,
            files: Vec::new(),
        };
        for (reason, host, os, want) in [
            (
                Some(WaitReason::UnknownHost),
                Some("mac"),
                None,
                "missing mac",
            ),
            (Some(WaitReason::Offline), Some("ubu"), None, "offline ubu"),
            (
                Some(WaitReason::OsMismatch),
                None,
                Some("linux"),
                "os linux",
            ),
            (
                Some(WaitReason::AgentMissing),
                Some("win"),
                None,
                "agent win",
            ),
            (None, Some("ubu"), None, "offline ubu"),
        ] {
            assert_eq!(body(&texts, &alert(reason, host, os)), want, "{reason:?}");
        }
        // #1643: a full disk has its own text and names the machine, not the `os:` label.
        let full = Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                machines: vec!["hpbox".into()],
                ..alert(Some(WaitReason::DiskLow), None, Some("windows"))
                    .target
                    .unwrap()
            }),
            ..alert(Some(WaitReason::DiskLow), None, Some("windows"))
        };
        assert_eq!(body(&texts, &full), "disk hpbox");
        // #1804: a full build budget has its own text, never the full disk's.
        let budget = Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                machines: vec!["studio".into()],
                ..alert(Some(WaitReason::BuildBudget), None, None)
                    .target
                    .unwrap()
            }),
            ..alert(Some(WaitReason::BuildBudget), None, None)
        };
        assert_eq!(body(&texts, &budget), "build studio");
        // #2538: an offline machine with a known cause names the step for it; a cause without
        // one keeps the general text.
        let asleep = |cause| Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                cause: Some(cause),
                ..alert(Some(WaitReason::Offline), Some("ubu"), None)
                    .target
                    .unwrap()
            }),
            ..alert(Some(WaitReason::Offline), Some("ubu"), None)
        };
        use gitoodo_core::ssh_failure::Cause;
        assert_eq!(body(&texts, &asleep(Cause::NoAnswer)), "cause ubu: wake it");
        assert_eq!(body(&texts, &asleep(Cause::Unknown)), "offline ubu");
        // A command no machine has names the command and points to checkout files.
        let tool = Alert {
            target: Some(gitoodo_core::alerts::HostTarget {
                tools: vec!["checkout-secrets".into()],
                ..alert(Some(WaitReason::ToolMissing), None, None)
                    .target
                    .unwrap()
            }),
            ..alert(Some(WaitReason::ToolMissing), None, None)
        };
        assert_eq!(body(&texts, &tool), "tool checkout-secrets");
    }

    #[test]
    fn a_missing_checkout_file_names_its_path_and_opens_the_issue() {
        let texts = crate::texts::ControlTexts::default();
        let alert = Alert {
            id: 1,
            kind: AlertKind::CheckoutMissing,
            account: Some("acc".into()),
            repo: "o/app".into(),
            item: Some(7),
            message: "source of checkout file ~/x.env missing".into(),
            target: None,
            cause: None,
            config: None,
            machine: None,
            block: None,
            files: vec!["~/x.env".into()],
        };
        assert_eq!(title(&texts, &alert), "Checkout file missing");
        let said = body(&texts, &alert);
        assert!(
            said.starts_with("app: ") && said.contains("~/x.env"),
            "{said}"
        );
        assert!(matches!(
            target(&alert, Some("acc")),
            Some(NotifyTarget::Item { number: 7, .. })
        ));
    }
}
