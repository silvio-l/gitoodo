//! New questions as system notifications (docs/mobile.md, "Notifications"): while the app is not
//! in the front, it asks the paired desktop every few seconds whether the list changed and shows
//! a notification with sound for every question or approval it has not shown yet. A tap opens the
//! item. While the app is in the front the list itself shows what is new, and what it showed
//! counts as seen. A notification goes again when its item leaves the list (answered elsewhere).
//!
//! It runs as long as the system lets the app run: on Android a foreground service keeps it
//! alive (`WatchService.kt`); iOS suspends an app in the background, so there it only notifies
//! until then. Notifications for a closed app come with push (#1897, #1898).
//!
//! Stored in the app's data folder: the keys of the items already shown (`seen.json`: account,
//! repository, number and the start of the wait), never a title, a question or a key.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// How often the app asks the desktop while it is in the background.
pub const CHECK_SECS: u64 = 15;
/// At most this many notifications at once; more new items say "and N more" in the last one.
pub const MAX_AT_ONCE: usize = 4;

/// The words of a notification in the page's language (the page sends them, `watch_texts`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Texts {
    /// The Android channel's name, e.g. "Questions for me".
    pub channel: String,
    /// The channel's description in the system settings.
    pub channel_hint: String,
    /// "New question", "New approval": the line above the item's title.
    pub question: String,
    pub approval: String,
}

/// The item a notification opens, as its `extra` carries it. The number goes out as text there:
/// the iOS notification plugin reads `extra` as text only and drops a notification with a number
/// in it (#1898); the page gets it as a number.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub account: String,
    pub repo: String,
    #[serde(deserialize_with = "number_or_text")]
    pub number: u64,
}

fn number_or_text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Number(u64),
        Text(String),
    }
    match Number::deserialize(deserializer)? {
        Number::Number(number) => Ok(number),
        Number::Text(text) => text.trim().parse().map_err(serde::de::Error::custom),
    }
}

/// A listed item the phone has not shown yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fresh {
    pub key: String,
    pub id: i32,
    pub target: Target,
    pub title: String,
    pub approval: bool,
}

/// What one item of the desktop's list counts as: a question or approval that waits for the
/// user, or something folded away ("other": repositories without the autopilot).
fn counts(item: &serde_json::Value) -> bool {
    match item.get("place").and_then(serde_json::Value::as_str) {
        None | Some("question" | "approval") => true,
        Some(_) => false,
    }
}

/// The key of a listed item: the issue and the start of its wait, so a new question on the same
/// issue notifies again. `None` for an item without them (a desktop of another version).
#[must_use]
pub fn key(item: &serde_json::Value) -> Option<String> {
    let account = item.get("account")?.as_str()?;
    let repo = item.get("repo")?.as_str()?;
    let number = item.get("number")?.as_u64()?;
    let since = item
        .get("waiting_since")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    Some(format!("{account}\u{1f}{repo}\u{1f}{number}\u{1f}{since}"))
}

/// A stable notification id for an issue (the same issue replaces its own notification).
#[must_use]
pub fn notification_id(target: &Target) -> i32 {
    // FNV-1a: small, stable across runs and platforms.
    let mut hash: u32 = 0x811c_9dc5;
    let text = format!(
        "{}\u{1f}{}\u{1f}{}",
        target.account, target.repo, target.number
    );
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    // Positive, so every platform takes it.
    i32::try_from(hash & 0x7fff_ffff).unwrap_or(1)
}

/// The waiting items of `items` whose key is not in `seen`, in the list's order.
#[must_use]
pub fn fresh(items: &[serde_json::Value], seen: &BTreeSet<String>) -> Vec<Fresh> {
    items
        .iter()
        .filter(|item| counts(item))
        .filter_map(|item| {
            let key = key(item)?;
            if seen.contains(&key) {
                return None;
            }
            let target = Target {
                account: item.get("account")?.as_str()?.to_owned(),
                repo: item.get("repo")?.as_str()?.to_owned(),
                number: item.get("number")?.as_u64()?,
            };
            Some(Fresh {
                id: notification_id(&target),
                key,
                title: item
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                approval: item.get("place").and_then(serde_json::Value::as_str) == Some("approval"),
                target,
            })
        })
        .collect()
}

/// The keys of every waiting item in `items`.
#[must_use]
pub fn keys(items: &[serde_json::Value]) -> BTreeSet<String> {
    items.iter().filter(|i| counts(i)).filter_map(key).collect()
}

