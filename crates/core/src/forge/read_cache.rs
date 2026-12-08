//! Read cache of the forge HTTP layer: fewer requests per classifier poll and per sync poll of
//! the app.
//!
//! Inside a [`scoped`] future (one classifier poll, or one account poll of the app's sync,
//! #1695), a GET that was already answered in the same scope is served from memory: the
//! reconcile pass, the queue snapshot and the read model read the same issue listings, comments,
//! pull requests and statuses, and each now costs one request per poll. Any other method sent to
//! a repository invalidates reads that the write may change; issue edits retain unrelated
//! issue details and metadata. Other writes conservatively invalidate the repository. Outside
//! a scope successful replies are not memoised. Optional permission probes returning 403 are
//! cached for 15 minutes even across scopes; rate limits and other failures are never cached.
//!
//! Across polls, a reply that carried an `ETag` is kept (bounded, process memory only) and the
//! next poll asks with `If-None-Match`; a `304 Not Modified` reuses the kept body. GitHub and
//! GitLab answer that way and GitHub does not count a 304 against the rate limit; a forge without
//! `ETag` (Forgejo, Gitea) is simply asked again.
//!
//! Entries are keyed by a fingerprint of the credential plus the full URL, so two accounts never
//! share a reply. The credential itself is never kept here.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use reqwest::header::HeaderMap;
use url::Url;

/// Replies with an `ETag` kept across polls at most (count and bytes); beyond, the oldest go.
const MAX_TAGGED: usize = 4096;
const MAX_TAGGED_BYTES: usize = 16 * 1024 * 1024;

/// A reply as the cache keeps it.
#[derive(Clone, Debug)]
pub(super) struct Stored {
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

struct Entry {
    origin: String,
    path: String,
    reply: Stored,
}

#[derive(Default)]
struct Scope {
    /// Distinct per scope, so callers can do something once per poll ([`scope_id`]).
    id: u64,
    replies: Mutex<HashMap<String, Entry>>,
}

static NEXT_SCOPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

tokio::task_local! {
    static SCOPE: Arc<Scope>;
}

struct Tagged {
    origin: String,
    path: String,
    etag: String,
    reply: Stored,
    /// Insertion order; the smallest is evicted first.
    seq: u64,
}

#[derive(Default)]
struct TagStore {
    entries: HashMap<String, Tagged>,
    bytes: usize,
    seq: u64,
}

static TAGS: Mutex<Option<TagStore>> = Mutex::new(None);

fn with_tags<T>(f: impl FnOnce(&mut TagStore) -> T) -> T {
    let mut guard = TAGS.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(TagStore::default))
}

/// Optional permission probes only; all other refusals still reach the server.
pub(super) fn optional_probe(url: &Url) -> bool {
    // Match routes at the API root, never owner/repository names within a route.
    let path = url.path();
    let route = path
        .split_once("/api/v1/")
        .or_else(|| path.split_once("/api/v3/"))
        .map_or_else(|| path.trim_start_matches('/'), |(_, route)| route);
    let parts: Vec<_> = route.split('/').collect();
    matches!(
        parts.as_slice(),
        ["orgs", _, "labels"]
            | ["orgs", _, "members", _]
            | ["repos", _, _, "branch_protections"]
            | ["repos", _, _, "collaborators", _, "permission"]
    )
}

const FORBIDDEN_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
struct Denied {
    url: Url,
    missing_scope: Option<String>,
    until: std::time::Instant,
}
static DENIED: Mutex<Option<HashMap<String, Denied>>> = Mutex::new(None);
// Weak handles keep this bounded by in-flight probes, not every origin ever contacted.
static ACCESS_EPOCHS: Mutex<Option<HashMap<String, std::sync::Weak<()>>>> = Mutex::new(None);

