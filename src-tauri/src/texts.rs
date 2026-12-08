//! Texts the Rust side shows (tray menu and tooltip, system notifications, chat messages) in the
//! UI language. The frontend resolves them from its catalogue and pushes them at start and on
//! every language change, so tray and window always switch together; until then English applies.

use gitoodo_core::chat::ChatTexts;
use gitoodo_core::digits::localize_digits;
use serde::Deserialize;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Runtime, State};

/// Longest accepted text per field; `NATIVE_TEXT_MAX_CHARS` in `src/shell/nativeTexts.ts` is the
/// same (kept equal by a test) and the frontend tests every language against it (#1042, #1158).
/// Notification bodies with filled-in placeholders run long in German and Spanish.
const MAX_TEXT_CHARS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiTexts {
    pub menu_open: String,
    pub menu_sync: String,
    pub menu_settings: String,
    pub menu_quit: String,
    /// "Settings…" in the app menu of the detached window (macOS).
    pub menu_app_settings: String,
    /// Tooltip with `{total}`.
    pub tooltip_waiting: String,
    /// Tooltip with `{total}` and `{unseen}`.
    pub tooltip_unseen: String,
    pub toast_question: String,
    /// Summary toast with `{questions}`.
    pub toast_summary: String,
    pub chat_repo: String,
    pub chat_due: String,
    pub chat_open: String,
    /// Chat summary with `{count}`.
    pub chat_more: String,
    pub chat_test_title: String,
    /// Daily chat digest title with `{count}` (#706); optional like `control`.
    #[serde(default = "default_chat_digest")]
    pub chat_digest: String,
    /// Chat message about a forwarded question with `{title}` (#704); optional like `control`.
    #[serde(default = "default_chat_forwarded")]
    pub chat_forwarded: String,
    pub reminder_title: String,
    /// Digits 0 to 9 of the language.
    pub digits: String,
    /// Human-control texts (#568); optional so an older frontend keeps working (English then).
    #[serde(default)]
    pub control: ControlTexts,
    /// Standard macOS menu bar (#337); optional like `control`.
    #[serde(default)]
    pub menu_bar: MenuBarTexts,
    /// Tray state of the background services (#737); optional like `control`.
    #[serde(default)]
    pub services: ServicesTexts,
    /// Usage-limit warnings as system notifications (#759); optional like `control`.
    #[serde(default)]
    pub limits: LimitTexts,
}

/// System notification of a usage-limit warning (#759).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct LimitTexts {
    /// Title with `{agent}`, `{window}` and `{percent}`.
    pub title: String,
    pub five_hour: String,
    pub week: String,
    /// `{percent}` as a number with its sign, e.g. "{n} %".
    pub percent: String,
    /// Body with `{threshold}` and `{time}` (the reset).
    pub body: String,
    /// Added when the dispatcher pauses new workers of that agent: `{time}`.
    pub paused: String,
    /// Added when the value is a few minutes old: `{minutes}`.
    pub age: String,
    /// A reset beyond the next 24 hours: `{day}`, `{month}` and `{time}`.
    pub date_time: String,
}

impl Default for LimitTexts {
    fn default() -> Self {
        Self {
            title: "{agent}: {window} at {percent}".into(),
            five_hour: "5-hour window".into(),
            week: "weekly limit".into(),
            percent: "{n}%".into(),
            body: "Warning threshold {threshold} reached. The window resets {time}.".into(),
            paused: "New workers start again from {time}.".into(),
            age: "As of {minutes} min ago.".into(),
            date_time: "{day}/{month} {time}".into(),
        }
    }
}

/// Tray lines while background services run (#737).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ServicesTexts {
    /// Disabled line: the services keep working while the window is closed.
    pub menu_running: String,
    /// The same while the orchestrator switch is off: they run but dispatch nothing (#735).
    pub menu_running_paused: String,
    pub menu_stop: String,
}

impl Default for ServicesTexts {
    fn default() -> Self {
        Self {
            menu_running: "Services running in the background".into(),
            menu_running_paused: "Services running, orchestrator off".into(),
            menu_stop: "Stop services".into(),
        }
    }
}

fn default_chat_digest() -> String {
    ChatTexts::default().digest
}

