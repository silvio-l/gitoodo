//! The open issues and pull requests of a repository, kept across the app's sync polls (#1695).
//!
//! Every poll used to read each repository's open issues and pulls in full. Inside a read scope
//! ([`super::read_cache::scoped`], one poll) the listing read before is kept here and only what
//! the forge changed since then is read: `since` on Forgejo, Gitea and GitHub, `updated_after`
//! on GitLab, in every state, so a closed or merged item drops out and a reopened one comes
//! back. The forge moves an item's update time with every comment and every change of its
//! labels, assignees, title, body or state.
//!
//! "Since then" is the forge's own clock (the `Date` of the reply that began the last read,
//! otherwise the newest update time it listed), less [`super::issue_listing::OVERLAP`], so a clock of the app ahead of
//! or behind the forge's loses nothing; items listed twice simply replace themselves. The time
//! only moves on when a read found something: while nothing changes the request stays the same,
//! and a forge that sends `ETag`s (GitHub, GitLab) answers it with `304 Not Modified` from the
//! read cache, which GitHub does not count against the rate limit.
//!
//! What `since` cannot show (an item deleted or moved to another repository) is caught by a full
//! read now and then ([`FULL_EVERY`], spread per repository). Outside a scope every call reads
//! the whole listing.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use time::OffsetDateTime;
#[cfg(test)]
use time::format_description::well_known::Rfc3339;

use super::ForgeError;
use crate::model::{Issue, IssueKind};

/// Longest a kept listing is only updated; then it is read whole again (spread per repository up
/// to twice this), so a deleted or transferred item does not stay.
pub const FULL_EVERY: Duration = Duration::from_secs(30 * 60);
/// Listings kept at most; beyond, all go and the next polls read them whole again.
const MAX_REPOS: usize = 2048;

/// One listing as an adapter read it: the items and the forge's time of the first reply.
pub(super) struct Listed {
    pub items: Vec<Issue>,
    pub date: Option<OffsetDateTime>,
}

/// GitLab numbers issues and merge requests apart; Forgejo, Gitea and GitHub share the numbers.
type ItemKey = (u64, u8);

fn item_key(issue: &Issue) -> ItemKey {
    (
        issue.number,
        match issue.kind {
            IssueKind::Issue => 0,
            IssueKind::Pull => 1,
        },
    )
}

struct Entry {
    items: BTreeMap<ItemKey, Issue>,
    /// Where the next read starts, before the overlap; `None` when nothing tells the forge's time.
    anchor: Option<OffsetDateTime>,
    /// When the listing was last read whole.
    full_at: Instant,
    /// The read scope (poll) that read it last: a further call in the same poll reads nothing.
    scope: Option<u64>,
}

static ENTRIES: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);

