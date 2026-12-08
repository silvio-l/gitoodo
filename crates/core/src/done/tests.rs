use super::*;
use crate::model::{ClosedIssue, Comment, Issue, IssueQuery, LabelCount, User};
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use time::macros::datetime;

const AT: OffsetDateTime = datetime!(2026-11-20 12:00 UTC);

fn hours(n: i64) -> time::Duration {
    time::Duration::hours(n)
}

fn issue(number: u64, closed_h: i64) -> ClosedIssue {
    let at = AT - hours(closed_h);
    ClosedIssue {
        issue: Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Issue {number}"),
            body: "long body the cache does not keep".into(),
            labels: vec!["kind/bug".into()],
            assignees: Vec::new(),
            author: "eva".into(),
            last_commenter: None,
            comments: 0,
            open: false,
            updated_at: at,
            html_url: format!("http://x/o/r/issues/{number}"),
        },
        closed_at: Some(at),
        merged: false,
        reason: None,
    }
}

fn pull(number: u64, closed_h: i64, body: &str, merged: bool) -> ClosedIssue {
    let mut p = issue(number, closed_h);
    p.issue.kind = IssueKind::Pull;
    p.issue.body = body.into();
    p.issue.html_url = format!("http://x/o/r/pulls/{number}");
    p.merged = merged;
    p
}

fn page(items: Vec<ClosedIssue>, more: bool) -> IssuePage {
    IssuePage {
        items,
        more,
        total: None,
    }
}

#[test]
fn a_page_keeps_closed_issues_and_links_the_merged_pull_that_closes_them() {
    let list = list_of(
        &[page_of(page(
            vec![
                issue(12, 1),
                pull(13, 2, "Closes #12", true),
                pull(14, 3, "Closes #15", false),
                issue(15, 4),
                pull(16, 5, "Refs #20", true),
            ],
            false,
        ))],
        false,
    );
    let numbers: Vec<u64> = list.items.iter().map(|i| i.number).collect();
    assert_eq!(numbers, [12, 15], "pulls are no done issues");
    assert_eq!(list.items[0].pull.as_ref().map(|p| p.number), Some(13));
    assert_eq!(
        list.items[1].pull, None,
        "a pull closed unmerged links nothing"
    );
    assert!(!list.more && !list.stale);
    assert_eq!(list.pages, 1);
}

#[test]
fn the_link_crosses_page_boundaries_and_takes_the_latest_merge() {
    let first = page_of(page(vec![issue(30, 1)], true));
    let second = page_of(page(
        vec![
            pull(31, 2, "Fixes #30", true),
            pull(29, 9, "closes #30", true),
        ],
        false,
    ));
    let list = list_of(&[first, second], false);
    assert_eq!(list.items[0].pull.as_ref().map(|p| p.number), Some(31));
}

#[test]
fn newest_close_first_unknown_dates_last_and_each_issue_once() {
    let mut undated = issue(5, 0);
    undated.closed_at = None;
    let first = page_of(page(vec![issue(1, 10), undated, issue(2, 1)], true));
    // An issue that moved to the next page while reading on shows once.
    let second = page_of(page(vec![issue(2, 1), issue(3, 20)], false));
    let numbers: Vec<u64> = list_of(&[first, second], false)
        .items
        .iter()
        .map(|i| i.number)
        .collect();
    assert_eq!(numbers, [2, 1, 3, 5]);
}

#[test]
fn a_repo_without_closed_issues_is_an_empty_finished_list() {
    let list = list_of(&[page_of(page(Vec::new(), false))], false);
    assert!(list.items.is_empty());
    assert!(!list.more);
    assert!(!wants_more(
        &[page_of(page(Vec::new(), false))],
        Want {
            pages: 3,
            since: None
        }
    ));
}

