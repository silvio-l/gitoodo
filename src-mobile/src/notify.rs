//! The platform half of the watch (`watch.rs`): the notification channel, showing and taking back
//! notifications, a tap that opens its item, the background checks and, on Android, the
//! foreground service that keeps them running (`WatchPlugin.kt`, `WatchService.kt`). The native
//! halves are app plugins: `WatchPlugin.kt` on Android, `src-mobile/ios` (`GitoodoPlugin`) on iOS;
//! both also carry the push half (`push.rs`).

use crate::watch::{CHECK_SECS, MAX_AT_ONCE, Outcome, Target, Texts, Watch};
use crate::{Connection, now_ms};
use std::sync::Arc;
use std::time::Duration;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;
#[cfg(target_os = "android")]
use tauri_plugin_notification::{Channel, Importance, Visibility};

/// The Android channel of new questions; its sound and importance are fixed once created.
const CHANNEL: &str = "questions";
/// The chime in `res/raw` (Android) and the app bundle (iOS).
#[cfg(target_os = "android")]
const SOUND: &str = "gitoodo_chime";
#[cfg(not(target_os = "android"))]
const SOUND: &str = "gitoodo_chime.caf";

/// The page's event when a tapped notification asks to open an item.
pub const EVENT_OPEN: &str = "open-item";

/// The app's native plugin: Android's foreground service, badge and push service
/// (`WatchPlugin.kt`), iOS's push registration, notification taps and background time
/// (`src-mobile/ios`).
pub struct Service<R: Runtime>(pub(crate) Option<Arc<PluginHandle<R>>>);

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_gitoodo);

/// Registers the app's native plugin.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("watch")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            let handle = Some(Arc::new(
                api.register_android_plugin("de.gitoodo.app.mobile", "WatchPlugin")?,
            ));
            #[cfg(target_os = "ios")]
            let handle = Some(Arc::new(api.register_ios_plugin(init_plugin_gitoodo)?));
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let handle = {
                let _ = api;
                None
            };
            app.manage(Service::<R>(handle));
            Ok(())
        })
        .build()
}

/// Whether the app may connect into the local network: Android 17 asks the user (and remembers
/// the answer); every other system answers yes here (iOS asks on its own at the first connection).
pub async fn local_network<R: Runtime>(app: &AppHandle<R>) -> bool {
    #[derive(serde::Deserialize)]
    struct Answer {
        granted: bool,
    }
    if cfg!(not(target_os = "android")) {
        return true;
    }
    let Some(plugin) = app.state::<Service<R>>().0.clone() else {
        return true;
    };
    // The system's question waits for the user: off the async workers.
    tauri::async_runtime::spawn_blocking(move || {
        plugin
            .run_mobile_plugin::<Answer>("localNetwork", ())
            // A failed question does not block pairing; the connection says what is wrong.
            .map_or(true, |answer| answer.granted)
    })
    .await
    .unwrap_or(true)
}

/// The item a tapped notification the native plugin saw asked to open (a push's; on iOS also a
/// local one's), once.
pub async fn take_open<R: Runtime>(app: &AppHandle<R>) -> Option<Target> {
    #[derive(serde::Deserialize)]
    struct Answer {
        target: Option<Target>,
        /// Android: the id of a tapped local notification (its plugin keeps no more).
        id: Option<i32>,
    }
    let plugin = app.state::<Service<R>>().0.clone()?;
    let answer = tauri::async_runtime::spawn_blocking(move || {
        plugin.run_mobile_plugin::<Answer>("takeOpen", ()).ok()
    })
    .await
    .ok()
    .flatten()?;
    answer
        .target
        .or_else(|| answer.id.and_then(|id| app.state::<Watch>().notified(id)))
}

/// Taps on notifications and the background checks; called once the app runs.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() == "dismiss" {
            return;
        }
        let Some(target) = action
            .notification()
            .and_then(|n| serde_json::to_value(n.extra()).ok())
            .and_then(|extra| serde_json::from_value::<Target>(extra).ok())
        else {
            return;
        };
        handle.state::<Watch>().request_open(target.clone());
        let _ = handle.emit(EVENT_OPEN, target);
    });
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(CHECK_SECS)).await;
            check(&handle).await;
        }
    });
}

