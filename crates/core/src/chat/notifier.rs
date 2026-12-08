//! Decides which questions are announced, how many, and sends them.
//!
//! Rules (see `docs/chat-notification.md`):
//! - at most once: a question is marked as reported *before* it is sent and the mark is
//!   persisted, so a failure, a crash or a restart never leads to a second message;
//! - no replay: questions waiting longer than `max_age` are marked silently (offline gaps, the
//!   first poll after a restart or after enabling the chat do not produce a burst);
//! - at most `per_poll` single messages per poll, the rest as one summary message;
//! - at most `per_hour` messages overall; the excess is dropped and logged;
//! - one attempt per message, no retries; after a failure the rest of the batch is dropped;
//! - digest mode (#706): new questions are queued and sent as one message a day.
//!
//! Messages mention the person asked through the login-to-handle mapping (#706).

use super::payload::{ChatTexts, DigestItem, Message, truncate};
use super::{ChatConfig, ChatError, ChatKind, WebhookUrl, send};
use crate::store::chat::{ChatNotified, PendingDigest, load_chat_notified, save_chat_notified};
use crate::sync::QuestionEntry;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use time::OffsetDateTime;

/// Tunable limits; [`Limits::default`] is the documented production behavior.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_age: Duration,
    pub per_poll: usize,
    pub per_hour: usize,
    pub spacing: Duration,
    /// How long the digest collects before it is sent.
    pub digest_every: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_age: Duration::from_secs(3600),
            per_poll: 3,
            per_hour: 20,
            spacing: Duration::from_secs(1),
            digest_every: Duration::from_secs(24 * 3600),
        }
    }
}

/// Result of one notification pass, for logging and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub sent: usize,
    /// Marked as reported without sending because they were too old.
    pub skipped_old: usize,
    /// Dropped by the hourly limit or after a failed send.
    pub dropped: usize,
    pub error: Option<&'static str>,
}

#[derive(Default)]
struct State {
    notified: ChatNotified,
    sent_at: VecDeque<Instant>,
}

