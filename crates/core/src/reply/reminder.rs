//! The reminder to reply at the end (#2066): an externally reported issue that is done and whose
//! reporter got no reply yet shows in "Asked of me" as "Reply to <reporter> pending".
//!
//! The app keeps the issues it knows to be externally reported in `reply-reminders.json` in the
//! state folder ([`Ledger`]): one filed through the bug form with an external reporter, and one
//! whose issue sheet found an origin while the issue was open. Nothing else is read for it, so the
//! read model's poll stays as it is. A watched issue is looked at on the forge at most every
//! [`CHECK_EVERY`] ([`due_checks`]), and not at all while the read model lists it as open: one
//! request for its state, and only once it is closed a second one for its comments ([`check`]).
//!
//! A closed issue without Gitoodo's reply note (`post::is_reply_note`: a posted or e-mailed reply,
//! or "No reply needed") is [`Watch::Due`]; with one, or once the person replied or chose "No reply
//! needed" in the app, it is [`Watch::Settled`]. The notes live on the forge, so the outcome holds
//! across restarts and machines; the ledger only spares the requests. Reopening makes a due entry
//! open again.

use super::post::{is_reply_note, origin_repo};
use crate::answer::AnswerError;
use crate::forge::ForgeAdapter;
use crate::model::{ForgeKind, IssueKind};
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "reply-reminders.json";
/// How often a watched issue is looked at on the forge, at most (seconds).
pub const CHECK_EVERY: i64 = 30 * 60;
/// Settled entries are forgotten after this many seconds.
const KEEP_SETTLED: i64 = 90 * 86_400;
/// The most entries kept; the oldest settled ones go first, then the oldest.
const CAP: usize = 500;

/// Where a watched issue stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Watch {
    /// Open, or not looked at yet.
    Open,
    /// Done, and the reporter got no reply yet.
    Due,
    /// The reporter got a reply, or none is needed.
    Settled,
}

/// One externally reported issue the app watches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watched {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    /// The reporter's name, login or address as the origin names it.
    #[serde(default)]
    pub reporter: Option<String>,
    /// The reply goes out by e-mail.
    #[serde(default)]
    pub mail: bool,
    pub state: Watch,
    /// Unix seconds of the last look on the forge (0: never).
    #[serde(default)]
    pub checked_at: i64,
    /// Unix seconds since the entry is in its state.
    #[serde(default)]
    pub since: i64,
}

impl Watched {
    fn is(&self, account: &str, repo: &str, number: u64) -> bool {
        self.account == account && self.repo.eq_ignore_ascii_case(repo) && self.number == number
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    watched: Vec<Watched>,
}

/// The watched issues in the state folder `dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ledger {
    path: PathBuf,
    pub watched: Vec<Watched>,
}

impl Ledger {
    /// The ledger of `dir`; a missing or broken file is empty.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE_NAME);
        let watched = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<File>(&text).ok())
            .map(|f| f.watched)
            .unwrap_or_default();
        Self { path, watched }
    }

    /// Writes the ledger, forgetting old settled entries; a failure is logged, not returned (the
    /// next look writes again).
    pub fn save(&mut self, now: i64) {
        self.watched
            .retain(|w| w.state != Watch::Settled || now - w.since < KEEP_SETTLED);
        if self.watched.len() > CAP {
            // Settled first, then the oldest.
            self.watched
                .sort_by_key(|w| (w.state != Watch::Settled, w.since));
            let drop = self.watched.len() - CAP;
            self.watched.drain(..drop);
        }
        let file = File {
            watched: self.watched.clone(),
        };
        let result = serde_json::to_vec_pretty(&file)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                crate::store::fsutil::write_atomic(&self.path, &bytes)
                    .map_err(std::io::Error::other)
            });
        if let Err(err) = result {
            tracing::warn!(event = "reply.reminders_not_written", error = %err, "reply reminders not recorded");
        }
    }

    /// Watches `entry` (state and times are set here). An entry already there keeps its state and
    /// takes the new title and reporter. `true` when something changed.
    pub fn watch(&mut self, entry: Watched, now: i64) -> bool {
        if let Some(known) = self
            .watched
            .iter_mut()
            .find(|w| w.is(&entry.account, &entry.repo, entry.number))
        {
            let changed = known.title != entry.title
                || known.reporter != entry.reporter
                || known.mail != entry.mail;
            known.title = entry.title;
            known.reporter = entry.reporter;
            known.mail = entry.mail;
            return changed;
        }
        self.watched.push(Watched {
            state: Watch::Open,
            checked_at: 0,
            since: now,
            ..entry
        });
        true
    }

    /// Ends the reminder of one issue: the person replied or needs none. `true` when it changed.
    pub fn settle(&mut self, account: &str, repo: &str, number: u64, now: i64) -> bool {
        match self
            .watched
            .iter_mut()
            .find(|w| w.is(account, repo, number))
        {
            Some(w) if w.state != Watch::Settled => {
                w.state = Watch::Settled;
                w.since = now;
                true
            }
            _ => false,
        }
    }

    /// Takes the forge's `verdict` on one issue, looked at `now`.
    pub fn record(&mut self, account: &str, repo: &str, number: u64, verdict: Watch, now: i64) {
        if let Some(w) = self
            .watched
            .iter_mut()
            .find(|w| w.is(account, repo, number))
        {
            w.checked_at = now;
            if w.state != verdict {
                w.state = verdict;
                w.since = now;
            }
        }
    }

    /// The issues whose reporter waits for a reply, oldest first.
    #[must_use]
    pub fn due(&self) -> Vec<Watched> {
        let mut due: Vec<Watched> = self
            .watched
            .iter()
            .filter(|w| w.state == Watch::Due)
            .cloned()
            .collect();
        due.sort_by_key(|w| w.since);
        due
    }
}

