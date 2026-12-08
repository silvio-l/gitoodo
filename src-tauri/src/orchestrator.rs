//! Orchestrator mode (spec 4, #305): the app shows the classifier's read model, fetched over the
//! local socket by gitoodo-core. When nothing listens, the app starts the registered background
//! service, or else `gitoodo classifier` once per request (the CLI next to the app binary, else on
//! `PATH`), and waits briefly for it. Failure is
//! reported as an error state; the app never falls back to polling the forges itself here.

use crate::error::CmdError;
use gitoodo_core::orchestration::read_model::ReadModel;
use gitoodo_core::service_install::{self, Registration, Service};
use gitoodo_core::service_rpc::{self, ClientError};
use std::time::Duration;
use tokio::sync::Mutex;

/// How long a freshly started classifier gets to open its socket.
const START_WAIT: Duration = Duration::from_secs(15);
const START_STEP: Duration = Duration::from_millis(250);

/// Serializes start attempts, so two windows or a fast retry never spawn two classifiers.
static STARTING: Mutex<()> = Mutex::const_new(());

pub(crate) fn error(reason: &'static str, message: String) -> CmdError {
    CmdError::Orchestrator { reason, message }
}

fn from_client(err: ClientError) -> CmdError {
    if err.is_busy() {
        return error("busy", err.to_string());
    }
    match err {
        ClientError::Unreachable(e) => error("unreachable", e.to_string()),
        ClientError::Protocol(e) => error("protocol", e.to_string()),
    }
}

/// The `gitoodo` CLI next to the app binary, else on `PATH`.
pub(crate) fn cli() -> Result<std::path::PathBuf, CmdError> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let path_var = std::env::var_os("PATH");
    service_rpc::find_cli(beside.as_deref(), path_var.as_deref()).ok_or_else(|| {
        error(
            "cli_missing",
            format!(
                "`{}` was found neither next to the app nor on PATH",
                service_rpc::CLI_NAME
            ),
        )
    })
}

/// Starts the classifier and waits until it answers. A registered background service is started
/// through its service manager: a detached copy would take the classifier lock while the service
/// restarts (e.g. after an update) and keep running the old binary outside the service manager.
async fn start_classifier() -> Result<(), CmdError> {
    let registered = tokio::task::spawn_blocking(|| {
        service_install::registration(Service::Classifier) == Registration::Installed
    })
    .await
    .unwrap_or(false);
    if registered
        && tokio::task::spawn_blocking(|| {
            gitoodo_core::service_control::switched_off_here(Service::Classifier)
        })
        .await
        .unwrap_or(false)
    {
        // Switched off by the user (#737): only the next app start or "Start services" brings
        // it back, not a view asking for data.
        return Err(error(
            "services_off",
            "the background services are switched off".to_owned(),
        ));
    }
    if registered {
        tracing::info!("starting the classifier service");
        tokio::task::spawn_blocking(|| service_install::start(Service::Classifier))
            .await
            .map_err(|e| error("start_failed", e.to_string()))?
            .map_err(|e| error("start_failed", e))?;
    } else {
        let cli = cli()?;
        tracing::info!(cli = %cli.display(), "starting the classifier");
        service_rpc::spawn_classifier(&cli).map_err(|e| error("start_failed", e.to_string()))?;
    }
    if service_rpc::wait_until_reachable(START_WAIT, START_STEP).await {
        Ok(())
    } else {
        Err(error(
            "start_failed",
            "the classifier was started but did not answer in time".to_owned(),
        ))
    }
}

/// Release planning view (spec 10): per repository with release planning on, the items of the
/// next release as `open`, `in-progress`, `merged` or `closed`; `repo` is `owner/name`.
#[tauri::command]
pub async fn release_status(
    repo: Option<String>,
) -> Result<gitoodo_core::orchestration::release::ReleaseReport, CmdError> {
    // With the repositories read for the release view only: every repository the sidebar lists
    // has its place, also one without autopilot.
    let model = full_read_model().await?;
    Ok(gitoodo_core::orchestration::release::report(
        &model,
        repo.as_deref(),
    ))
}

/// The classifier's read model; starts the classifier once if it is not reachable. Never waits
/// for a long first poll: the model then has no `polled_at`, and a classifier that does not answer
/// in time is reported as `busy` (#337). Without the repositories read for the release view only
/// (`release_only`): the board and the other views show the repositories Gitoodo works on.
#[tauri::command]
pub async fn orchestrator_read_model() -> Result<ReadModel, CmdError> {
    let mut model = full_read_model().await?;
    model.release_only.clear();
    Ok(model)
}

/// [`orchestrator_read_model`] with the repositories read for the release view only.
pub async fn full_read_model() -> Result<ReadModel, CmdError> {
    #[cfg(feature = "test-access")]
    if let Some(show) = crate::test_showcase::current() {
        if crate::test_showcase::services_down() {
            return Err(error(
                "start_failed",
                "the classifier was started but did not answer in time".to_owned(),
            ));
        }
        return Ok(crate::test_access::long_model_titles(
            show.read_model(crate::test_access::FIXTURE_ACCOUNT_ID),
        ));
    }
    match service_rpc::read_model_now().await {
        Ok(model) => return Ok(model),
        Err(err @ ClientError::Protocol(_)) => return Err(from_client(err)),
        Err(ClientError::Unreachable(_)) => {}
    }
    {
        let _guard = STARTING.lock().await;
        // Another request may have started it while this one waited for the lock.
        if service_rpc::ping().await.is_err() {
            start_classifier().await?;
        }
    }
    service_rpc::read_model_now().await.map_err(from_client)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(err: CmdError) -> &'static str {
        match err {
            CmdError::Orchestrator { reason, .. } => reason,
            _ => "other",
        }
    }

    #[test]
    fn a_classifier_that_answers_late_is_busy_not_broken() {
        let timed_out = std::io::Error::new(std::io::ErrorKind::TimedOut, "late");
        assert_eq!(
            reason(from_client(ClientError::Protocol(timed_out))),
            "busy"
        );
        let garbled = std::io::Error::other("bad json");
        assert_eq!(
            reason(from_client(ClientError::Protocol(garbled))),
            "protocol"
        );
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert_eq!(
            reason(from_client(ClientError::Unreachable(refused))),
            "unreachable"
        );
    }
}
