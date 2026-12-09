//! Phone access (#1687): the app side of `gitoodo_core::mobile`. It listens on the local network
//! only while a pairing is open or a phone is paired (off by default, so no port is open before
//! the user pairs a phone), serves the built phone page (`mobile.html`) and runs the phone's
//! requests through the same paths as the desktop's question card (`crate::answer`) and, for the
//! orchestrator (#1895), as the window's autopilot switch (`crate::labels`).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gitoodo_core::answer_lock::AnsweredBy;
use gitoodo_core::mobile::link::{self, LinkState};
use gitoodo_core::mobile::orchestrator::{AutopilotStep, Sources};
use gitoodo_core::mobile::push::{self as phone_push, PushNotice};
use gitoodo_core::mobile::releases as phone_releases;
use gitoodo_core::mobile::server::{self, Asset, MobileBackend};
use gitoodo_core::mobile::status::{self as phone_status, DesktopStatus};
use gitoodo_core::mobile::{
    self, CallError, DEFAULT_PORT, DEFAULT_REMOTE_RELAY, MobileError, MobileHub, Op,
};
use gitoodo_core::orchestration::config::{Backlog, Config, RepoState};
use gitoodo_core::store::mobile::{PairedDevice, PushPlatform};
use gitoodo_core::store::settings::AppMode;
use gitoodo_core::sync::ListPlace;
use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime, State};
use tokio::sync::{Mutex, watch};

use crate::answer::{Card, answer_card, close_card, comment_card, finish_card, tick_card};
use crate::error::CmdError;
use crate::hosts::error;
use crate::sync::SyncHub;

/// Event after a phone paired, a pairing ended or the access started or stopped.
pub const EVENT_CHANGED: &str = "mobile-changed";

/// Event after a phone switched a repository's autopilot (#1895): the window reads the states
/// again and says "… on <phone>".
pub const EVENT_REPO_STEERED: &str = "repo-steered";

/// Event after a phone decided a "Remember?" card entry (#2236): the window reads the cards
/// again, so its "needs you" number and "Asked of me" follow at once.
pub const EVENT_MEMORY_DECIDED: &str = "memory-decided";

/// Event when a phone asks for the status page (#2115): the window reads its status again, so a
/// pull to refresh on the phone brings a fresh read with the next `sync`.
pub const EVENT_STATUS_WANTED: &str = "mobile-status-wanted";

/// How long `sync` waits for the classifier's model; a busy classifier only delays the
/// orchestrator part, never the questions.
const MODEL_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// [`EVENT_REPO_STEERED`]'s payload.
#[derive(Debug, Clone, Serialize)]
pub struct RepoSteered {
    pub account: String,
    pub repo: String,
    /// `pause` or `activate`.
    pub action: &'static str,
    pub by: AnsweredBy,
}

/// The phone's home screen icon.
const ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");

struct Running {
    port: u16,
    stop: watch::Sender<bool>,
}

/// The QR code the settings show while a pairing is open.
#[derive(Debug, Clone, Serialize)]
pub struct PairingView {
    pub url: String,
    /// SVG of the QR code.
    pub qr: String,
    /// Unix seconds.
    pub expires_at: i64,
}

/// Managed state: the hub and the running server.
pub struct MobileState {
    hub: Arc<MobileHub>,
    running: Mutex<Option<Running>>,
    pairing: std::sync::Mutex<Option<PairingView>>,
    /// What the link to the remote relay does (#2127); `link::run` reports it.
    link: watch::Sender<LinkState>,
    /// Kept for the app's lifetime: the link ends when it is dropped.
    link_stop: watch::Sender<bool>,
    /// The status page as the window last published it (#2115); `None` before it did.
    page: std::sync::Mutex<Option<DesktopStatus>>,
}

impl MobileState {
    /// # Errors
    /// Unreadable `mobile.json` from a newer app version.
    pub fn load(dir: std::path::PathBuf) -> Result<Self, gitoodo_core::store::StoreError> {
        Ok(Self {
            hub: Arc::new(MobileHub::load(dir, Arc::new(crate::keychain::store()))?),
            running: Mutex::new(None),
            pairing: std::sync::Mutex::new(None),
            link: watch::Sender::new(LinkState::Off),
            link_stop: watch::Sender::new(false),
            page: std::sync::Mutex::new(None),
        })
    }

    fn pairing_view(&self, now: i64) -> Option<PairingView> {
        let mut view = self
            .pairing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.hub.pairing_expires(now).is_none() {
            *view = None;
        }
        view.clone()
    }

