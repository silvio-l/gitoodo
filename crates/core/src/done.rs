//! Done issues of a repository (#1458): the board's "Done" group and its "Done this week" quick
//! filter. Read from the forge only when the user asks (the group opened, the quick filter or
//! "include done" chosen), never by the classifier's poll, and one forge page (50 closed issues
//! and pulls together) at a time.
//!
//! A page holds issues and pulls together on purpose: a merged pull that closes an issue
//! (`Closes #12`, [`closing_refs`]) sits next to it in the list, both sorted by their last update,
//! so the done issue links its pull without a request of its own. The link looks at every page
//! read so far, since the boundary between two pages can fall between an issue and its pull.
//!
//! [`DoneCache`] keeps the pages per account and repository for [`TTL`], without bodies; a later
//! visit, a second view or "load more" reads only what is missing. After the TTL the next request
//! reads from the first page again; when the forge cannot be reached then, the older copy is
//! answered, marked `stale`. A reopened issue leaves the forge's closed list, so a fresh read no
//! longer has it; until then the app drops done issues that the read model lists as open.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use time::OffsetDateTime;

use crate::answer::AnswerError;
use crate::forge::pulls::closing_refs;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{CloseReason, IssueKind, IssuePage, Repo};
use crate::sync::SnapshotError;

/// How long read pages (and the account's repository list) are reused.
pub const TTL: Duration = Duration::from_secs(5 * 60);

/// At most this many forge pages per repository (1000 closed issues and pulls); older ones stay
/// on the forge.
pub const MAX_PAGES: u32 = 20;

/// Repositories kept; the one read longest ago goes first.
const CACHE_CAP: usize = 256;

/// The merged pull request that closed a done issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DonePull {
    pub number: u64,
    /// As the forge reported it; the app rewrites the origin.
    pub html_url: String,
}

/// One closed issue of the "Done" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoneIssue {
    pub number: u64,
    pub title: String,
    /// As the forge reported it; the app rewrites the origin.
    pub html_url: String,
    pub labels: Vec<String>,
    /// When it was closed; `None` where the forge does not say.
    #[serde(with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    /// Done or not planned, where the forge records why (GitHub); `None` elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<CloseReason>,
    /// The merged pull request that closes it, when one of the pages read names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull: Option<DonePull>,
}

/// The done issues read so far, newest close first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoneList {
    pub items: Vec<DoneIssue>,
    /// Forge pages read.
    pub pages: u32,
    /// The forge has a further page.
    pub more: bool,
    /// The forge could not be reached; this is an older copy.
    pub stale: bool,
}

/// What a caller wants read: at least `pages` pages, and with `since` every page until the
/// listing reaches updates older than it (the issues closed since then are all on them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub pages: u32,
    pub since: Option<OffsetDateTime>,
}

/// A merged pull as the link needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MergedPull {
    pull: DonePull,
    closes: Vec<u64>,
    at: Option<OffsetDateTime>,
}

/// One forge page as the cache keeps it: no bodies, no other pulls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    issues: Vec<DoneIssue>,
    pulls: Vec<MergedPull>,
    /// The oldest update on the page; the listing is sorted by it, newest first.
    oldest: Option<OffsetDateTime>,
    more: bool,
}

/// Reduces a forge page to what the done list needs.
#[must_use]
pub fn page_of(page: IssuePage) -> Page {
    let oldest = page.items.iter().map(|i| i.issue.updated_at).min();
    let mut issues = Vec::new();
    let mut pulls = Vec::new();
    for item in page.items {
        let issue = item.issue;
        match issue.kind {
            IssueKind::Issue if !issue.open => issues.push(DoneIssue {
                number: issue.number,
                title: issue.title,
                html_url: issue.html_url,
                labels: issue.labels,
                closed_at: item.closed_at,
                reason: item.reason,
                pull: None,
            }),
            IssueKind::Pull if item.merged => pulls.push(MergedPull {
                closes: closing_refs(&issue.body),
                pull: DonePull {
                    number: issue.number,
                    html_url: issue.html_url,
                },
                at: item.closed_at,
            }),
            _ => {}
        }
    }
    Page {
        issues,
        pulls,
        oldest,
        more: page.more,
    }
}

/// The done issues of `pages`: each once (pages shift while one reads on), linked to the latest
/// merged pull of any page that closes it, newest close first (unknown dates last, then by
/// number).
#[must_use]
pub fn list_of(pages: &[Page], stale: bool) -> DoneList {
    let pulls: Vec<&MergedPull> = pages.iter().flat_map(|p| &p.pulls).collect();
    let mut seen = BTreeSet::new();
    let mut items: Vec<DoneIssue> = pages
        .iter()
        .flat_map(|p| &p.issues)
        .filter(|i| seen.insert(i.number))
        .map(|issue| {
            let pull = pulls
                .iter()
                .filter(|p| p.closes.contains(&issue.number))
                .max_by_key(|p| (p.at, p.pull.number))
                .map(|p| p.pull.clone());
            DoneIssue {
                pull,
                ..issue.clone()
            }
        })
        .collect();
    items.sort_by(|a, b| {
        b.closed_at
            .cmp(&a.closed_at)
            .then_with(|| b.number.cmp(&a.number))
    });
    DoneList {
        items,
        pages: u32::try_from(pages.len()).unwrap_or(u32::MAX),
        more: pages.last().is_none_or(|p| p.more),
        stale,
    }
}

