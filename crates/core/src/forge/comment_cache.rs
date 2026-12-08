//! Comments of an issue kept across classifier polls. Forgejo and Gitea send no `ETag`, so the
//! HTTP read cache cannot ask "changed?" for them; the issue listing already says it: a new or
//! deleted comment changes the issue's `updated_at` and its comment count. Inside a read scope
//! ([`super::read_cache::scoped`]) the comments of an issue whose two values are unchanged since
//! the last read are reused. Outside a scope every call asks the forge.
//!
//! An edited comment changes neither value. Where the forge lists the comments of a whole
//! repository changed since a time ([`ForgeAdapter::repo_comments_page`], Forgejo, Gitea and
//! GitHub), each poll reads that listing once per repository, from shortly before the previous
//! poll's reading on, and drops the issues whose listed comments differ from the kept ones; kept
//! comments then stay until [`WATCHED_MAX_AGE`] (#1950). Elsewhere, and in a poll whose listing
//! failed, a read is reused for at most [`MAX_AGE`]. Both ages are spread per issue
//! ([`staggered`]), so the reads that started together at launch do not all expire in one poll.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use time::OffsetDateTime;

use super::{ForgeAdapter, ForgeError};
use crate::model::{Comment, Issue, Repo};

/// Longest reuse of one read where edited comments cannot be seen; then the comments are read
/// again even if the issue looks unchanged. Spread per issue up to twice this ([`staggered`]).
pub const MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// Longest reuse of one read while the repository's comment listing watches for edits: a safety
/// net only. Spread per issue up to twice this ([`staggered`]).
pub const WATCHED_MAX_AGE: Duration = Duration::from_secs(2 * 60 * 60);
/// How far each repository-wide listing reaches back before the previous one: covers a forge
/// clock behind the local one. Comments listed twice cost nothing (their text is compared).
const OVERLAP: Duration = Duration::from_secs(15 * 60);
/// Pages of the repository-wide listing read per poll; when more changed, the repository's kept
/// comments are dropped and read again.
const MAX_LISTING_PAGES: u32 = 10;
/// Issues remembered at most; beyond, entries past their age go, then everything.
const MAX_ENTRIES: usize = 20_000;

struct Entry {
    updated_at: OffsetDateTime,
    count: u32,
    read_at: Instant,
    comments: Vec<Comment>,
}

static ENTRIES: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);

