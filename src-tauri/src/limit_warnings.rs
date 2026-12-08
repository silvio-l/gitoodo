//! Usage-limit warnings (#759), app side: a loop reads the dispatcher's status once a minute in
//! orchestrator mode, lets the core decide which thresholds were crossed
//! (`gitoodo_core::usage_warnings`), keeps the fired state in the config directory and warns
//! where the user chose: a banner in the window (event) and a system notification.
//!
//! Clicking the notification brings the app forward; the window then opens the usage popover
//! once ([`limit_open_pending`]). A native click handler would need `unsafe` (forbidden here),
//! so the click is recognised as "the window gains focus while a warning is fresh".

use crate::commands::AppState;
use crate::texts::{LimitTexts, UiTexts};
use gitoodo_core::store::settings::AppMode;
use gitoodo_core::usage_warnings::{Fired, Warning, WindowKind};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime};
use time::OffsetDateTime;

/// A warning for the window's banner.
pub const EVENT_WARNING: &str = "limit-warning";
/// First round after the start (the dispatcher may still be starting), then every minute.
const FIRST_ROUND: Duration = Duration::from_secs(20);
const ROUND: Duration = Duration::from_secs(60);
/// How long after a system notification a focus of the window counts as its click.
const CLICK_WINDOW: Duration = Duration::from_secs(10 * 60);

/// When the last system notification of a warning was posted (for the click).
#[derive(Default)]
pub struct LimitWarnings {
    posted: Mutex<Option<Instant>>,
}

fn now_secs() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// Starts the loop.
pub fn spawn<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_ROUND).await;
        loop {
            round(&app).await;
            tokio::time::sleep(ROUND).await;
        }
    });
}

async fn round<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let settings = state.snapshot();
    if settings.app_mode != AppMode::Orchestrator {
        return;
    }
    let Some(status) = crate::dispatcher::current_status().await else {
        return;
    };
    let dir = state.dir().to_path_buf();
    let mut fired = Fired::load(&dir);
    let before = fired.clone();
    let config = &settings.limit_warnings;
    let warnings = fired.step(config, &status, now_secs());
    if fired != before
        && let Err(err) = fired.save(&dir)
    {
        tracing::warn!(event = "limit_warning", error = %err, "fired thresholds not saved");
    }
    if warnings.is_empty() {
        return;
    }
    let texts = crate::texts::current(app);
    for warning in &warnings {
        tracing::info!(
            event = "limit_warning",
            agent = ?warning.agent,
            window = ?warning.window,
            threshold = warning.threshold,
            "usage limit warning"
        );
        if config.in_app {
            app.emit(EVENT_WARNING, warning).ok();
        }
        // The app's notification switch applies too; the OS permission is checked by `notify`.
        if config.system && !settings.notifications.is_empty() {
            let (title, body) = notification(&texts, warning, now_secs());
            crate::notify::show(app, title, body, None);
            if let Some(limits) = app.try_state::<LimitWarnings>() {
                *limits
                    .posted
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
            }
        }
    }
}

/// Whether the window should open the usage popover now: once after a warning notification,
/// when the window gains focus within [`CLICK_WINDOW`] (the click on the notification).
#[tauri::command]
pub fn limit_open_pending(state: tauri::State<'_, LimitWarnings>) -> bool {
    let mut posted = state
        .posted
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let fresh = posted.is_some_and(|at| at.elapsed() <= CLICK_WINDOW);
    *posted = None;
    fresh
}

const fn agent_name(agent: gitoodo_core::agent::AgentKind) -> &'static str {
    use gitoodo_core::agent::AgentKind;
    match agent {
        AgentKind::ClaudeCode => "Claude Code",
        AgentKind::Codex => "Codex",
        AgentKind::Gemini => "Gemini CLI",
        AgentKind::OpenCode => "OpenCode",
        AgentKind::Pi => "Pi",
        AgentKind::Acp => "ACP agent",
        AgentKind::Antigravity => "Antigravity",
    }
}

/// Reset time in the local zone: "14:05" within a day, else with the date.
fn reset_text(texts: &UiTexts, limits: &LimitTexts, resets_at: i64, now: i64) -> String {
    let offset = crate::reminder::local_offset();
    let Ok(at) = OffsetDateTime::from_unix_timestamp(resets_at) else {
        return String::new();
    };
    let at = at.to_offset(offset);
    let time = texts.number(format!("{:02}:{:02}", at.hour(), at.minute()));
    if resets_at - now < 24 * 3600 {
        return time;
    }
    limits
        .date_time
        .replace("{day}", &texts.number(at.day()))
        .replace("{month}", &texts.number(u8::from(at.month())))
        .replace("{time}", &time)
}

/// Title and body of the system notification in the UI language.
fn notification(texts: &UiTexts, warning: &Warning, now: i64) -> (String, String) {
    let limits = &texts.limits;
    let percent = |n: u8| limits.percent.replace("{n}", &texts.number(n));
    let window = match warning.window {
        WindowKind::FiveHour => &limits.five_hour,
        WindowKind::SevenDay => &limits.week,
    };
    let title = limits
        .title
        .replace("{agent}", agent_name(warning.agent))
        .replace("{window}", window)
        .replace("{percent}", &percent(warning.percent));
    let reset = warning
        .resets_at
        .map(|r| reset_text(texts, limits, r, now))
        .unwrap_or_default();
    let mut body = limits
        .body
        .replace("{threshold}", &percent(warning.threshold))
        .replace("{time}", &reset);
    if warning.paused && !reset.is_empty() {
        body.push(' ');
        body.push_str(&limits.paused.replace("{time}", &reset));
    }
    if let Some(age) = warning.age_secs {
        body.push(' ');
        body.push_str(&texts.fill(
            &limits.age,
            &[("minutes", u64::try_from(age / 60).unwrap_or(0))],
        ));
    }
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::AgentKind;

    fn warning(paused: bool, age_secs: Option<i64>) -> Warning {
        Warning {
            agent: AgentKind::ClaudeCode,
            window: WindowKind::FiveHour,
            percent: 96,
            threshold: 95,
            resets_at: Some(3600),
            paused,
            age_secs,
        }
    }

    #[test]
    fn the_notification_names_agent_window_and_what_happens_next() {
        let texts = UiTexts::default();
        let (title, body) = notification(&texts, &warning(false, None), 0);
        assert_eq!(title, "Claude Code: 5-hour window at 96%");
        assert!(body.starts_with("Warning threshold 95% reached."), "{body}");
        assert!(!body.contains("New workers"));
        let (_, body) = notification(&texts, &warning(true, Some(240)), 0);
        assert!(body.contains("New workers start again from"), "{body}");
        assert!(body.ends_with("As of 4 min ago."), "{body}");
    }

    #[test]
    fn a_far_reset_carries_its_date() {
        let texts = UiTexts::default();
        let far = reset_text(&texts, &texts.limits, 3 * 24 * 3600, 0);
        assert!(far.contains('/'), "{far}");
        let near = reset_text(&texts, &texts.limits, 3600, 0);
        assert_eq!(near.len(), 5, "{near}");
    }
}
