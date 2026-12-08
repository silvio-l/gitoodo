//! Whether a trusted author still acts (#943): settings mark an entry "not active" once the
//! login opened no issue or pull request and wrote no comment in any configured repository for
//! [`QUIET_DAYS`], so old agent accounts do not linger in the list. Nothing is ever removed
//! automatically.
//!
//! The answer comes from the forge listings the loop metrics already read (issues and pulls
//! touched since a date, the repository's comments since a date), bounded to [`MAX_REPOS`]
//! repositories and [`MAX_PAGES`] pages per listing, and stops as soon as every asked login was
//! seen. When anything stays unread (a cut listing, a refused or failed request, a forge without
//! a repository-wide comment listing, too many repositories), nobody is called quiet: unknown
//! shows nothing rather than a guess.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use time::OffsetDateTime;

use crate::forge::ForgeAdapter;
use crate::model::Repo;

/// Days without an issue, pull request or comment after which a login counts as not active.
pub const QUIET_DAYS: i64 = 90;
/// Repositories read per check, over all accounts.
pub const MAX_REPOS: usize = 20;
/// Pages read per listing and repository.
pub const MAX_PAGES: u32 = 4;
/// How long an answer is reused.
pub const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// Entries kept in the cache.
const CACHE_CAP: usize = 512;

/// One connected account and the full names of its configured repositories.
pub struct Source<'a> {
    pub adapter: &'a dyn ForgeAdapter,
    pub repos: Vec<String>,
}

/// Drops `login` from `pending` (any case).
fn seen(pending: &mut Vec<String>, login: &str) {
    pending.retain(|p| !p.eq_ignore_ascii_case(login));
}

/// Removes from `pending` whoever opened a thread or wrote a comment in `repo` since `since`.
/// `false` when the repository could not be read completely.
async fn scan_repo(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    since: OffsetDateTime,
    pending: &mut Vec<String>,
) -> bool {
    // Comments first: a forge without the repository-wide listing stays unknown without
    // reading every thread.
    let mut complete = true;
    for page in 1..=MAX_PAGES {
        let Ok(listing) = adapter.repo_comments_page(repo, since, page).await else {
            return false;
        };
        for (_, comment) in listing.items.iter().filter(|(_, c)| c.created_at >= since) {
            seen(pending, &comment.author);
        }
        if pending.is_empty() {
            return true;
        }
        if !listing.has_next {
            break;
        }
        if page == MAX_PAGES {
            complete = false;
        }
    }
    for page in 1..=MAX_PAGES {
        let Ok(listing) = adapter.recent_threads_page(repo, since, page).await else {
            return false;
        };
        for thread in listing.items.iter().filter(|t| t.created_at >= since) {
            seen(pending, &thread.author);
        }
        if pending.is_empty() {
            return true;
        }
        if !listing.has_next {
            break;
        }
        if page == MAX_PAGES {
            complete = false;
        }
    }
    complete
}

/// What one read found out.
struct Reading {
    /// The asked logins (as given, each once) not seen acting.
    not_seen: Vec<String>,
    /// Every repository was read completely: `not_seen` did not act.
    complete: bool,
}

/// The `logins` (as given, each once) that provably did not act in any repository of
/// `sources` since `since`; empty when that cannot be known.
pub async fn quiet_logins(
    sources: &[Source<'_>],
    logins: &[String],
    since: OffsetDateTime,
) -> Vec<String> {
    let reading = read(sources, logins, since).await;
    if reading.complete {
        reading.not_seen
    } else {
        Vec::new()
    }
}

async fn read(sources: &[Source<'_>], logins: &[String], since: OffsetDateTime) -> Reading {
    let mut pending: Vec<String> = Vec::new();
    for login in logins.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if !pending.iter().any(|p| p.eq_ignore_ascii_case(login)) {
            pending.push(login.to_owned());
        }
    }
    let mut complete = true;
    let mut scanned = 0usize;
    'sources: for source in sources {
        if pending.is_empty() {
            break;
        }
        if source.repos.is_empty() {
            continue;
        }
        let Ok(known) = source.adapter.list_repos().await else {
            complete = false;
            continue;
        };
        for name in &source.repos {
            if pending.is_empty() {
                break 'sources;
            }
            if scanned == MAX_REPOS {
                complete = false;
                break 'sources;
            }
            // A repository the token no longer sees is not one the app acts in.
            let Some(repo) = known.iter().find(|r| r.full_name == *name) else {
                continue;
            };
            scanned += 1;
            if !scan_repo(source.adapter, repo, since, &mut pending).await {
                complete = false;
            }
        }
    }
    Reading {
        not_seen: pending,
        complete: complete && scanned > 0,
    }
}

/// Answers per set of repositories and login, reused for [`CACHE_TTL`]: `true` for quiet,
/// `false` for active. Unknown answers are not kept.
#[derive(Default)]
pub struct ActivityCache {
    known: Mutex<HashMap<(String, String), (Instant, bool)>>,
}

/// Which repositories an answer was read from.
fn fingerprint(sources: &[Source<'_>]) -> String {
    let mut names: Vec<&str> = sources
        .iter()
        .flat_map(|s| s.repos.iter().map(String::as_str))
        .collect();
    names.sort_unstable();
    names.join("\n")
}

impl ActivityCache {
    /// [`quiet_logins`] with the cached answers reused; only logins without one are read.
    pub async fn quiet_logins(
        &self,
        sources: &[Source<'_>],
        logins: &[String],
        since: OffsetDateTime,
    ) -> Vec<String> {
        let print = fingerprint(sources);
        let key = |login: &str| (print.clone(), login.trim().to_lowercase());
        let mut quiet: Vec<String> = Vec::new();
        let mut open: Vec<String> = Vec::new();
        {
            let map = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            for login in logins.iter().filter(|l| !l.trim().is_empty()) {
                match map
                    .get(&key(login))
                    .filter(|(at, _)| at.elapsed() < CACHE_TTL)
                {
                    Some((_, true)) => quiet.push(login.clone()),
                    Some((_, false)) => {}
                    None => open.push(login.clone()),
                }
            }
        }
        if open.is_empty() {
            return quiet;
        }
        let reading = read(sources, &open, since).await;
        let mut map = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        for login in &open {
            let not_seen = reading
                .not_seen
                .iter()
                .any(|n| n.eq_ignore_ascii_case(login));
            // Seen acting is certain; not seen only after a complete read.
            if (!not_seen || reading.complete) && map.len() < CACHE_CAP {
                map.insert(key(login), (Instant::now(), not_seen));
            }
        }
        drop(map);
        if reading.complete {
            quiet.extend(reading.not_seen);
        }
        quiet
    }
}

#[cfg(test)]
mod tests;