fn with_entries<T>(f: impl FnOnce(&mut HashMap<String, Entry>) -> T) -> T {
    let mut guard = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

fn key(repo: &Repo, number: u64) -> String {
    format!("{}#{number}", repo.html_url)
}

/// `base` lengthened by a share of up to `base` that is fixed per `key`: entries read in the
/// same poll expire spread over that span instead of all in one poll (#1950).
#[must_use]
pub fn staggered(base: Duration, key: &str) -> Duration {
    // FNV-1a: stable, and good enough to spread keys.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    base + base.mul_f64((hash % 1000) as f64 / 1000.0)
}

/// How far the repository-wide comment listing of one repository was read.
#[derive(Default)]
struct Watch {
    /// The scope (poll) of the last attempt.
    scope: Option<u64>,
    /// Whether that attempt read everything changed since `since`.
    covered: bool,
    /// Where the next listing starts.
    since: Option<OffsetDateTime>,
    /// The forge has no such listing.
    unsupported: bool,
}

static WATCHES: Mutex<Option<HashMap<String, Arc<tokio::sync::Mutex<Watch>>>>> = Mutex::new(None);

fn watch_of(repo: &Repo) -> Arc<tokio::sync::Mutex<Watch>> {
    let mut guard = WATCHES.lock().unwrap_or_else(PoisonError::into_inner);
    guard
        .get_or_insert_with(HashMap::new)
        .entry(repo.html_url.clone())
        .or_default()
        .clone()
}

/// Whether edited comments of `repo` are known up to this poll: reads the repository-wide
/// listing once per scope and drops the entries it shows as changed.
async fn watched(adapter: &dyn ForgeAdapter, repo: &Repo) -> bool {
    let Some(scope) = super::read_cache::scope_id() else {
        return false;
    };
    let watch = watch_of(repo);
    let mut watch = watch.lock().await;
    if watch.scope != Some(scope) {
        watch.scope = Some(scope);
        watch.covered = !watch.unsupported && sweep(adapter, repo, &mut watch).await;
    }
    watch.covered
}

async fn sweep(adapter: &dyn ForgeAdapter, repo: &Repo, watch: &mut Watch) -> bool {
    let next = OffsetDateTime::now_utc() - OVERLAP;
    let Some(since) = watch.since else {
        // Nothing of this repository is kept yet (every entry is read inside a watched scope):
        // the next poll lists what changes from now on.
        forget_repo(repo);
        watch.since = Some(next);
        return true;
    };
    let mut changed: Vec<(u64, Comment)> = Vec::new();
    for page in 1..=MAX_LISTING_PAGES {
        match adapter.repo_comments_page(repo, since, page).await {
            Ok(listing) => {
                changed.extend(listing.items);
                if !listing.has_next {
                    drop_changed(repo, &changed);
                    watch.since = Some(next);
                    return true;
                }
            }
            Err(ForgeError::Rejected { status: 501, .. }) => {
                watch.unsupported = true;
                return false;
            }
            // Read again from the same point next poll; this poll falls back to `MAX_AGE`.
            Err(_) => return false,
        }
    }
    // Too much changed to list: start over for this repository.
    forget_repo(repo);
    watch.since = Some(next);
    true
}

/// Drops the entries of `repo` whose kept comments lack one of `changed` as listed.
fn drop_changed(repo: &Repo, changed: &[(u64, Comment)]) {
    with_entries(|entries| {
        for (number, comment) in changed {
            let key = key(repo, *number);
            let same = entries.get(&key).is_none_or(|e| {
                e.comments
                    .iter()
                    .any(|c| c.id == comment.id && c.body == comment.body)
            });
            if !same {
                entries.remove(&key);
            }
        }
    });
}

fn forget_repo(repo: &Repo) {
    let prefix = format!("{}#", repo.html_url);
    with_entries(|entries| entries.retain(|k, _| !k.starts_with(&prefix)));
}

/// The comments of `issue`, oldest first; reused while the issue is unchanged (see the module).
///
/// # Errors
/// Whatever [`ForgeAdapter::list_comments`] reports.
pub async fn comments_of(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issue: &Issue,
) -> Result<Vec<Comment>, ForgeError> {
    if !super::read_cache::active() {
        return adapter.list_comments(repo, issue.number, issue.kind).await;
    }
    let max_age = if watched(adapter, repo).await {
        WATCHED_MAX_AGE
    } else {
        MAX_AGE
    };
    let key = key(repo, issue.number);
    let max_age = staggered(max_age, &key);
    let now = Instant::now();
    let kept = with_entries(|entries| {
        entries
            .get(&key)
            .filter(|e| {
                e.updated_at == issue.updated_at
                    && e.count == issue.comments
                    && now.saturating_duration_since(e.read_at) < max_age
            })
            .map(|e| e.comments.clone())
    });
    if let Some(comments) = kept {
        super::stats::record_cached();
        return Ok(comments);
    }
    let comments = adapter
        .list_comments(repo, issue.number, issue.kind)
        .await?;
    with_entries(|entries| {
        if entries.len() >= MAX_ENTRIES {
            entries.retain(|k, e| {
                now.saturating_duration_since(e.read_at) < staggered(WATCHED_MAX_AGE, k)
            });
            if entries.len() >= MAX_ENTRIES {
                entries.clear();
            }
        }
        entries.insert(
            key,
            Entry {
                updated_at: issue.updated_at,
                count: issue.comments,
                read_at: now,
                comments: comments.clone(),
            },
        );
    });
    Ok(comments)
}

/// Forgets the comments of one issue (after a comment was written to it).
pub fn forget(repo: &Repo, number: u64) {
    let key = key(repo, number);
    with_entries(|entries| {
        entries.remove(&key);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{IssueKind, User};
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Counting(AtomicUsize);

    #[async_trait]
    impl ForgeAdapter for Counting {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_issues(
            &self,
            _: &Repo,
            _: &crate::model::IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            Ok(Vec::new())
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            let n = self.0.fetch_add(1, Ordering::SeqCst) as u64;
            Ok(vec![Comment {
                id: n,
                author: "a".into(),
                body: format!("read {n}"),
                created_at: OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            }])
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/comment-cache".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://comment-cache.test/o/r".into(),
        }
    }

    fn issue(comments: u32, updated: i64) -> Issue {
        Issue {
            repo: "o/comment-cache".into(),
            number: 7,
            kind: IssueKind::Issue,
            title: String::new(),
            body: String::new(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: String::new(),
            last_commenter: None,
            comments,
            open: true,
            updated_at: OffsetDateTime::from_unix_timestamp(updated).unwrap(),
            html_url: String::new(),
        }
    }

    #[tokio::test]
    async fn unchanged_issues_reuse_their_comments_inside_a_scope_only() {
        let forge = Counting::default();
        let reads = || forge.0.load(Ordering::SeqCst);
        let repo = repo();
        comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
        comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
        assert_eq!(reads(), 2, "outside a scope every call reads");
        super::super::read_cache::scoped(async {
            comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
        })
        .await;
        assert_eq!(reads(), 3);
        // The next poll: the issue did not change, so its comments are not read again.
        super::super::read_cache::scoped(async {
            let kept = comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
            assert_eq!(kept[0].body, "read 2");
            assert_eq!(reads(), 3);
            // A new comment changes the count and the time: read again.
            comments_of(&forge, &repo, &issue(2, 160)).await.unwrap();
            assert_eq!(reads(), 4);
            forget(&repo, 7);
            comments_of(&forge, &repo, &issue(2, 160)).await.unwrap();
            assert_eq!(reads(), 5, "a comment written by Gitoodo drops the entry");
        })
        .await;
    }

    /// A forge with the repository-wide listing: `changed` is what it lists, every call.
    #[derive(Default)]
    struct Listing {
        reads: Counting,
        listings: AtomicUsize,
        changed: Mutex<Vec<(u64, Comment)>>,
        fail: std::sync::atomic::AtomicBool,
    }

    #[async_trait]
    impl ForgeAdapter for Listing {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_issues(
            &self,
            _: &Repo,
            _: &crate::model::IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            Ok(Vec::new())
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_comments(
            &self,
            repo: &Repo,
            number: u64,
            kind: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            self.reads.list_comments(repo, number, kind).await
        }
        async fn repo_comments_page(
            &self,
            _: &Repo,
            _: OffsetDateTime,
            _: u32,
        ) -> Result<crate::metrics::loops::ListingPage<(u64, Comment)>, ForgeError> {
            self.listings.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err(ForgeError::NotFound);
            }
            Ok(crate::metrics::loops::ListingPage {
                items: self.changed.lock().unwrap().clone(),
                total: None,
                has_next: false,
            })
        }
    }

    fn comment(id: u64, body: &str) -> Comment {
        Comment {
            id,
            author: "a".into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[tokio::test]
    async fn the_repository_listing_finds_edited_comments_once_per_poll() {
        let forge = Listing::default();
        let reads = || forge.reads.0.load(Ordering::SeqCst);
        let listings = || forge.listings.load(Ordering::SeqCst);
        let repo = Repo {
            html_url: "http://comment-cache.test/o/listed".into(),
            ..repo()
        };
        let other = Issue {
            number: 8,
            ..issue(1, 100)
        };
        // Launch: nothing is kept, so nothing is listed; both issues are read.
        super::super::read_cache::scoped(async {
            comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
            comments_of(&forge, &repo, &other).await.unwrap();
        })
        .await;
        assert_eq!((reads(), listings()), (2, 0));
        // Next poll: one listing for the repository, which names an unchanged comment of #7
        // (listed again by the overlap): everything is reused.
        *forge.changed.lock().unwrap() = vec![(7, comment(0, "read 0"))];
        super::super::read_cache::scoped(async {
            comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
            comments_of(&forge, &repo, &other).await.unwrap();
        })
        .await;
        assert_eq!((reads(), listings()), (2, 1));
        // Comment 0 of #7 was edited: only #7 is read again.
        *forge.changed.lock().unwrap() = vec![(7, comment(0, "edited"))];
        super::super::read_cache::scoped(async {
            comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
            comments_of(&forge, &repo, &other).await.unwrap();
        })
        .await;
        assert_eq!((reads(), listings()), (3, 2));
        // A failing listing is tried once per poll; the young entries are still reused.
        forge.fail.store(true, Ordering::SeqCst);
        super::super::read_cache::scoped(async {
            comments_of(&forge, &repo, &issue(1, 100)).await.unwrap();
            comments_of(&forge, &repo, &other).await.unwrap();
        })
        .await;
        assert_eq!((reads(), listings()), (3, 3));
    }

    #[test]
    fn expiry_is_spread_per_issue() {
        let base = Duration::from_secs(600);
        let limits: std::collections::BTreeSet<Duration> = (0..200)
            .map(|n| staggered(base, &format!("http://f.test/o/r#{n}")))
            .collect();
        assert!(limits.iter().all(|d| *d >= base && *d < base * 2));
        assert!(
            limits.len() > 150,
            "spread, not a few steps: {}",
            limits.len()
        );
        let first = limits.iter().next().unwrap();
        let last = limits.iter().last().unwrap();
        assert!(*last - *first > base / 2, "spread over the span");
        assert_eq!(staggered(base, "k"), staggered(base, "k"));
    }
}