    fn page(&self) -> Option<DesktopStatus> {
        self.page
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set_pairing_view(&self, value: Option<PairingView>) {
        *self
            .pairing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }
}

/// A paired phone as the settings show it: the push token and grant stay in Rust (#1897).
#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub paired_at: i64,
    pub last_seen: i64,
    /// The push service the phone's app registered with; `None` = no push address (web page).
    pub push: Option<PushPlatform>,
    pub push_enabled: bool,
    pub push_preview: bool,
}

impl From<PairedDevice> for DeviceView {
    fn from(device: PairedDevice) -> Self {
        Self {
            push: device.push.map(|t| t.platform),
            id: device.id,
            name: device.name,
            paired_at: device.paired_at,
            last_seen: device.last_seen,
            push_enabled: device.push_enabled,
            push_preview: device.push_preview,
        }
    }
}

/// What the settings show.
#[derive(Debug, Clone, Serialize)]
pub struct MobileStatus {
    /// Whether the access listens right now.
    pub running: bool,
    pub port: Option<u16>,
    /// The page address per local network address, likeliest first.
    pub urls: Vec<String>,
    pub devices: Vec<DeviceView>,
    pub pairing: Option<PairingView>,
    /// The push relay the settings name (#1897); `None` = [`phone_push::DEFAULT_RELAY`].
    pub push_relay: Option<String>,
    pub default_relay: &'static str,
    /// Access on the go through the remote relay (#2127).
    pub remote: RemoteView,
}

