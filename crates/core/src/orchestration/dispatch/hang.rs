//! Hang policy (spec 7.4) as a pure state machine: silence for the timeout restarts the worker,
//! after the maximum number of restarts the issue is `stalled`.

/// Policy values, from [`DispatchConfig`](crate::orchestration::config::DispatchConfig).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HangPolicy {
    pub timeout_seconds: u64,
    pub max_restarts: u32,
}

impl From<&crate::orchestration::config::DispatchConfig> for HangPolicy {
    fn from(c: &crate::orchestration::config::DispatchConfig) -> Self {
        Self {
            timeout_seconds: c.hang_timeout_seconds,
            max_restarts: c.max_restarts,
        }
    }
}

/// What is known about a running worker at one moment. Times are unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observation {
    pub now: i64,
    /// Last terminal output of the session (or its start).
    pub last_output: i64,
    /// Last change in the worktree (commit, file), if any.
    pub last_git_change: Option<i64>,
    /// Re-read of the issue: `needs-human` is open.
    pub needs_human_open: bool,
    /// The Claude login is locked by a usage limit (7.7).
    pub login_locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Output or changes within the timeout.
    Active,
    /// Silent, but waiting for a human or a usage limit: not a hang, not a restart.
    Waiting,
    /// Hung: start a new session on the same branch; `attempt` is the restart number (1-based).
    Restart { attempt: u32 },
    /// Restarts used up: set `stalled`.
    Stalled,
}

/// Restart bookkeeping of one issue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HangState {
    pub restarts: u32,
}

impl HangState {
    /// Decision for the current observation; does not change the state.
    #[must_use]
    pub fn evaluate(&self, obs: &Observation, policy: &HangPolicy) -> Decision {
        let last = obs
            .last_git_change
            .map_or(obs.last_output, |g| g.max(obs.last_output));
        let silent = obs.now.saturating_sub(last);
        let timeout = i64::try_from(policy.timeout_seconds).unwrap_or(i64::MAX);
        if silent < timeout {
            return Decision::Active;
        }
        if obs.needs_human_open || obs.login_locked {
            return Decision::Waiting;
        }
        if self.restarts >= policy.max_restarts {
            Decision::Stalled
        } else {
            Decision::Restart {
                attempt: self.restarts + 1,
            }
        }
    }

    /// Counts a restart. Also used for a provably dead worker and for red CI (7.6, 7.8).
    pub const fn record_restart(&mut self) {
        self.restarts = self.restarts.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: HangPolicy = HangPolicy {
        timeout_seconds: 600,
        max_restarts: 3,
    };

    fn obs(now: i64, output: i64, git: Option<i64>) -> Observation {
        Observation {
            now,
            last_output: output,
            last_git_change: git,
            needs_human_open: false,
            login_locked: false,
        }
    }

    #[test]
    fn table() {
        let waiting_human = Observation {
            needs_human_open: true,
            ..obs(2000, 0, None)
        };
        let locked = Observation {
            login_locked: true,
            ..obs(2000, 0, None)
        };
        let cases = [
            ("fresh output", 0, obs(1000, 700, None), Decision::Active),
            (
                "just below timeout",
                0,
                obs(1000, 401, None),
                Decision::Active,
            ),
            (
                "exactly timeout",
                0,
                obs(1000, 400, None),
                Decision::Restart { attempt: 1 },
            ),
            (
                "git change keeps it active",
                0,
                obs(5000, 0, Some(4900)),
                Decision::Active,
            ),
            (
                "both silent",
                0,
                obs(5000, 100, Some(200)),
                Decision::Restart { attempt: 1 },
            ),
            (
                "needs-human is not a hang",
                0,
                waiting_human,
                Decision::Waiting,
            ),
            ("locked login is not a hang", 0, locked, Decision::Waiting),
            (
                "third restart still allowed",
                2,
                obs(5000, 0, None),
                Decision::Restart { attempt: 3 },
            ),
            (
                "after three restarts stalled",
                3,
                obs(5000, 0, None),
                Decision::Stalled,
            ),
            ("stays stalled", 9, obs(5000, 0, None), Decision::Stalled),
            (
                "active after restarts",
                3,
                obs(5000, 4999, None),
                Decision::Active,
            ),
        ];
        for (name, restarts, o, want) in cases {
            assert_eq!(HangState { restarts }.evaluate(&o, &POLICY), want, "{name}");
        }
    }

    #[test]
    fn three_hangs_then_stalled() {
        let mut state = HangState::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            let d = state.evaluate(&obs(10_000, 0, None), &POLICY);
            seen.push(d);
            if matches!(d, Decision::Restart { .. }) {
                state.record_restart();
            }
        }
        assert_eq!(
            seen,
            [
                Decision::Restart { attempt: 1 },
                Decision::Restart { attempt: 2 },
                Decision::Restart { attempt: 3 },
                Decision::Stalled
            ]
        );
    }
}
