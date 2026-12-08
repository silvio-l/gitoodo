//! The status of a background step of the orchestrator (triage and the like) as the status page
//! shows it: switched on or off, its last activity, how much waits, and a fault that holds. One
//! shape for every step, so a new step is one more entry on the page, not a new kind of line.
//! No issue text, no tokens.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A failure must happen this many times in a row before the step reads as disturbed; a single
/// failed call is retried by itself and needs no word.
pub const FAILING_STREAK: u32 = 2;

/// Why a step does not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// No agent is installed that could run the step's (small) model.
    NoModel,
    /// The step's calls fail again and again; it retries by itself.
    Failing,
}

/// A fault as the step records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub kind: FaultKind,
    /// A short, token-free code of the cause (`timeout`, `invalid`, …).
    #[serde(default)]
    pub detail: String,
    /// Unix seconds of the first failure in the row.
    pub since: i64,
    /// Failures in a row.
    #[serde(default)]
    pub streak: u32,
}

/// What a step remembers for the status page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pulse {
    /// Key (`account/owner/repo#n`) of the issue last worked on.
    pub last_issue: Option<String>,
    /// Unix seconds of that work.
    pub last_at: Option<i64>,
    /// `account/owner/repo` -> issues that still wait after the last pass.
    pub waiting: BTreeMap<String, u32>,
    pub fault: Option<Fault>,
}

impl Pulse {
    /// The step worked on `issue`: a fault no longer holds.
    pub fn worked(&mut self, issue: &str, at: i64) {
        self.last_issue = Some(issue.to_owned());
        self.last_at = Some(at);
        self.fault = None;
    }

    /// The step failed (`kind`, `detail`): one more in the row, or a new row for another kind.
    pub fn failed(&mut self, kind: FaultKind, detail: &str, at: i64) {
        let fault = match self.fault.take() {
            Some(f) if f.kind == kind => Fault {
                detail: detail.to_owned(),
                streak: f.streak.saturating_add(1),
                ..f
            },
            _ => Fault {
                kind,
                detail: detail.to_owned(),
                since: at,
                streak: 1,
            },
        };
        self.fault = Some(fault);
    }

    /// The status for the page; `on`: the repositories where the step is switched on.
    #[must_use]
    pub fn status(&self, on: &[String]) -> StepStatus {
        let fault = self.fault.as_ref().filter(|f| holds(f)).map(|f| StepFault {
            kind: f.kind,
            detail: f.detail.clone(),
            since: f.since,
        });
        StepStatus {
            on: !on.is_empty(),
            last_issue: self.last_issue.clone(),
            last_at: self.last_at,
            waiting: on
                .iter()
                .filter_map(|repo| self.waiting.get(repo))
                .copied()
                .sum(),
            fault: if on.is_empty() { None } else { fault },
            current: None,
            current_host: None,
            current_since: None,
            held: false,
            system: None,
            triage: None,
        }
    }
}

/// A missing model holds at once; failing calls only when they repeat.
fn holds(fault: &Fault) -> bool {
    fault.kind == FaultKind::NoModel || fault.streak >= FAILING_STREAK
}

/// The fault the status page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepFault {
    pub kind: FaultKind,
    pub detail: String,
    pub since: i64,
}

/// One step's line on the status page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepStatus {
    /// Switched on for at least one repository whose autopilot is on.
    pub on: bool,
    pub last_issue: Option<String>,
    /// Unix seconds.
    pub last_at: Option<i64>,
    pub waiting: u32,
    pub fault: Option<StepFault>,
    /// Key of the issue the step works on right now (a step with long runs, like the resolver).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// The machine [`Self::current`] runs on, named for people (#1471).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_host: Option<String>,
    /// Unix seconds [`Self::current`] started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_since: Option<i64>,
    /// What waits is held back by a full disk (the disk guard), not by the step.
    #[serde(default)]
    pub held: bool,
    /// The system slots of the resolver ([`crate::system_slots`]), for the details;
    /// absent where the dispatcher did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemSlots>,
    /// Triage's budget and its pass over the older issues per repository
    /// ([`crate::triage::status`]); absent for the other steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage: Option<crate::triage::Detail>,
}

/// The system slots of the fleet ([`crate::system_slots`]): how many there are and how many
/// resolver runs hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemSlots {
    pub total: u32,
    pub used: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_shows_only_when_it_repeats_and_work_clears_it() {
        let on = vec!["a/o/r".to_owned()];
        let mut pulse = Pulse::default();
        pulse.failed(FaultKind::Failing, "timeout", 10);
        assert_eq!(pulse.status(&on).fault, None);
        pulse.failed(FaultKind::Failing, "invalid", 20);
        let fault = pulse.status(&on).fault.unwrap();
        assert_eq!(
            (fault.kind, fault.detail.as_str(), fault.since),
            (FaultKind::Failing, "invalid", 10)
        );
        pulse.worked("a/o/r#4", 30);
        let status = pulse.status(&on);
        assert_eq!(status.fault, None);
        assert_eq!(status.last_issue.as_deref(), Some("a/o/r#4"));
        assert_eq!(status.last_at, Some(30));
    }

    #[test]
    fn a_missing_model_shows_at_once_and_nothing_shows_when_off() {
        let on = vec!["a/o/r".to_owned()];
        let mut pulse = Pulse::default();
        pulse.failed(FaultKind::NoModel, "", 5);
        assert_eq!(
            pulse.status(&on).fault.map(|f| f.kind),
            Some(FaultKind::NoModel)
        );
        let off = pulse.status(&[]);
        assert!(!off.on);
        assert_eq!(off.fault, None);
    }

    #[test]
    fn only_switched_on_repositories_count_as_waiting() {
        let mut pulse = Pulse::default();
        pulse.waiting.insert("a/o/r".into(), 2);
        pulse.waiting.insert("a/o/s".into(), 3);
        assert_eq!(pulse.status(&["a/o/r".to_owned()]).waiting, 2);
        assert_eq!(
            pulse
                .status(&["a/o/r".to_owned(), "a/o/s".to_owned()])
                .waiting,
            5
        );
    }
}
