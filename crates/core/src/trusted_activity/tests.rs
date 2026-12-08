use super::*;
use crate::forge::ForgeError;
use crate::metrics::loops::{ListingPage, ThreadHead};
use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
use async_trait::async_trait;
use std::sync::atomic::{AtomicUsize, Ordering};

fn at(days_ago: i64) -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH + time::Duration::days(1000 - days_ago)
}

fn since() -> OffsetDateTime {
    at(QUIET_DAYS)
}

fn repo(name: &str) -> Repo {
    Repo {
        full_name: name.into(),
        owner: "o".into(),
        forge_id: 1,
        html_url: String::new(),
        size_kb: None,
    }
}

fn thread(author: &str, days_ago: i64) -> ThreadHead {
    ThreadHead {
        number: 1,
        pull: false,
        author: author.into(),
        body: String::new(),
        created_at: at(days_ago),
        updated_at: at(0),
        open: true,
        closed_at: None,
        merged_at: None,
        comments: 0,
    }
}

fn comment(author: &str, days_ago: i64) -> (u64, Comment) {
    (
        1,
        Comment {
            id: 1,
            author: author.into(),
            body: String::new(),
            created_at: at(days_ago),
            html_url: String::new(),
        },
    )
}

/// One forge: its repos, and per repo the threads and comments the listings return. More
/// comment pages than one follow when `pages` is set; `no_comments` is a forge without the
/// repository-wide comment listing.
#[derive(Default)]
struct Fake {
    repos: Vec<String>,
    threads: Vec<ThreadHead>,
    comments: Vec<(u64, Comment)>,
    pages: u32,
    no_comments: bool,
    reads: AtomicUsize,
}

#[async_trait]
impl ForgeAdapter for Fake {
    async fn current_user(&self) -> Result<User, ForgeError> {
        unreachable!()
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        unreachable!()
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        Ok(self.repos.iter().map(|r| repo(r)).collect())
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        unreachable!()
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
    async fn recent_threads_page(
        &self,
        _: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<ThreadHead>, ForgeError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Ok(ListingPage {
            items: if page == 1 {
                self.threads
                    .iter()
                    .filter(|t| t.updated_at >= since)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            },
            total: None,
            has_next: false,
        })
    }
    async fn repo_comments_page(
        &self,
        _: &Repo,
        _: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<(u64, Comment)>, ForgeError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        if self.no_comments {
            return Err(ForgeError::Rejected {
                status: 501,
                message: "not supported".into(),
            });
        }
        Ok(ListingPage {
            items: if page == 1 {
                self.comments.clone()
            } else {
                Vec::new()
            },
            total: None,
            has_next: page < self.pages,
        })
    }
}

fn logins(list: &[&str]) -> Vec<String> {
    list.iter().map(|l| (*l).to_owned()).collect()
}

#[tokio::test]
async fn a_login_without_issue_pull_or_comment_for_ninety_days_is_quiet() {
    let fake = Fake {
        repos: logins(&["o/a"]),
        threads: vec![thread("maik", 3), thread("old-agent", 200)],
        comments: vec![comment("ann", 10), comment("old-agent", 120)],
        ..Fake::default()
    };
    let sources = [Source {
        adapter: &fake,
        repos: logins(&["o/a"]),
    }];
    let quiet = quiet_logins(
        &sources,
        &logins(&["Maik", "ann", "old-agent", "never"]),
        since(),
    )
    .await;
    assert_eq!(quiet, ["old-agent", "never"]);
}

#[tokio::test]
async fn an_incomplete_read_calls_nobody_quiet() {
    // A forge without the repository-wide comment listing.
    let gitlab_like = Fake {
        repos: logins(&["o/a"]),
        no_comments: true,
        ..Fake::default()
    };
    let sources = [Source {
        adapter: &gitlab_like,
        repos: logins(&["o/a"]),
    }];
    assert!(
        quiet_logins(&sources, &logins(&["x"]), since())
            .await
            .is_empty()
    );
    // A comment listing longer than the page bound.
    let busy = Fake {
        repos: logins(&["o/a"]),
        pages: MAX_PAGES + 1,
        ..Fake::default()
    };
    let sources = [Source {
        adapter: &busy,
        repos: logins(&["o/a"]),
    }];
    assert!(
        quiet_logins(&sources, &logins(&["x"]), since())
            .await
            .is_empty()
    );
    // No repository read at all.
    let none = Fake::default();
    let sources = [Source {
        adapter: &none,
        repos: logins(&["o/gone"]),
    }];
    assert!(
        quiet_logins(&sources, &logins(&["x"]), since())
            .await
            .is_empty()
    );
    // More repositories than the bound.
    let names: Vec<String> = (0..=MAX_REPOS).map(|n| format!("o/r{n}")).collect();
    let many = Fake {
        repos: names.clone(),
        ..Fake::default()
    };
    let sources = [Source {
        adapter: &many,
        repos: names,
    }];
    assert!(
        quiet_logins(&sources, &logins(&["x"]), since())
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn the_read_stops_once_everyone_was_seen_and_answers_are_reused() {
    let fake = Fake {
        repos: logins(&["o/a", "o/b"]),
        comments: vec![comment("maik", 1)],
        threads: vec![thread("ann", 1)],
        ..Fake::default()
    };
    let sources = [Source {
        adapter: &fake,
        repos: logins(&["o/a", "o/b"]),
    }];
    let cache = ActivityCache::default();
    assert!(
        cache
            .quiet_logins(&sources, &logins(&["maik"]), since())
            .await
            .is_empty()
    );
    // One comment page of the first repo was enough.
    assert_eq!(fake.reads.load(Ordering::Relaxed), 1);
    let quiet = cache
        .quiet_logins(&sources, &logins(&["maik", "old-agent"]), since())
        .await;
    assert_eq!(quiet, ["old-agent"]);
    let reads = fake.reads.load(Ordering::Relaxed);
    // Both answers come from the cache now.
    let again = cache
        .quiet_logins(&sources, &logins(&["old-agent", "MAIK"]), since())
        .await;
    assert_eq!(again, ["old-agent"]);
    assert_eq!(fake.reads.load(Ordering::Relaxed), reads);
}
