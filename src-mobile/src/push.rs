//! Push notifications (#1898), the app's half of `docs/mobile.md`, "Push": the phone's push token
//! goes to the relay for a grant (`POST /v1/register`) and with it to the paired desktop (call op
//! `push`), which then sends new questions through the relay. The system shows them while the app
//! sleeps or is closed; the iOS notification extension and the Android push service open the
//! sealed content with a copy of the device key and its id (`Paired::push_secret`).
//!
//! The registration runs while notifications are on, the desktop lists the `push` capability and
//! the system gave a token; it stops with notifications off. What was sent is kept in
//! `push.json` (relay, device id, token: no key, no grant), so a start does not register again.
//! While the desktop has this phone's push address, the local watch (`notify.rs`) shows nothing
//! itself: the push does, and the two never ring twice for one question.

use gitoodo_mobile_protocol::{DEFAULT_RELAY, relay_address};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The phone's push address as the system gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// `apns` or `fcm`.
    pub platform: &'static str,
    /// `production` or `sandbox` (APNs development builds).
    pub env: &'static str,
    pub value: String,
}

/// What the desktop got last: its device id for this phone, the token and the relay's address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    device: String,
    token: String,
    relay: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    /// The relay the pairing offer or the desktop named; `None` = [`DEFAULT_RELAY`].
    #[serde(default)]
    relay: Option<String>,
    #[serde(default)]
    sent: Option<Sent>,
}

#[derive(Debug, Default)]
struct State {
    path: Option<PathBuf>,
    /// `None` until read from `push.json`.
    stored: Option<Stored>,
    token: Option<Token>,
    /// The paired desktop lists the `push` capability (its last `sync`).
    listed: bool,
    /// A registration or a stop is under way.
    busy: bool,
}

/// What to do next to bring the desktop in line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Get a grant for `token` at `relay` and hand both to the desktop.
    Register {
        relay: String,
        token: Token,
    },
    /// Tell the desktop to stop pushes to this phone.
    Stop,
}

/// Managed state of the push registration.
#[derive(Debug, Default)]
pub struct Push {
    state: Mutex<State>,
}

impl Push {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where `push.json` lives (the app's data folder).
    pub fn set_path(&self, path: PathBuf) {
        let mut state = self.lock();
        state.path = Some(path);
        state.stored = None;
    }

    fn stored(state: &mut State) -> &mut Stored {
        let path = state.path.clone();
        state.stored.get_or_insert_with(|| {
            path.and_then(|p| std::fs::read(p).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        })
    }

    fn save(state: &mut State) {
        let Some(path) = state.path.clone() else {
            return;
        };
        let stored = Self::stored(state);
        if let Ok(json) = serde_json::to_vec(stored) {
            // Lost on a failed write: the next start registers once more, nothing breaks.
            let _ = std::fs::write(path, json);
        }
    }

    /// A new pairing: the relay its offer named (`r`), nothing sent yet.
    pub fn paired(&self, offered: Option<&str>) {
        let mut state = self.lock();
        let stored = Self::stored(&mut state);
        stored.relay = offered.and_then(relay_address);
        stored.sent = None;
        state.listed = false;
        Self::save(&mut state);
    }

    /// The pairing is gone: nothing to stop at a desktop that no longer knows the phone.
    pub fn forget(&self) {
        let mut state = self.lock();
        state.stored = Some(Stored::default());
        state.listed = false;
        Self::save(&mut state);
    }

    /// The system's push token; `true` when it is new.
    pub fn set_token(&self, token: Token) -> bool {
        let mut state = self.lock();
        let new = state.token.as_ref() != Some(&token);
        state.token = Some(token);
        new
    }

    /// Whether the paired desktop lists `push`; `true` when it just started to.
    pub fn set_listed(&self, listed: bool) -> bool {
        let mut state = self.lock();
        let started = listed && !state.listed;
        state.listed = listed;
        started
    }

    /// The next step for the desktop `device` with notifications `on`.
    pub fn step(&self, device: &str, on: bool) -> Step {
        let mut state = self.lock();
        let listed = state.listed;
        let token = state.token.clone();
        let stored = Self::stored(&mut state);
        if !on {
            return if stored.sent.is_some() {
                Step::Stop
            } else {
                Step::Nothing
            };
        }
        let Some(token) = token else {
            return Step::Nothing;
        };
        if !listed {
            return Step::Nothing;
        }
        let relay = stored
            .relay
            .clone()
            .unwrap_or_else(|| DEFAULT_RELAY.to_owned());
        let current = Sent {
            device: device.to_owned(),
            token: token.value.clone(),
            relay: relay.clone(),
        };
        if stored.sent.as_ref() == Some(&current) {
            Step::Nothing
        } else {
            Step::Register { relay, token }
        }
    }

    /// The desktop took `token` for `device`, registered at `relay`.
    pub fn registered(&self, device: &str, token: &Token, relay: &str) {
        let mut state = self.lock();
        Self::stored(&mut state).sent = Some(Sent {
            device: device.to_owned(),
            token: token.value.clone(),
            relay: relay.to_owned(),
        });
        Self::save(&mut state);
    }

    /// The desktop pushes through another relay (its answer to `push`): register there. `false`
    /// for an address the app does not take.
    pub fn moved(&self, relay: &str) -> bool {
        let Some(relay) = relay_address(relay) else {
            return false;
        };
        let mut state = self.lock();
        Self::stored(&mut state).relay = Some(relay);
        Self::save(&mut state);
        true
    }

    /// The desktop no longer pushes to this phone.
    pub fn stopped(&self) {
        let mut state = self.lock();
        Self::stored(&mut state).sent = None;
        Self::save(&mut state);
    }

    /// Whether the desktop `device` has this phone's current push address.
    pub fn active(&self, device: &str) -> bool {
        let mut state = self.lock();
        let token = state.token.as_ref().map(|t| t.value.clone());
        Self::stored(&mut state)
            .sent
            .as_ref()
            .is_some_and(|sent| sent.device == device && token.is_none_or(|t| t == sent.token))
    }

    /// Starts a run unless one is under way.
    pub fn begin(&self) -> bool {
        let mut state = self.lock();
        !std::mem::replace(&mut state.busy, true)
    }

    pub fn end(&self) {
        self.lock().busy = false;
    }
}

/// Whether a `sync` reply's capabilities name `push`.
#[must_use]
pub fn lists_push(reply: &serde_json::Value) -> bool {
    reply
        .get("caps")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|caps| caps.iter().any(|cap| cap == "push"))
}

#[cfg(mobile)]
pub use run::{prepare, sync};

#[cfg(mobile)]
mod run {
    use super::{Push, Step, Token};
    use crate::notify::Service;
    use crate::{Connection, now_ms};
    use tauri::{AppHandle, Manager, Runtime};

