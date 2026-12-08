//! The number of waiting items on the app icon (#2092), the count the list shows in the app
//! switcher (`waitingCount`): iOS's icon badge, and on Android a quiet notification of its own
//! that carries the number, from which launchers that show counts take it (`WatchPlugin.kt`,
//! `badge`). Zero shows nothing. In the background the number last set stays; what the page
//! reports there is kept and shown once the app is in the front again. A system that refuses
//! (no notification permission, a launcher without counts) leaves the badge off, nothing else.

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};

/// The counter notification's words, in the page's language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BadgeTexts {
    /// Name of its Android channel in the system's notification settings.
    pub channel: String,
    pub channel_hint: String,
    pub title: String,
    /// The line with the number.
    pub text: String,
}

#[derive(Debug, Default)]
struct State {
    /// What the page reported last.
    wanted: u32,
    texts: BadgeTexts,
}

/// The badge's state, managed by the app.
#[derive(Debug, Default)]
pub struct Badge {
    state: Mutex<State>,
}

impl Badge {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what the page reported; it shows while the app is in the front (`apply`).
    pub fn report(&self, count: u32, texts: Option<BadgeTexts>) {
        let mut state = self.lock();
        state.wanted = count;
        if let Some(texts) = texts {
            state.texts = texts;
        }
    }

    /// The count and words to show.
    #[must_use]
    pub fn wanted(&self) -> (u32, BadgeTexts) {
        let state = self.lock();
        (state.wanted, state.texts.clone())
    }

    /// No pairing, no badge.
    pub fn reset(&self) {
        self.lock().wanted = 0;
    }
}

#[cfg(mobile)]
pub use platform::{apply, clear};

#[cfg(mobile)]
mod platform {
    use super::{Badge, BadgeTexts};
    use tauri::{AppHandle, Manager, Runtime};

    /// Shows the count the page reported last.
    pub fn apply<R: Runtime>(app: &AppHandle<R>) {
        let (count, texts) = app.state::<Badge>().wanted();
        set(app, count, &texts);
    }

    /// Removes the badge as the app quits, where the system lets it run that far.
    pub fn clear<R: Runtime>(app: &AppHandle<R>) {
        let texts = app.state::<Badge>().wanted().1;
        set(app, 0, &texts);
    }

    #[cfg(target_os = "ios")]
    fn set<R: Runtime>(app: &AppHandle<R>, count: u32, _texts: &BadgeTexts) {
        let count = isize::try_from(count).unwrap_or(isize::MAX);
        if objc2::available!(ios = 16.0) {
            objc2_user_notifications::UNUserNotificationCenter::currentNotificationCenter()
                .setBadgeCount_withCompletionHandler(count, None);
        } else {
            let _ = app.run_on_main_thread(move || {
                if let Some(main) = objc2::MainThreadMarker::new() {
                    #[expect(
                        deprecated,
                        reason = "iOS 15 predates the notification center badge API"
                    )]
                    objc2_ui_kit::UIApplication::sharedApplication(main)
                        .setApplicationIconBadgeNumber(count);
                }
            });
        }
    }

    #[cfg(target_os = "android")]
    fn set<R: Runtime>(app: &AppHandle<R>, count: u32, texts: &BadgeTexts) {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Args<'a> {
            count: u32,
            #[serde(flatten)]
            texts: &'a BadgeTexts,
        }
        if let Some(plugin) = &app.state::<crate::notify::Service<R>>().0 {
            let _ = plugin.run_mobile_plugin::<()>("badge", Args { count, texts });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(title: &str) -> BadgeTexts {
        BadgeTexts {
            title: title.to_owned(),
            ..BadgeTexts::default()
        }
    }

    #[test]
    fn a_later_count_keeps_the_words_reported_before() {
        let badge = Badge::default();
        badge.report(3, Some(texts("Fragen an mich")));
        badge.report(5, None);
        assert_eq!(badge.wanted(), (5, texts("Fragen an mich")));
    }

    #[test]
    fn forgetting_the_pairing_clears_the_count() {
        let badge = Badge::default();
        badge.report(4, None);
        badge.reset();
        assert_eq!(badge.wanted().0, 0);
    }
}
