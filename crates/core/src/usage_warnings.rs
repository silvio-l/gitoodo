//! Warnings when a coding agent nears its usage limit (#759), as pure logic: the user's choice
//! (switch, thresholds per window and optionally per agent, where to warn), the per-window state
//! of which thresholds already fired, and the step that turns a dispatcher status into the
//! warnings due now. Time is passed in; nothing here posts, reads a clock or touches a file
//! except [`Fired::load`] and [`Fired::save`].
//!
//! Rules: a threshold fires once when a window reaches it; it re-arms when the window resets (a
//! new period) or the value drops more than [`HYSTERESIS`] points below it. Stale values never
//! warn and do not re-arm either.

use crate::agent::AgentKind;
use crate::dispatcher_rpc::DispatcherStatus;
use crate::orchestration::dispatch::usage::{STALE_AFTER_SECS, Window};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Points below a threshold the value must drop before that threshold can fire again.
pub const HYSTERESIS: u8 = 5;
/// Most thresholds per window.
pub const MAX_THRESHOLDS: usize = 4;
/// A reset time that moved forward by more than this starts a new period (reported reset times
/// jitter by a second or so between sources).
const NEW_PERIOD_SECS: i64 = 300;
/// From this age on the warning names how old the value is (e.g. "As of 4 min ago").
pub const AGE_NOTE_SECS: i64 = 120;
/// File of [`Fired`] in the config directory.
pub const FIRED_FILE: &str = "usage-warnings.json";

/// Thresholds (percent) of the two windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    pub five_hour: Vec<u8>,
    pub seven_day: Vec<u8>,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            five_hour: vec![80, 95],
            seven_day: vec![80, 95],
        }
    }
}

impl Thresholds {
    /// Whether both lists hold only 1 to 100, no value twice and at most [`MAX_THRESHOLDS`].
    #[must_use]
    pub fn valid(&self) -> bool {
        [&self.five_hour, &self.seven_day].into_iter().all(|list| {
            let unique: BTreeSet<u8> = list.iter().copied().collect();
            list.len() <= MAX_THRESHOLDS
                && unique.len() == list.len()
                && list.iter().all(|p| (1..=100).contains(p))
        })
    }

    /// Drops values outside 1 to 100 and duplicates, sorts, keeps at most [`MAX_THRESHOLDS`]
    /// (hand-edited files).
    pub fn normalize(&mut self) {
        for list in [&mut self.five_hour, &mut self.seven_day] {
            let set: BTreeSet<u8> = list
                .iter()
                .copied()
                .filter(|p| (1..=100).contains(p))
                .collect();
            *list = set.into_iter().take(MAX_THRESHOLDS).collect();
        }
    }

    fn of(&self, window: WindowKind) -> &[u8] {
        match window {
            WindowKind::FiveHour => &self.five_hour,
            WindowKind::SevenDay => &self.seven_day,
        }
    }
}

/// The user's choice; part of the app settings (`limit_warnings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WarningConfig {
    pub enabled: bool,
    /// Thresholds for every agent without its own entry.
    pub thresholds: Thresholds,
    /// Own thresholds per agent id (`claude_code`, `codex`) when several agents report limits.
    pub per_agent: BTreeMap<String, Thresholds>,
    /// Banner in the window and the emphasized status-bar label.
    pub in_app: bool,
    /// System notification.
    pub system: bool,
}

impl Default for WarningConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            thresholds: Thresholds::default(),
            per_agent: BTreeMap::new(),
            in_app: true,
            system: true,
        }
    }
}

impl WarningConfig {
    #[must_use]
    pub fn thresholds_for(&self, agent: AgentKind) -> &Thresholds {
        self.per_agent
            .get(agent_id(agent))
            .unwrap_or(&self.thresholds)
    }

    pub fn normalize(&mut self) {
        self.thresholds.normalize();
        for t in self.per_agent.values_mut() {
            t.normalize();
        }
        self.per_agent
            .retain(|id, _| matches!(id.as_str(), "claude_code" | "codex" | "gemini"));
    }
}

