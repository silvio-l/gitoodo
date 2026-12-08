//! One gate per forge host (#1696): at most [`MAX_PER_HOST`] requests of this process run at
//! once against a host, shared by every account on it and handed out in turn between the
//! polling accounts, so a large account never starves a small one. Interactive operations
//! receive the next free place ahead of polling reads (#2327). A rate limit (429) or a server error
//! (5xx) holds the whole host back: `Retry-After` when the forge names it, else a
//! wait that doubles with every failure in a row, capped at the client's
//! [`RetryPolicy::max_delay`](super::http::RetryPolicy). A success ends the row.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use url::Url;

use super::error::ForgeError;
use super::http::RetryPolicy;

/// Requests of this process that run at once against one forge host, all accounts together.
pub const MAX_PER_HOST: usize = 6;

tokio::task_local! {
    static INTERACTIVE: ();
}

/// Prioritises all forge requests of an operation, including prerequisite reads and retries.
/// The scope follows this future across awaits; separately spawned tasks must opt in themselves.
/// It does not bypass the host's concurrency limit or backoff.
pub async fn interactive<F: Future>(operation: F) -> F::Output {
    INTERACTIVE.scope((), operation).await
}

/// Gates by host (`scheme://host:port`); a handful of hosts, kept for the process.
static GATES: LazyLock<Mutex<HashMap<String, Arc<HostGate>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The gate of `url`'s host.
pub(super) fn for_url(url: &Url) -> Arc<HostGate> {
    let key = url.origin().ascii_serialization();
    let mut gates = GATES.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(
        gates
            .entry(key)
            .or_insert_with(|| Arc::new(HostGate::new(MAX_PER_HOST))),
    )
}

/// Requests in flight, waiting accounts and the host's backoff.
#[derive(Debug)]
pub struct HostGate {
    limit: usize,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    running: usize,
    /// Accounts that wait, in turn order; each with its waiters in arrival order.
    turns: VecDeque<(String, VecDeque<oneshot::Sender<()>>)>,
    /// Interactive operations, in arrival order, ahead of polling accounts.
    interactive: VecDeque<oneshot::Sender<()>>,
    /// No request starts before this.
    blocked_until: Option<Instant>,
    /// 429 and 5xx answers in a row, for the doubling wait.
    strikes: u32,
}

/// A place in the host's limit, given back on drop.
#[derive(Debug)]
pub struct Permit {
    gate: Arc<HostGate>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.gate.release();
    }
}

/// A waiter that gives back a place handed to it after it stopped waiting (a cancelled request).
struct Waiting {
    rx: oneshot::Receiver<()>,
    gate: Arc<HostGate>,
    granted: bool,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if !self.granted {
            self.rx.close();
            if self.rx.try_recv().is_ok() {
                self.gate.release();
            }
        }
    }
}

