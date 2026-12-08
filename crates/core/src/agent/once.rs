//! One prompt, one answer: a text-only agent session that is started, asked once and stopped. The
//! task title (#923) and the reply draft to an external reporter (#1853) use it; the caller builds
//! the prompt and cleans the answer, which is untrusted.

use super::{AgentSession, PromptImage};
use crate::orchestrator_chat::ChatEvent;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Why a one-shot question got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnceFailure {
    /// The agent could not be started.
    Start(String),
    /// The prompt could not be sent.
    Send(String),
    /// The turn ended with an error (a usage limit, a refusal).
    Turn,
    /// The model connection failed temporarily.
    Connection,
    /// The model endpoint certificate failed validation.
    Tls,
    /// The agent ended or answered nothing.
    Empty,
    /// No answer within the wait.
    Timeout,
}

impl OnceFailure {
    /// Stable name for logs and the UI's error category.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Start(_) => "start_failed",
            Self::Send(_) => "send_failed",
            Self::Connection => "unreachable",
            Self::Tls => "tls",
            Self::Turn => "turn_failed",
            Self::Empty => "empty",
            Self::Timeout => "timeout",
        }
    }
}

/// Starts the agent `start` opens, sends `prompt` and returns the answer of its first turn (the
/// turn's result, else the streamed text). The session is stopped in every case.
///
/// # Errors
/// [`OnceFailure`] when the agent does not start, the turn fails, nothing usable comes back or
/// `wait` runs out.
pub async fn ask_once<F>(start: F, prompt: &str, wait: Duration) -> Result<String, OnceFailure>
where
    F: FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>,
{
    ask_once_with_images(start, prompt, &[], wait)
        .await
        .map(|(answer, _)| answer)
}

/// [`ask_once`] with `images` sent along (#2062); the answer comes with whether the images went
/// in (`false`: this agent takes none, it got the text alone).
///
/// # Errors
/// As [`ask_once`].
pub async fn ask_once_with_images<F>(
    start: F,
    prompt: &str,
    images: &[PromptImage],
    wait: Duration,
) -> Result<(String, bool), OnceFailure>
where
    F: FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>,
{
    ask_once_watching(start, prompt, images, wait, |_| {}).await
}

/// A fixed deadline, or separate limits for a queued local model and an active stream.
#[derive(Clone, Copy)]
pub enum TurnWait {
    Fixed(Duration),
    Streaming {
        queue: Duration,
        idle: Duration,
        total: Duration,
    },
}

impl From<Duration> for TurnWait {
    fn from(duration: Duration) -> Self {
        Self::Fixed(duration)
    }
}

/// [`ask_once_with_images`] that shows `watch` every event of the turn as it comes (the idea
/// interview's live status, #2062), before the answer is read from them.
///
/// # Errors
/// As [`ask_once`].
pub async fn ask_once_watching<F>(
    start: F,
    prompt: &str,
    images: &[PromptImage],
    wait: impl Into<TurnWait>,
    watch: impl Fn(&ChatEvent),
) -> Result<(String, bool), OnceFailure>
where
    F: FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>,
{
    let (tx, mut rx) = mpsc::unbounded_channel();
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |event| {
        tx.send(event).ok();
    });
    let session = start(emit).map_err(OnceFailure::Start)?;
    let (initial, idle, total) = match wait.into() {
        TurnWait::Fixed(wait) => (wait, None, wait),
        TurnWait::Streaming { queue, idle, total } => (queue, Some(idle), total),
    };
    let answer = tokio::time::timeout(total, async {
        let mut deadline = tokio::time::Instant::now() + initial;
        let seen = session
            .send_with_images(prompt, images)
            .await
            .map_err(OnceFailure::Send)?;
        let mut streamed = String::new();
        while let Some(event) = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .map_err(|_| OnceFailure::Timeout)?
        {
            if let Some(idle) = idle
                && (matches!(&event, ChatEvent::Text { text } if !text.is_empty())
                    || matches!(&event, ChatEvent::Other { kind } if kind == "thinking_delta"))
            {
                deadline = tokio::time::Instant::now() + idle;
            }
            watch(&event);
            match event {
                ChatEvent::Text { text } => streamed.push_str(&text),
                ChatEvent::TurnDone {
                    is_error, result, ..
                } => {
                    if is_error {
                        let detail = result.to_ascii_lowercase();
                        return Err(if detail.contains("certificate") {
                            OnceFailure::Tls
                        } else if [
                            "connection error",
                            "econnreset",
                            "econnrefused",
                            "und_err_socket",
                            "und_err_body_timeout",
                            "und_err_headers_timeout",
                            "socket hang up",
                            "502",
                            "503",
                            "504",
                        ]
                        .iter()
                        .any(|s| detail.contains(s))
                        {
                            OnceFailure::Connection
                        } else {
                            OnceFailure::Turn
                        });
                    }
                    let text = if result.trim().is_empty() {
                        streamed
                    } else {
                        result
                    };
                    return if text.trim().is_empty() {
                        Err(OnceFailure::Empty)
                    } else {
                        Ok((text, seen))
                    };
                }
                ChatEvent::Ended { .. } => break,
                _ => {}
            }
        }
        if streamed.trim().is_empty() {
            Err(OnceFailure::Empty)
        } else {
            Ok((streamed, seen))
        }
    })
    .await
    .unwrap_or(Err(OnceFailure::Timeout));
    session.stop().await;
    answer
}