/// Whether `want` needs a further page after `pages`.
#[must_use]
pub fn wants_more(pages: &[Page], want: Want) -> bool {
    let Some(last) = pages.last() else {
        return true;
    };
    let read = u32::try_from(pages.len()).unwrap_or(u32::MAX);
    if !last.more || read >= MAX_PAGES {
        return false;
    }
    if read < want.pages.min(MAX_PAGES) {
        return true;
    }
    // An issue closed after `since` was updated after it too: the pages go on while they reach it.
    match (want.since, last.oldest) {
        (Some(since), Some(oldest)) => oldest >= since,
        _ => false,
    }
}

struct Entry {
    read_at: Instant,
    pages: Vec<Page>,
}

/// Read pages per account and repository, and each account's repositories (to find the one
/// asked for without listing them per request).
#[derive(Default)]
pub struct DoneCache {
    entries: Mutex<HashMap<(String, String), Entry>>,
    repos: tokio::sync::Mutex<HashMap<String, (Instant, Vec<Repo>)>>,
}

impl DoneCache {
    /// The pages kept for `key` and when their first page was read.
    fn kept(&self, key: &(String, String)) -> Option<(Vec<Page>, Instant)> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.get(key).map(|e| (e.pages.clone(), e.read_at))
    }

    /// Keeps `pages` for `key`; `read_at` is when their first page was read.
    fn keep(&self, key: (String, String), pages: Vec<Page>, read_at: Instant) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if !entries.contains_key(&key)
            && entries.len() >= CACHE_CAP
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, e)| e.read_at)
                .map(|(k, _)| k.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(key, Entry { read_at, pages });
    }

    /// Forgets everything of `account` (after its token changed or it was removed).
    pub fn forget(&self, account: &str) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|k, _| k.0 != account);
        if let Ok(mut repos) = self.repos.try_lock() {
            repos.remove(account);
        }
    }

    /// The repository `full_name` of `account`, from its repository list (read once per TTL).
    async fn repo(
        &self,
        adapter: &dyn ForgeAdapter,
        account: &str,
        full_name: &str,
    ) -> Result<Option<Repo>, ForgeError> {
        // Held across the read, so parallel requests of one view list the repositories once.
        let mut repos = self.repos.lock().await;
        let fresh = repos
            .get(account)
            .filter(|(at, _)| at.elapsed() < TTL)
            .map(|(_, list)| list.iter().any(|r| r.full_name == full_name));
        if fresh != Some(true) {
            let list = adapter.list_repos().await?;
            repos.insert(account.to_owned(), (Instant::now(), list));
        }
        Ok(repos
            .get(account)
            .and_then(|(_, list)| list.iter().find(|r| r.full_name == full_name).cloned()))
    }
}

/// The done issues of `full_name` that `want` asks for, read from the cache and the forge.
///
/// # Errors
/// The snapshot's error categories ([`SnapshotError`]) when the forge fails and no older copy is
/// kept, or when a further page fails (the pages read before stay kept).
pub async fn load(
    adapter: &dyn ForgeAdapter,
    cache: &DoneCache,
    account: &str,
    full_name: &str,
    want: Want,
) -> Result<DoneList, AnswerError> {
    let key = (account.to_owned(), full_name.to_owned());
    let now = Instant::now();
    // Fresh pages are read on; older ones are read again from the first page, and answered
    // only when the forge cannot be reached.
    let (mut pages, older, read_at) = match cache.kept(&key) {
        Some((pages, at)) if now.saturating_duration_since(at) < TTL => (pages, Vec::new(), at),
        Some((pages, _)) => (Vec::new(), pages, now),
        None => (Vec::new(), Vec::new(), now),
    };
    if !wants_more(&pages, want) {
        return Ok(list_of(&pages, false));
    }
    let repo = match cache.repo(adapter, account, full_name).await {
        Ok(Some(repo)) => repo,
        Ok(None) => return Err(SnapshotError::Other("not found (404)".into()).into()),
        Err(err) => return fallback(adapter, &older, err).await,
    };
    while wants_more(&pages, want) {
        let number = u32::try_from(pages.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        match adapter.closed_page_uncounted(&repo, number).await {
            Ok(page) => pages.push(page_of(page)),
            Err(err) if pages.is_empty() => return fallback(adapter, &older, err).await,
            Err(err) => {
                cache.keep(key, pages, read_at);
                return Err(SnapshotError::from_forge(err, adapter).await.into());
            }
        }
    }
    let list = list_of(&pages, false);
    cache.keep(key, pages, read_at);
    Ok(list)
}

/// The older copy, marked stale, when there is one; else the error.
async fn fallback(
    adapter: &dyn ForgeAdapter,
    older: &[Page],
    err: ForgeError,
) -> Result<DoneList, AnswerError> {
    if older.is_empty() {
        return Err(SnapshotError::from_forge(err, adapter).await.into());
    }
    Ok(list_of(older, true))
}

#[cfg(test)]
mod tests;