pub struct Notifier {
    dir: PathBuf,
    limits: Limits,
    state: Mutex<State>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn question_key(entry: &QuestionEntry) -> String {
    format!("{}#{}", entry.repo, entry.number)
}

/// The login a waiting question asks: the addressee of its first addressed card.
#[must_use]
pub fn addressee(entry: &QuestionEntry) -> Option<&str> {
    entry.blocks.iter().find_map(|b| b.mention.as_deref())
}

/// Message for one waiting question; the text only when `include_text`, the mention when the
/// person asked has a chat handle.
#[must_use]
pub fn message_for(entry: &QuestionEntry, config: &ChatConfig) -> Message {
    let include_text = config.include_text;
    let deadline = entry.blocks.iter().filter_map(|b| b.deadline.clone()).min();
    let text = include_text
        .then(|| {
            entry
                .blocks
                .iter()
                .flat_map(|b| b.questions.iter().map(|q| q.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|t| !t.is_empty())
        .map(|t| truncate(&t));
    Message {
        title: entry.title.clone(),
        repo: Some(entry.repo.clone()),
        deadline,
        link: Some(entry.url.clone()),
        text,
        mention: addressee(entry).and_then(|login| config.handle_for(login)),
        items: Vec::new(),
    }
}

fn summary(count: usize, texts: &ChatTexts) -> Message {
    Message {
        title: texts.more_title(count),
        ..Message::default()
    }
}

/// The digest message for the queued items; logins become handles (or no mention).
#[must_use]
pub fn digest_message(items: &[DigestItem], config: &ChatConfig, texts: &ChatTexts) -> Message {
    Message {
        title: texts.digest_title(items.len()),
        items: items
            .iter()
            .map(|item| DigestItem {
                mention: item
                    .mention
                    .as_deref()
                    .and_then(|login| config.handle_for(login)),
                ..item.clone()
            })
            .collect(),
        ..Message::default()
    }
}

/// A question forwarded to someone else (#704): who is asked now, where, and the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardNotice {
    pub title: String,
    pub repo: String,
    pub link: String,
    /// Forge login of the person the question was forwarded to.
    pub to: String,
}

fn digest_item(entry: &QuestionEntry) -> DigestItem {
    DigestItem {
        title: entry.title.clone(),
        repo: entry.repo.clone(),
        link: entry.url.clone(),
        mention: addressee(entry).map(str::to_owned),
    }
}

fn log_failure(host: &str, error: &ChatError) {
    let key = format!("chat_notify:{host}:{}", error.category());
    if let Some(repeats) = crate::logging::throttle::throttle_global(&key) {
        tracing::warn!(
            event = "chat_notify",
            host,
            result = "error",
            reason = error.category(),
            repeats,
            "chat notification failed"
        );
    }
}

impl Notifier {
    /// Loads the persisted reported-ids from `dir`.
    ///
    /// # Errors
    /// I/O failure or a file from a newer schema version.
    pub fn load(dir: PathBuf, limits: Limits) -> Result<Self, crate::store::StoreError> {
        let notified = load_chat_notified(&dir)?;
        Ok(Self {
            dir,
            limits,
            state: Mutex::new(State {
                notified,
                sent_at: VecDeque::new(),
            }),
        })
    }

    /// Marks every unreported question as reported (persisted) and returns the fresh ones.
    fn claim(
        &self,
        account: &str,
        entries: &[QuestionEntry],
        now: OffsetDateTime,
    ) -> (Vec<QuestionEntry>, usize) {
        let mut state = lock(&self.state);
        let ids = state
            .notified
            .accounts
            .entry(account.to_owned())
            .or_default();
        let mut fresh = Vec::new();
        let mut old = 0;
        for entry in entries {
            if !ids.insert(&question_key(entry)) {
                continue;
            }
            if (now - entry.waiting_since) <= self.limits.max_age {
                fresh.push(entry.clone());
            } else {
                old += 1;
            }
        }
        if (!fresh.is_empty() || old > 0)
            && let Err(error) = save_chat_notified(&self.dir, &state.notified)
        {
            tracing::warn!(event = "chat_notify", result = "error", reason = "state", error = %error, "could not persist chat state");
        }
        (fresh, old)
    }

    /// Takes a slot of the hourly budget; `false` when it is used up.
    fn take_slot(&self) -> bool {
        let mut state = lock(&self.state);
        let now = Instant::now();
        while state
            .sent_at
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(3600))
        {
            state.sent_at.pop_front();
        }
        if state.sent_at.len() >= self.limits.per_hour {
            return false;
        }
        state.sent_at.push_back(now);
        true
    }

    /// Queues `items` of `account` for the digest; the collection window starts with the first.
    fn queue_digest(&self, account: &str, items: Vec<DigestItem>, now: OffsetDateTime) {
        if items.is_empty() {
            return;
        }
        let mut state = lock(&self.state);
        let notified = &mut state.notified;
        notified.digest_since.get_or_insert(now);
        notified
            .digest
            .extend(items.into_iter().map(|item| PendingDigest {
                account: account.to_owned(),
                item,
            }));
        if let Err(error) = save_chat_notified(&self.dir, notified) {
            tracing::warn!(event = "chat_notify", result = "error", reason = "state", error = %error, "could not persist chat state");
        }
    }

    /// Takes the queued items when the collection window is over (they are removed before the
    /// send, so a failure never repeats them).
    fn due_digest(&self, now: OffsetDateTime) -> Vec<DigestItem> {
        let mut state = lock(&self.state);
        let notified = &mut state.notified;
        let due = notified
            .digest_since
            .is_some_and(|since| now - since >= self.limits.digest_every);
        if !due {
            return Vec::new();
        }
        let items = std::mem::take(&mut notified.digest)
            .into_iter()
            .map(|p| p.item)
            .collect();
        notified.digest_since = None;
        if let Err(error) = save_chat_notified(&self.dir, notified) {
            tracing::warn!(event = "chat_notify", result = "error", reason = "state", error = %error, "could not persist chat state");
        }
        items
    }

    /// Sends `messages` in order under the hourly limit; see the module rules.
    async fn deliver(
        &self,
        messages: &[Message],
        kind: ChatKind,
        url: &WebhookUrl,
        texts: &ChatTexts,
        outcome: &mut Outcome,
    ) {
        let total = messages.len();
        for (index, message) in messages.iter().enumerate() {
            if !self.take_slot() {
                outcome.dropped += total - index;
                break;
            }
            if index > 0 {
                tokio::time::sleep(self.limits.spacing).await;
            }
            if let Err(error) = send(url, kind, message, texts).await {
                log_failure(&url.host(), &error);
                outcome.error = Some(error.category());
                outcome.dropped += total - index;
                break;
            }
            outcome.sent += 1;
        }
    }

    /// Announces a forwarded question (#704) to the person it was forwarded to: a single
    /// message, or a digest line in digest mode. Never the question text.
    pub async fn notify_forward(
        &self,
        account: &str,
        notice: &ForwardNotice,
        config: &ChatConfig,
        url: &WebhookUrl,
        now: OffsetDateTime,
        texts: &ChatTexts,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        if config.digest {
            self.queue_digest(
                account,
                vec![DigestItem {
                    title: notice.title.clone(),
                    repo: notice.repo.clone(),
                    link: notice.link.clone(),
                    mention: Some(notice.to.clone()),
                }],
                now,
            );
            return outcome;
        }
        let message = Message {
            title: texts.forwarded.replace("{title}", &notice.title),
            repo: Some(notice.repo.clone()),
            link: Some(notice.link.clone()),
            mention: config.handle_for(&notice.to),
            ..Message::default()
        };
        self.deliver(&[message], config.kind, url, texts, &mut outcome)
            .await;
        outcome
    }

    /// Announces the new questions of `account` once; see the module rules.
    pub async fn notify_new(
        &self,
        account: &str,
        entries: &[QuestionEntry],
        config: &ChatConfig,
        url: &WebhookUrl,
        now: OffsetDateTime,
        texts: &ChatTexts,
    ) -> Outcome {
        let (fresh, old) = self.claim(account, entries, now);
        let mut outcome = Outcome {
            skipped_old: old,
            ..Outcome::default()
        };
        let messages: Vec<Message> = if config.digest {
            self.queue_digest(account, fresh.iter().map(digest_item).collect(), now);
            let due = self.due_digest(now);
            if due.is_empty() {
                Vec::new()
            } else {
                vec![digest_message(&due, config, texts)]
            }
        } else {
            let mut messages: Vec<Message> = fresh
                .iter()
                .take(self.limits.per_poll)
                .map(|e| message_for(e, config))
                .collect();
            if fresh.len() > self.limits.per_poll {
                messages.push(summary(fresh.len() - self.limits.per_poll, texts));
            }
            messages
        };
        self.deliver(&messages, config.kind, url, texts, &mut outcome)
            .await;
        if outcome.sent > 0 || outcome.dropped > 0 || old > 0 {
            tracing::info!(
                event = "chat_notify",
                host = url.host(),
                kind = ?config.kind,
                sent = outcome.sent,
                skipped_old = outcome.skipped_old,
                dropped = outcome.dropped,
                "chat notification pass"
            );
        }
        outcome
    }

    /// Forgets the reported ids and queued digest lines of a removed account.
    pub fn forget_account(&self, account: &str) {
        let mut state = lock(&self.state);
        let notified = &mut state.notified;
        let queued = notified.digest.len();
        notified.digest.retain(|p| p.account != account);
        if notified.digest.is_empty() {
            notified.digest_since = None;
        }
        if notified.accounts.remove(account).is_some() || notified.digest.len() != queued {
            save_chat_notified(&self.dir, notified).ok();
        }
    }
}

/// Sends the test message; the kind comes from the caller so unsaved choices can be tried.
///
/// # Errors
/// A [`ChatError`] category, never containing the URL.
pub async fn send_test_message(
    url: &WebhookUrl,
    kind: ChatKind,
    texts: &ChatTexts,
) -> Result<(), ChatError> {
    let result = super::send_test(url, kind, texts).await;
    if let Err(error) = &result {
        log_failure(&url.host(), error);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::{LineSink, LogLevel, subscriber};
    use crate::model::IssueKind;
    use crate::question::{Question, QuestionBlock, QuestionKind};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU8;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const SECRET_PATH: &str = "/hook/SUPERSECRETTOKEN";

    #[derive(Default)]
    struct Lines(Mutex<Vec<String>>);
    impl LineSink for Lines {
        fn send(&self, line: Vec<u8>) {
            lock(&self.0).push(String::from_utf8_lossy(&line).into_owned());
        }
    }

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap()
    }

    fn entry(n: u64, age: Duration) -> QuestionEntry {
        QuestionEntry {
            repo: "org/repo".into(),
            number: n,
            title: format!("Question {n}"),
            author: "a".into(),
            url: format!("https://forge.test/org/repo/issues/{n}"),
            last_commenter: "x".into(),
            waiting_since: now() - age,
            blocks: vec![QuestionBlock {
                version: 2,
                id: "b".into(),
                kind: crate::question::BlockKind::Worker,
                origin: crate::question::Origin::Strict,
                mention: None,
                addressee: None,
                context: vec![],
                deadline: Some("2026-12-01".into()),
                questions: vec![Question {
                    number: 1,
                    kind: QuestionKind::Text,
                    text: "Secret question text".into(),
                    recommended: vec![],
                    options: None,
                }],
            }],
            kind: IssueKind::Issue,
            body: String::new(),
            comments: vec![],
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    fn fast() -> Limits {
        Limits {
            spacing: Duration::ZERO,
            ..Limits::default()
        }
    }

    async fn server(status: u16) -> (MockServer, WebhookUrl) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(SECRET_PATH))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let url = WebhookUrl::parse(&format!("{}{SECRET_PATH}", server.uri())).unwrap();
        (server, url)
    }

    fn cfg(include_text: bool) -> ChatConfig {
        ChatConfig {
            enabled: true,
            kind: ChatKind::Slack,
            include_text,
            ..ChatConfig::default()
        }
    }

    fn bodies(requests: &[wiremock::Request]) -> Vec<String> {
        requests
            .iter()
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .collect()
    }

    fn addressed(n: u64, to: &str) -> QuestionEntry {
        let mut e = entry(n, Duration::from_secs(5));
        e.blocks[0].mention = Some(to.into());
        e
    }

    #[tokio::test]
    async fn the_person_asked_is_mentioned_through_the_mapping() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let mut config = cfg(false);
        config.handles.insert("Maik".into(), "U0MAIK".into());
        config.handles.insert("eva".into(), "bad handle".into());
        let entries = [
            addressed(1, "maik"),
            addressed(2, "eva"),
            entry(3, Duration::ZERO),
        ];
        let out = n
            .notify_new("a", &entries, &config, &url, now(), &ChatTexts::default())
            .await;
        assert_eq!(out.sent, 3);
        let sent = bodies(&server.received_requests().await.unwrap());
        assert!(sent[0].contains("<@U0MAIK>"), "{}", sent[0]);
        assert!(!sent[1].contains("bad handle") && !sent[1].contains("<@"));
        assert!(!sent[2].contains("<@"));
    }

    #[tokio::test]
    async fn digest_mode_collects_for_a_day_and_sends_one_message() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let mut config = cfg(true);
        config.digest = true;
        config.handles.insert("maik".into(), "U0MAIK".into());
        let texts = ChatTexts::default();
        let out = n
            .notify_new("a", &[addressed(1, "maik")], &config, &url, now(), &texts)
            .await;
        assert_eq!(out.sent, 0);
        let later = now() + Duration::from_secs(3600);
        n.notify_forward(
            "a",
            &ForwardNotice {
                title: "Forwarded".into(),
                repo: "org/repo".into(),
                link: "https://forge.test/org/repo/issues/9".into(),
                to: "maik".into(),
            },
            &config,
            &url,
            later,
            &texts,
        )
        .await;
        // The queue survives a restart.
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let not_yet = now() + Duration::from_secs(23 * 3600);
        let mut fresh = entry(2, Duration::ZERO);
        fresh.waiting_since = not_yet;
        let entries = vec![addressed(1, "maik"), fresh];
        let out = n
            .notify_new("a", &entries, &config, &url, not_yet, &texts)
            .await;
        assert_eq!(out.sent, 0);
        assert!(server.received_requests().await.unwrap().is_empty());
        let day = now() + Duration::from_secs(24 * 3600);
        let out = n
            .notify_new("a", &entries, &config, &url, day, &texts)
            .await;
        assert_eq!(out.sent, 1);
        let sent = bodies(&server.received_requests().await.unwrap());
        assert!(
            sent[0].contains("Questions waiting today: 3"),
            "{}",
            sent[0]
        );
        assert!(sent[0].contains("<@U0MAIK>"));
        assert!(sent[0].contains("Forwarded"));
        // The digest never carries the question text, even with the option on.
        assert!(!sent[0].contains("Secret question text"));
        let out = n
            .notify_new(
                "a",
                &entries,
                &config,
                &url,
                day + Duration::from_secs(60),
                &texts,
            )
            .await;
        assert_eq!(out.sent, 0);
    }