    /// Notifications went on: the key copy for the push half, then the token from the system.
    pub fn prepare<R: Runtime>(app: &AppHandle<R>) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let secret = app
                .state::<Connection>()
                .paired()
                .ok()
                .flatten()
                .map(|paired| paired.push_secret().to_string());
            let Some(plugin) = app.state::<Service<R>>().0.clone() else {
                return;
            };
            let token = tauri::async_runtime::spawn_blocking(move || {
                #[derive(serde::Deserialize)]
                struct Answer {
                    token: Option<String>,
                }
                let _ = plugin
                    .run_mobile_plugin::<()>("pushKey", serde_json::json!({ "secret": secret }));
                // Waits for the system (APNs answers within seconds; the plugin gives up after
                // half a minute). No token: no push service on this phone, the watch stays local.
                plugin
                    .run_mobile_plugin::<Answer>("pushToken", ())
                    .ok()
                    .and_then(|answer| answer.token)
            })
            .await
            .ok()
            .flatten();
            if let Some(value) = token.filter(|t| !t.is_empty()) {
                let token = Token {
                    platform: if cfg!(target_os = "ios") {
                        "apns"
                    } else {
                        "fcm"
                    },
                    // A debug build's APNs token belongs to the development environment.
                    env: if cfg!(all(target_os = "ios", debug_assertions)) {
                        "sandbox"
                    } else {
                        "production"
                    },
                    value,
                };
                app.state::<Push>().set_token(token);
            }
            sync(&app).await;
        });
    }

    /// Brings the desktop in line with the phone: registers, registers again at the relay the
    /// desktop names, or stops. Failures wait for the next occasion (a start, a `sync` that
    /// lists `push`, notifications switched on).
    pub async fn sync<R: Runtime>(app: &AppHandle<R>) {
        let push = app.state::<Push>();
        if !push.begin() {
            return;
        }
        let on = app.state::<crate::watch::Watch>().texts().is_some();
        let connection = app.state::<Connection>();
        if let (Ok(client), Ok(Some(paired))) = (connection.client(), connection.paired()) {
            // At most one move to another relay per run.
            for _ in 0..2 {
                match push.step(&paired.device, on) {
                    Step::Nothing => break,
                    Step::Stop => {
                        let args = serde_json::Value::Null;
                        if client.call(&paired, "push", &args, now_ms()).await.is_ok() {
                            push.stopped();
                        }
                        break;
                    }
                    Step::Register { relay, token } => {
                        let Ok(grant) = client
                            .register_push(&relay, token.platform, token.env, &token.value)
                            .await
                        else {
                            break;
                        };
                        let args = serde_json::json!({
                            "platform": token.platform,
                            "env": token.env,
                            "token": token.value,
                            "grant": grant,
                        });
                        let Ok(reply) = client.call(&paired, "push", &args, now_ms()).await else {
                            break;
                        };
                        let named = reply.get("relay").and_then(serde_json::Value::as_str);
                        match named {
                            Some(other)
                                if gitoodo_mobile_protocol::relay_address(other).as_deref()
                                    != Some(relay.as_str())
                                    && push.moved(other) => {}
                            _ => {
                                push.registered(&paired.device, &token, &relay);
                                break;
                            }
                        }
                    }
                }
            }
        }
        push.end();
    }
}

#[cfg(test)]
mod tests;