/// The remote access as the settings show it (#2127).
#[derive(Debug, Clone, Serialize)]
pub struct RemoteView {
    /// The switch; on unless switched off. It only acts while a phone is paired.
    pub enabled: bool,
    /// The relay the settings name; `None` = [`DEFAULT_REMOTE_RELAY`].
    pub relay: Option<String>,
    pub default_relay: &'static str,
    pub state: LinkState,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn cmd_error(err: &MobileError) -> CmdError {
    error(err.category(), err.to_string())
}

/// What "Fragen an mich" lists for the phone (#1839): every running account's items with their
/// account and place, without the ones answered through the app.
fn phone_list(hub: &SyncHub) -> serde_json::Value {
    let items: Vec<serde_json::Value> = hub
        .all_listed()
        .into_iter()
        .flat_map(|(account, entries)| {
            entries.into_iter().filter_map(move |(entry, place)| {
                let mut value = serde_json::to_value(entry).ok()?;
                value["account"] = account.clone().into();
                value["place"] = serde_json::to_value(place).ok()?;
                Some(value)
            })
        })
        .collect();
    serde_json::Value::Array(items)
}

/// The waiting "Remember?" cards for the phone (#2236); `None` when none waits or the memory
/// cannot be read (the desktop's memory page says why).
fn phone_memory(state: &crate::commands::AppState) -> Option<serde_json::Value> {
    let reply = crate::memory::inbox_reply(state, &gitoodo_core::memory::inbox::Request::List);
    (!reply.cards.is_empty())
        .then(|| serde_json::to_value(reply.cards).ok())
        .flatten()
}

/// The cards of merges held back that wait for a person, for the phone (#3032): what the
/// desktop's "Asked of me" shows and counts (not an outdated branch or a failed check, which the
/// orchestrator fixes itself, and not a card whose fix only waits to be confirmed). `None` when
/// none waits.
fn phone_merge_blocks(entries: Vec<gitoodo_core::merge_block::Entry>) -> Option<serde_json::Value> {
    use gitoodo_core::merge_block::BlockCause;
    let cards: Vec<_> = entries
        .into_iter()
        .filter(|e| {
            !e.fixed
                && !matches!(
                    e.block.cause,
                    BlockCause::Outdated | BlockCause::CheckFailing
                )
        })
        .collect();
    (!cards.is_empty())
        .then(|| serde_json::to_value(cards).ok())
        .flatten()
}

/// The merge-block cards read from the state folder.
fn read_merge_blocks() -> Option<serde_json::Value> {
    crate::merge_blocks::merge_blocks()
        .ok()
        .and_then(phone_merge_blocks)
}

/// A person's action on the card of a merge held back (#3032), as the window's card makes it:
/// the reply is the cards afterwards (empty when none waits).
fn merge_block_reply(args: &mobile::MergeBlockArgs) -> Result<serde_json::Value, CallError> {
    use mobile::MergeBlockAction as Action;
    let (account, repo, pull) = (args.account.clone(), args.repo.clone(), args.pull);
    let entries = match args.action {
        Action::Rerun => crate::merge_blocks::merge_block_promise_rerun(account, repo, pull),
        Action::Waive => crate::merge_blocks::merge_block_promise_waive(account, repo, pull),
        Action::Retry => crate::merge_blocks::merge_block_retry(account, repo, pull),
    }
    .map_err(|err| call_error(&err))?;
    let cards = phone_merge_blocks(entries).unwrap_or_else(|| serde_json::json!([]));
    Ok(cards)
}

/// What a snooze hides, for the phone's "Zurückgestellt" (#2118): the list items with the
/// wake-up time (`until`, unix seconds) added. `None` when nothing is snoozed.
fn phone_snoozed(hub: &SyncHub) -> Option<serde_json::Value> {
    let items: Vec<serde_json::Value> = hub
        .all_snoozed()
        .into_iter()
        .flat_map(|(account, snoozed)| {
            snoozed.into_iter().filter_map(move |item| {
                let mut value = serde_json::to_value(item).ok()?;
                value["account"] = account.clone().into();
                Some(value)
            })
        })
        .collect();
    (!items.is_empty()).then_some(serde_json::Value::Array(items))
}

/// The entry of `repo#number` the phone's list shows for `account`, if it still lists it.
fn phone_item(
    hub: &SyncHub,
    account: &str,
    repo: &str,
    number: u64,
) -> Option<gitoodo_core::sync::QuestionEntry> {
    hub.all_listed()
        .into_iter()
        .filter(|(id, _)| id == account)
        .flat_map(|(_, entries)| entries)
        .map(|(entry, _)| entry)
        .find(|entry| entry.repo == repo && entry.number == number)
}

/// The questions and approvals of [`phone_list`]: the number on the phone's app icon
/// (`waitingCount` in `src/mobile/model.ts`).
fn waiting_count(hub: &SyncHub) -> usize {
    hub.all_listed()
        .iter()
        .flat_map(|(_, entries)| entries)
        .filter(|(_, place)| matches!(place, ListPlace::Question | ListPlace::Approval))
        .count()
}

/// The classifier's model for the phone, without starting a classifier (the window does that)
/// and without waiting long; empty when none answers. With the repositories read for the release
/// view only (`release_only`), so the phone's release page lists what the release tab lists
/// (#2282); the phone's other pages read the board's repositories alone.
async fn quick_model() -> gitoodo_core::orchestration::read_model::ReadModel {
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return crate::orchestrator::full_read_model()
            .await
            .unwrap_or_default();
    }
    match gitoodo_core::service_rpc::socket() {
        Ok(socket) => gitoodo_core::service_rpc::read_model_within(&socket, MODEL_WAIT)
            .await
            .unwrap_or_default(),
        Err(_) => gitoodo_core::orchestration::read_model::ReadModel::default(),
    }
}

/// What the orchestrator part of the phone is built from (#1895): the same sources as the
/// window's sidebar and worker list, with the sync's listing of every account (#2286), so a
/// repository whose autopilot was never switched on is listed too. In direct mode nothing is read.
async fn orchestrator_sources<R: Runtime>(app: &AppHandle<R>) -> Sources {
    let state = app.state::<crate::commands::AppState>();
    let settings = state.snapshot();
    let accounts: Vec<String> = settings.accounts.iter().map(|a| a.id.clone()).collect();
    let disabled = settings
        .disabled_repos
        .iter()
        .map(|r| (r.account_id.clone(), r.full_name.clone()))
        .collect();
    let orchestrator = settings.app_mode == AppMode::Orchestrator;
    if !orchestrator {
        return Sources {
            orchestrator,
            accounts,
            disabled,
            ..Sources::default()
        };
    }
    let config = Config::load(state.dir()).unwrap_or_default();
    let stored = accounts
        .iter()
        .map(|a| (a.clone(), config.states(a)))
        .collect();
    let listed = app
        .try_state::<crate::sync::SyncHub>()
        .map(|hub| {
            accounts
                .iter()
                .map(|a| (a.clone(), hub.sidebar_names(a)))
                .collect()
        })
        .unwrap_or_default();
    let (model, workers) = tokio::join!(quick_model(), crate::dispatcher::dispatcher_workers());
    Sources {
        orchestrator,
        accounts,
        model,
        stored,
        disabled,
        listed,
        workers: workers.running(),
    }
}

