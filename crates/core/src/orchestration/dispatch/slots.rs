//! The worker limit as one gate (#1531): `dispatch.max_workers` bounds everything that runs an
//! agent for the orchestrator — workers, resolver runs, restarts and resumes — on all machines
//! together. Every start reserves its slot here first and holds the [`Reservation`] until the run
//! shows in the running set (or the start failed); dropping it frees the slot, exactly once.
//!
//! * A slot counts per issue key: the running keys and the reserved ones together, each once. A
//!   start for a key that already runs (a restart in place, a move to another machine) takes no
//!   second slot.
//! * The check and the reservation happen under one lock, with the running set read inside it,
//!   so two starts at the same time can never both take the last slot.
//! * Nothing comes on top of the limit: the resolver's system slots are a priority within it.
//! * A lowered limit stops nothing that runs; no new start happens until the count is below it.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// The reservations of starts under way.
#[derive(Debug, Default, Clone)]
pub struct Ledger {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    /// Reservation id → the issue key (or start token) it holds a slot for.
    held: BTreeMap<u64, String>,
}

/// Why a start got no slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full {
    /// Runs and reserved starts counted.
    pub counted: u32,
    /// The limit.
    pub max: u32,
}

/// A slot held for a start; freed when dropped.
#[derive(Debug)]
#[must_use = "the slot is freed as soon as the reservation is dropped"]
pub struct Reservation {
    inner: Arc<Mutex<Inner>>,
    id: u64,
    key: String,
    companion: Option<Box<Reservation>>,
}

impl Reservation {
    /// Holds a second capacity reservation for the same lifetime.
    pub fn with_companion(mut self, other: Self) -> Self {
        self.companion = Some(Box::new(other));
        self
    }

    /// The key the slot is held for.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held
            .remove(&self.id);
    }
}

fn count(running: &HashSet<String>, held: &BTreeMap<u64, String>, exclude: Option<&str>) -> u32 {
    let mut keys: HashSet<&str> = running.iter().map(String::as_str).collect();
    keys.extend(held.values().map(String::as_str));
    if let Some(key) = exclude {
        keys.remove(key);
    }
    u32::try_from(keys.len()).unwrap_or(u32::MAX)
}

impl Ledger {
    /// Reserves a slot for `key` when the runs `running` reads (called under the ledger's lock)
    /// and the reservations under way leave one below `max`; a key already running or reserved
    /// takes none of its own.
    ///
    /// # Errors
    /// [`Full`] when every slot is taken.
    pub fn try_reserve(
        &self,
        key: &str,
        max: u32,
        running: impl FnOnce() -> HashSet<String>,
    ) -> Result<Reservation, Full> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let running = running();
        let known = running.contains(key) || inner.held.values().any(|k| k == key);
        let counted = count(&running, &inner.held, None);
        if !known && counted >= max {
            return Err(Full { counted, max });
        }
        let id = inner.next;
        inner.next += 1;
        inner.held.insert(id, key.to_owned());
        Ok(Reservation {
            inner: Arc::clone(&self.inner),
            id,
            key: key.to_owned(),
            companion: None,
        })
    }

    /// The runs in `running` and the reserved starts, each key once, less `exclude`.
    #[must_use]
    pub fn count(&self, running: &HashSet<String>, exclude: Option<&str>) -> u32 {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        count(running, &inner.held, exclude)
    }

    /// The keys with a reserved start.
    #[must_use]
    pub fn reserved(&self) -> Vec<String> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.held.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    fn set(keys: &[&str]) -> HashSet<String> {
        keys.iter().map(|k| (*k).to_owned()).collect()
    }

    #[test]
    fn a_start_gets_a_slot_only_below_the_limit() {
        let ledger = Ledger::default();
        let running = set(&["a", "b"]);
        let c = ledger
            .try_reserve("c", 3, || running.clone())
            .expect("free");
        assert_eq!(ledger.count(&running, None), 3);
        assert_eq!(
            ledger.try_reserve("d", 3, || running.clone()).unwrap_err(),
            Full { counted: 3, max: 3 }
        );
        drop(c);
        assert_eq!(ledger.count(&running, None), 2);
        assert!(ledger.reserved().is_empty(), "freed exactly once");
    }

    #[test]
    fn a_key_that_runs_or_is_reserved_takes_no_second_slot() {
        let ledger = Ledger::default();
        let running = set(&["a", "b"]);
        let again = ledger
            .try_reserve("a", 2, || running.clone())
            .expect("restart in place");
        assert_eq!(ledger.count(&running, None), 2);
        let first = ledger
            .try_reserve("x", 3, || running.clone())
            .expect("free");
        let second = ledger
            .try_reserve("x", 3, || running.clone())
            .expect("same key");
        assert_eq!(ledger.count(&running, None), 3);
        drop((again, first));
        assert_eq!(ledger.count(&running, None), 3, "x still reserved once");
        drop(second);
        assert_eq!(ledger.count(&running, None), 2);
    }

    #[test]
    fn the_count_leaves_out_the_excluded_key() {
        let ledger = Ledger::default();
        let running = set(&["a", "b"]);
        let _c = ledger
            .try_reserve("c", 8, || running.clone())
            .expect("free");
        assert_eq!(ledger.count(&running, Some("a")), 2);
        assert_eq!(ledger.count(&running, Some("c")), 2);
    }

    #[test]
    fn a_lowered_limit_stops_nothing_and_starts_nothing() {
        let ledger = Ledger::default();
        let running = set(&["a", "b", "c", "d", "e"]);
        assert!(ledger.try_reserve("f", 4, || running.clone()).is_err());
        // A run that already goes on may restart in its slot.
        assert!(ledger.try_reserve("a", 4, || running.clone()).is_ok());
        let fewer = set(&["a", "b", "c"]);
        assert!(ledger.try_reserve("f", 4, || fewer.clone()).is_ok());
    }

    /// Many starts at once never take more slots than the limit, whatever the order.
    #[test]
    fn parallel_starts_never_exceed_the_limit() {
        const MAX: u32 = 8;
        const THREADS: usize = 64;
        for round in 0..50 {
            let ledger = Ledger::default();
            let running = Arc::new(Mutex::new(set(&["r1", "r2", "r3"])));
            let barrier = Arc::new(Barrier::new(THREADS));
            let handles: Vec<_> = (0..THREADS)
                .map(|i| {
                    let (ledger, running, barrier) =
                        (ledger.clone(), Arc::clone(&running), Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        let key = format!("k{round}-{i}");
                        let got = ledger.try_reserve(&key, MAX, || running.lock().unwrap().clone());
                        // Half of the starts turn into runs (the reservation goes, the run
                        // counts), the rest keep their reservation until the end.
                        match got {
                            Ok(slot) if i % 2 == 0 => {
                                running.lock().unwrap().insert(key);
                                drop(slot);
                                None
                            }
                            Ok(slot) => Some(slot),
                            Err(_) => None,
                        }
                    })
                })
                .collect();
            let held: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            let running = running.lock().unwrap().clone();
            let total = ledger.count(&running, None);
            assert_eq!(total, MAX, "round {round}: exactly the limit, never more");
            drop(held);
            assert!(ledger.reserved().is_empty());
        }
    }
}
