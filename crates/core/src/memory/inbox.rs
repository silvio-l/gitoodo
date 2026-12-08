//! "Remember?" cards under "Asked of me" (#2236): what workers proposed for the memory waits where
//! a person decides anyway, on the desktop and on the phone, instead of only on the memory page.
//!
//! - Only global proposals become cards: the memory serves Gitoodo's workers in every repository.
//!   A lesson for one repository is a note of that repository since #2241
//!   ([`crate::repo_context::notes`]): no memory entry, no card.
//! - The proposals of one worker run share one card, each with its own decision. Entries from
//!   before runs were recorded share the card of the issue whose worker proposed them first.
//! - Remember makes an entry active, Remove archives it (undone by Restore while the card's
//!   notice offers it), and an edited text is remembered in the same step. Each is a new version
//!   by the person in the entry's history, as on the memory page.
//! - The entries of all cards can be ticked and changed at once ([`Request::Batch`]): Remember,
//!   Remove or Change scope; a proposal moved to one repository leaves the cards.
//! - The cards are local: memory is private, so no forge issue is made. They count toward "needs
//!   you" (the badge) but never notify (#2208).

use super::batch::BatchChange;
use super::page::Refusal;
use super::{Edit, Entry, MemoryError, Origin, Scope, Status, Store};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The issue a card's proposals came from: its key parts and, where the account is known, its web
/// page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueRef {
    pub account: String,
    pub repo: String,
    pub number: u64,
    /// The issue's web page; `None` when the account is no longer configured.
    pub url: Option<String>,
}

/// One card: the proposals of one worker run (or, for older ones, of one issue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    /// Stable while the card waits: `run:<id>`, `issue:<key>` or `entry:<id>`.
    pub key: String,
    /// Where the proposals came from; `None` for an entry without a recorded issue.
    pub issue: Option<IssueRef>,
    /// The waiting entries, oldest first.
    pub entries: Vec<Entry>,
    /// The token estimate of all of them.
    pub tokens: usize,
}

/// A forge account as far as a card's link needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLink {
    pub id: String,
    pub kind: crate::model::ForgeKind,
    pub base_url: String,
}

/// The web page of issue `number` of `repo` on an account of `kind` at `base_url`.
#[must_use]
pub fn issue_url(
    kind: crate::model::ForgeKind,
    base_url: &str,
    repo: &str,
    number: u64,
) -> Option<String> {
    let parsed = url::Url::parse(base_url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    // A GitHub account may carry the API origin; people read the web origin.
    let base = if parsed.host_str() == Some("api.github.com") {
        "https://github.com"
    } else {
        base_url.trim_end_matches('/')
    };
    let path = match kind {
        crate::model::ForgeKind::GitLab => "-/issues",
        crate::model::ForgeKind::GitHub | crate::model::ForgeKind::Gitea => "issues",
    };
    Some(format!("{base}/{}/{path}/{number}", repo.trim_matches('/')))
}

/// `account/owner/repo#n` into its parts.
fn issue_parts(key: &str) -> Option<(String, String, u64)> {
    let (path, number) = key.rsplit_once('#')?;
    let (account, repo) = path.split_once('/')?;
    Some((account.to_owned(), repo.to_owned(), number.parse().ok()?))
}

impl Store {
    /// The waiting "Remember?" cards: proposed global entries, one card per worker run (or issue),
    /// oldest first. `accounts` give the issues' links.
    ///
    /// # Errors
    /// The read fails.
    pub fn inbox(&self, accounts: &[AccountLink]) -> Result<Vec<Card>, MemoryError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run,
                 (SELECT issue FROM sightings s WHERE s.entry_id = entries.id
                  ORDER BY s.at, s.rowid LIMIT 1)
             FROM entries
             WHERE status = 'proposed' AND account IS NULL
             ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut cards: Vec<Card> = Vec::new();
        for (id, run, issue) in rows {
            let Some(entry) = self.get(id)? else { continue };
            let key = match (&run, &issue) {
                (Some(run), _) => format!("run:{run}"),
                (None, Some(issue)) => format!("issue:{issue}"),
                (None, None) => format!("entry:{id}"),
            };
            if let Some(card) = cards.iter_mut().find(|c| c.key == key) {
                card.tokens += entry.tokens;
                card.entries.push(entry);
                continue;
            }
            let issue = issue
                .as_deref()
                .and_then(issue_parts)
                .map(|(account, repo, number)| {
                    let url = accounts
                        .iter()
                        .find(|a| a.id == account)
                        .and_then(|a| issue_url(a.kind, &a.base_url, &repo, number));
                    IssueRef {
                        account,
                        repo,
                        number,
                        url,
                    }
                });
            cards.push(Card {
                key,
                issue,
                tokens: entry.tokens,
                entries: vec![entry],
            });
        }
        Ok(cards)
    }

    /// Carries out a person's `decision` on proposed entry `id` (for [`Decision::Restore`]: on
    /// the entry removed from its card).
    ///
    /// # Errors
    /// [`MemoryError::NotFound`] for an entry that is gone, [`Refusal::Decided`] (through
    /// [`handle`]) for one that waits no longer; the text is refused or the write fails.
    pub fn decide(&mut self, id: i64, decision: &Decision) -> Result<Entry, InboxError> {
        let change = match decision {
            Decision::Remember { text: Some(text) } => {
                self.waiting(&[id])?;
                let edit = Edit {
                    text: Some(text.clone()),
                    status: Some(Status::Active),
                    ..Edit::default()
                };
                return Ok(self.edit(id, edit, Origin::Human)?);
            }
            Decision::Remember { text: None } => BatchChange::Remember,
            Decision::Remove => BatchChange::Remove,
            Decision::Restore => BatchChange::Restore,
        };
        let mut changed = self.decide_many(&[id], &change)?;
        changed
            .pop()
            .ok_or(InboxError::Memory(MemoryError::NotFound(id)))
    }

    /// Carries out `change` on the ticked entries `ids`, in one step: all of them wait as cards
    /// (or, for [`BatchChange::Restore`], were removed from one), or nothing changes.
    ///
    /// # Errors
    /// As [`Store::decide`], for the first entry that cannot take the change.
    pub fn decide_many(
        &mut self,
        ids: &[i64],
        change: &BatchChange,
    ) -> Result<Vec<Entry>, InboxError> {
        if *change != BatchChange::Restore {
            self.waiting(ids)?;
        }
        Ok(self.change_many(ids, change, Origin::Human)?)
    }

    /// Every entry in `ids` still waits for a decision.
    fn waiting(&self, ids: &[i64]) -> Result<(), InboxError> {
        for &id in ids {
            let entry = self.get(id)?.ok_or(MemoryError::NotFound(id))?;
            if entry.status != Status::Proposed {
                return Err(InboxError::Decided { id });
            }
        }
        Ok(())
    }
}