/// The id the settings and the state file use for an agent.
#[must_use]
pub const fn agent_id(agent: AgentKind) -> &'static str {
    agent.id()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    FiveHour,
    SevenDay,
}

impl WindowKind {
    const fn id(self) -> &'static str {
        match self {
            Self::FiveHour => "five_hour",
            Self::SevenDay => "seven_day",
        }
    }
}

/// Which thresholds fired in which window period; kept in the config directory so a restart
/// does not repeat a warning.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fired {
    /// Key `<agent>/<window>`.
    pub windows: BTreeMap<String, FiredWindow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FiredWindow {
    /// Reset time of the period the thresholds fired in (unix seconds).
    pub resets_at: Option<i64>,
    pub thresholds: BTreeSet<u8>,
}

/// One warning due now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub agent: AgentKind,
    pub window: WindowKind,
    pub percent: u8,
    /// The highest threshold crossed in this step.
    pub threshold: u8,
    pub resets_at: Option<i64>,
    /// The dispatcher's pause threshold applies: new workers of this agent wait until the reset.
    pub paused: bool,
    /// Age of the value in seconds when it is [`AGE_NOTE_SECS`] or older, else `None`.
    pub age_secs: Option<i64>,
}

impl Fired {
    /// Reads the state; a missing or broken file is an empty one.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(FIRED_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the state atomically.
    ///
    /// # Errors
    /// The directory is not writable.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!("{FIRED_FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join(FIRED_FILE))
    }

    /// One step: updates the state from `status` and returns the warnings due now. Nothing fires
    /// while the switch is off, but the state still follows resets and drops, so switching on
    /// does not replay old crossings as new.
    pub fn step(
        &mut self,
        config: &WarningConfig,
        status: &DispatcherStatus,
        now: i64,
    ) -> Vec<Warning> {
        let mut out = Vec::new();
        for provider in &status.providers {
            let usage = &provider.usage;
            let Some(updated) = usage.updated_at else {
                continue;
            };
            let age = now - updated;
            // Never on stale values (and a value from the future is not trusted either).
            if usage.stale || !(0..=STALE_AFTER_SECS).contains(&age) {
                continue;
            }
            let thresholds = config.thresholds_for(provider.agent);
            for (kind, window) in [
                (WindowKind::FiveHour, usage.five_hour),
                (WindowKind::SevenDay, usage.seven_day),
            ] {
                let Some(window) = window else { continue };
                let key = format!("{}/{}", agent_id(provider.agent), kind.id());
                let entry = self.windows.entry(key).or_default();
                let crossed = advance(entry, window, thresholds.of(kind), now);
                if config.enabled
                    && let Some(threshold) = crossed
                {
                    let percent = window.effective_percent(now);
                    out.push(Warning {
                        agent: provider.agent,
                        window: kind,
                        percent,
                        threshold,
                        resets_at: window.resets_at,
                        paused: percent >= status.threshold_percent,
                        age_secs: (age >= AGE_NOTE_SECS).then_some(age),
                    });
                }
            }
        }
        out
    }
}

