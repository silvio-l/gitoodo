//! Rate limits of the relay: fixed windows per sender address and per push target, in memory.
//! A restart forgets them, which costs at most one window's worth of pushes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What a limit counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// `POST /v1/register` per sender address.
    RegisterPeer,
    /// `POST /v1/push` per sender address.
    PushPeer,
    /// `POST /v1/push` per grant, i.e. per phone app.
    PushTarget,
}

/// How many requests a scope allows per window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quotas {
    pub window: Duration,
    pub register_peer: u32,
    pub push_peer: u32,
    pub push_target: u32,
}

impl Default for Quotas {
    /// A desktop announces each new question once, and several at once as one summary: 30 pushes
    /// per phone in ten minutes is far above what it sends, and far below a flood.
    fn default() -> Self {
        Self {
            window: Duration::from_secs(600),
            register_peer: 30,
            push_peer: 600,
            push_target: 30,
        }
    }
}

impl Quotas {
    const fn of(&self, scope: Scope) -> u32 {
        match scope {
            Scope::RegisterPeer => self.register_peer,
            Scope::PushPeer => self.push_peer,
            Scope::PushTarget => self.push_target,
        }
    }
}

/// Entries kept at most; beyond it, new keys are refused until old windows expire.
const MAX_ENTRIES: usize = 200_000;

#[derive(Debug)]
pub struct Limits {
    quotas: Quotas,
    entries: HashMap<(Scope, String), (Instant, u32)>,
    pruned: Option<Instant>,
}

impl Limits {
    #[must_use]
    pub fn new(quotas: Quotas) -> Self {
        Self {
            quotas,
            entries: HashMap::new(),
            pruned: None,
        }
    }

    /// Counts one request of `key` in `scope`; `false` once the window's quota is used up.
    pub fn allow(&mut self, scope: Scope, key: &str, now: Instant) -> bool {
        let window = self.quotas.window;
        if self.pruned.is_none_or(|t| now.duration_since(t) >= window) {
            self.entries
                .retain(|_, (start, _)| now.duration_since(*start) < window);
            self.pruned = Some(now);
        }
        let quota = self.quotas.of(scope);
        let id = (scope, key.to_owned());
        if let Some((start, count)) = self.entries.get_mut(&id) {
            if now.duration_since(*start) >= window {
                *start = now;
                *count = 0;
            }
            if *count >= quota {
                return false;
            }
            *count += 1;
            return true;
        }
        if self.entries.len() >= MAX_ENTRIES || quota == 0 {
            return false;
        }
        self.entries.insert(id, (now, 1));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_per_key_and_scope_refills_after_the_window() {
        let quotas = Quotas {
            window: Duration::from_secs(10),
            register_peer: 1,
            push_peer: 2,
            push_target: 2,
        };
        let mut limits = Limits::new(quotas);
        let t0 = Instant::now();
        assert!(limits.allow(Scope::PushTarget, "a", t0));
        assert!(limits.allow(Scope::PushTarget, "a", t0));
        assert!(!limits.allow(Scope::PushTarget, "a", t0));
        assert!(limits.allow(Scope::PushTarget, "b", t0), "other key");
        assert!(limits.allow(Scope::PushPeer, "a", t0), "other scope");
        assert!(limits.allow(Scope::RegisterPeer, "a", t0));
        assert!(!limits.allow(Scope::RegisterPeer, "a", t0));
        let later = t0 + Duration::from_secs(10);
        assert!(limits.allow(Scope::PushTarget, "a", later));
        assert!(limits.allow(Scope::RegisterPeer, "a", later));
    }
}
