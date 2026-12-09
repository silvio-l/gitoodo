//! Native phone app (#1893, #1894): the phone page (`mobile.html`, `src/mobile/`) as an installed
//! app on iOS and Android. It scans the desktop's pairing code with the camera, keeps the pairing
//! in the system's secure store (`secure`) and calls the desktop through the Rust client of
//! `gitoodo_mobile_protocol`, so no key and no request leaves the app unencrypted; on iOS its
//! cryptography is CryptoKit's (`gitoodo_mobile_cryptokit`, #2211), elsewhere Rust's. The desktop's
//! server, tray, sidecar, autostart and plugins stay in `src-tauri` (docs/mobile.md, "Native app").

pub mod badge;
#[cfg(mobile)]
mod notify;
pub mod push;
mod secure;
pub mod watch;

use gitoodo_mobile_protocol::client::Client;
use gitoodo_mobile_protocol::phone::{self, Paired, Refusal};
use gitoodo_mobile_protocol::route::{self, GrantStep, Route};
use serde::Serialize;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

/// The paired desktop as the page sees it: its name, never the key or the device id.
#[derive(Debug, Clone, Serialize)]
struct Desktop {
    host: String,
}

/// Managed state: the HTTP client and the pairing, read from the secure store once.
pub(crate) struct Connection {
    client: Result<Client, Refusal>,
    /// `None` until the first read; then what the secure store holds.
    paired: Mutex<Option<Option<Paired>>>,
}

impl Connection {
    fn new() -> Self {
        Self {
            client: Client::new(),
            paired: Mutex::new(None),
        }
    }

    pub(crate) fn client(&self) -> Result<&Client, Refusal> {
        self.client.as_ref().map_err(Clone::clone)
    }

    pub(crate) fn paired(&self) -> Result<Option<Paired>, Refusal> {
        let mut cached = self.paired.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(paired) = cached.as_ref() {
            return Ok(paired.clone());
        }
        let stored = secure::load()?.and_then(|text| Paired::from_secret(&text).ok());
        *cached = Some(stored.clone());
        Ok(stored)
    }

    fn keep(&self, paired: Option<Paired>) {
        *self.paired.lock().unwrap_or_else(PoisonError::into_inner) = Some(paired);
    }

    /// Follows a `sync` reply's capabilities with the relay grant (`docs/mobile.md`, "Choosing
    /// the path"): fetches one when the desktop offers remote access and none is kept or it runs
    /// out soon, forgets it when remote access is off. A failed fetch keeps what there is; the
    /// next sync tries again.
    pub(crate) async fn follow_sync(&self, paired: &Paired, reply: &serde_json::Value) {
        let Ok(client) = self.client() else {
            return;
        };
        let now = now_ms().div_euclid(1000);
        let caps = reply.get("caps").unwrap_or(&serde_json::Value::Null);
        let grant = match route::after_sync(paired.grant.as_ref(), caps, now) {
            GrantStep::Keep => return,
            GrantStep::Drop => None,
            GrantStep::Fetch => {
                let Ok(data) = client
                    .call(paired, "relay", &serde_json::Value::Null, now_ms())
                    .await
                else {
                    return;
                };
                let Some(grant) = route::grant_of(&data, now) else {
                    return;
                };
                Some(grant)
            }
        };
        let mut updated = paired.clone();
        updated.grant = grant;
        // Unpaired in the meantime: nothing to keep.
        if !matches!(self.paired(), Ok(Some(current)) if current.device == updated.device) {
            return;
        }
        if secure::save(&updated.to_secret()).is_ok() {
            self.keep(Some(updated));
        }
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The desktop this phone is paired with, if any.
#[tauri::command]
fn paired(state: tauri::State<'_, Connection>) -> Result<Option<Desktop>, Refusal> {
    Ok(state.paired()?.map(|p| Desktop { host: p.host }))
}

/// Pairs with the desktop the scanned or typed `link` names and keeps the pairing.
#[tauri::command]
async fn pair<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Connection>,
    link: String,
    name: String,
) -> Result<Desktop, Refusal> {
    let link = phone::read_link(&link)?;
    // Android 17 asks for the local network first; without it the desktop is out of reach.
    #[cfg(mobile)]
    if !notify::local_network(&app).await {
        return Err(Refusal::new("local_network"));
    }
    let paired = state.client()?.pair(&link, &name, now_ms()).await?;
    secure::save(&paired.to_secret())?;
    let host = paired.host.clone();
    state.keep(Some(paired));
    // The relay the desktop pushes through; the first `sync` that lists `push` registers.
    app.state::<push::Push>().paired(link.offer.r.as_deref());
    Ok(Desktop { host })
}

/// Runs one op of the page (`sync`, `answer`, `comment`, `close`, `finish`, `tick`, `snooze`) on
/// the paired desktop and returns its reply's data.
#[tauri::command]
async fn call<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    watch: tauri::State<'_, watch::Watch>,
    state: tauri::State<'_, Connection>,
    op: String,
    args: Option<serde_json::Value>,
) -> Result<serde_json::Value, Refusal> {
    let paired = state.paired()?.ok_or_else(|| Refusal::new("unpaired"))?;
    let args = args.unwrap_or(serde_json::Value::Null);
    let reply = state.client()?.call(&paired, &op, &args, now_ms()).await?;
    if op == "sync" {
        state.follow_sync(&paired, &reply).await;
    }
    // The list the page shows in the front counts as seen: no notification for it later.
    #[cfg(mobile)]
    if op == "sync"
        && watch.visible()
        && let Some(items) = reply.get("items").and_then(serde_json::Value::as_array)
    {
        notify::shown(&app, items);
    }
    #[cfg(not(mobile))]
    let _ = (&app, &watch);
    // A desktop that takes push addresses: hand it this phone's.
    if op == "sync"
        && app
            .state::<push::Push>()
            .set_listed(push::lists_push(&reply))
    {
        #[cfg(mobile)]
        tauri::async_runtime::spawn(async move { push::sync(&app).await });
    }
    Ok(reply)
}

