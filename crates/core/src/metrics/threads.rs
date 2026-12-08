//! Reading the threads behind the loop metrics and the dashboard's activity (#702, #736) fast
//! enough for many large repositories (#337):
//!
//! - the comments of all threads come from the repository-wide listing (GitHub and Gitea
//!   `issues/comments?since=`) in a few pages instead of one request per thread; only threads
//!   whose comment count the listing does not explain (older comments, deletions) or forges
//!   without that listing (GitLab) are read one by one, at most [`MAX_READS`] per run;
//! - once the forge tells the total (`X-Total-Count`), the remaining pages are read in parallel;
//! - every request waits for the caller's shared gate, so several repositories read at once
//!   without flooding the forge;
//! - [`refresh`] updates a cached [`RepoThreads`] with only what changed since its last read.
//!
//! Network only through the user's own forge adapter, i.e. the user's own token.

use super::loops::{ListingPage, Thread, ThreadHead};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Comment, IssueKind, Repo};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use time::{Duration, OffsetDateTime};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Most threads of one repository whose comments are read one by one per run (newest change
/// first). The rest stay marked [`Thread::unread`] and are tried again on the next run.
pub const MAX_READS: usize = 150;

/// An incremental read starts this long before the last one, against clock skew and changes
/// that landed while the last read ran. Merging is idempotent, so the overlap costs nothing.
pub const OVERLAP: Duration = Duration::minutes(10);

/// Upper bound of pages per listing, as the shared page reader has.
const MAX_PAGES: u64 = 1000;

/// The threads of one repository touched at or after `since`, as read at `checked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoThreads {
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    /// Start of the read this copy comes from; the next read asks for changes after it.
    #[serde(with = "time::serde::rfc3339")]
    pub checked: OffsetDateTime,
    pub threads: Vec<Thread>,
}

impl RepoThreads {
    /// The threads a fresh read with `since` would return, or `None` when this copy does not
    /// reach back that far.
    #[must_use]
    pub fn covering(&self, since: OffsetDateTime) -> Option<Vec<Thread>> {
        (self.since <= since).then(|| {
            self.threads
                .iter()
                .filter(|t| t.head.updated_at >= since)
                .cloned()
                .collect()
        })
    }
}