/// The entries to look at on the forge now: not settled, last looked at [`CHECK_EVERY`] ago or
/// never, and not listed as open by the read model (`open` says whether it does).
#[must_use]
pub fn due_checks(
    ledger: &Ledger,
    now: i64,
    open: impl Fn(&Watched) -> bool,
) -> Vec<(String, String, u64)> {
    ledger
        .watched
        .iter()
        .filter(|w| w.state != Watch::Settled)
        .filter(|w| w.checked_at == 0 || now - w.checked_at >= CHECK_EVERY || w.checked_at > now)
        .filter(|w| !(w.state == Watch::Open && open(w)))
        .map(|w| (w.account.clone(), w.repo.clone(), w.number))
        .collect()
}

/// Looks at one watched issue on the forge: open is [`Watch::Open`]; closed is [`Watch::Due`]
/// unless a reply note is among its comments ([`Watch::Settled`]).
///
/// # Errors
/// The snapshot's error categories.
pub async fn check(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &str,
    number: u64,
) -> Result<Watch, AnswerError> {
    let repo = origin_repo(adapter, kind, repo).await?;
    let issue = match adapter.get_issue(&repo, number, IssueKind::Issue).await {
        Ok(issue) => issue,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
    };
    if issue.open {
        return Ok(Watch::Open);
    }
    match adapter.list_comments(&repo, number, IssueKind::Issue).await {
        Ok(comments) => Ok(verdict_of(false, comments.iter().map(|c| c.body.as_str()))),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// The verdict on an issue: open, or closed with or without a reply note among `comments`.
#[must_use]
pub fn verdict_of<'a>(open: bool, mut comments: impl Iterator<Item = &'a str>) -> Watch {
    if open {
        Watch::Open
    } else if comments.any(is_reply_note) {
        Watch::Settled
    } else {
        Watch::Due
    }
}

#[cfg(test)]
mod tests {
    use super::super::post::{mail_note_body, no_reply_body};
    use super::*;
    use crate::forge_language::Locale;

    fn entry(number: u64) -> Watched {
        Watched {
            account: "nas".into(),
            repo: "team/widget".into(),
            number,
            title: "Export stops".into(),
            reporter: Some("Ana Lima".into()),
            mail: true,
            state: Watch::Settled,
            checked_at: 99,
            since: 99,
        }
    }

    fn ledger() -> (tempfile::TempDir, Ledger) {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::load(dir.path());
        (dir, ledger)
    }

    #[test]
    fn a_done_issue_without_a_reply_note_is_due_and_a_note_settles_it() {
        assert_eq!(verdict_of(true, std::iter::empty()), Watch::Open);
        assert_eq!(
            verdict_of(false, ["Thanks!", "Merged in #12."].into_iter()),
            Watch::Due
        );
        let mailed = mail_note_body(Locale::De, Some("Ana"), "Hallo");
        assert_eq!(
            verdict_of(false, ["x", mailed.as_str()].into_iter()),
            Watch::Settled
        );
        let none = no_reply_body(Locale::En);
        assert_eq!(
            verdict_of(false, std::iter::once(none.as_str())),
            Watch::Settled
        );
    }

    #[test]
    fn the_reminder_appears_when_done_and_goes_with_a_reply_or_no_reply_needed() {
        let (dir, mut ledger) = ledger();
        assert!(ledger.watch(entry(7), 1_000));
        assert!(ledger.watch(entry(8), 1_000));
        // A new entry starts open and unchecked, whatever was passed.
        assert_eq!(ledger.watched[0].state, Watch::Open);
        assert!(!ledger.watch(entry(7), 2_000));
        // Listed as open by the read model: no request.
        let open = |w: &Watched| w.number == 7;
        assert_eq!(
            due_checks(&ledger, 1_000, open),
            vec![("nas".into(), "team/widget".into(), 8)]
        );
        ledger.record("nas", "team/widget", 8, Watch::Due, 1_000);
        assert_eq!(ledger.due().len(), 1);
        // Looked at a minute ago: not again yet.
        assert!(due_checks(&ledger, 1_060, open).is_empty());
        ledger.save(1_060);
        let mut again = Ledger::load(dir.path());
        assert_eq!(again.due()[0].number, 8);
        // Replied (or "No reply needed"): gone, and stays gone.
        assert!(again.settle("nas", "TEAM/widget", 8, 1_100));
        assert!(again.due().is_empty());
        assert!(!again.watch(entry(8), 1_200));
        assert_eq!(again.watched[1].state, Watch::Settled);
        assert!(
            due_checks(&again, 99_999, |_| false)
                .iter()
                .all(|c| c.2 != 8)
        );
        // Reopened: open again.
        again.record("nas", "team/widget", 7, Watch::Due, 5_000);
        again.record("nas", "team/widget", 7, Watch::Open, 9_000);
        assert!(again.due().is_empty());
    }

    #[test]
    fn old_settled_entries_are_forgotten() {
        let (dir, mut ledger) = ledger();
        ledger.watch(entry(1), 0);
        ledger.settle("nas", "team/widget", 1, 0);
        ledger.watch(entry(2), 0);
        ledger.save(KEEP_SETTLED + 1);
        let kept = Ledger::load(dir.path());
        assert_eq!(kept.watched.len(), 1);
        assert_eq!(kept.watched[0].number, 2);
    }
}