/// The way the last call reached the desktop (`local` or `relay`), for the page's hint.
#[tauri::command]
fn route(state: tauri::State<'_, Connection>) -> Route {
    state.client().map_or(Route::Local, Client::route)
}

/// Notifications for new questions on (with the words in the page's language) or off.
#[tauri::command]
fn watch_switch<R: tauri::Runtime>(app: tauri::AppHandle<R>, texts: Option<watch::Texts>) {
    #[cfg(mobile)]
    notify::switch(&app, texts);
    #[cfg(not(mobile))]
    let _ = (app, texts);
}

/// The page came to the front or left it.
#[tauri::command]
fn watch_visible<R: tauri::Runtime>(app: tauri::AppHandle<R>, visible: bool) {
    #[cfg(mobile)]
    notify::visible(&app, visible);
    #[cfg(not(mobile))]
    let _ = (app, visible);
}

/// The number of waiting items for the app icon (#2092), with the words of Android's counter
/// notification; shown while the app is in the front, kept for its return otherwise.
#[tauri::command]
fn app_badge<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    badge: tauri::State<'_, badge::Badge>,
    watch: tauri::State<'_, watch::Watch>,
    count: u32,
    texts: Option<badge::BadgeTexts>,
) {
    badge.report(count, texts);
    #[cfg(mobile)]
    if watch.visible() {
        badge::apply(&app);
    }
    #[cfg(not(mobile))]
    let _ = (app, watch);
}

/// The item a tapped notification asked to open, once: a local notification's from Rust's tap
/// handler, a push's (and on iOS every one's) from the native plugin.
#[tauri::command]
async fn take_open<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    watch: tauri::State<'_, watch::Watch>,
) -> Result<Option<watch::Target>, Refusal> {
    if let Some(target) = watch.take_open() {
        return Ok(Some(target));
    }
    #[cfg(mobile)]
    return Ok(notify::take_open(&app).await);
    #[cfg(not(mobile))]
    {
        let _ = app;
        Ok(None)
    }
}

/// A new question came in while the list is in the front (#2113): one chime and a light tap, as
/// the phone's ring mode allows.
#[tauri::command]
fn arrived<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    #[cfg(mobile)]
    notify::arrived(&app);
    #[cfg(not(mobile))]
    let _ = app;
}

/// Forgets the pairing on this phone ("Unpair on this phone", or the desktop no longer knows it).
#[tauri::command]
fn forget<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Connection>,
) -> Result<(), Refusal> {
    secure::delete()?;
    state.keep(None);
    app.state::<push::Push>().forget();
    // No desktop, nothing to listen for and nothing waiting.
    app.state::<badge::Badge>().reset();
    #[cfg(mobile)]
    {
        notify::switch(&app, None);
        badge::apply(&app);
    }
    #[cfg(not(mobile))]
    let _ = app;
    Ok(())
}

/// The iOS and Android projects' entry point. A start that fails has nowhere to report to: the
/// system shows the app ending, and Tauri has logged why.
#[cfg(mobile)]
#[tauri::mobile_entry_point]
fn start() {
    if run().is_err() {
        std::process::abort();
    }
}

/// Starts the app; the mobile entry point calls it, the desktop binary (`main.rs`, only for
/// `cargo check` and lints on a computer) directly.
///
/// # Errors
///
/// Fails when Tauri cannot build or run the app (no webview, broken embedded assets).
pub fn run() -> tauri::Result<()> {
    // Before the first key, call or pairing: the iOS build has no other cryptography.
    #[cfg(target_os = "ios")]
    gitoodo_mobile_cryptokit::install();
    let builder = tauri::Builder::default()
        .manage(Connection::new())
        .manage(watch::Watch::new(None))
        .manage(badge::Badge::default())
        .manage(push::Push::default());
    #[cfg(mobile)]
    let builder = builder
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_haptics::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(notify::plugin())
        .setup(|app| {
            if let Ok(dir) = app.path().app_data_dir() {
                app.state::<watch::Watch>().set_path(dir.join("seen.json"));
                app.state::<push::Push>().set_path(dir.join("push.json"));
            }
            notify::start(app.handle());
            Ok(())
        })
        // The system says when the app leaves the front and comes back (Android's onPause and
        // onResume, iOS's resign-active and enter-foreground): the background checks follow it.
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Suspended => notify::visible(window.app_handle(), false),
            tauri::WindowEvent::Resumed => notify::visible(window.app_handle(), true),
            _ => {}
        });
    builder
        .invoke_handler(tauri::generate_handler![
            paired,
            pair,
            call,
            route,
            forget,
            watch_switch,
            watch_visible,
            app_badge,
            take_open,
            arrived
        ])
        .build(tauri::generate_context!())?
        .run(|_app, _event| {
            // Where the system lets the app run until it ends, the badge goes with it (#2092).
            #[cfg(mobile)]
            if let tauri::RunEvent::Exit = _event {
                badge::clear(_app);
            }
        });
    Ok(())
}

#[cfg(test)]
#[path = "../windows_icon.rs"]
mod windows_icon;

#[cfg(test)]
mod tests;