#[test]
fn the_close_reason_passes_through_and_stays_open_without_one() {
    let mut not_planned = issue(7, 1);
    not_planned.reason = Some(CloseReason::NotPlanned);
    let list = list_of(
        &[page_of(page(vec![not_planned, issue(8, 2)], false))],
        false,
    );
    assert_eq!(list.items[0].reason, Some(CloseReason::NotPlanned));
    assert_eq!(list.items[1].reason, None, "a forge without state_reason");
    let json = serde_json::to_value(&list.items[1]).unwrap_or_default();
    assert!(json.get("reason").is_none() && json.get("pull").is_none());
    assert_eq!(
        serde_json::to_value(&list.items[0]).unwrap_or_default()["reason"],
        "not_planned"
    );
}

#[test]
fn more_pages_follow_the_count_and_the_week() {
    let full = |oldest_h: i64| page_of(page(vec![issue(1, 1), issue(2, oldest_h)], true));
    assert!(wants_more(
        &[],
        Want {
            pages: 1,
            since: None
        }
    ));
    assert!(!wants_more(
        &[full(2)],
        Want {
            pages: 1,
            since: None
        }
    ));
    assert!(wants_more(
        &[full(2)],
        Want {
            pages: 2,
            since: None
        }
    ));
    let since = Some(AT - hours(48));
    assert!(
        wants_more(&[full(24)], Want { pages: 1, since }),
        "the page still reaches into the week"
    );
    assert!(!wants_more(&[full(72)], Want { pages: 1, since }));
    let last = page_of(page(vec![issue(1, 1)], false));
    assert!(!wants_more(&[last], Want { pages: 5, since }));
    let many: Vec<Page> = (0..MAX_PAGES).map(|_| full(1)).collect();
    assert!(!wants_more(&many, Want { pages: 99, since }));
}

/// A forge with `pages` closed pages of one issue each, newest first.
struct Forge {
    pages: u32,
    reads: AtomicU32,
    lists: AtomicU32,
    offline: AtomicBool,
    reopened: AtomicBool,
}

impl Forge {
    fn new(pages: u32) -> Self {
        Self {
            pages,
            reads: AtomicU32::new(0),
            lists: AtomicU32::new(0),
            offline: AtomicBool::new(false),
            reopened: AtomicBool::new(false),
        }
    }
}

fn repo() -> Repo {
    Repo {
        full_name: "o/r".into(),
        owner: "o".into(),
        forge_id: 1,
        html_url: "http://x/o/r".into(),
        size_kb: None,
    }
}

#[async_trait]
impl ForgeAdapter for Forge {
    async fn current_user(&self) -> Result<User, ForgeError> {
        unreachable!()
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(Vec::new())
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(ForgeError::Unreachable);
        }
        self.lists.fetch_add(1, Ordering::SeqCst);
        Ok(vec![repo()])
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        unreachable!()
    }
    async fn closed_page(&self, _: &Repo, _: u32) -> Result<IssuePage, ForgeError> {
        unreachable!("the done list never asks for the count")
    }
    async fn closed_page_uncounted(&self, _: &Repo, n: u32) -> Result<IssuePage, ForgeError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(ForgeError::Unreachable);
        }
        self.reads.fetch_add(1, Ordering::SeqCst);
        // Issue 1 was reopened: the forge's closed list no longer has it.
        let skip = self.reopened.load(Ordering::SeqCst) && n == 1;
        let items = if n > self.pages || skip {
            Vec::new()
        } else {
            vec![issue(u64::from(n), i64::from(n) * 24)]
        };
        Ok(page(items, n < self.pages))
    }
    async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        unreachable!()
    }
    async fn list_comments(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        unreachable!()
    }
    async fn post_comment(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        _: &str,
    ) -> Result<Comment, ForgeError> {
        unreachable!()
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!()
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        unreachable!()
    }
}

const ONE: Want = Want {
    pages: 1,
    since: None,
};