fn default_chat_forwarded() -> String {
    ChatTexts::default().forwarded
}

/// Titles of the standard macOS menus and their built-in items. `{app}` stands for the app name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MenuBarTexts {
    pub file: String,
    pub edit: String,
    pub view: String,
    pub window: String,
    pub about: String,
    pub services: String,
    pub hide: String,
    pub hide_others: String,
    pub quit: String,
    pub undo: String,
    pub redo: String,
    pub cut: String,
    pub copy: String,
    pub paste: String,
    pub select_all: String,
    pub fullscreen: String,
    pub minimize: String,
    pub zoom: String,
    pub close_window: String,
}

impl Default for MenuBarTexts {
    fn default() -> Self {
        Self {
            file: "File".into(),
            edit: "Edit".into(),
            view: "View".into(),
            window: "Window".into(),
            about: "About {app}".into(),
            services: "Services".into(),
            hide: "Hide {app}".into(),
            hide_others: "Hide Others".into(),
            quit: "Quit {app}".into(),
            undo: "Undo".into(),
            redo: "Redo".into(),
            cut: "Cut".into(),
            copy: "Copy".into(),
            paste: "Paste".into(),
            select_all: "Select All".into(),
            fullscreen: "Toggle Full Screen".into(),
            minimize: "Minimize".into(),
            zoom: "Zoom".into(),
            close_window: "Close Window".into(),
        }
    }
}

