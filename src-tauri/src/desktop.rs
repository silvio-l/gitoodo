//! Agent Desktop (desktop control) and Gitoodo's skills in the app (#995): the state on this
//! computer, install or update now, the permission guide, the skills per assistant folder, the
//! test desktop of the workers' checks (#986) and the automatic updates here and on every worker
//! computer. The work is `gitoodo_core::desktop_rollout`.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use gitoodo_core::desktop_rollout::{self, LocalDesktop};
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Manager as _, Runtime};

/// The sandboxed store build can neither run npm nor reach other computers over SSH.
const SUPPORTED: bool = !cfg!(feature = "store") && !cfg!(feature = "test-access");

/// Agent Desktop here, as the skills page shows it.
#[derive(Serialize)]
pub struct DesktopStatus {
    /// `false` in the store build: the page explains instead of offering actions.
    supported: bool,
    #[serde(flatten)]
    local: LocalDesktop,
}

/// The state on this computer; asks npm for the newest version.
#[tauri::command]
pub async fn desktop_status() -> Result<DesktopStatus, CmdError> {
    if !SUPPORTED {
        return Ok(DesktopStatus {
            supported: false,
            local: LocalDesktop::default(),
        });
    }
    Ok(DesktopStatus {
        supported: true,
        local: desktop_rollout::local(true).await,
    })
}

/// Installs or updates Agent Desktop here with its skills, then reports the state.
///
/// # Errors
/// Not supported in this build, or the install failed (`desktop_install`, with the reason).
#[tauri::command]
pub async fn desktop_install(app: AppHandle) -> Result<DesktopStatus, CmdError> {
    if !SUPPORTED {
        return Err(crate::hosts::error(
            "unsupported",
            "Agent Desktop needs the direct build",
        ));
    }
    let dirs = crate::skill_catalog::rollout_bundled(&app);
    desktop_rollout::update_local(true, &dirs)
        .await
        .map_err(|e| crate::hosts::error("desktop_install", e.message))?;
    desktop_status().await
}

/// The state on this computer without asking npm: the live check while the person switches a
/// permission on (#1450).
#[tauri::command]
pub async fn desktop_access_check() -> Result<DesktopStatus, CmdError> {
    if !SUPPORTED {
        return desktop_status().await;
    }
    Ok(DesktopStatus {
        supported: true,
        local: desktop_rollout::local(false).await,
    })
}

/// Asks the system for `permission` (`accessibility`, `screen_recording`) for the program the
/// workers run under (#1450): the system's own dialog, shown for Gitoodo Service, then the
/// exact pane of System Settings where the person switches it on. A grant that belongs to an
/// earlier build of the service is reset first (#1452). Reports the state afterwards.
///
/// # Errors
/// Not a Mac, not supported in this build, Agent Desktop missing, or no such permission.
#[tauri::command]
pub async fn desktop_permission_request(
    app: AppHandle,
    permission: String,
) -> Result<DesktopStatus, CmdError> {
    use gitoodo_core::desktop_access;
    if !cfg!(target_os = "macos") || !SUPPORTED {
        return Err(crate::hosts::error(
            "unsupported",
            "no desktop permissions on this system",
        ));
    }
    let url = desktop_access::settings_url(&permission)
        .ok_or_else(|| crate::hosts::error("unknown_permission", "no such permission"))?;
    if gitoodo_core::agent_desktop::installed().is_none() {
        return Err(crate::hosts::error(
            "not_installed",
            "Agent Desktop is not installed",
        ));
    }
    let stale = gitoodo_core::paths::state_dir()
        .ok()
        .and_then(|dir| desktop_access::load(&dir))
        .map(|record| record.stale())
        .unwrap_or_default();
    let reset: Vec<String> = stale.into_iter().filter(|p| *p == permission).collect();
    tracing::info!(
        event = "desktop_access.request",
        permission = %permission,
        stale = !reset.is_empty(),
        "the person asked for a desktop permission of the workers"
    );
    let status = desktop_rollout::local_with(false, true, reset).await;
    let missing = status
        .permissions
        .iter()
        .any(|p| p.name == permission && gitoodo_core::agent_desktop::blocking(p));
    if missing {
        use tauri_plugin_opener::OpenerExt as _;
        if let Err(err) = app.opener().open_url(url, None::<&str>) {
            tracing::warn!(
                event = "integration_error",
                integration = "system_settings",
                error = %err,
                "opening the system settings failed"
            );
        }
    }
    Ok(DesktopStatus {
        supported: true,
        local: status,
    })
}

