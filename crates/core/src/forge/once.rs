//! Forge writes that create something happen once, also when the reply was lost (#2346).
//!
//! The HTTP layer never repeats a `POST` that may have taken effect ([`super::RetryPolicy`]). That
//! alone does not stop a duplicate: the caller sees the error, and its next round finds nothing
//! recorded and writes the same comment, issue or pull request again. So the adapters' creating
//! writes ([`comment`], [`issue`], [`pull`]) go through here:
//!
//! - A write that fails with an *uncertain* error ([`uncertain`]: no reply, a gateway timeout, a
//!   reply that broke off) is noted in a process-wide journal under a stable key (the target and
//!   a fingerprint of what was sent), and the forge is asked at once whether the object is there.
//!   When it is, the call succeeds with it.
//! - The next write with the same key (the next round of the classifier or dispatcher) first looks
//!   whether the object arrived after all, and only writes when it did not. When that look itself
//!   fails uncertainly (or is rate limited), nothing is written: the forge is still unsteady, and
//!   the round after tries again.
//!
//! In the normal case (no uncertain error before) this costs no request at all: one lookup in a
//! map. The key is the text itself: Gitoodo's notes and question blocks carry their hidden
//! markers (`<!-- gitoodo:… -->`) and are built from the issue's state, so the next round builds
//! the same text. The journal holds keys only (a hash of the text), never the text, and lives in
//! process memory for [`PENDING_FOR`].

use std::collections::HashMap;
use std::future::Future;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use super::{ForgeAdapter, ForgeError};
use crate::model::{Comment, Issue, IssueKind, IssueQuery, NewIssue, NewPull, Repo};

/// How long an uncertain write is remembered. Longer than any pause between two rounds.
pub const PENDING_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// Most keys kept; beyond, the oldest go.
const MAX_PENDING: usize = 4096;
/// Clock difference between this computer and the forge a found comment may have.
const CLOCK_SKEW: Duration = Duration::from_secs(10 * 60);

/// Errors after which the forge may have done the write: no reply at all (timeout, reset,
/// unreachable after sending), a gateway that lost the backend's reply (502, 504), a server error
/// in the middle of the work (500), or a success reply that broke off or did not decode.
#[must_use]
pub fn uncertain(err: &ForgeError) -> bool {
    matches!(
        err,
        ForgeError::Unreachable
            | ForgeError::Decode(_)
            | ForgeError::Server {
                status: 500 | 502 | 504,
                ..
            }
    )
}

struct Pending {
    noted: Instant,
    /// When the first uncertain attempt started, by this computer's clock.
    since: OffsetDateTime,
}

static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Mutex::default);

fn pending_since(key: &str) -> Option<OffsetDateTime> {
    let map = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    map.get(key)
        .filter(|p| p.noted.elapsed() < PENDING_FOR)
        .map(|p| p.since)
}

fn note(key: &str, since: OffsetDateTime) {
    let mut map = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    map.retain(|_, p| p.noted.elapsed() < PENDING_FOR);
    if map.len() >= MAX_PENDING
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, p)| p.noted)
            .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    map.entry(key.to_owned()).or_insert(Pending {
        noted: Instant::now(),
        since,
    });
}

fn settle(key: &str) {
    PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
}

/// Whether an uncertain write is remembered under `key` (tests, logs).
#[must_use]
pub fn is_pending(key: &str) -> bool {
    pending_since(key).is_some()
}