/// The phone's read-only pages: the status page (#2115) with the window's words and the
/// dispatcher's workers, and the releases and the overview (#2060) from the read model's release
/// view, the workers and the window's status sentence. Nothing is read from the forge. Asking
/// for the status or the overview has the window read its status again, so the next pull shows
/// the fresh page.
async fn page_reply(app: &AppHandle, op: Op) -> Result<serde_json::Value, CallError> {
    let sources = orchestrator_sources(app).await;
    let page = app.state::<MobileState>().page();
    let view = match op {
        Op::Status(args) => {
            let lang = args.and_then(|a| a.lang);
            app.emit(EVENT_STATUS_WANTED, ()).ok();
            serde_json::to_value(phone_status::status_view(
                page.as_ref(),
                &sources,
                lang.as_deref(),
                now_secs(),
            ))
        }
        Op::Overview(args) => {
            let lang = args.and_then(|a| a.lang);
            app.emit(EVENT_STATUS_WANTED, ()).ok();
            serde_json::to_value(phone_releases::overview_view(
                page.as_ref(),
                &sources,
                lang.as_deref(),
                now_secs(),
            ))
        }
        _ => serde_json::to_value(phone_releases::releases_view(&sources)),
    };
    view.map_err(|_| CallError::from("malformed".to_owned()))
}

/// `autopilot` from a phone: the step the window's switch takes, through the same store paths,
/// then the window hears of it and an activated repo is set up on the forge as from the window.
async fn switch_autopilot(
    app: &AppHandle,
    args: mobile::AutopilotArgs,
    by: AnsweredBy,
) -> Result<serde_json::Value, CallError> {
    let sources = orchestrator_sources(app).await;
    let current = sources.steerable(&args.account, &args.repo)?;
    let step = sources.autopilot_step(&args.account, &args.repo, args.on)?;
    let state = app.state::<crate::commands::AppState>();
    let stored = match step {
        AutopilotStep::Unchanged => Ok(()),
        AutopilotStep::Pause | AutopilotStep::Resume => crate::labels::store_repo_state(
            app,
            &state,
            &args.account,
            &args.repo,
            step.target(current),
        ),
        AutopilotStep::Adopt => crate::labels::store_adoption(
            app,
            &state,
            &args.account,
            &args.repo,
            RepoState::Active,
            Backlog::Ask,
        ),
    };
    stored.map_err(|err| call_error(&err))?;
    let target = step.target(current);
    if let Some(action) = step.action() {
        // As the window's commands: the classifier's next poll carries the switch, now.
        crate::service_access::nudge_classifier();
        let event = RepoSteered {
            account: args.account.clone(),
            repo: args.repo.clone(),
            action,
            by,
        };
        app.emit(EVENT_REPO_STEERED, &event).ok();
        if action == "activate" {
            // As the window's switch: the worker account's access and the labels, in the
            // background; a failure is named by the repo's next poll.
            let later = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::repo_prepare::prepare_repo(
                    later.state(),
                    later.state(),
                    later.state(),
                    args.account,
                    args.repo,
                )
                .await;
            });
        }
    }
    Ok(serde_json::json!({ "state": target, "autopilot": target == RepoState::Active }))
}

/// A failed call as the phone sees it: the category, and for `already_answered` where the first
/// answer came from (#1873).
fn call_error(err: &CmdError) -> CallError {
    CallError {
        category: err.kind().to_owned(),
        data: match err {
            CmdError::AlreadyAnswered { by } => Some(serde_json::json!({ "by": by })),
            _ => None,
        },
    }
}

/// One page of a listed item's history for the detail page (#2114): only what the list read,
/// never the forge.
fn item_reply<R: Runtime>(
    app: &AppHandle<R>,
    args: &mobile::ItemArgs,
) -> Result<serde_json::Value, CallError> {
    let hub = app.state::<SyncHub>();
    let page = phone_item(&hub, &args.account, &args.repo, args.number)
        .map(|entry| mobile::history::item_page(&entry, args.before))
        .ok_or_else(|| CallError::from("not_listed".to_owned()))?;
    serde_json::to_value(page).map_err(|_| CallError::from("malformed".to_owned()))
}