/// Tray item and notification titles of the human control (#568).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ControlTexts {
    pub menu_pause: String,
    pub menu_resume: String,
    /// Word the tray tooltip adds while all automation is halted (#1333).
    pub tooltip_paused: String,
    pub alert_question: String,
    pub alert_stalled: String,
    pub alert_merge_failed: String,
    pub alert_host_wait: String,
    /// Title of a wait that became a lasting blockade (#2532); the body is the wait's own.
    pub alert_wait_escalated: String,
    /// Body when no host of that name is set up here: `{repo}`, `{number}`, `{host}` (#735).
    pub alert_host_wait_missing: String,
    /// Body when the matching host is set up but offline: `{repo}`, `{number}`, `{host}`.
    pub alert_host_wait_offline: String,
    /// Body when the cause of the offline machine is known (#2538): `{repo}`, `{number}`,
    /// `{host}` and `{cause}`, one of the sentences below that names the step.
    pub alert_host_wait_cause: String,
    pub cause_name_unresolved: String,
    pub cause_no_answer: String,
    pub cause_ssh_closed: String,
    pub cause_login_refused: String,
    pub cause_host_key_changed: String,
    pub cause_satellite_failed: String,
    /// Body when the matching machine answers but its disk is nearly full (#1643): `{repo}`,
    /// `{number}`, `{host}` (the machine).
    pub alert_host_wait_disk: String,
    /// Body when the matching machine's build budget has no room for the build of the issue's
    /// repository (#1804): `{repo}`, `{number}`, `{host}` (the machine).
    pub alert_host_wait_build: String,
    /// Body when no host has the required system (#750): `{repo}`, `{number}`, `{host}`.
    pub alert_host_wait_os: String,
    /// Body when the coding agent is missing on the matching host (#750).
    pub alert_host_wait_agent: String,
    /// Body when no machine has a command the issue needs: `{repo}`, `{number}`, `{host}` (the
    /// commands); points to the repository's checkout files.
    pub alert_host_wait_tool: String,
    /// Title when the source of a checkout file is missing on this computer.
    pub alert_checkout_missing: String,
    /// Body of that notification: `{repo}`, `{files}` (the configured paths).
    pub alert_checkout_missing_body: String,
    /// Body of a merge the forge refused the access for (`alerts::MergeCause::Auth`, the one
    /// merge cause that notifies): `{repo}`, `{number}`.
    pub alert_merge_auth: String,
    /// Bodies of a merge a repository setting refuses (#942), pointing at the card in "Asked of
    /// me": the merge account is not allowed (`{login}`, `{branch}`), a required check never
    /// reports (`{checks}`), approvals are missing (`{approvals}` of `{required}`), and a refusal
    /// whose rule could not be read or explained (`{branch}`). All with `{repo}`, `{number}`.
    pub alert_block_allowlist: String,
    pub alert_block_check_missing: String,
    /// Body of a required check that reports elsewhere and did not run for the head, after
    /// Gitoodo started it again without result (`{checks}`, `{repo}`, `{number}`).
    pub alert_block_check_not_run: String,
    pub alert_block_approvals: String,
    /// Body of a merge Gitoodo holds for the repository's promises (#2349): `{checks}` (the
    /// promises), `{repo}`, `{number}`.
    pub alert_block_promise: String,
    pub alert_block_unknown: String,
    /// Title and bodies when `orchestration.json` cannot be used (M9): `{path}`, and in the
    /// positioned body `{line}` and `{column}`.
    pub alert_config_invalid: String,
    pub alert_config_invalid_body: String,
    pub alert_config_invalid_at: String,
    /// Body of a question (#939): `{repo}`, `{number}` and `{question}` (its first line, or the
    /// issue's title).
    pub alert_question_body: String,
    /// Body of a question whose text could not be read in time: `{repo}`, `{number}`.
    pub alert_question_waiting: String,
    /// Body of an issue stuck after every retry: `{repo}`, `{number}`.
    pub alert_stalled_body: String,
    /// Body when an alert has nothing more specific to say: `{repo}`, `{number}`.
    pub alert_item: String,
    /// Added to the body when one notification stands for several alike at once: `{count}`.
    pub alert_more: String,
    /// Titles of a machine fault (#982) on this computer: agent missing, signed out, other start
    /// error; and on a worker machine (`{host}`).
    pub alert_machine_agent: String,
    pub alert_machine_login: String,
    pub alert_machine_start: String,
    pub alert_machine_remote: String,
    /// Bodies of a machine fault: that new workers wait, and the next step (`{host}` remote).
    pub alert_machine_agent_body: String,
    pub alert_machine_login_body: String,
    pub alert_machine_start_body: String,
    pub alert_machine_remote_body: String,
    /// A worker machine without its copy of a repository (#965): `{host}`, `{repo}`.
    pub alert_machine_checkout_body: String,
    /// The same, when git on this computer could not reach the forge for the copy (#2068):
    /// `{host}`, `{repo}`.
    pub alert_machine_local_git_body: String,
    /// A worker machine Gitoodo could not update by itself (#1181): `{host}`, `{reason}` (one of
    /// [`Self::alert_update_reasons`]).
    pub alert_machine_outdated_body: String,
    /// A worker machine no Gitoodo build exists for (#1181): `{host}`.
    pub alert_machine_no_build_body: String,
    /// What failed in an automatic update, by reason (`satellite_update::Notice::reason`); a
    /// missing one is said in English.
    pub alert_update_reasons: std::collections::BTreeMap<String, String>,
}