/// What the workers on each machine miss for desktop tests, for the "needs you" list: this
/// computer from its record (only while its desktop use is on and Agent Desktop is installed),
/// worker computers from their setup records. Empty in builds without Agent Desktop.
#[tauri::command]
pub async fn desktop_access_overview(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<gitoodo_core::desktop_access::MachineAccess>, CmdError> {
    if !SUPPORTED {
        return Ok(Vec::new());
    }
    let Ok(config) = orchestration(&state) else {
        return Ok(Vec::new());
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let local = (config.local_host.desktop.guard().is_some()
        && gitoodo_core::agent_desktop::installed().is_some())
    .then(|| {
        let record = gitoodo_core::paths::state_dir()
            .ok()
            .and_then(|dir| gitoodo_core::desktop_access::load(&dir));
        gitoodo_core::desktop_access::local_access(record.as_ref(), now)
    })
    .flatten();
    let records = desktop_rollout::load_records(state.dir());
    let hosts = config
        .hosts
        .iter()
        .filter(|h| h.desktop.guard().is_some() && !h.setup_pending)
        .filter_map(|h| {
            let record = records.get(&h.name)?;
            (record.needs_permission && !record.missing.is_empty()).then(|| {
                gitoodo_core::desktop_access::MachineAccess {
                    host: Some(h.name.clone()),
                    missing: record.missing.clone(),
                    stale: Vec::new(),
                    denied: false,
                }
            })
        });
    Ok(local.into_iter().chain(hosts).collect())
}

/// The assistants' skill folders with the state of every skill Gitoodo provides.
#[derive(Serialize)]
pub struct SkillsOverview {
    folders: Vec<crate::skill_catalog::Folder>,
}

async fn skill_names() -> Vec<String> {
    let mut names = vec![crate::skill_catalog::QUESTIONS_NAME.to_owned()];
    if SUPPORTED && let Some(binary) = gitoodo_core::agent_desktop::installed() {
        names.extend(
            gitoodo_core::agent_desktop::skill_names(&binary)
                .await
                .unwrap_or_default(),
        );
    }
    names
}

/// The skills per assistant folder (fast; no network).
#[tauri::command]
pub async fn skills_overview(app: AppHandle) -> Result<SkillsOverview, CmdError> {
    let names = skill_names().await;
    Ok(SkillsOverview {
        folders: crate::skill_catalog::folders(&app, &names)?,
    })
}

/// Rolls the skills out again now (also Agent Desktop's, without updating it) and reports them.
#[tauri::command]
pub async fn skills_refresh(app: AppHandle) -> Result<SkillsOverview, CmdError> {
    let dirs = crate::skill_catalog::rollout_bundled(&app);
    if SUPPORTED && let Some(binary) = gitoodo_core::agent_desktop::installed() {
        let _ = gitoodo_core::worker_setup::install_desktop_skills(&binary, &dirs).await;
    }
    skills_overview(app).await
}

/// First check after start, then once a day.
const FIRST: Duration = Duration::from_secs(45);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Keeps the skills, Agent Desktop here and on every worker computer current without the user:
/// at start and daily. Failures stay visible (skills page here, the computer list for workers).
pub fn start_updates<R: Runtime>(app: &AppHandle<R>) {
    let updates = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            update_once(&updates).await;
            tokio::time::sleep(EVERY).await;
        }
    });
    let asks = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST * 2).await;
        loop {
            ask_hosts(&asks).await;
            tokio::time::sleep(ASK_TICK).await;
        }
    });
}

/// How often the desktop permissions of the worker computers are read again (#1657).
const ASK_TICK: Duration = Duration::from_secs(15 * 60);