/// A "Remember?" decision from a phone (#2236), as the window's card makes it: the reply is the
/// cards afterwards with the refusal if it did nothing, and the window reads its cards again.
fn remember_reply<R: Runtime>(
    app: &AppHandle<R>,
    args: mobile::RememberArgs,
) -> Result<serde_json::Value, CallError> {
    let request = gitoodo_core::memory::inbox::Request::Decide {
        id: args.id,
        decision: args.decision,
    };
    let reply = crate::memory::inbox_reply(&app.state::<crate::commands::AppState>(), &request);
    app.emit(EVENT_MEMORY_DECIDED, ()).ok();
    serde_json::to_value(reply).map_err(|_| CallError::from("malformed".to_owned()))
}

struct AppBackend<R: Runtime> {
    app: AppHandle<R>,
}

#[async_trait::async_trait]
impl MobileBackend for AppBackend<tauri::Wry> {
    fn asset(&self, path: &str) -> Option<Asset> {
        if path == "icon.png" {
            return Some(Asset {
                bytes: ICON.to_vec(),
                mime: "image/png".into(),
            });
        }
        self.app
            .asset_resolver()
            .get(path.to_owned())
            .map(|asset| Asset {
                bytes: asset.bytes,
                mime: asset.mime_type,
            })
    }

    fn host_name(&self) -> String {
        gitoodo_core::orchestration::local_host::system_host_name()
            .unwrap_or_else(|| "Gitoodo".to_owned())
    }