/// Moves one window's state forward; returns the highest threshold that newly fired.
fn advance(entry: &mut FiredWindow, window: Window, thresholds: &[u8], now: i64) -> Option<u8> {
    let new_period = match (entry.resets_at, window.resets_at) {
        (Some(old), Some(new)) => new > old + NEW_PERIOD_SECS || now >= old,
        (Some(old), None) => now >= old,
        _ => false,
    };
    if new_period {
        entry.thresholds.clear();
    }
    if window.resets_at.is_some() {
        entry.resets_at = window.resets_at;
    }
    let percent = window.effective_percent(now);
    entry
        .thresholds
        .retain(|t| percent.saturating_add(HYSTERESIS) >= *t);
    let mut crossed = None;
    for t in thresholds {
        if percent >= *t && entry.thresholds.insert(*t) {
            crossed = crossed.max(Some(*t));
        }
    }
    crossed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::dispatch::pool::ProviderUsage;
    use crate::orchestration::dispatch::usage::UsageStatus;

    const RESET: i64 = 100_000;

    fn status(
        five: Option<u8>,
        week: Option<u8>,
        updated_at: i64,
        resets_at: i64,
    ) -> DispatcherStatus {
        let w = |p: u8| Window {
            percent: p,
            resets_at: Some(resets_at),
        };
        let usage = UsageStatus {
            five_hour: five.map(w),
            seven_day: week.map(w),
            models: BTreeMap::new(),
            updated_at: Some(updated_at),
            stale: false,
            source: None,
            problem: None,
            seeded: false,
            weeks: Vec::new(),
            daily_runs: Vec::new(),
        };
        DispatcherStatus {
            host_sleep: Default::default(),
            usage_agent: Some(AgentKind::ClaudeCode),
            providers: vec![ProviderUsage {
                subscription_ended: false,
                share: None,
                agent: AgentKind::ClaudeCode,
                ready: true,
                usage: usage.clone(),
                blocked: false,
                locked_until: None,
                wait: None,
                login: None,
            }],
            usage,
            threshold_percent: 90,
            throttled: false,
            locked_until: None,
            workers: 0,
            max_workers: 2,
            queued: 0,
            host_waits: 0,
            disk_low: false,
            host_wait_reasons: BTreeMap::new(),
            unknown_hosts: BTreeMap::new(),
            missing_platforms: BTreeMap::new(),
            host_wait_machines: BTreeMap::new(),
            host_wait_offline_causes: BTreeMap::new(),
            host_wait_escalated: BTreeMap::new(),
            config_problem: None,
            last_round: None,
            machine_faults: Vec::new(),
            machine_updates: Vec::new(),
            disk: None,
            disk_hosts: BTreeMap::new(),
            signed_out: BTreeMap::new(),
            login_offer: Vec::new(),
            transferred: BTreeMap::new(),
            stranded: Vec::new(),
            accounts: Vec::new(),
            other_account: std::collections::BTreeMap::new(),
            carry: std::collections::BTreeMap::new(),
            machines: Vec::new(),
            places: Vec::new(),
            machine_models: Vec::new(),
            machine_usage: Vec::new(),
            stopped: None,
            full_disk_access: None,
            carry_leaving: Vec::new(),
            branch_notices: Vec::new(),
            files: std::collections::BTreeMap::new(),
            resolver: None,
        }
    }

    fn fired(warnings: &[Warning]) -> Vec<(WindowKind, u8)> {
        warnings.iter().map(|w| (w.window, w.threshold)).collect()
    }

    #[test]
    fn a_crossing_warns_once_per_threshold() {
        let config = WarningConfig::default();
        let mut state = Fired::default();
        assert!(
            state
                .step(&config, &status(Some(50), Some(10), 0, RESET), 0)
                .is_empty()
        );
        let w = state.step(&config, &status(Some(82), Some(10), 60, RESET), 60);
        assert_eq!(fired(&w), [(WindowKind::FiveHour, 80)]);
        assert!(!w[0].paused, "below the dispatcher's 90 %");
        // Same value, later: no repeat.
        assert!(
            state
                .step(&config, &status(Some(84), Some(10), 120, RESET), 120)
                .is_empty()
        );
        // A jump over two thresholds gives one warning for the higher one.
        let mut jump = Fired::default();
        let w = jump.step(&config, &status(Some(97), None, 0, RESET), 0);
        assert_eq!(fired(&w), [(WindowKind::FiveHour, 95)]);
        assert!(w[0].paused, "at or above the dispatcher's threshold");
        assert!(
            jump.step(&config, &status(Some(98), None, 30, RESET), 30)
                .is_empty()
        );
    }

    #[test]
    fn hysteresis_rearms_only_after_a_real_drop() {
        let config = WarningConfig::default();
        let mut state = Fired::default();
        assert_eq!(
            state
                .step(&config, &status(Some(81), None, 0, RESET), 0)
                .len(),
            1
        );
        // Wobbling around the threshold does not repeat.
        assert!(
            state
                .step(&config, &status(Some(78), None, 10, RESET), 10)
                .is_empty()
        );
        assert!(
            state
                .step(&config, &status(Some(80), None, 20, RESET), 20)
                .is_empty()
        );
        // More than five points below re-arms; the next crossing warns again.
        assert!(
            state
                .step(&config, &status(Some(74), None, 30, RESET), 30)
                .is_empty()
        );
        assert_eq!(
            state
                .step(&config, &status(Some(80), None, 40, RESET), 40)
                .len(),
            1
        );
    }

    #[test]
    fn a_window_reset_starts_a_new_period() {
        let config = WarningConfig::default();
        let mut state = Fired::default();
        assert_eq!(
            state
                .step(&config, &status(Some(85), None, 0, RESET), 0)
                .len(),
            1
        );
        // Jitter of the reset time is the same period.
        assert!(
            state
                .step(&config, &status(Some(86), None, 10, RESET + 1), 10)
                .is_empty()
        );
        // The next period climbs again: it warns again.
        let next = RESET + 5 * 3600;
        assert!(
            state
                .step(
                    &config,
                    &status(Some(5), None, RESET + 10, next),
                    RESET + 10
                )
                .is_empty()
        );
        assert_eq!(
            state
                .step(
                    &config,
                    &status(Some(81), None, RESET + 20, next),
                    RESET + 20
                )
                .len(),
            1
        );
    }

    #[test]
    fn stale_values_never_warn() {
        let config = WarningConfig::default();
        let mut state = Fired::default();
        let mut old = status(Some(99), Some(99), 0, RESET);
        assert!(
            state.step(&config, &old, STALE_AFTER_SECS + 1).is_empty(),
            "too old"
        );
        old.providers[0].usage.stale = true;
        old.providers[0].usage.updated_at = Some(10);
        assert!(state.step(&config, &old, 10).is_empty(), "marked stale");
        assert!(state.windows.is_empty(), "nothing recorded either");
        // Fresh but a few minutes old: warns and says how old.
        let w = state.step(&config, &status(Some(81), None, 0, RESET), 200);
        assert_eq!(w[0].age_secs, Some(200));
    }

    #[test]
    fn off_switch_and_per_agent_thresholds() {
        let off = WarningConfig {
            enabled: false,
            ..WarningConfig::default()
        };
        let mut state = Fired::default();
        assert!(
            state
                .step(&off, &status(Some(85), None, 0, RESET), 0)
                .is_empty()
        );
        // Switching on later does not replay the crossing that happened while off.
        assert!(
            state
                .step(
                    &WarningConfig::default(),
                    &status(Some(85), None, 10, RESET),
                    10
                )
                .is_empty()
        );
        let mut own = WarningConfig::default();
        own.per_agent.insert(
            "claude_code".into(),
            Thresholds {
                five_hour: vec![50],
                seven_day: vec![],
            },
        );
        let mut state = Fired::default();
        let w = state.step(&own, &status(Some(60), Some(99), 0, RESET), 0);
        assert_eq!(
            fired(&w),
            [(WindowKind::FiveHour, 50)],
            "no weekly thresholds"
        );
    }

    #[test]
    fn fired_state_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let config = WarningConfig::default();
        let mut state = Fired::default();
        assert_eq!(
            state
                .step(&config, &status(Some(85), None, 0, RESET), 0)
                .len(),
            1
        );
        state.save(dir.path()).unwrap();
        let mut again = Fired::load(dir.path());
        assert!(
            again
                .step(&config, &status(Some(85), None, 10, RESET), 10)
                .is_empty()
        );
        std::fs::write(dir.path().join(FIRED_FILE), "nope").unwrap();
        assert_eq!(Fired::load(dir.path()), Fired::default());
    }

    #[test]
    fn threshold_validation_and_normalizing() {
        assert!(Thresholds::default().valid());
        let dup = Thresholds {
            five_hour: vec![80, 80],
            seven_day: vec![],
        };
        assert!(!dup.valid());
        let out = Thresholds {
            five_hour: vec![0, 101],
            seven_day: vec![],
        };
        assert!(!out.valid());
        let mut messy = Thresholds {
            five_hour: vec![95, 0, 80, 80, 101, 10, 20, 30],
            seven_day: vec![100],
        };
        messy.normalize();
        assert_eq!(messy.five_hour, [10, 20, 30, 80]);
        assert_eq!(messy.seven_day, [100]);
    }
}