impl Default for ControlTexts {
    fn default() -> Self {
        Self {
            menu_pause: "Pause automation".into(),
            menu_resume: "Resume automation".into(),
            tooltip_paused: "Stopped".into(),
            alert_question: "A worker asks a question".into(),
            alert_stalled: "An issue needs you".into(),
            alert_merge_failed: "A merge needs you".into(),
            alert_host_wait: "An issue waits for its worker machine".into(),
            alert_wait_escalated: "Blocked until you act".into(),
            alert_host_wait_missing:
                "#{number} in {repo} is marked for the machine “{host}” (label host:{host}), which does not exist here. Under Settings → Worker machines, give this machine that name, set it up or remove the label."
                    .into(),
            alert_host_wait_offline:
                "#{number} in {repo} waits for the worker machine “{host}”, which does not answer. Start it or check it under Settings → Worker machines."
                    .into(),
            alert_host_wait_cause:
                "#{number} in {repo} waits for the worker machine “{host}”. {cause} Details under Settings → Worker machines."
                    .into(),
            cause_name_unresolved:
                "This name cannot be resolved in this network. Remove the machine and add it again with the right name or its IP address."
                    .into(),
            cause_no_answer:
                "The machine does not answer: it is asleep, switched off or not in this network. Wake it up or switch it on, then check again."
                    .into(),
            cause_ssh_closed:
                "The machine is in the network, but its SSH service accepts no connection. Turn on remote login (SSH) there or add the machine again with the right port."
                    .into(),
            cause_login_refused:
                "The machine refuses the sign-in. Remove it and add it again to set up the sign-in anew."
                    .into(),
            cause_host_key_changed:
                "The machine presents another host key than the confirmed one. If it was set up again, remove it and add it again to confirm the new key."
                    .into(),
            cause_satellite_failed:
                "The machine is reachable, but Gitoodo does not start there. Gitoodo tries again by itself; if it stays this way, restart the machine."
                    .into(),
            alert_host_wait_disk:
                "#{number} in {repo} waits for the worker machine “{host}”: it answers, but its disk is nearly full. Free up space there and the issue starts."
                    .into(),
            alert_host_wait_build:
                "#{number} in {repo} waits for “{host}”: Gitoodo's build output there has reached its budget. The issue starts once running workers have cleaned up their build output, or raise the budget under Settings → Storage."
                    .into(),
            alert_host_wait_os:
                "#{number} in {repo} needs a worker machine with “{host}”, and none is set up here. Add one under Settings → Worker machines or remove the label."
                    .into(),
            alert_host_wait_agent:
                "#{number} in {repo} waits for “{host}”, where the coding agent is missing or signed out. Install it there or sign in."
                    .into(),
            alert_host_wait_tool:
                "#{number} in {repo} waits for a machine with the command “{host}”, which no machine has. If that command only fetches git-ignored files such as .env, set them up as checkout files under Settings → the repository → Workers and remove the tool: label."
                    .into(),
            alert_checkout_missing: "Checkout file missing".into(),
            alert_checkout_missing_body:
                "{repo}: the source of the checkout file {files} is missing on this computer. Workers start without it; fix the path under Settings → the repository → Workers → Checkout files."
                    .into(),
            alert_merge_auth:
                "#{number} in {repo} is done, but Gitoodo may not merge it: the forge refused access. Check the account's token and its right to merge under Settings → Accounts & repositories."
                    .into(),
            alert_block_allowlist:
                "#{number} in {repo} waits: the account {login} may not merge into {branch}. Allow it under “Asked of me”."
                    .into(),
            alert_block_check_missing:
                "#{number} in {repo} waits for the required check {checks}, which reports no result. Details under “Asked of me”."
                    .into(),
            alert_block_check_not_run:
                "#{number} in {repo} waits: the required check {checks} runs on other commits but did not run for this one, even after Gitoodo started it again. Details under “Asked of me”."
                    .into(),
            alert_block_approvals:
                "#{number} in {repo} waits for approvals ({approvals} of {required}). Details under “Asked of me”."
                    .into(),
            alert_block_promise:
                "#{number} in {repo} waits: the promise {checks} was not checked or its check failed. Details under “Asked of me”."
                    .into(),
            alert_block_unknown:
                "#{number} in {repo} could not be merged: the branch protection of {branch} refused it. Details under “Asked of me”."
                    .into(),
            alert_config_invalid: "The orchestrator settings are invalid".into(),
            alert_config_invalid_body:
                "{path} cannot be used. Running workers continue with the last valid settings; no new work starts until the file is fixed."
                    .into(),
            alert_config_invalid_at:
                "{path} cannot be used (line {line}, column {column}). Running workers continue with the last valid settings; no new work starts until the file is fixed."
                    .into(),
            alert_question_body: "#{number} in {repo}: {question}".into(),
            alert_question_waiting: "#{number} in {repo} waits for your answer.".into(),
            alert_stalled_body:
                "#{number} in {repo}: Gitoodo could not finish it on its own, even after several tries. Open it to see where it is stuck and decide how to go on."
                    .into(),
            alert_item: "#{number} in {repo}".into(),
            alert_more: "And {count} more like it.".into(),
            alert_machine_agent: "Coding agent not found on this computer".into(),
            alert_machine_login: "The coding agent is signed out on this computer".into(),
            alert_machine_start: "Workers cannot start on this computer".into(),
            alert_machine_remote: "Workers cannot start on {host}".into(),
            alert_machine_agent_body:
                "New workers are paused. Install the coding agent or enter its full path under Settings → Dispatcher → Worker program. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_login_body:
                "New workers are paused. Sign in to the coding agent on this computer. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_start_body:
                "New workers are paused; the status page shows the reason. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_remote_body:
                "New workers on {host} are paused. Check the coding agent and its sign-in there. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_checkout_body:
                "{host} has no copy of {repo} and could not create one. Check that git on {host} can reach the forge and has access. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_local_git_body:
                "This computer cannot reach the forge with git, so {host} gets no copy of {repo}. On a Mac, allow Gitoodo in System Settings → Privacy & Security → Local Network, or quit and reopen Gitoodo if its services still run an older program. Gitoodo retries by itself; the issues stay in the queue."
                    .into(),
            alert_machine_outdated_body:
                "Gitoodo could not update {host} automatically: {reason}. New workers there wait; running ones go on. “Update” in Settings → Worker machines tries again."
                    .into(),
            alert_machine_no_build_body:
                "No Gitoodo build fits the system of {host}, so it is not updated automatically. New workers there wait; running ones go on."
                    .into(),
            alert_update_reasons: std::collections::BTreeMap::new(),
        }
    }
}