pub(super) fn access_epoch(url: &Url) -> Arc<()> {
    let mut guard = ACCESS_EPOCHS.lock().unwrap_or_else(PoisonError::into_inner);
    let epochs = guard.get_or_insert_with(HashMap::new);
    epochs.retain(|_, epoch| epoch.strong_count() > 0);
    let epoch = epochs.entry(origin_of(url)).or_default();
    if let Some(epoch) = epoch.upgrade() {
        return epoch;
    }
    let current = Arc::new(());
    *epoch = Arc::downgrade(&current);
    current
}

pub(super) fn store_forbidden_if_current(
    key: &str,
    url: &Url,
    missing_scope: &Option<String>,
    epoch: &Arc<()>,
) {
    let guard = ACCESS_EPOCHS.lock().unwrap_or_else(PoisonError::into_inner);
    let current = guard
        .as_ref()
        .and_then(|epochs| epochs.get(&origin_of(url)))
        .and_then(std::sync::Weak::upgrade);
    if current.is_some_and(|current| Arc::ptr_eq(&current, epoch)) {
        store_forbidden(key, url, missing_scope);
    }
}

pub(super) fn forbidden(key: &str) -> Option<super::ForgeError> {
    forbidden_at(key, std::time::Instant::now())
}

fn forbidden_at(key: &str, now: std::time::Instant) -> Option<super::ForgeError> {
    let mut guard = DENIED.lock().unwrap_or_else(PoisonError::into_inner);
    let entries = guard.as_mut()?;
    if entries.get(key).is_some_and(|entry| entry.until <= now) {
        entries.remove(key);
    }
    entries.get(key).map(|entry| super::ForgeError::Forbidden {
        missing_scope: entry.missing_scope.clone(),
    })
}

fn store_forbidden(key: &str, url: &Url, missing_scope: &Option<String>) {
    if !optional_probe(url) {
        return;
    }
    let mut guard = DENIED.lock().unwrap_or_else(PoisonError::into_inner);
    let entries = guard.get_or_insert_with(HashMap::new);
    let now = std::time::Instant::now();
    entries.retain(|_, entry| entry.until > now);
    if entries.len() >= MAX_TAGGED
        && let Some(oldest) = entries
            .iter()
            .min_by_key(|(_, entry)| entry.until)
            .map(|(k, _)| k.clone())
    {
        entries.remove(&oldest);
    }
    entries.insert(
        key.to_owned(),
        Denied {
            url: url.clone(),
            missing_scope: missing_scope.clone(),
            until: now + FORBIDDEN_TTL,
        },
    );
}

/// Runs `future` as one read scope: repeated GETs inside it are answered from memory.
pub async fn scoped<F: Future>(future: F) -> F::Output {
    let id = NEXT_SCOPE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    SCOPE
        .scope(
            Arc::new(Scope {
                id,
                ..Scope::default()
            }),
            future,
        )
        .await
}

/// The identity of the current scope (one per classifier poll); `None` outside a scope.
#[must_use]
pub fn scope_id() -> Option<u64> {
    SCOPE.try_with(|scope| scope.id).ok()
}

/// Whether the current task runs inside [`scoped`].
#[must_use]
pub fn active() -> bool {
    SCOPE.try_with(|_| ()).is_ok()
}

/// Cache key of a GET: credential fingerprint and the full URL.
pub(super) fn key(auth_id: &str, url: &Url) -> String {
    format!("{auth_id} {url}")
}