/// Where [`refresh`] reads from; the forge adapter in the app, a fake in tests.
#[async_trait]
pub trait ThreadSource: Send + Sync + 'static {
    async fn heads(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<ThreadHead>, ForgeError>;

    async fn comments(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<(u64, Comment)>, ForgeError>;

    async fn thread_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError>;
}

/// The user's forge as a [`ThreadSource`].
pub struct Forge(pub Arc<dyn ForgeAdapter>);

#[async_trait]
impl ThreadSource for Forge {
    async fn heads(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<ThreadHead>, ForgeError> {
        self.0.recent_threads_page(repo, since, page).await
    }

    async fn comments(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<(u64, Comment)>, ForgeError> {
        self.0.repo_comments_page(repo, since, page).await
    }

    async fn thread_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        self.0.list_comments(repo, number, kind).await
    }
}

/// A forge without the repository-wide comment listing.
fn lacks_listing(err: &ForgeError) -> bool {
    matches!(
        err,
        ForgeError::NotFound
            | ForgeError::Rejected {
                status: 404 | 405 | 501,
                ..
            }
    )
}

fn task_failed() -> ForgeError {
    ForgeError::Decode("a read task stopped unexpectedly".to_owned())
}

/// Every page of a listing. Page 1 first; when it tells the total, the remaining pages in
/// parallel, else one after the other. Each request waits for a permit of `gate`.
async fn all_pages<T, F, Fut>(gate: &Arc<Semaphore>, fetch: F) -> Result<Vec<T>, ForgeError>
where
    T: Send + 'static,
    F: Fn(u32) -> Fut,
    Fut: Future<Output = Result<ListingPage<T>, ForgeError>> + Send + 'static,
{
    let gated = |page: u32| {
        let gate = gate.clone();
        let read = fetch(page);
        async move {
            let _permit = gate.acquire_owned().await.map_err(|_| task_failed())?;
            read.await
        }
    };
    let first = gated(1).await?;
    let mut items = first.items;
    if !first.has_next || items.is_empty() {
        return Ok(items);
    }
    let per_page = u64::try_from(items.len()).unwrap_or(u64::MAX);
    if let Some(total) = first.total {
        let pages = total.div_ceil(per_page).min(MAX_PAGES);
        let mut tasks = JoinSet::new();
        for page in 2..=u32::try_from(pages).unwrap_or(u32::MAX) {
            tasks.spawn(gated(page));
        }
        while let Some(done) = tasks.join_next().await {
            items.extend(done.map_err(|_| task_failed())??.items);
        }
        return Ok(items);
    }
    for page in 2..=u32::try_from(MAX_PAGES).unwrap_or(u32::MAX) {
        let next = gated(page).await?;
        let more = next.has_next && !next.items.is_empty();
        items.extend(next.items);
        if !more {
            break;
        }
    }
    Ok(items)
}

/// Merges changed `heads` and, when the forge lists them repository-wide, the changed
/// `comments` into the cached `old` threads. Returns all threads and, newest change first, the
/// numbers whose comments must be read one by one: changed threads whose comment count the
/// merged comments do not match (or all changed threads with comments, without the listing),
/// and threads left unread before.
#[must_use]
pub fn merge(
    old: Vec<Thread>,
    repo: &str,
    heads: Vec<ThreadHead>,
    comments: Option<Vec<(u64, Comment)>>,
) -> (Vec<Thread>, Vec<u64>) {
    let mut by_number: BTreeMap<u64, Thread> =
        old.into_iter().map(|t| (t.head.number, t)).collect();
    let mut touched = BTreeSet::new();
    for head in heads {
        touched.insert(head.number);
        match by_number.get_mut(&head.number) {
            Some(thread) => thread.head = head,
            None => {
                by_number.insert(
                    head.number,
                    Thread {
                        repo: repo.to_owned(),
                        head,
                        comments: Vec::new(),
                        unread: false,
                    },
                );
            }
        }
    }
    let listed = comments.is_some();
    for (number, comment) in comments.into_iter().flatten() {
        let Some(thread) = by_number.get_mut(&number) else {
            continue;
        };
        match thread.comments.iter_mut().find(|c| c.id == comment.id) {
            Some(known) => *known = comment,
            None => thread.comments.push(comment),
        }
    }
    let mut to_read = Vec::new();
    for thread in by_number.values_mut() {
        thread.comments.sort_by_key(|c| (c.created_at, c.id));
        let changed = touched.contains(&thread.head.number);
        if changed && thread.head.comments == 0 {
            thread.comments.clear();
            thread.unread = false;
            continue;
        }
        let explained = listed && thread.comments.len() == thread.head.comments as usize;
        if (changed && !explained) || thread.unread {
            to_read.push((thread.head.updated_at, thread.head.number));
        }
    }
    to_read.sort_by_key(|&(at, number)| Reverse((at, number)));
    (
        by_number.into_values().collect(),
        to_read.into_iter().map(|(_, n)| n).collect(),
    )
}

/// Reads the comments of `numbers` one by one (the first [`MAX_READS`]) and marks the rest
/// unread. A thread that vanished is dropped.
async fn read_threads<S: ThreadSource>(
    source: &Arc<S>,
    repo: &Repo,
    threads: &mut Vec<Thread>,
    numbers: &[u64],
    gate: &Arc<Semaphore>,
) -> Result<(), ForgeError> {
    let (now, later) = numbers.split_at(numbers.len().min(MAX_READS));
    let mut tasks = JoinSet::new();
    for &number in now {
        let Some(thread) = threads.iter().find(|t| t.head.number == number) else {
            continue;
        };
        let kind = if thread.head.pull {
            IssueKind::Pull
        } else {
            IssueKind::Issue
        };
        let (source, gate, repo) = (source.clone(), gate.clone(), repo.clone());
        tasks.spawn(async move {
            let read = match gate.acquire_owned().await {
                Ok(_permit) => source.thread_comments(&repo, number, kind).await,
                Err(_) => Err(task_failed()),
            };
            (number, read)
        });
    }
    let mut gone = BTreeSet::new();
    while let Some(done) = tasks.join_next().await {
        let (number, read) = done.map_err(|_| task_failed())?;
        match read {
            Ok(mut comments) => {
                comments.sort_by_key(|c| (c.created_at, c.id));
                if let Some(thread) = threads.iter_mut().find(|t| t.head.number == number) {
                    thread.comments = comments;
                    thread.unread = false;
                }
            }
            Err(ForgeError::NotFound) => {
                gone.insert(number);
            }
            Err(other) => return Err(other),
        }
    }
    threads.retain(|t| !gone.contains(&t.head.number));
    for thread in threads.iter_mut() {
        if later.contains(&thread.head.number) {
            thread.unread = true;
        }
    }
    Ok(())
}

/// Reads the threads of `repo` touched at or after `since`: everything when `cached` is absent
/// or does not reach back that far, else only what changed since its last read. `now` is the
/// start of this read. Every request waits for a permit of the shared `gate`.
///
/// # Errors
/// A listing failed, or a single thread's comments failed for another reason than a vanished
/// thread. The cached copy stays the caller's to keep.
pub async fn refresh<S: ThreadSource>(
    source: Arc<S>,
    repo: &Repo,
    cached: Option<RepoThreads>,
    since: OffsetDateTime,
    now: OffsetDateTime,
    gate: &Arc<Semaphore>,
) -> Result<RepoThreads, ForgeError> {
    let base = cached.filter(|c| c.since <= since);
    let from = base
        .as_ref()
        .map_or(since, |c| (c.checked - OVERLAP).max(since));
    let heads = all_pages(gate, |page| {
        let (source, repo) = (source.clone(), repo.clone());
        async move { source.heads(&repo, from, page).await }
    });
    let comments = all_pages(gate, |page| {
        let (source, repo) = (source.clone(), repo.clone());
        async move { source.comments(&repo, from, page).await }
    });
    let (heads, comments) = tokio::join!(heads, comments);
    let comments = match comments {
        Ok(list) => Some(list),
        Err(err) if lacks_listing(&err) => None,
        Err(err) => return Err(err),
    };
    let old = base.map(|c| c.threads).unwrap_or_default();
    let (mut threads, to_read) = merge(old, &repo.full_name, heads?, comments);
    read_threads(&source, repo, &mut threads, &to_read, gate).await?;
    threads.retain(|t| t.head.updated_at >= since);
    Ok(RepoThreads {
        since,
        checked: now,
        threads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use time::macros::datetime;

    const T0: OffsetDateTime = datetime!(2026-11-01 00:00 UTC);

    fn head(number: u64, comments: u32, updated: OffsetDateTime) -> ThreadHead {
        ThreadHead {
            number,
            pull: false,
            author: "a".into(),
            body: String::new(),
            created_at: T0,
            updated_at: updated,
            open: true,
            closed_at: None,
            merged_at: None,
            comments,
        }
    }

    fn comment(id: u64, at: OffsetDateTime) -> Comment {
        Comment {
            id,
            author: "b".into(),
            body: format!("c{id}"),
            created_at: at,
            html_url: String::new(),
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: String::new(),
            size_kb: None,
        }
    }

    fn ids(thread: &Thread) -> Vec<u64> {
        thread.comments.iter().map(|c| c.id).collect()
    }

    #[test]
    fn listed_comments_are_grouped_by_thread_oldest_first() {
        let h = |d| T0 + Duration::days(d);
        let (threads, to_read) = merge(
            Vec::new(),
            "o/r",
            vec![head(1, 2, h(3)), head(2, 1, h(2)), head(3, 0, h(1))],
            Some(vec![
                (1, comment(12, h(3))),
                (2, comment(20, h(2))),
                (1, comment(11, h(1))),
                // A thread outside the listing is ignored.
                (9, comment(90, h(1))),
            ]),
        );
        assert!(to_read.is_empty());
        assert_eq!(threads.len(), 3);
        assert_eq!(ids(&threads[0]), [11, 12]);
        assert_eq!(ids(&threads[1]), [20]);
        assert!(threads[2].comments.is_empty());
        assert!(threads.iter().all(|t| t.repo == "o/r" && !t.unread));
    }

    #[test]
    fn unexplained_counts_and_unread_threads_are_read_newest_first() {
        let h = |d| T0 + Duration::days(d);
        let old = vec![Thread {
            repo: "o/r".into(),
            head: head(5, 1, h(0)),
            comments: Vec::new(),
            unread: true,
        }];
        // #1 has an older comment the listing since `since` does not show.
        let (_, to_read) = merge(
            old,
            "o/r",
            vec![head(1, 2, h(1)), head(2, 1, h(2))],
            Some(vec![(1, comment(11, h(1))), (2, comment(21, h(2)))]),
        );
        assert_eq!(to_read, [1, 5]);
        // Without the listing every changed thread with comments is read.
        let (_, to_read) = merge(
            Vec::new(),
            "o/r",
            vec![head(1, 2, h(1)), head(2, 1, h(2)), head(3, 0, h(3))],
            None,
        );
        assert_eq!(to_read, [2, 1]);
    }

    #[test]
    fn an_incremental_merge_updates_heads_and_upserts_comments() {
        let h = |d| T0 + Duration::days(d);
        let mut closed = head(1, 2, h(4));
        closed.open = false;
        closed.closed_at = Some(h(4));
        let old = vec![
            Thread {
                repo: "o/r".into(),
                head: head(1, 1, h(1)),
                comments: vec![comment(11, h(1))],
                unread: false,
            },
            Thread {
                repo: "o/r".into(),
                head: head(2, 1, h(1)),
                comments: vec![comment(21, h(1))],
                unread: false,
            },
        ];
        let mut edited = comment(11, h(1));
        edited.body = "edited".into();
        let (threads, to_read) = merge(
            old,
            "o/r",
            vec![closed, head(3, 0, h(4))],
            Some(vec![(1, edited), (1, comment(12, h(4)))]),
        );
        assert!(to_read.is_empty());
        assert_eq!(threads.len(), 3);
        assert!(!threads[0].head.open);
        assert_eq!(ids(&threads[0]), [11, 12]);
        assert_eq!(threads[0].comments[0].body, "edited");
        // Untouched threads keep what they had.
        assert_eq!(ids(&threads[1]), [21]);
    }

    /// A forge of `heads` and `comments` in pages of two, with request counters.
    struct Fake {
        heads: Vec<ThreadHead>,
        comments: Vec<(u64, Comment)>,
        listing: bool,
        fail_heads: bool,
        total: bool,
        head_pages: AtomicUsize,
        comment_pages: AtomicUsize,
        thread_reads: AtomicUsize,
        asked_since: Mutex<Vec<OffsetDateTime>>,
    }

    impl Fake {
        fn new(heads: Vec<ThreadHead>, comments: Vec<(u64, Comment)>) -> Self {
            Self {
                heads,
                comments,
                listing: true,
                fail_heads: false,
                total: true,
                head_pages: AtomicUsize::new(0),
                comment_pages: AtomicUsize::new(0),
                thread_reads: AtomicUsize::new(0),
                asked_since: Mutex::new(Vec::new()),
            }
        }

        fn page<T: Clone>(&self, all: &[T], page: u32) -> ListingPage<T> {
            let start = (page as usize - 1) * 2;
            let items: Vec<T> = all.iter().skip(start).take(2).cloned().collect();
            ListingPage {
                has_next: start + 2 < all.len(),
                total: self.total.then_some(all.len() as u64),
                items,
            }
        }
    }

    #[async_trait]
    impl ThreadSource for Fake {
        async fn heads(
            &self,
            _: &Repo,
            since: OffsetDateTime,
            page: u32,
        ) -> Result<ListingPage<ThreadHead>, ForgeError> {
            self.head_pages.fetch_add(1, Ordering::SeqCst);
            self.asked_since.lock().unwrap().push(since);
            if self.fail_heads {
                return Err(ForgeError::server(500));
            }
            let all: Vec<_> = self
                .heads
                .iter()
                .filter(|h| h.updated_at >= since)
                .cloned()
                .collect();
            Ok(self.page(&all, page))
        }

        async fn comments(
            &self,
            _: &Repo,
            since: OffsetDateTime,
            page: u32,
        ) -> Result<ListingPage<(u64, Comment)>, ForgeError> {
            if !self.listing {
                return Err(ForgeError::Rejected {
                    status: 501,
                    message: String::new(),
                });
            }
            self.comment_pages.fetch_add(1, Ordering::SeqCst);
            let all: Vec<_> = self
                .comments
                .iter()
                .filter(|(_, c)| c.created_at >= since)
                .cloned()
                .collect();
            Ok(self.page(&all, page))
        }

        async fn thread_comments(
            &self,
            _: &Repo,
            number: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            self.thread_reads.fetch_add(1, Ordering::SeqCst);
            Ok(self
                .comments
                .iter()
                .filter(|(n, _)| *n == number)
                .map(|(_, c)| c.clone())
                .collect())
        }
    }

    fn gate() -> Arc<Semaphore> {
        Arc::new(Semaphore::new(2))
    }

    fn sample() -> Fake {
        let h = |d| T0 + Duration::days(d);
        Fake::new(
            vec![
                head(1, 2, h(5)),
                head(2, 1, h(6)),
                head(3, 0, h(7)),
                head(4, 1, h(8)),
                head(5, 0, h(9)),
            ],
            vec![
                // #1's first comment predates `since`.
                (1, comment(10, h(-3))),
                (1, comment(11, h(5))),
                (2, comment(20, h(6))),
                (4, comment(40, h(8))),
            ],
        )
    }

    #[tokio::test]
    async fn a_first_read_lists_pages_and_reads_only_unexplained_threads() {
        let fake = Arc::new(sample());
        let read = refresh(
            fake.clone(),
            &repo(),
            None,
            T0,
            T0 + Duration::days(10),
            &gate(),
        )
        .await
        .expect("read");
        assert_eq!(read.threads.len(), 5);
        assert_eq!(fake.head_pages.load(Ordering::SeqCst), 3);
        assert_eq!(fake.comment_pages.load(Ordering::SeqCst), 2);
        // Only #1 (an older comment) needed its own read.
        assert_eq!(fake.thread_reads.load(Ordering::SeqCst), 1);
        assert_eq!(ids(&read.threads[0]), [10, 11]);
        assert_eq!(read.checked, T0 + Duration::days(10));
    }

    #[tokio::test]
    async fn pages_without_a_total_are_read_one_after_the_other() {
        let mut fake = sample();
        fake.total = false;
        let fake = Arc::new(fake);
        let read = refresh(
            fake.clone(),
            &repo(),
            None,
            T0,
            T0 + Duration::days(10),
            &gate(),
        )
        .await
        .expect("read");
        assert_eq!(read.threads.len(), 5);
        assert_eq!(fake.head_pages.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn without_the_listing_threads_are_read_one_by_one() {
        let mut fake = sample();
        fake.listing = false;
        let fake = Arc::new(fake);
        let read = refresh(
            fake.clone(),
            &repo(),
            None,
            T0,
            T0 + Duration::days(10),
            &gate(),
        )
        .await
        .expect("read");
        assert_eq!(fake.thread_reads.load(Ordering::SeqCst), 3);
        assert_eq!(ids(&read.threads[3]), [40]);
    }

    #[tokio::test]
    async fn a_refresh_asks_only_for_changes_since_the_last_read() {
        let h = |d| T0 + Duration::days(d);
        let fake = Arc::new(sample());
        let first = refresh(fake.clone(), &repo(), None, T0, h(10), &gate())
            .await
            .expect("first");
        let mut later = sample();
        later.heads[1] = head(2, 2, h(11));
        later.comments.push((2, comment(21, h(11))));
        let later = Arc::new(later);
        let second = refresh(later.clone(), &repo(), Some(first), T0, h(12), &gate())
            .await
            .expect("second");
        assert_eq!(later.asked_since.lock().unwrap()[0], h(10) - OVERLAP);
        assert_eq!(later.thread_reads.load(Ordering::SeqCst), 0);
        assert_eq!(ids(&second.threads[1]), [20, 21]);
        assert_eq!(ids(&second.threads[0]), [10, 11]);
        assert_eq!(second.checked, h(12));
    }

    #[tokio::test]
    async fn a_later_since_drops_threads_untouched_since() {
        let h = |d| T0 + Duration::days(d);
        let fake = Arc::new(sample());
        let first = refresh(fake.clone(), &repo(), None, T0, h(10), &gate())
            .await
            .expect("first");
        assert_eq!(first.covering(h(7)).map(|t| t.len()), Some(3));
        assert_eq!(first.covering(T0 - Duration::days(1)), None);
        let second = refresh(fake, &repo(), Some(first), h(7), h(11), &gate())
            .await
            .expect("second");
        let numbers: Vec<u64> = second.threads.iter().map(|t| t.head.number).collect();
        assert_eq!(numbers, [3, 4, 5]);
    }

    #[tokio::test]
    async fn a_failed_listing_fails_the_repository() {
        let mut fake = sample();
        fake.fail_heads = true;
        let got = refresh(Arc::new(fake), &repo(), None, T0, T0, &gate()).await;
        assert!(matches!(got, Err(ForgeError::Server { status: 500, .. })));
    }

    #[test]
    fn the_cached_copy_survives_a_round_trip() {
        let (threads, _) = merge(
            Vec::new(),
            "o/r",
            vec![head(1, 1, T0)],
            Some(vec![(1, comment(11, T0))]),
        );
        let copy = RepoThreads {
            since: T0,
            checked: T0 + Duration::days(1),
            threads,
        };
        let text = serde_json::to_string(&copy).expect("write");
        let back: RepoThreads = serde_json::from_str(&text).expect("read");
        assert_eq!(back, copy);
    }
}