/// One prepared candidate for [`ask_any_watching`]: how to start it and the prompt built for it.
pub struct PreparedOnce<F> {
    pub start: F,
    pub prompt: String,
}

/// Why [`ask_any_watching`] got no usable answer from any candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnyFailure {
    /// No candidate could be prepared (none installed or signed in).
    NoCandidate,
    /// At least one candidate ran, and none gave a usable answer; holds the last failure.
    Failed(OnceFailure),
}

/// Tries `candidates` in order within one shared `wait` budget (#2471).
///
/// For each candidate, `prepare` checks whether it can run now and builds its `(start, prompt)`
/// (`None` skips it). For each prepared candidate, [`ask_once_watching`] runs with the remaining
/// time and `accept` validates/parses the answer (`None` treats it as unusable). A candidate that
/// fails to start, send, finishes with an error turn (such as a usage limit), answers empty, or
/// whose answer `accept` rejects falls through to the next candidate; `on_skip` is notified so the
/// caller can log it.
///
/// # Errors
/// [`AnyFailure::NoCandidate`] when no candidate was prepared, or [`AnyFailure::Failed`] with the
/// last [`OnceFailure`] when every prepared candidate failed or timed out.
pub async fn ask_any_watching<C, F, Fut, T>(
    candidates: &[C],
    images: &[PromptImage],
    wait: Duration,
    mut prepare: impl FnMut(&C) -> Fut,
    watch: impl Fn(&ChatEvent),
    mut accept: impl FnMut(usize, String, bool) -> Option<T>,
    mut on_skip: impl FnMut(&C, &OnceFailure),
) -> Result<(usize, T), AnyFailure>
where
    F: FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>,
    Fut: Future<Output = Option<PreparedOnce<F>>>,
{
    let deadline = Instant::now() + wait;
    let mut last_failure: Option<OnceFailure> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(AnyFailure::Failed(OnceFailure::Timeout));
        };
        let Ok(prepared) = tokio::time::timeout(remaining, prepare(candidate)).await else {
            return Err(AnyFailure::Failed(OnceFailure::Timeout));
        };
        let Some(PreparedOnce { start, prompt }) = prepared else {
            continue;
        };
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(AnyFailure::Failed(OnceFailure::Timeout));
        };
        match ask_once_watching(start, &prompt, images, remaining, &watch).await {
            Ok((answer, seen)) => {
                if let Some(value) = accept(index, answer, seen) {
                    return Ok((index, value));
                }
                let failure = OnceFailure::Empty;
                on_skip(candidate, &failure);
                last_failure = Some(failure);
            }
            Err(failure) => {
                on_skip(candidate, &failure);
                if failure == OnceFailure::Timeout {
                    return Err(AnyFailure::Failed(OnceFailure::Timeout));
                }
                last_failure = Some(failure);
            }
        }
    }
    Err(last_failure.map_or(AnyFailure::NoCandidate, AnyFailure::Failed))
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use crate::agent::AgentChannel;
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// Answers every message with `reply` (none = it never answers) and keeps what it was sent.
    struct Fake {
        emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
        reply: Option<Vec<ChatEvent>>,
        sent: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl AgentChannel for Fake {
        async fn send(&self, text: &str) -> Result<(), String> {
            self.sent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(text.to_owned());
            for event in self.reply.clone().unwrap_or_default() {
                (self.emit)(event);
            }
            Ok(())
        }
        async fn stop(&self) {}
    }

    /// A start function for [`ask_once`] whose agent answers `reply` and records the prompts.
    pub(crate) fn fake(
        reply: Option<Vec<ChatEvent>>,
        sent: Arc<Mutex<Vec<String>>>,
    ) -> impl FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String> {
        move |emit| Ok(Box::new(Fake { emit, reply, sent }) as AgentSession)
    }

    pub(crate) fn done(is_error: bool, result: &str) -> ChatEvent {
        ChatEvent::TurnDone {
            session_id: None,
            is_error,
            result: result.to_owned(),
            usage: crate::orchestrator_chat::Usage::default(),
            cost_usd: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{done, fake};
    use super::*;
    use std::sync::Mutex;

    const WAIT: Duration = Duration::from_millis(200);

    #[tokio::test(start_paused = true)]
    async fn a_queued_model_can_start_after_four_minutes_and_keep_streaming() {
        let wait = TurnWait::Streaming {
            queue: Duration::from_secs(900),
            idle: Duration::from_secs(240),
            total: Duration::from_secs(1800),
        };
        let reply = ask_once_watching(
            |emit| {
                let send = Arc::clone(&emit);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(310)).await;
                    send(ChatEvent::Other {
                        kind: "thinking_delta".into(),
                    });
                    tokio::time::sleep(Duration::from_secs(220)).await;
                    send(ChatEvent::Text {
                        text: "answer".into(),
                    });
                    tokio::time::sleep(Duration::from_secs(220)).await;
                    send(done(false, "answer"));
                });
                fake(None, Arc::new(Mutex::new(Vec::new())))(emit)
            },
            "prompt",
            &[],
            wait,
            |_| {},
        )
        .await;
        assert_eq!(reply, Ok(("answer".into(), true)));
    }

    #[tokio::test]
    async fn the_turn_result_wins_over_the_streamed_text() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let reply = vec![
            ChatEvent::Text { text: "a".into() },
            done(false, "Whole answer"),
        ];
        assert_eq!(
            ask_once(fake(Some(reply), sent.clone()), "p", WAIT).await,
            Ok("Whole answer".into())
        );
        assert_eq!(sent.lock().unwrap().as_slice(), ["p"]);
        let blocks = vec![
            ChatEvent::Text {
                text: "One ".into(),
            },
            ChatEvent::Text { text: "two".into() },
            done(false, ""),
        ];
        assert_eq!(
            ask_once(fake(Some(blocks), sent), "p", WAIT).await,
            Ok("One two".into())
        );
    }

    #[tokio::test]
    async fn an_agent_without_images_gets_the_text_and_says_so() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let image = PromptImage {
            media_type: "image/png".into(),
            base64: "AAAA".into(),
            path: std::path::PathBuf::from("x.png"),
        };
        let reply = vec![done(false, "Answer")];
        assert_eq!(
            ask_once_with_images(fake(Some(reply.clone()), sent.clone()), "p", &[image], WAIT)
                .await,
            Ok(("Answer".into(), false))
        );
        assert_eq!(
            ask_once_with_images(fake(Some(reply), sent.clone()), "p", &[], WAIT).await,
            Ok(("Answer".into(), true))
        );
        assert_eq!(sent.lock().unwrap().as_slice(), ["p", "p"]);
    }

    #[tokio::test]
    async fn every_failure_is_named() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let failed = vec![done(true, "limit")];
        assert_eq!(
            ask_once(fake(Some(failed), sent.clone()), "p", WAIT).await,
            Err(OnceFailure::Turn)
        );
        let ended = vec![ChatEvent::Ended { code: Some(1) }];
        assert_eq!(
            ask_once(fake(Some(ended), sent.clone()), "p", WAIT).await,
            Err(OnceFailure::Empty)
        );
        assert_eq!(
            ask_once(fake(None, sent), "p", WAIT).await,
            Err(OnceFailure::Timeout)
        );
        let refused = |_: Arc<dyn Fn(ChatEvent) + Send + Sync>| -> Result<AgentSession, String> {
            Err("not installed".into())
        };
        let failure = ask_once(refused, "p", WAIT).await.unwrap_err();
        assert_eq!(failure.reason(), "start_failed");
    }

    type BoxStart =
        Box<dyn FnOnce(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>>;

    #[tokio::test]
    async fn ask_any_falls_back_when_first_agent_hits_limit_or_fails() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let skipped = Arc::new(Mutex::new(Vec::new()));
        let candidates = ["claude", "codex", "antigravity"];
        let result = ask_any_watching(
            &candidates,
            &[],
            WAIT,
            |&name| {
                let sent = sent.clone();
                async move {
                    let start: BoxStart = match name {
                        "claude" => Box::new(fake(Some(vec![done(true, "usage limit")]), sent)),
                        "codex" => Box::new(|_| Err("binary missing".into())),
                        _ => Box::new(fake(Some(vec![done(false, "ok from antigravity")]), sent)),
                    };
                    Some(PreparedOnce {
                        start,
                        prompt: format!("prompt for {name}"),
                    })
                }
            },
            |_| {},
            |_, answer, _| Some(answer),
            |&name, failure| skipped.lock().unwrap().push((name, failure.reason())),
        )
        .await;
        assert_eq!(result, Ok((2, "ok from antigravity".to_owned())));
        assert_eq!(
            skipped.lock().unwrap().as_slice(),
            &[("claude", "turn_failed"), ("codex", "start_failed")]
        );
        assert_eq!(
            sent.lock().unwrap().as_slice(),
            &["prompt for claude", "prompt for antigravity"]
        );
    }

    #[tokio::test]
    async fn ask_any_falls_back_when_answer_is_unusable() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let candidates = ["claude", "codex"];
        let result = ask_any_watching(
            &candidates,
            &[],
            WAIT,
            |&name| {
                let sent = sent.clone();
                async move {
                    let reply = if name == "claude" {
                        // A CLI that reports a usage limit as plain text without is_error.
                        vec![done(false, "You've hit your limit · resets 5pm")]
                    } else {
                        vec![done(false, r#"{"done":true,"description":"Clear spec"}"#)]
                    };
                    Some(PreparedOnce {
                        start: fake(Some(reply), sent),
                        prompt: "p".into(),
                    })
                }
            },
            |_| {},
            |_, answer, _| crate::idea_interview::read_round(&answer, &[], true),
            |_, _| {},
        )
        .await;
        let (index, round) = result.expect("fallback agent produced a valid round");
        assert_eq!(index, 1);
        assert!(round.done);
        assert_eq!(round.description, "Clear spec");
    }

    #[tokio::test]
    async fn ask_any_skips_unprepared_agents_and_reports_no_candidate() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let none: Result<(usize, String), AnyFailure> = ask_any_watching(
            &["claude", "codex"],
            &[],
            WAIT,
            |_| async {
                None::<
                    PreparedOnce<
                        fn(Arc<dyn Fn(ChatEvent) + Send + Sync>) -> Result<AgentSession, String>,
                    >,
                >
            },
            |_| {},
            |_, answer, _| Some(answer),
            |_, _| {},
        )
        .await;
        assert_eq!(none, Err(AnyFailure::NoCandidate));

        let second = ask_any_watching(
            &["claude", "codex"],
            &[],
            WAIT,
            |&name| {
                let sent = sent.clone();
                async move {
                    (name == "codex").then(|| PreparedOnce {
                        start: fake(Some(vec![done(false, "codex answer")]), sent),
                        prompt: "p".into(),
                    })
                }
            },
            |_| {},
            |_, answer, _| Some(answer),
            |_, _| {},
        )
        .await;
        assert_eq!(second, Ok((1, "codex answer".to_owned())));
    }

    #[tokio::test]
    async fn ask_any_stops_on_shared_timeout() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let tried = Arc::new(Mutex::new(Vec::new()));
        let result = ask_any_watching(
            &["claude", "codex"],
            &[],
            Duration::from_millis(80),
            |&name| {
                let sent = sent.clone();
                let tried = tried.clone();
                async move {
                    tried.lock().unwrap().push(name);
                    let reply = if name == "claude" {
                        None
                    } else {
                        Some(vec![done(false, "too late")])
                    };
                    Some(PreparedOnce {
                        start: fake(reply, sent),
                        prompt: "p".into(),
                    })
                }
            },
            |_| {},
            |_, answer, _| Some(answer),
            |_, _| {},
        )
        .await;
        assert_eq!(result, Err(AnyFailure::Failed(OnceFailure::Timeout)));
        assert_eq!(tried.lock().unwrap().as_slice(), &["claude"]);
    }
}