    async fn call(&self, device: &PairedDevice, op: Op) -> Result<serde_json::Value, CallError> {
        let by = AnsweredBy::Phone {
            name: device.name.clone(),
        };
        match op {
            Op::Questions => Ok(phone_list(&self.app.state::<SyncHub>())),
            Op::Sync(args) => {
                let items = phone_list(&self.app.state::<SyncHub>());
                let sources = orchestrator_sources(&self.app).await;
                let mut reply = mobile::sync_reply(items, args.since.as_deref());
                reply.snoozed = phone_snoozed(&self.app.state::<SyncHub>());
                reply.memory = phone_memory(&self.app.state::<crate::commands::AppState>());
                reply.merge_blocks = read_merge_blocks();
                reply.orchestrator = sources
                    .orchestrator
                    .then(|| mobile::orchestrator::orchestrator_version(&sources));
                let page = self.app.state::<MobileState>().page();
                reply.status = Some(phone_status::status_version(page.as_ref(), &sources));
                // Releases and the overview (#2060): only where release planning can run.
                if sources.orchestrator {
                    reply.releases = Some(phone_releases::releases_version(&sources));
                    reply.overview =
                        Some(phone_releases::overview_version(page.as_ref(), &sources));
                }
                // Feedback only from a build with a feedback relay (#2116).
                if crate::feedback::phone_relay().is_some()
                    && let Some(caps) = reply.caps.as_mut()
                {
                    caps.push(mobile::Capability::Feedback);
                }
                serde_json::to_value(reply).map_err(|_| CallError::from("malformed".to_owned()))
            }
            // The orchestrator (#1895): the window's sidebar, worker list and switch.
            Op::Repos => serde_json::to_value(orchestrator_sources(&self.app).await.view())
                .map_err(|_| CallError::from("malformed".to_owned())),
            Op::Sessions(args) => {
                let view = orchestrator_sources(&self.app).await.sessions(
                    &args.account,
                    &args.repo,
                    now_secs(),
                )?;
                serde_json::to_value(view).map_err(|_| CallError::from("malformed".to_owned()))
            }
            Op::Autopilot(args) => switch_autopilot(&self.app, args, by).await,
            // The read-only pages: status (#2115), releases and overview (#2060).
            Op::Status(_) | Op::Releases | Op::Overview(_) => page_reply(&self.app, op).await,
            // The detail page's history (#2114): only what the list read, never the forge.
            Op::Item(args) => item_reply(&self.app, &args),
            Op::Answer(args) => {
                let card = Card {
                    account: args.account,
                    repo: args.repo,
                    number: args.number,
                    kind: args.kind,
                };
                let comment = answer_card(
                    &self.app,
                    &card,
                    &args.block,
                    &args.answers,
                    args.note.as_deref(),
                    &[],
                    by,
                )
                .await
                .map_err(|err| call_error(&err))?;
                self.app.state::<SyncHub>().changed(&card.account).await;
                Ok(serde_json::json!({ "comment": comment.id }))
            }
            Op::Comment(args) => {
                let card = Card {
                    account: args.account,
                    repo: args.repo,
                    number: args.number,
                    kind: args.kind,
                };
                let comment = comment_card(&self.app, &card, &args.body, by)
                    .await
                    .map_err(|err| call_error(&err))?;
                self.app.state::<SyncHub>().changed(&card.account).await;
                Ok(serde_json::json!({ "comment": comment.id }))
            }
            // The desktop card's item actions (#1876), through the same paths as the window.
            Op::Close(args) => {
                let card = Card {
                    account: args.account,
                    repo: args.repo,
                    number: args.number,
                    kind: args.kind,
                };
                let comment = close_card(&self.app, &card, args.reason.as_deref(), by)
                    .await
                    .map_err(|err| call_error(&err))?;
                self.app.state::<SyncHub>().changed(&card.account).await;
                Ok(serde_json::json!({ "comment": comment.map(|c| c.id) }))
            }
            Op::Finish(args) => {
                let card = Card {
                    account: args.account,
                    repo: args.repo,
                    number: args.number,
                    kind: args.kind,
                };
                let text = gitoodo_core::human_task::TaskComment {
                    lead: &args.lead,
                    note: args.note.as_deref(),
                    label: args.label.as_deref().unwrap_or_default(),
                };
                let comment = finish_card(&self.app, &card, &text, args.finish, by)
                    .await
                    .map_err(|err| call_error(&err))?;
                self.app.state::<SyncHub>().changed(&card.account).await;
                Ok(serde_json::json!({ "comment": comment.id }))
            }
            Op::Tick(args) => {
                let card = Card {
                    account: args.account,
                    repo: args.repo,
                    number: args.number,
                    kind: args.kind,
                };
                let items = tick_card(&self.app, &card, args.index, &args.text, args.checked)
                    .await
                    .map_err(|err| call_error(&err))?;
                serde_json::to_value(items).map_err(|_| CallError::from("malformed".to_owned()))
            }
            // A message from the phone (#2116): the desktop writes the technical lines itself
            // and sends it like the window's feedback dialog.
            Op::Feedback(args) => {
                let version = self.app.package_info().version.to_string();
                let message = mobile::feedback::phone_message(&args, &version);
                match crate::feedback::submit_for_phone(&self.app, message).await {
                    None => Err(CallError::from("unsupported".to_owned())),
                    Some(Err(_)) => Err(CallError::from("invalid".to_owned())),
                    Some(Ok(submit)) => serde_json::to_value(submit)
                        .map_err(|_| CallError::from("malformed".to_owned())),
                }
            }
            // The core's server keeps the push address itself and never hands it on.
            Op::Relay | Op::Push(_) => Err(CallError::from("malformed".to_owned())),
            // The server answers an unknown op of a newer phone itself.
            Op::Unsupported => Err(CallError::from("unsupported".to_owned())),
            Op::Remember(args) => remember_reply(&self.app, args),
            Op::MergeBlock(args) => merge_block_reply(&args),
            Op::Unsnooze(args) => {
                let key = format!("q:{}#{}", args.repo, args.number);
                self.app
                    .state::<SyncHub>()
                    .unsnooze(&self.app, &args.account, &key);
                Ok(serde_json::json!({}))
            }
            Op::Snooze(args) => {
                let key = format!("q:{}#{}", args.repo, args.number);
                self.app
                    .state::<SyncHub>()
                    .snooze(&self.app, &args.account, &key, args.until);
                Ok(serde_json::json!({ "until": args.until }))
            }
        }
    }

    fn changed(&self) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<MobileState>();
            if state.hub.pairing_expires(now_secs()).is_none() {
                state.set_pairing_view(None);
            }
            ensure(&app).await;
        });
    }
}