#[derive(Debug, Default)]
struct State {
    /// `None` until read from `seen.json`; a phone without it has shown nothing yet.
    seen: Option<BTreeSet<String>>,
    /// The notifications shown and for which item, to take them back once it leaves the list.
    shown: BTreeMap<String, i32>,
    /// The version of the list last checked in the background (`sync`'s `since`).
    version: Option<String>,
    visible: bool,
    texts: Option<Texts>,
    /// An item a tapped notification asked to open, until the page takes it.
    open: Option<Target>,
    /// The items of the notifications shown, by notification id, while they are listed: Android
    /// reports a tap with the id only (`WatchPlugin.kt`, `takeOpen`).
    notified: BTreeMap<i32, (String, Target)>,
}

/// The watch's state, managed by the app.
#[derive(Debug)]
pub struct Watch {
    state: Mutex<State>,
    /// `seen.json` in the app's data folder, known once the app has started.
    path: Mutex<Option<PathBuf>>,
}

/// What a background check found: notifications to show and to take back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub show: Vec<Fresh>,
    pub withdraw: Vec<i32>,
}

impl Watch {
    #[must_use]
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            state: Mutex::new(State {
                visible: true,
                ..State::default()
            }),
            path: Mutex::new(path),
        }
    }

    pub fn set_path(&self, path: PathBuf) {
        *self.path.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    }

    fn path(&self) -> Option<PathBuf> {
        self.path
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, state: &mut State) {
        if state.seen.is_some() {
            return;
        }
        state.seen = self
            .path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<BTreeSet<String>>(&bytes).ok());
    }

    fn save(&self, seen: &BTreeSet<String>) {
        if let Some(path) = self.path() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(bytes) = serde_json::to_vec(seen) {
                let _ = std::fs::write(&path, bytes);
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        let mut state = self.lock();
        state.visible = visible;
        // The background check starts from the full list again.
        state.version = None;
    }

    #[must_use]
    pub fn visible(&self) -> bool {
        self.lock().visible
    }

    /// The notifications' words while notifications are on, `None` when off.
    pub fn set_texts(&self, texts: Option<Texts>) {
        self.lock().texts = texts;
    }

    #[must_use]
    pub fn texts(&self) -> Option<Texts> {
        self.lock().texts.clone()
    }

    #[must_use]
    pub fn version(&self) -> Option<String> {
        self.lock().version.clone()
    }

    /// The page showed `items` in the front: all of them count as seen, and the notifications of
    /// shown items are taken back (returned).
    pub fn shown(&self, items: &[serde_json::Value]) -> Vec<i32> {
        let seen = keys(items);
        self.save(&seen);
        let mut state = self.lock();
        state.seen = Some(seen);
        std::mem::take(&mut state.shown).into_values().collect()
    }

    /// A background check read `items` at `version`: what to notify and what to take back. The
    /// very first read of a phone that never showed its list only learns what is there.
    pub fn checked(&self, items: &[serde_json::Value], version: Option<String>) -> Outcome {
        let mut state = self.lock();
        state.version = version;
        self.load(&mut state);
        let current = keys(items);
        let Some(seen) = state.seen.clone() else {
            self.save(&current);
            state.seen = Some(current);
            return Outcome::default();
        };
        let show = fresh(items, &seen);
        let withdraw: Vec<i32> = state
            .shown
            .iter()
            .filter(|(key, _)| !current.contains(*key))
            .map(|(_, id)| *id)
            .collect();
        state.shown.retain(|key, _| current.contains(key));
        state.notified.retain(|_, (key, _)| current.contains(key));
        for item in &show {
            state.shown.insert(item.key.clone(), item.id);
            state
                .notified
                .insert(item.id, (item.key.clone(), item.target.clone()));
        }
        // Keys of items no longer listed are dropped, so the file stays the size of the list.
        let mut next: BTreeSet<String> = seen.intersection(&current).cloned().collect();
        next.extend(show.iter().map(|item| item.key.clone()));
        self.save(&next);
        state.seen = Some(next);
        Outcome { show, withdraw }
    }

    pub fn request_open(&self, target: Target) {
        self.lock().open = Some(target);
    }

    pub fn take_open(&self) -> Option<Target> {
        self.lock().open.take()
    }

    /// The item of the shown notification `id`, while it is listed.
    #[must_use]
    pub fn notified(&self, id: i32) -> Option<Target> {
        self.lock()
            .notified
            .get(&id)
            .map(|(_, target)| target.clone())
    }
}

#[cfg(test)]
mod tests;