impl Default for UiTexts {
    fn default() -> Self {
        Self {
            menu_open: "Open".into(),
            menu_sync: "Sync now".into(),
            menu_settings: "Settings".into(),
            menu_quit: "Quit".into(),
            menu_app_settings: "Settings…".into(),
            tooltip_waiting: "Gitoodo · Waiting: {total}".into(),
            tooltip_unseen: "Gitoodo · Waiting: {total} · New: {unseen}".into(),
            toast_question: "New question".into(),
            toast_summary: "New questions: {questions}".into(),
            chat_repo: "Repo".into(),
            chat_due: "Due".into(),
            chat_open: "Open".into(),
            chat_more: "More questions waiting: {count}".into(),
            chat_test_title: "Gitoodo test message".into(),
            chat_digest: default_chat_digest(),
            chat_forwarded: default_chat_forwarded(),
            reminder_title: "Question due soon".into(),
            digits: "0123456789".into(),
            control: ControlTexts::default(),
            menu_bar: MenuBarTexts::default(),
            services: ServicesTexts::default(),
            limits: LimitTexts::default(),
        }
    }
}

impl UiTexts {
    /// `value` in the digits of the language.
    #[must_use]
    pub fn number(&self, value: impl ToString) -> String {
        localize_digits(&value.to_string(), &self.digits)
    }

    /// `template` with each `{name}` replaced by its number in the digits of the language.
    #[must_use]
    pub fn fill(&self, template: &str, vars: &[(&str, u64)]) -> String {
        vars.iter()
            .fold(template.to_owned(), |text, (name, value)| {
                text.replace(&format!("{{{name}}}"), &self.number(value))
            })
    }

    #[must_use]
    pub fn chat(&self) -> ChatTexts {
        ChatTexts {
            repo: self.chat_repo.clone(),
            due: self.chat_due.clone(),
            open: self.chat_open.clone(),
            more: self.chat_more.clone(),
            test_title: self.chat_test_title.clone(),
            digest: self.chat_digest.clone(),
            forwarded: self.chat_forwarded.clone(),
            digits: self.digits.clone(),
        }
    }