/// What a person decides about one proposed entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    /// Use it from now on; `text` replaces the proposal's text first ("Edit, then remember").
    Remember {
        #[serde(default)]
        text: Option<String>,
    },
    /// Archive it (kept with its history, not used).
    Remove,
    /// Undo a removal: it waits as a card again.
    Restore,
}

/// Why a decision did nothing.
#[derive(Debug, thiserror::Error)]
pub enum InboxError {
    #[error(transparent)]
    Memory(#[from] MemoryError),
    #[error("memory entry {id} waits for no decision any more")]
    Decided { id: i64 },
}

impl From<InboxError> for Refusal {
    fn from(error: InboxError) -> Self {
        match error {
            InboxError::Memory(error) => error.into(),
            InboxError::Decided { id } => Self::Decided { id },
        }
    }
}

/// What the desktop and the phone ask of the cards.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    List,
    Decide {
        id: i64,
        #[serde(flatten)]
        decision: Decision,
    },
    /// One change for the ticked entries of the cards.
    Batch {
        ids: Vec<i64>,
        #[serde(flatten)]
        change: BatchChange,
    },
}

/// The cards after a request; `refused` says why it did nothing. A memory file that cannot be
/// opened shows no cards and says why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub cards: Vec<Card>,
    pub refused: Option<Refusal>,
    /// The repositories Change scope offers: the configured ones.
    pub repos: Vec<Scope>,
}

/// Handles `request` against the memory in `config_dir`; `accounts` give the issues' links,
/// `repos` the repositories Change scope offers. No memory file yet: no cards, and none is
/// created for a list.
#[must_use]
pub fn handle(
    config_dir: &Path,
    accounts: &[AccountLink],
    repos: &[Scope],
    request: &Request,
) -> Reply {
    let reply = |cards: Vec<Card>, refused: Option<Refusal>| Reply {
        cards,
        refused,
        repos: repos.to_vec(),
    };
    if matches!(request, Request::List) && !super::path_in(config_dir).exists() {
        return reply(Vec::new(), None);
    }
    let mut store = match Store::open_in(config_dir) {
        Ok(store) => store,
        Err(error) => return reply(Vec::new(), Some(error.into())),
    };
    let refused = match request {
        Request::List => None,
        Request::Decide { id, decision } => store.decide(*id, decision).err().map(Refusal::from),
        Request::Batch { ids, change } => store.decide_many(ids, change).err().map(Refusal::from),
    };
    match store.inbox(accounts) {
        Ok(cards) => reply(cards, refused),
        Err(error) => reply(Vec::new(), Some(refused.unwrap_or_else(|| error.into()))),
    }
}

#[cfg(test)]
mod tests;