fn with_entries<T>(f: impl FnOnce(&mut HashMap<String, Entry>) -> T) -> T {
    let mut guard = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

/// The forge's time of a reply (`Date`), where it sends one.
pub(super) fn reply_date(headers: &reqwest::header::HeaderMap) -> Option<OffsetDateTime> {
    headers
        .get(reqwest::header::DATE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| httpdate::parse_http_date(v).ok())
        .map(OffsetDateTime::from)
}

/// The time a read tells: the forge's `Date`, otherwise the newest update it listed.
fn anchor_of(listed: &Listed) -> Option<OffsetDateTime> {
    listed
        .date
        .or_else(|| listed.items.iter().map(|i| i.updated_at).max())
}

/// The kept items, newest number first as the forges list them.
fn listing(entry: &Entry) -> Vec<Issue> {
    entry.items.values().rev().cloned().collect()
}

/// The kept listing of `key` when the current poll already read it.
fn read_this_poll(key: &str) -> Option<Vec<Issue>> {
    let scope = super::read_cache::scope_id()?;
    with_entries(|entries| {
        let entry = entries.get(key)?;
        (entry.scope == Some(scope)).then(|| listing(entry))
    })
}

/// Pulls from the listing already refreshed by this sync poll.
pub(super) fn pull_numbers(auth: &str, repo: &crate::model::Repo) -> Option<Vec<u64>> {
    let scope = super::read_cache::scope_id()?;
    let key = format!("{auth} {}", repo.html_url);
    with_entries(|entries| {
        let entry = entries.get(&key)?;
        (entry.scope == Some(scope)).then(|| {
            entry
                .items
                .values()
                .filter(|item| item.kind == IssueKind::Pull)
                .map(|item| item.number)
                .collect()
        })
    })
}

/// Where the next read of `key` starts, when a kept listing may be updated instead of read whole.
fn due_since(key: &str) -> Option<String> {
    with_entries(|entries| {
        let entry = entries.get(key)?;
        if entry.full_at.elapsed() >= super::comment_cache::staggered(FULL_EVERY, key) {
            return None;
        }
        super::issue_listing::query(entry.anchor?)
    })
}

/// Keeps the whole listing `listed` of `key` and returns its open items.
fn keep(key: &str, listed: Listed) -> Vec<Issue> {
    let anchor = anchor_of(&listed);
    let entry = Entry {
        items: listed
            .items
            .into_iter()
            .filter(|i| i.open)
            .map(|i| (item_key(&i), i))
            .collect(),
        anchor,
        full_at: Instant::now(),
        scope: super::read_cache::scope_id(),
    };
    let open = listing(&entry);
    with_entries(|entries| {
        if entries.len() >= MAX_REPOS && !entries.contains_key(key) {
            entries.clear();
        }
        entries.insert(key.to_owned(), entry);
    });
    open
}

/// Puts the items `changed` (any state) into the kept listing of `key` and returns its open
/// items; `None` when nothing is kept any more.
fn merge(key: &str, changed: Listed) -> Option<Vec<Issue>> {
    with_entries(|entries| {
        let entry = entries.get_mut(key)?;
        entry.scope = super::read_cache::scope_id();
        if changed.items.is_empty() {
            // Nothing changed: the same request next time, which an `ETag` answers with 304.
            return Some(listing(entry));
        }
        let anchor = anchor_of(&changed);
        for item in changed.items {
            if item.open {
                entry.items.insert(item_key(&item), item);
            } else {
                entry.items.remove(&item_key(&item));
            }
        }
        // Never back: a reply kept from earlier (a 304) carries its own, older time.
        entry.anchor = entry.anchor.max(anchor);
        Some(listing(entry))
    })
}

/// The open items of the repository `key` (credential fingerprint and repository): read whole by
/// `full` (open items), or inside a read scope, once a listing is kept, updated by `changed`
/// (every item changed since the given `since`, in any state).
///
/// # Errors
/// The first [`ForgeError`] of a read.
pub(super) async fn read<Full, FullFut, Changed, ChangedFut>(
    key: &str,
    full: Full,
    changed: Changed,
) -> Result<Vec<Issue>, ForgeError>
where
    Full: FnOnce() -> FullFut,
    FullFut: Future<Output = Result<Listed, ForgeError>>,
    Changed: FnOnce(String) -> ChangedFut,
    ChangedFut: Future<Output = Result<Listed, ForgeError>>,
{
    if !super::read_cache::active() {
        return Ok(full().await?.items.into_iter().filter(|i| i.open).collect());
    }
    // Two accounts can poll the same repository with the same credential concurrently.
    // Serialize reads for that key so a slow older reply cannot overwrite a newer one.
    use std::hash::{DefaultHasher, Hash, Hasher};
    static LOCKS: [tokio::sync::Mutex<()>; 64] = [const { tokio::sync::Mutex::const_new(()) }; 64];
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    let _guard = LOCKS[(hash.finish() % 64) as usize].lock().await;
    if let Some(kept) = read_this_poll(key) {
        return Ok(kept);
    }
    if let Some(since) = due_since(key) {
        let listed = changed(since).await?;
        if let Some(open) = merge(key, listed) {
            return Ok(open);
        }
    }
    let listed = full().await?;
    Ok(keep(key, listed))
}

/// Forgets the kept listing of `key`.
#[cfg(test)]
pub(super) fn forget(key: &str) {
    with_entries(|entries| entries.remove(key));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> OffsetDateTime {
        OffsetDateTime::parse(text, &Rfc3339).unwrap()
    }

    fn item(number: u64, open: bool, updated: &str) -> Issue {
        Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("#{number}"),
            body: String::new(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: "a".into(),
            last_commenter: None,
            comments: 0,
            open,
            updated_at: at(updated),
            html_url: String::new(),
        }
    }

    fn numbers(items: &[Issue]) -> Vec<u64> {
        items.iter().map(|i| i.number).collect()
    }

    #[test]
    fn changes_merge_into_the_kept_listing_and_closed_items_drop_out() {
        let key = "open_items merge";
        forget(key);
        assert_eq!(due_since(key), None, "nothing kept yet");
        let open = keep(
            key,
            Listed {
                items: vec![
                    item(3, true, "2026-11-25T10:00:00Z"),
                    item(2, true, "2026-11-25T09:00:00Z"),
                    item(1, true, "2026-11-25T08:00:00Z"),
                ],
                date: Some(at("2026-11-25T12:00:00Z")),
            },
        );
        assert_eq!(numbers(&open), [3, 2, 1]);
        assert_eq!(due_since(key).as_deref(), Some("2026-11-25T11:59:00Z"));
        let open = merge(
            key,
            Listed {
                items: vec![
                    item(4, true, "2026-11-25T12:01:00Z"),
                    item(2, false, "2026-11-25T12:02:00Z"),
                ],
                date: Some(at("2026-11-25T12:05:00Z")),
            },
        )
        .unwrap();
        assert_eq!(numbers(&open), [4, 3, 1]);
        assert_eq!(due_since(key).as_deref(), Some("2026-11-25T12:04:00Z"));
        let open = merge(
            key,
            Listed {
                items: Vec::new(),
                date: Some(at("2026-11-25T12:10:00Z")),
            },
        )
        .unwrap();
        assert_eq!(numbers(&open), [4, 3, 1]);
        assert_eq!(
            due_since(key).as_deref(),
            Some("2026-11-25T12:04:00Z"),
            "an empty read keeps the request, so an ETag can answer it"
        );
        forget(key);
    }

    #[test]
    fn without_a_date_the_newest_update_is_the_anchor_and_an_old_one_never_wins() {
        let key = "open_items anchor";
        forget(key);
        keep(
            key,
            Listed {
                items: vec![item(1, true, "2026-11-25T08:00:00Z")],
                date: None,
            },
        );
        assert_eq!(due_since(key).as_deref(), Some("2026-11-25T07:59:00Z"));
        merge(
            key,
            Listed {
                items: vec![item(1, true, "2026-11-25T08:00:00Z")],
                date: Some(at("2026-11-25T07:00:00Z")),
            },
        );
        assert_eq!(due_since(key).as_deref(), Some("2026-11-25T07:59:00Z"));
        forget(key);
    }

    #[test]
    fn gitlab_issues_and_merge_requests_with_the_same_number_stay_apart() {
        let key = "open_items kinds";
        forget(key);
        let mut pull = item(1, true, "2026-11-25T08:00:00Z");
        pull.kind = IssueKind::Pull;
        let open = keep(
            key,
            Listed {
                items: vec![item(1, true, "2026-11-25T08:00:00Z"), pull],
                date: None,
            },
        );
        assert_eq!(open.len(), 2);
        let open = merge(
            key,
            Listed {
                items: vec![item(1, false, "2026-11-25T09:00:00Z")],
                date: None,
            },
        )
        .unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].kind, IssueKind::Pull);
        forget(key);
    }
}