    /// The texts with every empty or overlong field replaced by its English default, every such
    /// update reason dropped (said in English then) and wrong digits replaced by 0 to 9 (#1042).
    /// Returns the names of the replaced fields; one bad text never costs the others their language.
    fn sanitized(mut self) -> (Self, Vec<String>) {
        let fallback = Self::default();
        let mut replaced = Vec::new();
        macro_rules! check {
            ($($($field:ident).+),* $(,)?) => {
                $(
                    replace_unacceptable(
                        &mut self.$($field).+,
                        &fallback.$($field).+,
                        stringify!($($field).+),
                        &mut replaced,
                    );
                )*
            };
        }
        check!(
            menu_open,
            menu_sync,
            menu_settings,
            menu_quit,
            menu_app_settings,
            tooltip_waiting,
            tooltip_unseen,
            toast_question,
            toast_summary,
            chat_repo,
            chat_due,
            chat_open,
            chat_more,
            chat_test_title,
            chat_digest,
            chat_forwarded,
            reminder_title,
            control.menu_pause,
            control.menu_resume,
            control.tooltip_paused,
            control.alert_question,
            control.alert_stalled,
            control.alert_merge_failed,
            control.alert_host_wait,
            control.alert_wait_escalated,
            control.alert_host_wait_missing,
            control.alert_host_wait_offline,
            control.alert_host_wait_cause,
            control.cause_name_unresolved,
            control.cause_no_answer,
            control.cause_ssh_closed,
            control.cause_login_refused,
            control.cause_host_key_changed,
            control.cause_satellite_failed,
            control.alert_host_wait_disk,
            control.alert_host_wait_build,
            control.alert_host_wait_os,
            control.alert_host_wait_agent,
            control.alert_host_wait_tool,
            control.alert_checkout_missing,
            control.alert_checkout_missing_body,
            control.alert_merge_auth,
            control.alert_block_allowlist,
            control.alert_block_check_missing,
            control.alert_block_check_not_run,
            control.alert_block_approvals,
            control.alert_block_promise,
            control.alert_block_unknown,
            control.alert_config_invalid,
            control.alert_config_invalid_body,
            control.alert_config_invalid_at,
            control.alert_question_body,
            control.alert_question_waiting,
            control.alert_stalled_body,
            control.alert_item,
            control.alert_more,
            control.alert_machine_agent,
            control.alert_machine_login,
            control.alert_machine_start,
            control.alert_machine_remote,
            control.alert_machine_agent_body,
            control.alert_machine_login_body,
            control.alert_machine_start_body,
            control.alert_machine_remote_body,
            control.alert_machine_checkout_body,
            control.alert_machine_local_git_body,
            control.alert_machine_outdated_body,
            control.alert_machine_no_build_body,
            services.menu_running,
            services.menu_running_paused,
            services.menu_stop,
            limits.title,
            limits.five_hour,
            limits.week,
            limits.percent,
            limits.body,
            limits.paused,
            limits.age,
            limits.date_time,
            menu_bar.file,
            menu_bar.edit,
            menu_bar.view,
            menu_bar.window,
            menu_bar.about,
            menu_bar.services,
            menu_bar.hide,
            menu_bar.hide_others,
            menu_bar.quit,
            menu_bar.undo,
            menu_bar.redo,
            menu_bar.cut,
            menu_bar.copy,
            menu_bar.paste,
            menu_bar.select_all,
            menu_bar.fullscreen,
            menu_bar.minimize,
            menu_bar.zoom,
            menu_bar.close_window,
        );
        self.control.alert_update_reasons.retain(|reason, text| {
            let keep = acceptable(text);
            if !keep {
                replaced.push(format!("control.alert_update_reasons.{reason}"));
            }
            keep
        });
        if self.digits.chars().count() != 10 {
            replaced.push("digits".into());
            self.digits = fallback.digits;
        }
        (self, replaced)
    }
}

/// Puts `fallback` in place of an unacceptable `text` and notes the field `name`.
fn replace_unacceptable(text: &mut String, fallback: &str, name: &str, replaced: &mut Vec<String>) {
    if !acceptable(text) {
        replaced.push(name.replace(' ', ""));
        fallback.clone_into(text);
    }
}

/// A text that can be shown: not blank and at most [`MAX_TEXT_CHARS`] long.
fn acceptable(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_TEXT_CHARS
}

/// The texts currently in use.
#[derive(Default)]
pub struct TextsState(Mutex<UiTexts>);