/// Turns notifications on with the page's `texts`, or off.
pub fn switch<R: Runtime>(app: &AppHandle<R>, texts: Option<Texts>) {
    let service = app.state::<Service<R>>();
    match texts {
        Some(texts) => {
            // Only Android has channels (sound and importance are the channel's there).
            #[cfg(target_os = "android")]
            {
                let channel = Channel::builder(CHANNEL, texts.channel.clone())
                    .description(texts.channel_hint.clone())
                    .importance(Importance::High)
                    .visibility(Visibility::Private)
                    .sound(SOUND)
                    .vibration(true)
                    .lights(true)
                    .light_color("#29AEA9")
                    .build();
                let _ = app.notification().create_channel(channel);
            }
            app.state::<Watch>().set_texts(Some(texts));
            #[cfg(target_os = "android")]
            if let Some(plugin) = &service.0 {
                let _ = plugin.run_mobile_plugin::<()>("start", ());
            }
            crate::push::prepare(app);
        }
        None => {
            app.state::<Watch>().set_texts(None);
            if let Some(plugin) = service.0.clone() {
                #[cfg(target_os = "android")]
                let _ = plugin.run_mobile_plugin::<()>("stop", ());
                // No pushes expected: the push half's key copy goes.
                let _ = plugin
                    .run_mobile_plugin::<()>("pushKey", serde_json::json!({ "secret": null }));
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move { crate::push::sync(&app).await });
        }
    }
}

/// The page is in the front (its list shows what is new) or not.
pub fn visible<R: Runtime>(app: &AppHandle<R>, visible: bool) {
    app.state::<Watch>().set_visible(visible);
    if !visible {
        // Right away, not only after the next pause: iOS gives an app that left the front about
        // half a minute (`GitoodoPlugin` asks for it) before it suspends it.
        let app = app.clone();
        tauri::async_runtime::spawn(async move { check(&app).await });
    }
    if visible {
        #[cfg(target_os = "android")]
        let _ = app.notification().remove_all_active();
        // Withdrawing delivered notifications leaves the iOS icon badge alone. The plugin's
        // remove_all_active also schedules a badge reset on the main queue.
        #[cfg(target_os = "ios")]
        objc2_user_notifications::UNUserNotificationCenter::currentNotificationCenter()
            .removeAllDeliveredNotifications();
        crate::badge::apply(app);
    }
}

/// A new question in the front (#2113): the native plugin plays the chime and a light tap, as the
/// ring mode allows. No local notification sounds then: the watch checks only in the background,
/// and a push in the front stays quiet (`PushService.kt`, `GitoodoPlugin`).
pub fn arrived<R: Runtime>(app: &AppHandle<R>) {
    if let Some(plugin) = app.state::<Service<R>>().0.clone() {
        // Off the command's thread: nothing waits for the sound.
        tauri::async_runtime::spawn_blocking(move || {
            let _ = plugin.run_mobile_plugin::<()>("arrived", ());
        });
    }
}

/// The page showed `items` in the front: they count as seen, their notifications go.
pub fn shown<R: Runtime>(app: &AppHandle<R>, items: &[serde_json::Value]) {
    let withdraw = app.state::<Watch>().shown(items);
    if !withdraw.is_empty() {
        let _ = app.notification().remove_active(withdraw);
    }
}

/// One background check: asks for the list when it changed and notifies what is new.
async fn check<R: Runtime>(app: &AppHandle<R>) {
    let (since, texts) = {
        let watch = app.state::<Watch>();
        if watch.visible() {
            return;
        }
        let Some(texts) = watch.texts() else {
            return;
        };
        (watch.version(), texts)
    };
    let (client, paired) = {
        let connection = app.state::<Connection>();
        let (Ok(client), Ok(Some(paired))) = (connection.client().cloned(), connection.paired())
        else {
            return;
        };
        (client, paired)
    };
    let args = serde_json::json!({ "since": since });
    let Ok(reply) = client.call(&paired, "sync", &args, now_ms()).await else {
        return;
    };
    app.state::<Connection>().follow_sync(&paired, &reply).await;
    let version = reply
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let Some(items) = reply.get("items").and_then(serde_json::Value::as_array) else {
        return;
    };
    let outcome = app.state::<Watch>().checked(items, version);
    if app.state::<crate::push::Push>().active(&paired.device) {
        // The desktop pushes these (`push.rs`): only take back what was answered.
        if !outcome.withdraw.is_empty() {
            let _ = app.notification().remove_active(outcome.withdraw);
        }
        return;
    }
    show(app, &outcome, &texts);
}

fn show<R: Runtime>(app: &AppHandle<R>, outcome: &Outcome, texts: &Texts) {
    if !outcome.withdraw.is_empty() {
        let _ = app.notification().remove_active(outcome.withdraw.clone());
    }
    for item in outcome.show.iter().take(MAX_AT_ONCE) {
        let label = if item.approval {
            &texts.approval
        } else {
            &texts.question
        };
        let _ = app
            .notification()
            .builder()
            .id(item.id)
            .channel_id(CHANNEL)
            .title(item.title.clone())
            .body(format!(
                "{label} · {}#{}",
                item.target.repo, item.target.number
            ))
            .sound(SOUND)
            // No group: Android hides a grouped notification that has no summary next to it.
            .icon("ic_stat_gitoodo")
            .icon_color("#29AEA9")
            .auto_cancel()
            .extra("account", item.target.account.clone())
            .extra("repo", item.target.repo.clone())
            .extra("number", item.target.number.to_string())
            .show();
    }
}