    #[tokio::test]
    async fn a_forward_is_announced_once_to_the_new_person() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let mut config = cfg(false);
        config
            .handles
            .insert("maik".into(), "@maik:matrix.org".into());
        config.kind = ChatKind::Matrix;
        let notice = ForwardNotice {
            title: "Pick a store".into(),
            repo: "org/repo".into(),
            link: "https://forge.test/org/repo/issues/9".into(),
            to: "maik".into(),
        };
        let out = n
            .notify_forward("a", &notice, &config, &url, now(), &ChatTexts::default())
            .await;
        assert_eq!(out.sent, 1);
        let sent = bodies(&server.received_requests().await.unwrap());
        assert!(sent[0].contains("matrix.to/#/@maik:matrix.org"));
        assert!(sent[0].contains("Question forwarded: Pick a store"));
    }

    #[test]
    fn removing_an_account_drops_its_queued_digest_lines() {
        let dir = tempfile::tempdir().unwrap();
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        n.queue_digest("a", vec![digest_item(&entry(1, Duration::ZERO))], now());
        n.queue_digest("b", vec![digest_item(&entry(2, Duration::ZERO))], now());
        n.forget_account("a");
        let state = load_chat_notified(dir.path()).unwrap();
        assert_eq!(state.digest.len(), 1);
        assert_eq!(state.digest[0].account, "b");
        n.forget_account("b");
        assert_eq!(load_chat_notified(dir.path()).unwrap().digest_since, None);
    }

    #[tokio::test]
    async fn each_question_is_sent_once_even_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let entries = [entry(1, Duration::from_secs(60))];

        let first = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let out = first
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!(out.sent, 1);
        let again = first
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!(again.sent, 0);

        let restarted = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let out = restarted
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!(out.sent, 0);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn old_questions_are_marked_but_never_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let old = [entry(1, Duration::from_secs(2 * 3600))];
        let out = n
            .notify_new("a", &old, &cfg(false), &url, now(), &ChatTexts::default())
            .await;
        assert_eq!((out.sent, out.skipped_old), (0, 1));
        // Even when it later counts as recent (clock jump) it stays reported.
        let out = n
            .notify_new("a", &old, &cfg(false), &url, now(), &ChatTexts::default())
            .await;
        assert_eq!((out.sent, out.skipped_old), (0, 0));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_burst_becomes_single_messages_plus_one_summary() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let entries: Vec<_> = (1..=7).map(|i| entry(i, Duration::from_secs(5))).collect();
        let out = n
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!(out.sent, 4);
        let bodies: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .collect();
        assert!(bodies[3].contains("More questions waiting: 4"));
    }

    #[tokio::test]
    async fn the_hourly_limit_drops_the_excess() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let limits = Limits {
            per_hour: 2,
            ..fast()
        };
        let n = Notifier::load(dir.path().to_path_buf(), limits).unwrap();
        let entries: Vec<_> = (1..=3).map(|i| entry(i, Duration::from_secs(5))).collect();
        let out = n
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!((out.sent, out.dropped), (2, 1));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_failure_is_not_retried_and_the_question_is_not_resent() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(500).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        let entries = [
            entry(1, Duration::from_secs(5)),
            entry(2, Duration::from_secs(5)),
        ];
        let out = n
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!((out.sent, out.dropped, out.error), (0, 2, Some("status")));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        let out = n
            .notify_new(
                "a",
                &entries,
                &cfg(false),
                &url,
                now(),
                &ChatTexts::default(),
            )
            .await;
        assert_eq!(out, Outcome::default());
    }

    #[tokio::test]
    async fn question_text_is_sent_only_with_the_option() {
        let dir = tempfile::tempdir().unwrap();
        let (server, url) = server(200).await;
        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        n.notify_new(
            "a",
            &[entry(1, Duration::ZERO)],
            &cfg(false),
            &url,
            now(),
            &ChatTexts::default(),
        )
        .await;
        n.notify_new(
            "a",
            &[entry(2, Duration::ZERO)],
            &cfg(true),
            &url,
            now(),
            &ChatTexts::default(),
        )
        .await;
        let bodies: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .collect();
        assert!(!bodies[0].contains("Secret question text"));
        assert!(bodies[0].contains("org/repo") && bodies[0].contains("2026-12-01"));
        assert!(bodies[0].contains("issues/1"));
        assert!(bodies[1].contains("Secret question text"));
    }

    #[tokio::test]
    async fn the_url_never_reaches_errors_or_logs() {
        let sink = Arc::new(Lines::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Trace as u8));
        let _guard = tracing::subscriber::set_default(subscriber(sink.clone(), level));

        let dir = tempfile::tempdir().unwrap();
        let (_server, url) = server(500).await;
        let status_error = send_test_message(&url, ChatKind::Teams, &ChatTexts::default())
            .await
            .unwrap_err();
        assert!(!status_error.to_string().contains("SUPERSECRETTOKEN"));
        assert!(!format!("{status_error:?}").contains("SUPERSECRETTOKEN"));

        let dead = WebhookUrl::parse("http://127.0.0.1:1/hook/SUPERSECRETTOKEN").unwrap();
        let refused = send_test_message(&dead, ChatKind::Slack, &ChatTexts::default())
            .await
            .unwrap_err();
        assert!(!refused.to_string().contains("SUPERSECRETTOKEN"));
        assert!(!format!("{refused:?}").contains("SUPERSECRETTOKEN"));

        let n = Notifier::load(dir.path().to_path_buf(), fast()).unwrap();
        n.notify_new(
            "a",
            &[entry(9, Duration::ZERO)],
            &cfg(false),
            &dead,
            now(),
            &ChatTexts::default(),
        )
        .await;

        let logged = lock(&sink.0).join("");
        assert!(!logged.is_empty());
        assert!(!logged.contains("SUPERSECRETTOKEN"), "{logged}");
        let state = std::fs::read_to_string(dir.path().join("chat-notified.json")).unwrap();
        assert!(!state.contains("SUPERSECRETTOKEN"));
    }

    #[test]
    fn the_settings_file_has_no_webhook_url() {
        let url = "https://hooks.test/SUPERSECRETTOKEN";
        let store = crate::secrets::MemoryStore::new();
        crate::chat::save_webhook(&store, url).unwrap();
        let settings = crate::store::Settings {
            chat: cfg(true),
            ..crate::store::Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(!json.contains("SUPERSECRETTOKEN"));
        assert!(json.contains("\"chat\""));
        assert!(!format!("{settings:?}").contains("SUPERSECRETTOKEN"));
    }
}