impl TextsState {
    #[must_use]
    pub fn snapshot(&self) -> UiTexts {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Current texts, English when the state is not managed (tests, early start).
pub fn current<R: Runtime>(app: &AppHandle<R>) -> UiTexts {
    use tauri::Manager;
    app.try_state::<TextsState>()
        .map(|s| s.snapshot())
        .unwrap_or_default()
}

/// Takes over the texts of the UI language and applies them to the tray right away.
#[tauri::command]
pub fn set_ui_texts<R: Runtime>(app: AppHandle<R>, state: State<'_, TextsState>, texts: UiTexts) {
    let (texts, replaced) = texts.sanitized();
    for field in &replaced {
        tracing::warn!(event = "ui_texts", result = "field_replaced", field = %field, "ui text replaced by its English default");
    }
    {
        let mut current = state.0.lock().unwrap_or_else(PoisonError::into_inner);
        if *current == texts {
            return;
        }
        *current = texts;
    }
    crate::tray::apply_texts(&app);
    crate::app_menu::apply_texts(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_uses_the_digits_of_the_language() {
        let texts = UiTexts {
            digits: "٠١٢٣٤٥٦٧٨٩".into(),
            ..UiTexts::default()
        };
        assert_eq!(
            texts.fill("{total} / {unseen}", &[("total", 12), ("unseen", 3)]),
            "١٢ / ٣"
        );
        assert_eq!(texts.chat().more_title(4), "More questions waiting: ٤");
    }

    #[test]
    fn invalid_fields_fall_back_one_by_one() {
        let (texts, replaced) = UiTexts::default().sanitized();
        assert_eq!(texts, UiTexts::default());
        assert!(replaced.is_empty());

        let german = UiTexts {
            menu_open: "Öffnen".into(),
            menu_quit: " ".into(),
            digits: "012".into(),
            control: ControlTexts {
                alert_host_wait_missing: "x".repeat(MAX_TEXT_CHARS + 1),
                alert_update_reasons: [
                    ("network".to_owned(), "Netzwerk".to_owned()),
                    ("empty".to_owned(), String::new()),
                ]
                .into_iter()
                .collect(),
                ..ControlTexts::default()
            },
            menu_bar: MenuBarTexts {
                about: "Über {app}".into(),
                edit: String::new(),
                ..MenuBarTexts::default()
            },
            ..UiTexts::default()
        };
        let (texts, replaced) = german.sanitized();
        assert_eq!(
            replaced,
            [
                "menu_quit",
                "control.alert_host_wait_missing",
                "menu_bar.edit",
                "control.alert_update_reasons.empty",
                "digits"
            ]
        );
        // The good texts keep their language.
        assert_eq!(texts.menu_open, "Öffnen");
        assert_eq!(texts.menu_bar.about, "Über {app}");
        assert_eq!(texts.control.alert_update_reasons.len(), 1);
        // The bad ones say it in English.
        assert_eq!(texts.menu_quit, "Quit");
        assert_eq!(texts.menu_bar.edit, "Edit");
        assert_eq!(
            texts.control.alert_host_wait_missing,
            ControlTexts::default().alert_host_wait_missing
        );
        assert_eq!(texts.digits, "0123456789");
        // A text of exactly the limit is taken.
        let (_, replaced) = UiTexts {
            menu_open: "x".repeat(MAX_TEXT_CHARS),
            ..UiTexts::default()
        }
        .sanitized();
        assert!(replaced.is_empty());
    }

    #[test]
    fn the_limit_matches_the_frontend() {
        let source = include_str!("../../src/shell/nativeTexts.ts");
        assert!(
            source.contains(&format!("NATIVE_TEXT_MAX_CHARS = {MAX_TEXT_CHARS};")),
            "NATIVE_TEXT_MAX_CHARS in src/shell/nativeTexts.ts differs from MAX_TEXT_CHARS"
        );
    }

    #[test]
    fn the_frontend_shape_deserializes() {
        let json = serde_json::json!({
            "menuOpen": "Abrir", "menuSync": "Sincronizar", "menuSettings": "Ajustes",
            "menuQuit": "Salir", "menuAppSettings": "Ajustes…", "tooltipWaiting": "{total}", "tooltipUnseen": "{total} {unseen}",
            "toastQuestion": "q", "toastSummary": "{questions}",
            "chatRepo": "Repo", "chatDue": "Plazo", "chatOpen": "Abrir",
            "chatMore": "{count}", "chatTestTitle": "t", "reminderTitle": "r", "digits": "0123456789"
        });
        let texts: UiTexts = serde_json::from_value(json).unwrap();
        assert_eq!(texts.menu_open, "Abrir");
        assert_eq!(texts.menu_bar, MenuBarTexts::default());
        assert!(texts.sanitized().1.is_empty());
    }
}