#[tokio::test]
async fn pages_load_on_request_and_come_from_the_cache_after() {
    let forge = Forge::new(3);
    let cache = DoneCache::default();
    let first = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!((first.items.len(), first.pages, first.more), (1, 1, true));
    let again = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(again, first);
    assert_eq!(
        forge.reads.load(Ordering::SeqCst),
        1,
        "the second view reads nothing"
    );
    let more = load(
        &forge,
        &cache,
        "a",
        "o/r",
        Want {
            pages: 3,
            since: None,
        },
    )
    .await
    .unwrap_or_else(|_| unreachable!());
    assert_eq!((more.items.len(), more.more), (3, false));
    assert_eq!(
        forge.reads.load(Ordering::SeqCst),
        3,
        "only the missing pages"
    );
    assert_eq!(forge.lists.load(Ordering::SeqCst), 1, "the repo list once");
}

#[tokio::test]
async fn the_week_reads_on_until_older_updates() {
    let forge = Forge::new(5);
    let cache = DoneCache::default();
    // Page n holds an issue closed n days ago: since two and a half days needs pages 1 to 3.
    let since = Some(AT - hours(60));
    let list = load(&forge, &cache, "a", "o/r", Want { pages: 1, since })
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(list.pages, 3);
    assert!(list.more);
}

#[tokio::test]
async fn an_offline_forge_answers_the_older_copy_or_the_error() {
    let forge = Forge::new(2);
    let cache = DoneCache::default();
    forge.offline.store(true, Ordering::SeqCst);
    assert!(
        load(&forge, &cache, "a", "o/r", ONE).await.is_err(),
        "nothing kept yet"
    );
    forge.offline.store(false, Ordering::SeqCst);
    let read = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    age(&cache);
    forge.offline.store(true, Ordering::SeqCst);
    let old = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert!(old.stale);
    assert_eq!(old.items, read.items);
}

#[tokio::test]
async fn a_failed_further_page_keeps_what_was_read() {
    let forge = Forge::new(3);
    let cache = DoneCache::default();
    let _ = load(&forge, &cache, "a", "o/r", ONE).await;
    forge.offline.store(true, Ordering::SeqCst);
    assert!(
        load(
            &forge,
            &cache,
            "a",
            "o/r",
            Want {
                pages: 2,
                since: None
            }
        )
        .await
        .is_err()
    );
    forge.offline.store(false, Ordering::SeqCst);
    let list = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(list.pages, 1, "the first page stays kept");
}

#[tokio::test]
async fn a_reopened_issue_leaves_the_list_with_the_next_fresh_read() {
    let forge = Forge::new(2);
    let cache = DoneCache::default();
    let before = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert_eq!(before.items[0].number, 1);
    forge.reopened.store(true, Ordering::SeqCst);
    age(&cache);
    let after = load(&forge, &cache, "a", "o/r", ONE)
        .await
        .unwrap_or_else(|_| unreachable!());
    assert!(after.items.iter().all(|i| i.number != 1));
}

#[tokio::test]
async fn an_unknown_repo_is_not_found() {
    let forge = Forge::new(1);
    let cache = DoneCache::default();
    assert!(load(&forge, &cache, "a", "o/gone", ONE).await.is_err());
}

#[test]
fn the_cache_forgets_an_account_and_stays_bounded() {
    let cache = DoneCache::default();
    let now = Instant::now();
    for n in 0..=CACHE_CAP {
        cache.keep(("a".into(), format!("o/{n}")), Vec::new(), now);
    }
    assert_eq!(
        cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len(),
        CACHE_CAP
    );
    cache.forget("a");
    assert!(
        cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
}

/// Makes every kept copy older than the TTL.
fn age(cache: &DoneCache) {
    let mut entries = cache.entries.lock().unwrap_or_else(PoisonError::into_inner);
    for entry in entries.values_mut() {
        entry.read_at = Instant::now().checked_sub(TTL * 2).unwrap_or(entry.read_at);
    }
}
