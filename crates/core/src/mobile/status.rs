//! The status page on the phone (#2115): the desktop's parts (app sync, dispatcher, workers,
//! services, …) with their state and short reason, its key figures and the workers running now.
//!
//! The parts and their texts come from the window: it already derives them for its status page
//! (`src/views/status/`) and publishes them, worded in every language of the phone, with
//! `set_mobile_status` (`src/views/status/phoneStatus.ts`), so the phone says exactly what the
//! desktop says. The running workers come from the dispatcher and the read model, as the
//! orchestrator's sessions do ([`super::orchestrator`]). Only read: the repair steps stay on the
//! desktop; a part with a problem carries one sentence of what to do at the computer.

use super::orchestrator::{SessionView, Sources, running_session};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The language the texts fall back to when the phone's is not there.
pub const FALLBACK_LANG: &str = "en";

/// The most rows and figures a published status may hold; the window publishes about ten.
pub const MAX_ENTRIES: usize = 32;

/// The longest text the window may publish, in bytes.
pub const MAX_TEXT: usize = 600;

/// A part's state, the desktop's `HealthState` (`src/views/status/model.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartState {
    Running,
    NeedsYou,
    Idle,
    Stopped,
    Off,
    Error,
}

/// The sentence at the top of the desktop's status page (`statusSummary`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryKind {
    /// All running.
    Ok,
    /// The emergency stop holds the orchestrator.
    Halted,
    /// Parts need the person.
    Needs,
    /// Parts are stopped.
    Stopped,
}

/// One line of the status page, without its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusRow {
    /// `app_sync`, `dispatcher`, `workers`, `triage`, `resolver`, `services`, `keychain`.
    pub id: String,
    pub state: PartState,
    /// The service manager restarts the part right now.
    #[serde(default)]
    pub restarting: bool,
}

/// One key figure without its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusFigure {
    /// `workers` (slots in use now), `starts` (workers started over the last day), `errors`
    /// (errors the services recorded over the last day).
    pub id: String,
    pub value: u64,
}

/// A line's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowTexts {
    pub name: String,
    pub state: String,
    /// Why it does not run, as the desktop's line says it; `None` for a line that is fine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For a line with a problem: what to do at the computer, in one sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo: Option<String>,
}

/// A figure's words in one language: its name, the figure as the desktop writes it and its line
/// below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FigureTexts {
    pub label: String,
    pub value: String,
    pub hint: String,
}

/// The status page's words in one language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusTexts {
    pub summary: String,
    #[serde(default)]
    pub rows: BTreeMap<String, RowTexts>,
    #[serde(default)]
    pub figures: BTreeMap<String, FigureTexts>,
}

/// What the window publishes: its status page without the repair steps, worded per language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopStatus {
    /// Unix milliseconds of the read the page shows; `None` before the first one finished.
    #[serde(default)]
    pub read_at: Option<i64>,
    pub summary: SummaryKind,
    /// How many parts need the person (`needs`).
    #[serde(default)]
    pub count: usize,
    pub rows: Vec<StatusRow>,
    #[serde(default)]
    pub figures: Vec<StatusFigure>,
    /// Language → words; every language of the phone (`src/i18n/define.ts`).
    pub texts: BTreeMap<String, StatusTexts>,
}

impl DesktopStatus {
    /// Whether what the window sent is in bounds: a handful of lines and short texts. A larger
    /// one is not kept, so a fault in the window never fills the phone's replies.
    #[must_use]
    pub fn in_bounds(&self) -> bool {
        let short = |text: &str| text.len() <= MAX_TEXT;
        self.rows.len() <= MAX_ENTRIES
            && self.figures.len() <= MAX_ENTRIES
            && self.texts.len() <= MAX_ENTRIES
            && self.texts.values().all(|texts| {
                short(&texts.summary)
                    && texts.rows.len() <= MAX_ENTRIES
                    && texts.figures.len() <= MAX_ENTRIES
                    && texts.rows.values().all(|row| {
                        short(&row.name)
                            && short(&row.state)
                            && row.reason.as_deref().is_none_or(short)
                            && row.todo.as_deref().is_none_or(short)
                    })
                    && texts
                        .figures
                        .values()
                        .all(|f| short(&f.label) && short(&f.value) && short(&f.hint))
            })
    }

    /// The words in `lang`, else in English, else in any language there is.
    fn texts_in(&self, lang: Option<&str>) -> Option<&StatusTexts> {
        lang.and_then(|lang| self.texts.get(lang))
            .or_else(|| self.texts.get(FALLBACK_LANG))
            .or_else(|| self.texts.values().next())
    }