/// Text as the forges store it: line ends unified, trailing blanks of each line and of the whole
/// text dropped (Forgejo and GitLab trim, GitHub keeps them).
fn normal(text: &str) -> String {
    text.replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn fingerprint(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(normal(part).as_bytes());
        hash.update([0]);
    }
    hash.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The journal key (`account`: the adapter's fingerprint of forge and credential) of a comment with `body` on `number` of `repo`.
#[must_use]
pub fn comment_key(account: &str, repo: &Repo, number: u64, kind: IssueKind, body: &str) -> String {
    format!(
        "{account}|{}|comment|{kind:?}#{number}|{}",
        repo.full_name,
        fingerprint(&[body])
    )
}

/// The journal key of a new issue.
#[must_use]
pub fn issue_key(account: &str, repo: &Repo, new: &NewIssue) -> String {
    format!(
        "{account}|{}|issue|{}",
        repo.full_name,
        fingerprint(&[&new.title, &new.body])
    )
}

/// The journal key of a new pull request.
#[must_use]
pub fn pull_key(account: &str, repo: &Repo, new: &NewPull) -> String {
    format!(
        "{account}|{}|pull|{}",
        repo.full_name,
        fingerprint(&[&new.head, &new.base])
    )
}

/// Runs `write` once per `key`: see the module text. `lookup` gets the time the first uncertain
/// attempt started and finds the object the forge made, if any.
///
/// # Errors
/// The write's error; after an uncertain one whose object is not found, that error. A look
/// before a repeated write that fails uncertainly returns the look's error and writes nothing.
pub async fn once<T, W, L, LF>(key: &str, write: W, lookup: L) -> Result<T, ForgeError>
where
    W: Future<Output = Result<T, ForgeError>>,
    L: Fn(OffsetDateTime) -> LF,
    LF: Future<Output = Result<Option<T>, ForgeError>>,
{
    if let Some(since) = pending_since(key) {
        match lookup(since).await {
            Ok(Some(found)) => {
                settle(key);
                tracing::info!(key = %redacted(key), "forge.write_recovered");
                return Ok(found);
            }
            Ok(None) => {}
            // The forge answers, but not this question (a listing it refuses): the write itself
            // gets the forge's clear answer.
            Err(err) if !uncertain(&err) && !matches!(err, ForgeError::RateLimited { .. }) => {}
            Err(err) => {
                tracing::warn!(
                    key = %redacted(key),
                    error = %err,
                    "forge.write_unconfirmed"
                );
                return Err(err);
            }
        }
    }
    let started = OffsetDateTime::now_utc();
    match write.await {
        Ok(made) => {
            settle(key);
            Ok(made)
        }
        Err(err) if uncertain(&err) => {
            let since = pending_since(key).unwrap_or(started);
            note(key, since);
            match lookup(since).await {
                Ok(Some(found)) => {
                    settle(key);
                    tracing::info!(key = %redacted(key), "forge.write_recovered");
                    Ok(found)
                }
                _ => {
                    tracing::warn!(
                        key = %redacted(key),
                        error = %err,
                        "forge.write_uncertain"
                    );
                    Err(err)
                }
            }
        }
        Err(err) => Err(err),
    }
}

/// The key without the account's fingerprint, for logs.
fn redacted(key: &str) -> &str {
    key.split_once('|').map_or(key, |(_, rest)| rest)
}

/// [`once`] for a comment: found among the comments of the item written since the first attempt
/// (less [`CLOCK_SKEW`]) with the same text.
///
/// # Errors
/// See [`once`].
pub async fn comment<A, W>(
    adapter: &A,
    account: &str,
    repo: &Repo,
    number: u64,
    kind: IssueKind,
    body: &str,
    write: W,
) -> Result<Comment, ForgeError>
where
    A: ForgeAdapter + ?Sized,
    W: Future<Output = Result<Comment, ForgeError>>,
{
    let key = comment_key(account, repo, number, kind, body);
    let wanted = normal(body);
    once(&key, write, |since| {
        let wanted = &wanted;
        async move {
            let actor = adapter.current_user().await?.login;
            let floor = since - CLOCK_SKEW;
            let comments = adapter.list_comments(repo, number, kind).await?;
            Ok(comments.into_iter().rev().find(|c| {
                c.author.eq_ignore_ascii_case(&actor)
                    && c.created_at >= floor
                    && normal(&c.body) == *wanted
            }))
        }
    })
    .await
}

/// [`once`] for an issue: found among the open issues with the same title and text.
///
/// # Errors
/// See [`once`].
pub async fn issue<A, W>(
    adapter: &A,
    account: &str,
    repo: &Repo,
    new: &NewIssue,
    write: W,
) -> Result<Issue, ForgeError>
where
    A: ForgeAdapter + ?Sized,
    W: Future<Output = Result<Issue, ForgeError>>,
{
    let key = issue_key(account, repo, new);
    let (title, body) = (normal(&new.title), normal(&new.body));
    once(&key, write, |_| {
        let (title, body) = (&title, &body);
        async move {
            let query = IssueQuery {
                kind: Some(IssueKind::Issue),
                ..IssueQuery::default()
            };
            let actor = adapter.current_user().await?.login;
            let open = adapter.list_issues(repo, &query).await?;
            Ok(open
                .into_iter()
                .filter(|i| {
                    i.author.eq_ignore_ascii_case(&actor)
                        && normal(&i.title) == *title
                        && normal(&i.body) == *body
                })
                .max_by_key(|i| i.number))
        }
    })
    .await
}

/// [`once`] for a pull request: the open one from the same head into the same base. Forges allow
/// only one such pull request, so a second attempt would be refused anyway; the lookup turns that
/// into the pull request itself.
///
/// # Errors
/// See [`once`].
pub async fn pull<A, W>(
    adapter: &A,
    account: &str,
    repo: &Repo,
    new: &NewPull,
    write: W,
) -> Result<Issue, ForgeError>
where
    A: ForgeAdapter + ?Sized,
    W: Future<Output = Result<Issue, ForgeError>>,
{
    let key = pull_key(account, repo, new);
    once(&key, write, |_| async move {
        let pulls = adapter.branch_pulls(repo).await?;
        let Some(found) = pulls.into_iter().find(|p| {
            p.state == super::branches::PullOpen::Open
                && p.branch == new.head
                && p.base.as_deref().is_none_or(|b| b == new.base)
        }) else {
            return Ok(None);
        };
        adapter
            .get_issue(repo, found.number, IssueKind::Pull)
            .await
            .map(Some)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_errors_after_which_the_forge_may_have_acted_are_uncertain() {
        assert!(uncertain(&ForgeError::Unreachable));
        assert!(uncertain(&ForgeError::server(500)));
        assert!(uncertain(&ForgeError::server(502)));
        assert!(uncertain(&ForgeError::server(504)));
        assert!(uncertain(&ForgeError::Decode("x".into())));
        // Answered before the forge acts, or a clear refusal.
        assert!(!uncertain(&ForgeError::server(503)));
        assert!(!uncertain(&ForgeError::RateLimited { retry_after: None }));
        assert!(!uncertain(&ForgeError::NotFound));
        assert!(!uncertain(&ForgeError::Unauthorized));
        assert!(!uncertain(&ForgeError::Rejected {
            status: 422,
            message: String::new()
        }));
    }

    #[test]
    fn the_key_ignores_what_the_forge_changes_in_the_text() {
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        };
        let a = comment_key(
            "acct",
            &repo,
            3,
            IssueKind::Issue,
            "<!-- gitoodo:x -->\r\nHallo  \n",
        );
        let b = comment_key(
            "acct",
            &repo,
            3,
            IssueKind::Issue,
            "<!-- gitoodo:x -->\nHallo",
        );
        assert_eq!(a, b);
        assert_ne!(
            a,
            comment_key(
                "acct",
                &repo,
                4,
                IssueKind::Issue,
                "<!-- gitoodo:x -->\nHallo"
            )
        );
        assert_ne!(
            a,
            comment_key(
                "acct",
                &repo,
                3,
                IssueKind::Issue,
                "<!-- gitoodo:y -->\nHallo"
            )
        );
        assert!(redacted(&a).starts_with("o/r|comment|"));
    }

    #[tokio::test]
    async fn a_failed_look_writes_nothing_and_a_clear_refusal_is_not_remembered() {
        let key = "test|refusal";
        let refused: Result<(), _> = once(
            key,
            async {
                Err(ForgeError::Rejected {
                    status: 422,
                    message: String::new(),
                })
            },
            |_| async { Ok(None) },
        )
        .await;
        assert!(refused.is_err());
        assert!(!is_pending(key));

        let key = "test|unsteady";
        let lost: Result<(), _> = once(key, async { Err(ForgeError::server(504)) }, |_| async {
            Err(ForgeError::Unreachable)
        })
        .await;
        assert!(lost.is_err());
        assert!(is_pending(key));
        let wrote = std::sync::atomic::AtomicBool::new(false);
        let again: Result<(), _> = once(
            key,
            async {
                wrote.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
            |_| async { Err(ForgeError::Unreachable) },
        )
        .await;
        assert!(again.is_err());
        assert!(!wrote.load(std::sync::atomic::Ordering::SeqCst));
        let done: Result<(), _> = once(key, async { Ok(()) }, |_| async { Ok(None) }).await;
        assert!(done.is_ok());
        assert!(!is_pending(key));
    }

    #[tokio::test]
    async fn a_look_the_forge_refuses_clearly_lets_the_write_answer() {
        let key = "test|refused-look";
        let lost: Result<(), _> = once(key, async { Err(ForgeError::Unreachable) }, |_| async {
            Ok(None)
        })
        .await;
        assert!(lost.is_err());
        assert!(is_pending(key));
        // A listing the forge forbids does not park the write for a day.
        let wrote: Result<(), _> = once(key, async { Ok(()) }, |_| async {
            Err(ForgeError::Unauthorized)
        })
        .await;
        assert!(wrote.is_ok());
        assert!(!is_pending(key));
        // A rate limited look still writes nothing.
        let _ = once::<(), _, _, _>(key, async { Err(ForgeError::server(504)) }, |_| async {
            Ok(None)
        })
        .await;
        let limited: Result<(), _> = once(key, async { Ok(()) }, |_| async {
            Err(ForgeError::RateLimited { retry_after: None })
        })
        .await;
        assert!(limited.is_err());
        assert!(is_pending(key));
        settle(key);
    }
}
