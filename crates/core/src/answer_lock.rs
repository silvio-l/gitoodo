//! One answer per question at a time (#1873): the desktop window and every paired phone answer
//! through the same app, and a question must never be answered twice. [`ItemLocks`] lets one
//! answer to an item run at a time; the one that waited then sees the first one's mark and is
//! refused instead of posting again. [`AnsweredBy`] names where an answer came from, so the
//! refused client can say "already answered on …".

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

/// Where an answer to a question came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "via", rename_all = "snake_case")]
pub enum AnsweredBy {
    /// The app on this computer (its window or tray).
    Computer,
    /// A paired phone, with the name it paired under.
    Phone { name: String },
    /// Found on the forge: an answer posted elsewhere (another computer, the browser).
    Forge,
}

impl AnsweredBy {
    /// The short category for logs and the phone protocol: `computer`, `phone` or `forge`.
    #[must_use]
    pub const fn via(&self) -> &'static str {
        match self {
            Self::Computer => "computer",
            Self::Phone { .. } => "phone",
            Self::Forge => "forge",
        }
    }
}

/// Per-item locks: one answer to an item runs at a time, others wait for it. An item's lock is
/// dropped from the map once nobody holds or waits for it.
#[derive(Debug, Default)]
pub struct ItemLocks {
    locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

/// The turn of one answer to an item; the next waiting answer runs once it is dropped.
#[derive(Debug)]
pub struct ItemTurn<'a> {
    locks: &'a ItemLocks,
    key: String,
    guard: Option<OwnedMutexGuard<()>>,
}

impl ItemLocks {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Arc<AsyncMutex<()>>>> {
        self.locks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until no other answer to `key` runs and returns this answer's turn.
    pub async fn take(&self, key: &str) -> ItemTurn<'_> {
        let lock = Arc::clone(self.map().entry(key.to_owned()).or_default());
        let guard = lock.lock_owned().await;
        ItemTurn {
            locks: self,
            key: key.to_owned(),
            guard: Some(guard),
        }
    }

    /// How many items have an answer running or waiting.
    #[must_use]
    pub fn busy(&self) -> usize {
        self.map().len()
    }
}

impl Drop for ItemTurn<'_> {
    fn drop(&mut self) {
        drop(self.guard.take());
        let mut map = self.locks.map();
        // Only the map's own handle left: nobody holds or waits for this item.
        if map
            .get(&self.key)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            map.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn answers_to_one_item_run_one_after_the_other() {
        let locks = Arc::new(ItemLocks::default());
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let (locks, running, most) =
                (Arc::clone(&locks), Arc::clone(&running), Arc::clone(&most));
            tasks.push(tokio::spawn(async move {
                let _turn = locks.take("acc\u{0}o/r#1").await;
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(5)).await;
                running.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(most.load(Ordering::SeqCst), 1);
        assert_eq!(locks.busy(), 0, "a finished item leaves the map");
    }

    #[tokio::test]
    async fn other_items_do_not_wait() {
        let locks = ItemLocks::default();
        let first = locks.take("a#1").await;
        let second = tokio::time::timeout(Duration::from_millis(100), locks.take("a#2"))
            .await
            .expect("another item is not blocked");
        assert_eq!(locks.busy(), 2);
        drop(first);
        drop(second);
        assert_eq!(locks.busy(), 0);
    }

    #[tokio::test]
    async fn a_waiting_answer_keeps_the_lock_alive() {
        let locks = Arc::new(ItemLocks::default());
        let first = locks.take("a#1").await;
        let waiter = {
            let locks = Arc::clone(&locks);
            tokio::spawn(async move {
                let _turn = locks.take("a#1").await;
            })
        };
        tokio::time::sleep(Duration::from_millis(10)).await;
        drop(first);
        assert_eq!(locks.busy(), 1, "the waiter still needs the lock");
        waiter.await.unwrap();
        assert_eq!(locks.busy(), 0);
    }

    #[test]
    fn origins_serialize_with_their_category() {
        let phone = AnsweredBy::Phone {
            name: "Phone · Browser".into(),
        };
        assert_eq!(
            serde_json::to_value(&phone).unwrap(),
            serde_json::json!({ "via": "phone", "name": "Phone · Browser" })
        );
        assert_eq!(
            serde_json::to_value(AnsweredBy::Computer).unwrap(),
            serde_json::json!({ "via": "computer" })
        );
        assert_eq!(phone.via(), "phone");
        assert_eq!(AnsweredBy::Forge.via(), "forge");
    }
}
