//! "Take my setup along" (`gitoodo_core::carry`) on the dispatcher's side: every
//! [`CARRY_SECS`] (at once when the app asks) this computer's setup is discovered again, with
//! the values of the credentials it references, and handed to the fleet, whose polls carry what
//! changed (`fleet::carry`). The user's choices per machine take effect every usage round. The
//! status shows per machine what it does with it.
//!
//! A machine removed from the list while it was unreachable still holds this computer's setup
//! and sign-ins: its drop waits in `carry::revoke` and is tried every [`REVOKE_SECS`] until the
//! machine confirms it (#1416); the status names those machines.

use super::Dispatcher;
use crate::fleet::carry::{CarryOffer, Choice};
use gitoodo_core::carry::revoke;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often this computer's setup is discovered again: a changed hook reaches the worker
/// machines within this time.
pub(super) const CARRY_SECS: u64 = 300;

/// How often the drops owed to removed machines are tried: each try is one ssh connection with
/// a short timeout.
pub(super) const REVOKE_SECS: u64 = 60;

static LAST: Mutex<Option<Instant>> = Mutex::new(None);
static LAST_REVOKE: Mutex<Option<Instant>> = Mutex::new(None);
/// A round of drops is under way (one at a time).
static REVOKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Discovers again in the next round (a choice changed in the app, "send now").
pub(super) fn ask() {
    ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn due() -> bool {
    let asked = ASKED.swap(false, std::sync::atomic::Ordering::Relaxed);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let due = asked || last.is_none_or(|t| t.elapsed() >= Duration::from_secs(CARRY_SECS));
    if due {
        *last = Some(Instant::now());
    }
    due
}

fn revoke_due() -> bool {
    let mut last = LAST_REVOKE.lock().unwrap_or_else(PoisonError::into_inner);
    let due = last.is_none_or(|t| t.elapsed() >= Duration::from_secs(REVOKE_SECS));
    if due {
        *last = Some(Instant::now());
    }
    due
}

fn names(list: &[revoke::Revocation]) -> Vec<String> {
    list.iter().map(|r| r.name.clone()).collect()
}

impl Dispatcher {
    /// The drops owed to removed machines (`carry::revoke`): one a machine configured again no
    /// longer needs goes (its poll follows the user's choice), the rest is tried in the
    /// background when due; each the machine confirms is forgotten.
    fn deliver_revocations(&self, config: &gitoodo_core::orchestration::config::Config) {
        let state = self.state_dir.clone();
        let left = match revoke::retain(&state, |r| !config.hosts.iter().any(|h| r.is(h))) {
            Ok(left) => left,
            Err(err) => {
                tracing::warn!(event = "dispatch.setup_revoke_failed", error = %err, "the open drops of removed machines could not be read");
                revoke::load(&state)
            }
        };
        self.hub.set_carry_leaving(names(&left));
        if left.is_empty()
            || !revoke_due()
            || REVOKING.swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return;
        }
        let hub = Arc::clone(&self.hub);
        let source = self.main_host_id();
        tokio::spawn(async move {
            for owed in left {
                match revoke::deliver(&owed.link(), &source).await {
                    Ok(()) => {
                        if let Err(err) = revoke::settle(&state, &owed.name, owed.since) {
                            tracing::warn!(event = "dispatch.setup_revoke_failed", host = %owed.name, error = %err, "the confirmed drop could not be recorded");
                        }
                        tracing::info!(event = "dispatch.setup_revoked", host = %owed.name, "the machine removed from the list dropped this computer's setup and sign-ins");
                    }
                    Err(message) => {
                        tracing::debug!(event = "dispatch.setup_revoke_waiting", host = %owed.name, error = %message, "the machine removed from the list is not reachable; its drop waits for its next contact");
                    }
                }
            }
            hub.set_carry_leaving(names(&revoke::load(&state)));
            REVOKING.store(false, std::sync::atomic::Ordering::Release);
        });
    }

    /// The user's choices per machine every round; this computer's setup when due.
    pub(super) async fn refresh_carry(&self) {
        // Without a readable configuration it is unknown which machines are in the list again.
        let config = self.last_good_config();
        if let Some(config) = &config {
            self.deliver_revocations(config);
        }
        let config = config.unwrap_or_default();
        let choices: BTreeMap<String, Choice> = config
            .hosts
            .iter()
            .map(|h| {
                (
                    h.name.clone(),
                    Choice {
                        // A test machine never gets this computer's setup.
                        on: h.carry_choice(),
                        prefer: h.carry_prefer,
                        off: h.carry_off.clone(),
                    },
                )
            })
            .collect();
        self.fleet.set_carry_choices(choices.clone());
        self.hub.set_carry(
            self.fleet
                .snapshot()
                .into_iter()
                .filter(|(name, _)| choices.contains_key(name))
                .filter_map(|(name, facts)| Some((name, facts.carry?)))
                .collect(),
        );
        if config.hosts.is_empty() || !due() {
            return;
        }
        let source = self.main_host_id();
        let found = tokio::task::spawn_blocking(|| {
            let env = |name: &str| std::env::var(name).ok();
            let run = gitoodo_core::carry::discover::run_program;
            let src = gitoodo_core::carry::discover::from_env(&env, &run, true)?;
            Some((
                gitoodo_core::carry::discover::discover(&src),
                gitoodo_core::carry::own_identity(),
            ))
        })
        .await
        .ok()
        .flatten();
        let Some((found, identity)) = found else {
            return;
        };
        tracing::debug!(
            event = "dispatch.setup_discovered",
            files = found.manifest.files.len(),
            credentials = found.manifest.credentials.len(),
            programs = found.manifest.programs.len(),
            "this computer's setup for worker machines"
        );
        self.fleet.set_carry(CarryOffer {
            source,
            identity,
            found: Arc::new(found),
            choices,
        });
    }
}