/// Worker computers with Agent Desktop set up (#1657): reads their grants again, so a grant ends
/// the hold without anyone pressing a button and a missing one is noticed even when only the
/// workers there were refused, and asks a Mac's system for a missing grant by itself, at most
/// every [`desktop_rollout::ASK_AGAIN_SECS`]: the system's dialog and the matching place in
/// System Settings open there for the person at that Mac. Granting stays theirs; macOS allows
/// nothing else.
async fn ask_hosts<R: Runtime>(app: &AppHandle<R>) {
    if !SUPPORTED {
        return;
    }
    let state = app.state::<AppState>();
    let Ok(config) = orchestration(&state) else {
        return;
    };
    let records = desktop_rollout::load_records(state.dir());
    let tools = gitoodo_core::satellite_host::Tools::from_env();
    for host in &config.hosts {
        let Some(record) = records.get(&host.name) else {
            continue;
        };
        if host.setup_pending || record.version.is_none() {
            continue;
        }
        let link = host.link();
        let Some(mut updated) = read_host(&tools, &link, &host.name, false).await.map(|p| {
            desktop_rollout::with_permissions(record, &p).unwrap_or_else(|| record.clone())
        }) else {
            continue;
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let asked = desktop_rollout::ask_due(&updated, now);
        if asked && let Some(permissions) = read_host(&tools, &link, &host.name, true).await {
            updated = desktop_rollout::with_permissions(&updated, &permissions).unwrap_or(updated);
            if updated.needs_permission {
                updated.asked_at = Some(now);
            }
        }
        if updated != *record {
            tracing::info!(
                event = "desktop_access.host_asked",
                host = %host.name,
                asked,
                missing = %updated.missing.join(","),
                "the desktop permissions of a worker computer changed"
            );
            if let Err(err) = desktop_rollout::save_record(state.dir(), &host.name, Some(updated)) {
                tracing::warn!(event = "desktop_rollout", "not recorded: {err}");
            }
        }
    }
}

/// The desktop permissions on a worker computer (with `request`, after asking its system);
/// `None` while it cannot be reached.
async fn read_host(
    tools: &gitoodo_core::satellite_host::Tools,
    link: &gitoodo_core::orchestration::dispatch::satellite::Link,
    name: &str,
    request: bool,
) -> Option<Vec<gitoodo_core::agent_desktop::Permission>> {
    match gitoodo_core::worker_setup::remote_permissions(tools, link, request).await {
        Ok(permissions) => Some(permissions),
        Err(err) => {
            tracing::info!(
                event = "desktop_access.host_unchecked",
                host = %name,
                "cannot read the permissions there now: {}",
                err.message
            );
            None
        }
    }
}

async fn update_once<R: Runtime>(app: &AppHandle<R>) {
    let dirs = crate::skill_catalog::rollout_bundled(app);
    if !SUPPORTED {
        return;
    }
    // A failure here stays in the local status; the workers are updated regardless.
    if let Err(err) = desktop_rollout::update_local(false, &dirs).await {
        tracing::warn!(event = "desktop_update", "failed: {}", err.message);
    }
    update_hosts(app).await;
}

/// Sets every online worker computer up again whose Agent Desktop is older than npm's newest or
/// was never set up automatically; an offline one waits for the next round.
async fn update_hosts<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let Ok(config) = orchestration(&state) else {
        return;
    };
    if config.hosts.is_empty() {
        return;
    }
    let latest = gitoodo_core::agent_desktop::latest_version().await;
    let records = desktop_rollout::load_records(state.dir());
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let tools = gitoodo_core::satellite_host::Tools::from_env();
    for host in &config.hosts {
        if host.setup_pending
            || !desktop_rollout::host_due(records.get(&host.name), latest.as_deref(), now)
        {
            continue;
        }
        let facts = gitoodo_core::satellite_client::handshake_passive(&tools.ssh, &host.link())
            .await
            .map(|(_session, facts)| facts)
            .map_err(|failure| failure.error);
        match gitoodo_core::satellite_host::HostState::from_handshake(facts) {
            gitoodo_core::satellite_host::HostState::Online { .. } => {}
            gitoodo_core::satellite_host::HostState::VersionMismatch { .. } => {
                // Its Gitoodo is updated from the computer list; the record says so.
                let record = desktop_rollout::HostRecord::failed(
                    records.get(&host.name),
                    "Gitoodo there is another version; update it in the computer list so Agent Desktop can be updated".to_owned(),
                    now,
                );
                let _ = desktop_rollout::save_record(state.dir(), &host.name, Some(record));
                continue;
            }
            _ => continue,
        }
        if let Err(err) = crate::hosts::provision_host(&state, &host.name).await {
            tracing::warn!(event = "desktop_update", host = %host.name, "failed: {err:?}");
        }
    }
}