fn origin_of(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// The reply of `key` answered earlier in this scope.
pub(super) fn lookup(key: &str) -> Option<Stored> {
    SCOPE
        .try_with(|scope| {
            scope
                .replies
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(key)
                .map(|e| e.reply.clone())
        })
        .ok()
        .flatten()
}

/// The `ETag` and body kept for `key` from an earlier poll; only inside a scope.
pub(super) fn tagged(key: &str) -> Option<(String, Stored)> {
    if !active() {
        return None;
    }
    with_tags(|tags| {
        tags.entries
            .get(key)
            .map(|t| (t.etag.clone(), t.reply.clone()))
    })
}

/// Keeps a successful GET reply for the rest of the scope, and across polls when it has an
/// `ETag`.
pub(super) fn store(key: &str, url: &Url, reply: &Stored) {
    let origin = origin_of(url);
    let path = url.path().to_owned();
    let kept = SCOPE.try_with(|scope| {
        scope
            .replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                key.to_owned(),
                Entry {
                    origin: origin.clone(),
                    path: path.clone(),
                    reply: reply.clone(),
                },
            );
    });
    if kept.is_err() {
        return;
    }
    let Some(etag) = reply
        .headers
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
    else {
        return;
    };
    if reply.body.len() > MAX_TAGGED_BYTES / 16 {
        return;
    }
    with_tags(|tags| {
        tags.seq += 1;
        let seq = tags.seq;
        if let Some(old) = tags.entries.remove(key) {
            tags.bytes -= old.reply.body.len();
        }
        tags.bytes += reply.body.len();
        tags.entries.insert(
            key.to_owned(),
            Tagged {
                origin,
                path,
                etag,
                reply: reply.clone(),
                seq,
            },
        );
        while tags.entries.len() > MAX_TAGGED || tags.bytes > MAX_TAGGED_BYTES {
            let Some(oldest) = tags
                .entries
                .iter()
                .min_by_key(|(_, t)| t.seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(gone) = tags.entries.remove(&oldest) {
                tags.bytes -= gone.reply.body.len();
            }
        }
    });
}

/// `/…/repos/<owner>/<name>` of a Gitea or GitHub API path; `None` for anything else (GitLab
/// addresses projects by id or by encoded path, so its writes clear the whole origin).
fn repo_prefix(path: &str) -> Option<String> {
    let segments: Vec<&str> = path.split('/').collect();
    let at = segments.iter().position(|s| *s == "repos")?;
    if segments.len() < at + 3 || segments[at + 1].is_empty() || segments[at + 2].is_empty() {
        return None;
    }
    Some(segments[..at + 3].join("/"))
}

/// Whether a write to a path with `prefix` (`None`: no repository) can change the reply cached
/// for `path`.
fn affected(prefix: Option<&str>, path: &str) -> bool {
    match (prefix, repo_prefix(path)) {
        (Some(p), Some(_)) => path == p || path.starts_with(&format!("{p}/")),
        _ => true,
    }
}

/// Issue edits invalidate aggregate/global reads and that issue's details. Keep other
/// issues' details, label definitions and permission probes; unknown endpoints are dropped.
fn write_affects(write: &str, read: &str) -> bool {
    let prefix = repo_prefix(write);
    if !affected(prefix.as_deref(), read) {
        return false;
    }
    if let Some(prefix) = prefix {
        let tail = write.strip_prefix(&format!("{prefix}/")).unwrap_or("");
        let parts: Vec<_> = tail.split('/').collect();
        if matches!(parts.as_slice(), ["issues", id, ..] if id.parse::<u64>().is_ok()) {
            let Some(read_tail) = read.strip_prefix(&format!("{prefix}/")) else {
                return true;
            };
            let read_parts: Vec<_> = read_tail.split('/').collect();
            return match read_parts.as_slice() {
                ["issues", id, ..] if id.parse::<u64>().is_ok() => *id == parts[1],
                ["labels" | "collaborators" | "branch_protections", ..] => false,
                _ => true,
            };
        }
    }
    true
}

/// Forgets what a write to `url` may have changed: in the current scope and across polls.
pub(super) fn invalidate(url: &Url) {
    let origin = origin_of(url);
    // Issue/pull/label writes cannot grant access. Repository configuration and permission
    // writes can; outside the repository API conservatively invalidate the origin.
    let prefix = repo_prefix(url.path());
    let access_write = prefix.as_ref().is_none_or(|prefix| {
        let tail = url.path().strip_prefix(prefix).unwrap_or("");
        tail.is_empty()
            || ["/collaborators", "/branch_protections", "/teams"]
                .iter()
                .any(|kind| tail == *kind || tail.starts_with(&format!("{kind}/")))
    });
    if access_write {
        // Hold the epoch lock through eviction so an old response cannot refill the cache.
        let mut epochs = ACCESS_EPOCHS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(epochs) = epochs.as_mut() {
            epochs.remove(&origin);
        }
        let mut guard = DENIED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entries) = guard.as_mut() {
            entries.retain(|_, e| {
                origin_of(&e.url) != origin || !affected(prefix.as_deref(), e.url.path())
            });
        }
    }
    let _ = SCOPE.try_with(|scope| {
        scope
            .replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, e| e.origin != origin || !write_affects(url.path(), &e.path));
    });
    with_tags(|tags| {
        let mut freed = 0;
        tags.entries.retain(|_, t| {
            let keep = t.origin != origin || !write_affects(url.path(), &t.path);
            if !keep {
                freed += t.reply.body.len();
            }
            keep
        });
        tags.bytes -= freed;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_write_rejects_late_forbidden_responses() {
        let url = Url::parse("https://late.example/repos/o/r/collaborators/me/permission").unwrap();
        let k = key("late", &url);
        let before = access_epoch(&url);
        invalidate(&url); // Write starts.
        store_forbidden_if_current(&k, &url, &None, &before);
        assert!(forbidden(&k).is_none());
        let during = access_epoch(&url);
        store_forbidden_if_current(&k, &url, &None, &during);
        assert!(forbidden(&k).is_some());
        invalidate(&url); // Write finishes.
        assert!(forbidden(&k).is_none());
        store_forbidden_if_current(&k, &url, &None, &during);
        assert!(forbidden(&k).is_none());
        let after = access_epoch(&url);
        store_forbidden_if_current(&k, &url, &None, &after);
        assert!(forbidden(&k).is_some());
    }

    #[tokio::test]
    async fn write_completion_evicts_a_refusal_received_during_the_request() {
        use crate::forge::http::{HttpClient, Secret};
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let client = HttpClient::new(&server.uri(), "authorization", Secret::new("test")).unwrap();
        let url = Url::parse(&format!(
            "{}/repos/o/r/collaborators/me/permission",
            server.uri()
        ))
        .unwrap();
        let k = key(client.auth_id(), &url);
        let (during_url, during_key) = (url.clone(), k.clone());
        Mock::given(method("PUT"))
            .respond_with(move |_: &wiremock::Request| {
                // Deliver a concurrent probe's refusal after send_with's initial invalidation.
                let during = access_epoch(&during_url);
                store_forbidden_if_current(&during_key, &during_url, &None, &during);
                assert!(forbidden(&during_key).is_some());
                ResponseTemplate::new(204)
            })
            .expect(1)
            .mount(&server)
            .await;
        client.send(reqwest::Method::PUT, url, None).await.unwrap();
        assert!(forbidden(&k).is_none());
    }

    #[test]
    fn forbidden_expires_and_credentials_origins_and_writes_are_isolated() {
        let url = Url::parse("https://denied.example/api/v1/repos/o/r/branch_protections").unwrap();
        let k = key("first", &url);
        store_forbidden(&k, &url, &Some("admin".into()));
        assert!(
            matches!(forbidden(&k), Some(super::super::ForgeError::Forbidden { missing_scope: Some(s) }) if s == "admin")
        );
        assert!(forbidden(&key("new-token", &url)).is_none());
        assert!(
            forbidden(&key(
                "first",
                &Url::parse("https://other.example/api/v1/repos/o/r/branch_protections").unwrap()
            ))
            .is_none()
        );
        invalidate(&Url::parse("https://denied.example/api/v1/repos/o/r/issues/1/labels").unwrap());
        assert!(forbidden(&k).is_some());
        invalidate(&Url::parse("https://denied.example/api/v1/repos/o/r/pulls/1/merge").unwrap());
        assert!(forbidden(&k).is_some());
        invalidate(&url);
        assert!(forbidden(&k).is_none());
        store_forbidden(&k, &url, &None);
        assert!(forbidden_at(&k, std::time::Instant::now() + FORBIDDEN_TTL).is_none());
    }

    #[test]
    fn only_optional_endpoints_are_negative_cached() {
        for path in [
            "orgs/o/labels",
            "orgs/o/members/me",
            "repos/o/r/collaborators/me/permission",
            "repos/o/r/branch_protections",
        ] {
            for root in ["", "api/v1/", "git/api/v1/", "api/v3/", "git/api/v3/"] {
                assert!(optional_probe(
                    &Url::parse(&format!("https://h/{root}{path}")).unwrap()
                ));
            }
        }
        for path in [
            "repos/o/r/issues",
            "repos/orgs/project/labels",
            "repos/orgs/members/me",
            "repos/o/orgs/labels",
            "orgs/o",
            "repos/o/r/branch_protections/main",
            "user",
        ] {
            let url = Url::parse(&format!("https://h/api/v1/{path}")).unwrap();
            let k = key("allowlist", &url);
            store_forbidden(&k, &url, &None);
            assert!(forbidden(&k).is_none());
        }
    }

    #[tokio::test]
    async fn optional_forbidden_costs_one_request_across_scopes() {
        use crate::forge::http::{HttpClient, Secret};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o/labels"))
            .respond_with(ResponseTemplate::new(403))
            .expect(1)
            .mount(&server)
            .await;
        for endpoint in ["repos/o/r/issues", "repos/orgs/project/labels"] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v1/{endpoint}")))
                .respond_with(ResponseTemplate::new(403))
                .expect(2)
                .mount(&server)
                .await;
        }
        let client = HttpClient::new(
            &server.uri(),
            "authorization",
            Secret::new("token optional-denied"),
        )
        .unwrap();
        for _ in 0..2 {
            scoped(async {
                for endpoint in [
                    "orgs/o/labels",
                    "repos/o/r/issues",
                    "repos/orgs/project/labels",
                ] {
                    let url = Url::parse(&format!("{}/api/v1/{endpoint}", server.uri())).unwrap();
                    assert!(matches!(
                        client.send(reqwest::Method::GET, url, None).await,
                        Err(super::super::ForgeError::Forbidden { .. })
                    ));
                }
            })
            .await;
        }
    }

    #[tokio::test]
    async fn optional_rate_limits_and_writes_are_never_negative_cached() {
        use crate::forge::http::{HttpClient, Secret};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/o/labels"))
            .respond_with(ResponseTemplate::new(403).insert_header("x-ratelimit-remaining", "0"))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/orgs/o/labels"))
            .respond_with(ResponseTemplate::new(403))
            .expect(2)
            .mount(&server)
            .await;
        let client = HttpClient::new(
            &server.uri(),
            "authorization",
            Secret::new("token optional-rate-limit"),
        )
        .unwrap();
        let url = Url::parse(&format!("{}/api/v1/orgs/o/labels", server.uri())).unwrap();
        for _ in 0..2 {
            assert!(matches!(
                client.send(reqwest::Method::GET, url.clone(), None).await,
                Err(super::super::ForgeError::RateLimited { .. })
            ));
            assert!(matches!(
                client.send(reqwest::Method::POST, url.clone(), None).await,
                Err(super::super::ForgeError::Forbidden { .. })
            ));
        }
    }

    #[tokio::test]
    async fn issue_write_preserves_unrelated_reads() {
        assert!(write_affects(
            "/repos/o/r/issues/1/labels",
            "/issues/search"
        ));
        assert!(write_affects(
            "/repos/o/r/issues/1/labels",
            "/repos/o/r/unknown"
        ));
        scoped(async {
            let base = "http://selective.example/repos/o/r";
            for path in [
                "issues",
                "issues/1/comments",
                "issues/2/comments",
                "labels",
                "milestones",
                "pulls",
            ] {
                let url = Url::parse(&format!("{base}/{path}")).unwrap();
                store(&key("acc", &url), &url, &reply("[]", Some("v1")));
            }
            invalidate(&Url::parse(&format!("{base}/issues/1/labels")).unwrap());
            for (path, kept) in [
                ("issues", false),
                ("issues/1/comments", false),
                ("issues/2/comments", true),
                ("labels", true),
                ("milestones", false),
                ("pulls", false),
            ] {
                let k = key("acc", &Url::parse(&format!("{base}/{path}")).unwrap());
                assert_eq!(lookup(&k).is_some(), kept, "{path}");
                assert_eq!(tagged(&k).is_some(), kept, "{path}");
            }
        })
        .await;
    }

    fn reply(body: &str, etag: Option<&str>) -> Stored {
        let mut headers = HeaderMap::new();
        if let Some(tag) = etag {
            headers.insert(reqwest::header::ETAG, tag.parse().unwrap());
        }
        Stored {
            headers,
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn the_repo_prefix_covers_gitea_and_github_paths() {
        assert_eq!(
            repo_prefix("/api/v1/repos/o/r/issues/3/comments").as_deref(),
            Some("/api/v1/repos/o/r")
        );
        assert_eq!(repo_prefix("/repos/o/r").as_deref(), Some("/repos/o/r"));
        assert_eq!(repo_prefix("/api/v1/user/repos"), None);
        assert_eq!(repo_prefix("/api/v4/projects/7/issues"), None);
        assert!(affected(Some("/repos/o/r"), "/repos/o/r/labels"));
        assert!(!affected(Some("/repos/o/r"), "/repos/o/r2/labels"));
        assert!(affected(Some("/repos/o/r"), "/user"), "no repo: dropped");
        assert!(affected(None, "/repos/o/x/labels"), "no prefix: all");
    }

    #[tokio::test]
    async fn a_scope_answers_repeats_and_a_write_drops_its_repo() {
        let issues = Url::parse("http://h/api/v1/repos/o/r/issues?page=1").unwrap();
        let other = Url::parse("http://h/api/v1/repos/o/s/issues?page=1").unwrap();
        let (a, b) = (key("acc", &issues), key("acc", &other));
        assert!(lookup(&a).is_none(), "outside a scope nothing is kept");
        store(&a, &issues, &reply("[]", None));
        assert!(lookup(&a).is_none());
        scoped(async {
            store(&a, &issues, &reply("[1]", None));
            store(&b, &other, &reply("[2]", None));
            assert_eq!(lookup(&a).unwrap().body, b"[1]");
            assert!(lookup(&key("other-token", &issues)).is_none());
            invalidate(&Url::parse("http://h/api/v1/repos/o/r/issues/1/labels").unwrap());
            assert!(lookup(&a).is_none(), "the written repo is read again");
            assert_eq!(lookup(&b).unwrap().body, b"[2]", "other repos stay");
        })
        .await;
        scoped(async { assert!(lookup(&b).is_none(), "a new scope starts empty") }).await;
    }

    #[tokio::test]
    async fn tagged_replies_outlive_the_scope_until_written() {
        let url = Url::parse("http://tagged.example/repos/o/r/pulls").unwrap();
        let k = key("acc", &url);
        scoped(async { store(&k, &url, &reply("[9]", Some("\"v1\""))) }).await;
        assert!(tagged(&k).is_none(), "only asked inside a scope");
        scoped(async {
            let (etag, kept) = tagged(&k).unwrap();
            assert_eq!(
                (etag.as_str(), kept.body.as_slice()),
                ("\"v1\"", &b"[9]"[..])
            );
            invalidate(&Url::parse("http://tagged.example/repos/o/r/issues/1").unwrap());
            assert!(tagged(&k).is_none());
        })
        .await;
    }
}