/// Starts or stops the server so it listens exactly while [`MobileHub::wanted`], and registers
/// at the remote relay exactly while the switch is on and a phone is paired (#2127).
async fn ensure(app: &AppHandle) {
    let state = app.state::<MobileState>();
    if let Err(err) = state.hub.apply_remote(now_secs(), false) {
        tracing::warn!(
            event = "mobile_remote_failed",
            component = "mobile",
            category = err.category()
        );
    }
    let wanted = state.hub.wanted(now_secs());
    let mut running = state.running.lock().await;
    match (wanted, running.is_some()) {
        (true, false) => {
            let preferred = state.hub.port().unwrap_or(DEFAULT_PORT);
            match server::listen(preferred).await {
                Ok(listener) => {
                    let port = listener.local_addr().map_or(preferred, |a| a.port());
                    if let Err(err) = state.hub.set_port(port) {
                        tracing::warn!(event = "mobile_save_failed", component = "mobile", error = %err);
                    }
                    let (stop, stopped) = watch::channel(false);
                    let backend: Arc<dyn MobileBackend> = Arc::new(AppBackend { app: app.clone() });
                    tauri::async_runtime::spawn(server::serve(
                        listener,
                        Arc::clone(&state.hub),
                        backend,
                        stopped,
                    ));
                    tracing::info!(event = "mobile_listening", component = "mobile", port);
                    *running = Some(Running { port, stop });
                }
                Err(err) => {
                    tracing::warn!(event = "mobile_listen_failed", component = "mobile", error = %err);
                }
            }
        }
        (false, true) => {
            if let Some(old) = running.take() {
                let _ = old.stop.send(true);
                tracing::info!(event = "mobile_stopped", component = "mobile");
            }
        }
        _ => {}
    }
    drop(running);
    let _ = app.emit(EVENT_CHANGED, ());
}

