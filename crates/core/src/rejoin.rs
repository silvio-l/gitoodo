//! Noticing that this computer woke from sleep or joined a network (#2541).
//!
//! A worker machine that slept or got a new address is reachable again before the main host's
//! next regular poll finds it. Both ends watch for it the same way on every system: a tick every
//! [`TICK`] that compares how much time passed on the monotonic clock and on the wall clock
//! against the tick (a process that slept misses its tick on at least one of them), and the set
//! of the computer's own addresses (a new one is a network change). Neither needs a system event,
//! a privilege or a fixed name.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How often [`watch`] looks.
pub const TICK: Duration = Duration::from_secs(5);

/// A tick that came this much later than due means the computer slept (or the clock was set
/// forward that far, which is worth a fresh look as well).
pub const SLEPT_AFTER: Duration = Duration::from_secs(15);

/// What made the computer worth a fresh look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// It woke from sleep (or its clock jumped forward).
    Woke,
    /// It has an address it did not have before: a new network or a new lease.
    Network,
}

impl Reason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Woke => "woke",
            Self::Network => "network",
        }
    }
}

/// One look at the clocks and the addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// Time on the monotonic clock since any fixed point.
    pub monotonic: Duration,
    /// Wall-clock time in unix milliseconds.
    pub wall_ms: i64,
    /// The computer's own addresses without loopback; `None` when they could not be read.
    pub addresses: Option<BTreeSet<IpAddr>>,
}

/// Compares each [`Sample`] with the one before. Pure, so tests feed it any clock.
#[derive(Debug, Clone)]
pub struct Detector {
    tick: Duration,
    slept_after: Duration,
    last: Option<(Duration, i64)>,
    addresses: Option<BTreeSet<IpAddr>>,
}

impl Default for Detector {
    fn default() -> Self {
        Self::new(TICK, SLEPT_AFTER)
    }
}

impl Detector {
    #[must_use]
    pub const fn new(tick: Duration, slept_after: Duration) -> Self {
        Self {
            tick,
            slept_after,
            last: None,
            addresses: None,
        }
    }

    /// The reason for a fresh look since the last sample, if any. The first sample only sets the
    /// starting point. A wall clock set back never counts; an address that went away does not
    /// either (nothing is reachable through it), only one that is new.
    pub fn observe(&mut self, sample: Sample) -> Option<Reason> {
        let woke = self.last.is_some_and(|(monotonic, wall_ms)| {
            let on_monotonic = sample.monotonic.saturating_sub(monotonic);
            let on_wall = u64::try_from(sample.wall_ms.saturating_sub(wall_ms))
                .map_or(Duration::ZERO, Duration::from_millis);
            on_monotonic.max(on_wall) >= self.tick + self.slept_after
        });
        self.last = Some((sample.monotonic, sample.wall_ms));
        let joined = match (&self.addresses, &sample.addresses) {
            (Some(before), Some(now)) => now.difference(before).next().is_some(),
            _ => false,
        };
        if sample.addresses.is_some() {
            self.addresses = sample.addresses;
        }
        if woke {
            Some(Reason::Woke)
        } else if joined {
            Some(Reason::Network)
        } else {
            None
        }
    }
}

/// This computer's own addresses without loopback; `None` when the system does not tell them.
#[must_use]
pub fn own_addresses() -> Option<BTreeSet<IpAddr>> {
    let interfaces = if_addrs::get_if_addrs().ok()?;
    Some(
        interfaces
            .into_iter()
            .filter(|i| !i.is_loopback())
            .map(|i| i.ip())
            .collect(),
    )
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Looks every [`TICK`] until the task is dropped and calls `on_rejoin` with each reason.
pub async fn watch(mut on_rejoin: impl FnMut(Reason)) {
    let start = std::time::Instant::now();
    let mut detector = Detector::default();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let addresses = tokio::task::spawn_blocking(own_addresses)
            .await
            .ok()
            .flatten();
        let sample = Sample {
            monotonic: start.elapsed(),
            wall_ms: wall_ms(),
            addresses,
        };
        if let Some(reason) = detector.observe(sample) {
            on_rejoin(reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64, wall_secs: i64, addresses: &[&str]) -> Sample {
        Sample {
            monotonic: Duration::from_secs(secs),
            wall_ms: wall_secs * 1000,
            addresses: Some(addresses.iter().map(|a| a.parse().unwrap()).collect()),
        }
    }

    #[test]
    fn regular_ticks_are_quiet() {
        let mut d = Detector::default();
        for n in 0..10 {
            assert_eq!(
                d.observe(at(n * 5, 1_000 + 5 * n as i64, &["192.168.50.5"])),
                None
            );
        }
    }

    #[test]
    fn a_wall_clock_jump_with_a_stopped_monotonic_clock_is_a_wake() {
        // Linux and macOS stop the monotonic clock while asleep: only the wall clock moved.
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &["192.168.50.5"])), None);
        assert_eq!(d.observe(at(5, 1_005, &["192.168.50.5"])), None);
        assert_eq!(
            d.observe(at(10, 1_605, &["192.168.50.5"])),
            Some(Reason::Woke)
        );
        assert_eq!(d.observe(at(15, 1_610, &["192.168.50.5"])), None);
    }

    #[test]
    fn a_late_tick_on_the_monotonic_clock_is_a_wake() {
        // A monotonic clock that runs on in sleep (and a wall clock set back at the same time).
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &[])), None);
        assert_eq!(d.observe(at(600, 900, &[])), Some(Reason::Woke));
    }

    #[test]
    fn a_short_delay_or_a_clock_set_back_is_no_wake() {
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &[])), None);
        assert_eq!(d.observe(at(12, 1_012, &[])), None);
        assert_eq!(d.observe(at(17, 100, &[])), None);
    }

    #[test]
    fn a_new_address_is_a_network_change_a_lost_one_is_not() {
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &["192.168.50.5"])), None);
        assert_eq!(d.observe(at(5, 1_005, &[])), None, "address lost");
        assert_eq!(
            d.observe(at(10, 1_010, &["192.168.50.5"])),
            Some(Reason::Network),
            "back on the network"
        );
        assert_eq!(
            d.observe(at(15, 1_015, &["192.168.50.5", "10.0.0.7"])),
            Some(Reason::Network)
        );
        assert_eq!(d.observe(at(20, 1_020, &["10.0.0.7"])), None);
    }

    #[test]
    fn unreadable_addresses_keep_the_last_known_ones() {
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &["192.168.50.5"])), None);
        let unreadable = Sample {
            addresses: None,
            ..at(5, 1_005, &[])
        };
        assert_eq!(d.observe(unreadable), None);
        assert_eq!(d.observe(at(10, 1_010, &["192.168.50.5"])), None);
    }

    #[test]
    fn a_wake_wins_over_a_network_change() {
        let mut d = Detector::default();
        assert_eq!(d.observe(at(0, 1_000, &["192.168.50.5"])), None);
        assert_eq!(d.observe(at(5, 2_000, &["10.0.0.7"])), Some(Reason::Woke));
    }

    #[test]
    fn this_computer_tells_its_addresses() {
        let addresses = own_addresses().expect("the system lists its interfaces");
        assert!(addresses.iter().all(|a| !a.is_loopback()));
    }

    #[test]
    fn the_reason_travels_as_a_word() {
        assert_eq!(serde_json::to_string(&Reason::Woke).unwrap(), "\"woke\"");
        assert_eq!(
            serde_json::from_str::<Reason>("\"network\"").unwrap(),
            Reason::Network
        );
        assert_eq!(Reason::Network.as_str(), "network");
    }
}