impl HostGate {
    fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            state: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a place for `account` (the credential's fingerprint) and for the host's backoff.
    pub async fn acquire(self: &Arc<Self>, account: &str) -> Permit {
        let rx = {
            let mut state = self.state();
            if state.running < self.limit && state.turns.is_empty() && state.interactive.is_empty()
            {
                state.running += 1;
                None
            } else {
                let (tx, rx) = oneshot::channel();
                if INTERACTIVE.try_with(|()| ()).is_ok() {
                    state.interactive.push_back(tx);
                } else if let Some((_, queue)) = state.turns.iter_mut().find(|(a, _)| a == account)
                {
                    queue.push_back(tx);
                } else {
                    state
                        .turns
                        .push_back((account.to_owned(), VecDeque::from([tx])));
                }
                Some(rx)
            }
        };
        if let Some(rx) = rx {
            let mut waiting = Waiting {
                rx,
                gate: Arc::clone(self),
                granted: false,
            };
            // The sender is only dropped after a send; a closed channel cannot happen.
            let _ = (&mut waiting.rx).await;
            waiting.granted = true;
        }
        let permit = Permit {
            gate: Arc::clone(self),
        };
        loop {
            let until = self.state().blocked_until;
            match until {
                Some(until) if until > Instant::now() => {
                    tokio::time::sleep_until(until.into()).await;
                }
                _ => break,
            }
        }
        permit
    }

    /// Hands the place to an interactive waiter, then the next polling account, or frees it.
    fn release(&self) {
        let mut state = self.state();
        while let Some(tx) = state.interactive.pop_front() {
            if tx.send(()).is_ok() {
                return;
            }
        }
        while let Some((account, mut queue)) = state.turns.pop_front() {
            let next = queue.pop_front();
            if !queue.is_empty() {
                state.turns.push_back((account, queue));
            }
            if let Some(tx) = next
                && tx.send(()).is_ok()
            {
                return;
            }
        }
        state.running = state.running.saturating_sub(1);
    }

    /// Notes the end of one request: a 429 or 5xx holds the host back and returns the wait,
    /// anything else ends a row of failures.
    pub fn note(&self, result: Result<(), &ForgeError>, policy: &RetryPolicy) -> Option<Duration> {
        let mut state = self.state();
        let Err(err) = result else {
            state.strikes = 0;
            return None;
        };
        let backoff = policy
            .base_delay
            .saturating_mul(2u32.saturating_pow(state.strikes.min(16)))
            .min(policy.max_delay);
        let wait = match err {
            ForgeError::RateLimited { retry_after } => retry_after.unwrap_or(backoff),
            ForgeError::Server {
                status: 500..=599, ..
            } => backoff,
            _ => return None,
        };
        state.strikes = state.strikes.saturating_add(1);
        if wait.is_zero() {
            return None;
        }
        let now = Instant::now();
        let until = now
            .checked_add(wait)
            .unwrap_or_else(|| now + Duration::from_secs(u32::MAX.into()));
        if state.blocked_until.is_none_or(|b| b < until) {
            state.blocked_until = Some(until);
        }
        Some(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn places_go_round_the_accounts() {
        let gate = Arc::new(HostGate::new(1));
        let first = gate.acquire("a").await;
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for (i, account) in ["a", "a", "a", "b"].into_iter().enumerate() {
            let gate = Arc::clone(&gate);
            let order = Arc::clone(&order);
            tasks.push(tokio::spawn(async move {
                let _p = gate.acquire(account).await;
                order.lock().unwrap().push(format!("{account}{i}"));
            }));
            tokio::task::yield_now().await;
        }
        drop(first);
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), ["a0", "b3", "a1", "a2"]);
    }

    #[tokio::test]
    async fn a_cancelled_waiter_does_not_keep_a_place() {
        let gate = Arc::new(HostGate::new(1));
        let first = gate.acquire("a").await;
        let waiter = {
            let gate = Arc::clone(&gate);
            tokio::spawn(async move {
                let _p = gate.acquire("b").await;
            })
        };
        tokio::task::yield_now().await;
        waiter.abort();
        let _ = waiter.await;
        drop(first);
        let again = tokio::time::timeout(Duration::from_secs(1), gate.acquire("c")).await;
        assert!(again.is_ok());
        assert_eq!(gate.state().running, 1);
    }

    #[tokio::test]
    async fn without_priority_an_action_waits_behind_the_accounts_poll_reads() {
        let gate = Arc::new(HostGate::new(1));
        let first = gate.acquire("a").await;
        let mut poll = Box::pin(gate.acquire("a"));
        let mut action = Box::pin(gate.acquire("a"));
        assert!(futures_util::poll!(&mut poll).is_pending());
        assert!(futures_util::poll!(&mut action).is_pending());
        drop(first);
        assert!(futures_util::poll!(&mut action).is_pending());
        drop(poll.await);
        drop(action.await);
        assert_eq!(gate.state().running, 0);
    }

    // Poll each future explicitly: queue order must not depend on task scheduling or sleeps.
    #[tokio::test]
    async fn the_next_free_place_goes_to_the_interactive_operation() {
        let gate = Arc::new(HostGate::new(2));
        let first = gate.acquire("a").await;
        let second = gate.acquire("b").await;
        let mut a1 = Box::pin(gate.acquire("a"));
        let mut a2 = Box::pin(gate.acquire("a"));
        let mut b = Box::pin(gate.acquire("b"));
        assert!(futures_util::poll!(&mut a1).is_pending());
        assert!(futures_util::poll!(&mut a2).is_pending());
        assert!(futures_util::poll!(&mut b).is_pending());
        let mut action = Box::pin(interactive(gate.acquire("a")));
        assert!(futures_util::poll!(&mut action).is_pending());
        assert_eq!(gate.state().running, 2);
        drop(first);
        assert!(futures_util::poll!(&mut a1).is_pending());
        let action = action.await;
        assert_eq!(gate.state().running, 2);
        drop(action);
        let a1 = a1.await;
        assert!(futures_util::poll!(&mut a2).is_pending());
        drop(a1);
        let b = b.await;
        assert!(futures_util::poll!(&mut a2).is_pending());
        drop(b);
        drop(a2.await);
        drop(second);
        assert_eq!(gate.state().running, 0);
    }

    #[tokio::test]
    async fn cancelled_interactive_waiters_return_queued_and_granted_places() {
        for granted in [false, true] {
            let gate = Arc::new(HostGate::new(1));
            let first = gate.acquire("a").await;
            let mut action = Box::pin(interactive(gate.acquire("b")));
            assert!(futures_util::poll!(&mut action).is_pending());
            let mut poll = Box::pin(gate.acquire("c"));
            assert!(futures_util::poll!(&mut poll).is_pending());
            if granted {
                drop(first);
                drop(action);
            } else {
                drop(action);
                drop(first);
            }
            let permit = tokio::time::timeout(Duration::from_secs(1), poll)
                .await
                .unwrap();
            assert_eq!(gate.state().running, 1);
            drop(permit);
            assert_eq!(gate.state().running, 0);
        }
    }

    #[tokio::test]
    async fn interactive_operations_respect_backoff_and_release_when_cancelled() {
        let gate = Arc::new(HostGate::new(1));
        gate.note(
            Err(&ForgeError::RateLimited {
                retry_after: Some(Duration::from_secs(60)),
            }),
            &RetryPolicy::none(),
        );
        let mut action = Box::pin(interactive(gate.acquire("a")));
        assert!(futures_util::poll!(&mut action).is_pending());
        assert_eq!(gate.state().running, 1);
        drop(action);
        assert_eq!(gate.state().running, 0);
        gate.state().blocked_until = None;
        drop(gate.acquire("b").await);
        assert_eq!(gate.state().running, 0);
    }

    #[tokio::test]
    async fn interactive_scope_is_nested_and_does_not_leak() {
        assert!(INTERACTIVE.try_with(|()| ()).is_err());
        interactive(async {
            interactive(async {}).await;
            tokio::task::yield_now().await;
            assert!(INTERACTIVE.try_with(|()| ()).is_ok());
        })
        .await;
        assert!(INTERACTIVE.try_with(|()| ()).is_err());
    }

    #[test]
    fn waits_double_and_honour_retry_after() {
        let gate = HostGate::new(1);
        let policy = RetryPolicy {
            max_retries: 3,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(2),
        };
        let limited = ForgeError::RateLimited { retry_after: None };
        assert_eq!(
            gate.note(Err(&limited), &policy),
            Some(Duration::from_millis(100))
        );
        assert_eq!(
            gate.note(Err(&limited), &policy),
            Some(Duration::from_millis(200))
        );
        let named = ForgeError::RateLimited {
            retry_after: Some(Duration::from_secs(1)),
        };
        assert_eq!(
            gate.note(Err(&named), &policy),
            Some(Duration::from_secs(1))
        );
        let long = ForgeError::RateLimited {
            retry_after: Some(Duration::from_secs(600)),
        };
        assert_eq!(
            gate.note(Err(&long), &policy),
            Some(Duration::from_secs(600))
        );
        assert_eq!(gate.note(Ok(()), &policy), None);
        let crash = ForgeError::server(502);
        assert_eq!(
            gate.note(Err(&crash), &policy),
            Some(Duration::from_millis(100))
        );
        assert_eq!(gate.note(Err(&ForgeError::NotFound), &policy), None);
        assert_eq!(gate.note(Err(&crash), &RetryPolicy::none()), None);
    }
}