/// At start-up: listens when a phone is paired, and keeps the link to the remote relay for the
/// app's lifetime (it idles while there is no registration).
pub fn start(app: &AppHandle) {
    let state = app.state::<MobileState>();
    let backend: Arc<dyn MobileBackend> = Arc::new(AppBackend { app: app.clone() });
    tauri::async_runtime::spawn(link::run(
        Arc::clone(&state.hub),
        backend,
        state.link_stop.subscribe(),
        state.link.clone(),
    ));
    let mut states = state.link.subscribe();
    let later = app.clone();
    tauri::async_runtime::spawn(async move {
        while states.changed().await.is_ok() {
            let _ = later.emit(EVENT_CHANGED, ());
        }
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move { ensure(&app).await });
}

async fn status(app: &AppHandle) -> MobileStatus {
    let state = app.state::<MobileState>();
    let port = state.running.lock().await.as_ref().map(|r| r.port);
    let urls = port.map_or_else(Vec::new, |port| {
        mobile::lan_addresses()
            .into_iter()
            .map(|ip| mobile::page_url(ip, port, None))
            .collect()
    });
    MobileStatus {
        running: port.is_some(),
        port,
        urls,
        devices: state
            .hub
            .devices()
            .into_iter()
            .map(DeviceView::from)
            .collect(),
        pairing: state.pairing_view(now_secs()),
        push_relay: state.hub.push_relay(),
        default_relay: phone_push::DEFAULT_RELAY,
        remote: remote_view(&state),
    }
}

fn remote_view(state: &MobileState) -> RemoteView {
    let settings = state.hub.remote_settings();
    RemoteView {
        enabled: settings.enabled,
        relay: settings.relay,
        default_relay: DEFAULT_REMOTE_RELAY,
        state: *state.link.borrow(),
    }
}

/// Switches access on the go on or off and sets the relay's address; empty = the Gitoodo relay
/// (#2127). It acts at once: the link connects or closes before the next call.
#[tauri::command]
pub async fn set_mobile_remote(
    app: AppHandle,
    state: State<'_, MobileState>,
    enabled: bool,
    relay: Option<String>,
) -> Result<MobileStatus, CmdError> {
    state
        .hub
        .set_remote(enabled, relay.as_deref(), now_secs())
        .map_err(|e| match e {
            MobileError::Malformed => error("address", e.to_string()),
            other => cmd_error(&other),
        })?;
    tracing::info!(
        event = "mobile_remote",
        component = "mobile",
        enabled,
        custom = state.hub.remote_settings().relay.is_some()
    );
    Ok(status(&app).await)
}

/// Sends `notices` to the paired phones' apps through the push relay (#1897), in the background;
/// nothing happens without a phone that registered a push address.
pub fn push<R: Runtime>(app: &AppHandle<R>, mut notices: Vec<PushNotice>) {
    if notices.is_empty() {
        return;
    }
    let hub = Arc::clone(&app.state::<MobileState>().hub);
    if !hub
        .devices()
        .iter()
        .any(|d| d.push_enabled && d.push.is_some())
    {
        return;
    }
    // The app icon's badge on a closed app: what the phone's list counts (#1898), with the
    // "Remember?" cards (#2236) and the cards of held merges (#3032).
    let memory = phone_memory(&app.state::<crate::commands::AppState>())
        .and_then(|cards| cards.as_array().map(Vec::len))
        .unwrap_or(0);
    let held = read_merge_blocks()
        .and_then(|cards| cards.as_array().map(Vec::len))
        .unwrap_or(0);
    let waiting = waiting_count(&app.state::<SyncHub>()) + memory + held;
    for notice in &mut notices {
        notice.waiting = Some(waiting);
    }
    tauri::async_runtime::spawn(async move {
        for notice in &notices {
            phone_push::deliver(&hub, notice, now_secs()).await;
        }
    });
}

/// Switches push messages to one phone on or off, and with or without the question (#1897).
#[tauri::command]
pub async fn set_mobile_push(
    app: AppHandle,
    state: State<'_, MobileState>,
    id: String,
    enabled: bool,
    preview: bool,
) -> Result<MobileStatus, CmdError> {
    state
        .hub
        .set_push_options(&id, enabled, preview)
        .map_err(|e| cmd_error(&e))?;
    tracing::info!(event = "mobile_push_options", component = "mobile", device = %id, enabled, preview);
    Ok(status(&app).await)
}

/// Sets the push relay's address; empty = the GbR's relay (#1897).
#[tauri::command]
pub async fn set_mobile_push_relay(
    app: AppHandle,
    state: State<'_, MobileState>,
    address: Option<String>,
) -> Result<MobileStatus, CmdError> {
    state
        .hub
        .set_push_relay(address.as_deref())
        .map_err(|e| error(e.category(), e.to_string()))?;
    tracing::info!(
        event = "mobile_push_relay",
        component = "mobile",
        custom = state.hub.push_relay().is_some()
    );
    Ok(status(&app).await)
}

/// The window's status page for the phone (#2115), worded in every language of the phone; it
/// sends it while a phone is paired and whenever it changed. One out of bounds is not kept.
#[tauri::command]
pub fn set_mobile_status(state: State<'_, MobileState>, status: DesktopStatus) {
    if !status.in_bounds() {
        return;
    }
    *state
        .page
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(status);
}

#[tauri::command]
pub async fn get_mobile_status(app: AppHandle) -> MobileStatus {
    status(&app).await
}

/// Opens a pairing: the access starts listening and the settings show the QR code.
#[tauri::command]
pub async fn start_mobile_pairing(
    app: AppHandle,
    state: State<'_, MobileState>,
) -> Result<MobileStatus, CmdError> {
    let Some(ip) = mobile::lan_addresses().into_iter().next() else {
        return Err(error("no_network", "no local network address"));
    };
    let now = now_secs();
    // The code names the relay, so the new phone gets its grant with the pairing (#2127).
    if let Err(err) = state.hub.apply_remote(now, true) {
        tracing::warn!(
            event = "mobile_remote_failed",
            component = "mobile",
            category = err.category()
        );
    }
    let offer = state.hub.start_pairing(now).map_err(|e| cmd_error(&e))?;
    ensure(&app).await;
    let Some(port) = state.running.lock().await.as_ref().map(|r| r.port) else {
        state.hub.cancel_pairing();
        return Err(error("listen", "the phone access could not listen"));
    };
    let url = mobile::page_url(ip, port, Some(&offer));
    let qr = mobile::qr::svg(&url).ok_or_else(|| error("qr", "the pairing code is too long"))?;
    let expires_at = offer.x;
    state.set_pairing_view(Some(PairingView {
        url,
        qr,
        expires_at,
    }));
    tracing::info!(event = "mobile_pairing_started", component = "mobile");
    // When nobody scans the code, the pairing ends and, without a paired phone, so does the port.
    let later = app.clone();
    tauri::async_runtime::spawn(async move {
        let wait = u64::try_from(expires_at - now + 1).unwrap_or(1);
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        ensure(&later).await;
    });
    Ok(status(&app).await)
}

#[tauri::command]
pub async fn cancel_mobile_pairing(
    app: AppHandle,
    state: State<'_, MobileState>,
) -> Result<MobileStatus, CmdError> {
    state.hub.cancel_pairing();
    state.set_pairing_view(None);
    ensure(&app).await;
    Ok(status(&app).await)
}

/// Unpairs a phone; the last one closes the port.
#[tauri::command]
pub async fn remove_mobile_device(
    app: AppHandle,
    state: State<'_, MobileState>,
    id: String,
) -> Result<MobileStatus, CmdError> {
    state.hub.remove_device(&id).map_err(|e| cmd_error(&e))?;
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "mobile_unpaired",
        component = "mobile",
        device = %id,
        "phone unpaired"
    );
    ensure(&app).await;
    Ok(status(&app).await)
}