    /// The page in one language, as the phone shows it.
    #[must_use]
    pub fn localized(&self, lang: Option<&str>) -> LocalStatus {
        let empty = StatusTexts::default();
        let texts = self.texts_in(lang).unwrap_or(&empty);
        LocalStatus {
            read_at: self.read_at,
            summary: self.summary,
            count: self.count,
            text: texts.summary.clone(),
            rows: self
                .rows
                .iter()
                .map(|row| {
                    let words = texts.rows.get(&row.id);
                    LocalRow {
                        id: row.id.clone(),
                        state: row.state,
                        restarting: row.restarting,
                        name: words.map_or_else(|| row.id.clone(), |w| w.name.clone()),
                        state_text: words.map(|w| w.state.clone()).unwrap_or_default(),
                        reason: words.and_then(|w| w.reason.clone()),
                        todo: words.and_then(|w| w.todo.clone()),
                    }
                })
                .collect(),
            figures: self
                .figures
                .iter()
                .map(|figure| {
                    let words = texts.figures.get(&figure.id);
                    LocalFigure {
                        id: figure.id.clone(),
                        label: words.map(|w| w.label.clone()).unwrap_or_default(),
                        value: words.map_or_else(|| figure.value.to_string(), |w| w.value.clone()),
                        hint: words.map(|w| w.hint.clone()).unwrap_or_default(),
                    }
                })
                .collect(),
        }
    }
}

/// The page's part of the `status` reply, in the phone's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalStatus {
    /// Unix milliseconds of the desktop's read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
    pub summary: SummaryKind,
    pub count: usize,
    /// The sentence at the top.
    pub text: String,
    pub rows: Vec<LocalRow>,
    pub figures: Vec<LocalFigure>,
}

/// One line in the phone's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalRow {
    pub id: String,
    pub state: PartState,
    pub restarting: bool,
    pub name: String,
    pub state_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todo: Option<String>,
}

/// One figure in the phone's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalFigure {
    pub id: String,
    pub label: String,
    pub value: String,
    pub hint: String,
}

/// One running worker on the status page: where it works and since when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusWorker {
    pub account: String,
    pub repo: String,
    #[serde(flatten)]
    pub session: SessionView,
}

/// `status`: the page, `None` while the window has not published one (it is not open yet, or no
/// phone was paired when it last read), and the workers running now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusView {
    pub desktop: Option<LocalStatus>,
    /// App mode is the orchestrator; in direct mode no worker runs.
    pub orchestrator: bool,
    /// The dispatcher answered.
    pub dispatcher: bool,
    pub workers: Vec<StatusWorker>,
}

/// `account`, `owner/name` and number of a worker's issue key (`<account>/<owner/name>#<n>`).
fn issue_of(key: &str) -> Option<(&str, &str, u64)> {
    let (account, rest) = key.split_once('/')?;
    let (repo, number) = rest.rsplit_once('#')?;
    Some((account, repo, number.parse().ok()?))
}

/// The workers running now in a repository the phone may see, the longest running first. A
/// repository switched off in the settings or of an account that is not connected is left out,
/// as the orchestrator's views leave it out.
#[must_use]
pub fn running_workers(sources: &Sources, now: i64) -> Vec<StatusWorker> {
    if !sources.orchestrator {
        return Vec::new();
    }
    let mut workers: Vec<StatusWorker> = sources
        .workers
        .iter()
        .flatten()
        .filter_map(|worker| {
            let (account, repo, number) = issue_of(&worker.issue)?;
            if !sources.accounts.iter().any(|a| a == account) || sources.disabled(account, repo) {
                return None;
            }
            let title = sources
                .issues_of(account, repo)
                .iter()
                .find(|i| i.number == number)
                .map(|i| i.title.clone())
                .unwrap_or_default();
            Some(StatusWorker {
                account: account.to_owned(),
                repo: repo.to_owned(),
                session: running_session(number, title, worker, now),
            })
        })
        .collect();
    workers.sort_by(|a, b| {
        a.session
            .since
            .unwrap_or(i64::MAX)
            .cmp(&b.session.since.unwrap_or(i64::MAX))
            .then_with(|| {
                (&a.account, &a.repo, a.session.number).cmp(&(
                    &b.account,
                    &b.repo,
                    b.session.number,
                ))
            })
    });
    workers
}

/// The reply of `status` at `now` (unix seconds) in `lang`.
#[must_use]
pub fn status_view(
    desktop: Option<&DesktopStatus>,
    sources: &Sources,
    lang: Option<&str>,
    now: i64,
) -> StatusView {
    StatusView {
        desktop: desktop.map(|d| d.localized(lang)),
        orchestrator: sources.orchestrator,
        dispatcher: sources.workers.is_some(),
        workers: running_workers(sources, now),
    }
}

/// The version of what `status` shows, for `sync`: a fingerprint of the published page (its
/// lines, figures and words, not the time of its read) and of every running worker's state, so
/// a new problem, a fixed one, a new or ended worker counts. Running times are left out: they
/// change every second without anything to fetch.
#[must_use]
pub fn status_version(desktop: Option<&DesktopStatus>, sources: &Sources) -> String {
    let page = desktop.map(|d| serde_json::json!([d.summary, d.count, d.rows, d.figures, d.texts]));
    let workers: Vec<serde_json::Value> = running_workers(sources, 0)
        .iter()
        .map(|w| {
            let s = &w.session;
            serde_json::json!([
                w.account, w.repo, s.number, s.state, s.host, s.title, s.since
            ])
        })
        .collect();
    super::list_version(&serde_json::json!({
        "page": page,
        "dispatcher": sources.workers.is_some(),
        "workers": workers,
    }))
}

#[cfg(test)]
pub(super) mod tests;
