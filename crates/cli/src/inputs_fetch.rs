//! `gitoodo worker input <path>` on the main host (`docs/orchestrator/inputs.md`, "Fetching
//! more"): a running worker asks for a further local file the main host has. The main host looks
//! it up by the same rules as the inputs an issue names (inside its working copy of the
//! repository, untracked, never a credential, or a session transcript by its id) and copies it
//! into the worker's worktree: here directly, on a worker machine over the satellite connection.

use gitoodo_core::inputs::{self, Resolved};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::satellite::Link;
use std::path::{Path, PathBuf};

/// This computer's working copy of the repository of `issue` (`<account>/<owner/repo>#<n>`) and
/// the repository's list of files for every worker (#1583), which releases credentials and
/// symlinks by their exact path (#2542).
async fn copy_of(issue: &str) -> Result<(PathBuf, Vec<String>), String> {
    let (account, repo, _) = crate::dispatcher::parse_key(issue).ok_or("invalid issue key")?;
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&config_dir)?;
    let listed = config.worktree_files(&account, &repo);
    let base_url = gitoodo_core::store::settings::load_settings(&config_dir)
        .map_err(|e| e.to_string())?
        .settings
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .unwrap_or_default();
    let home = gitoodo_core::agent::detect::home_dir().ok_or("no home folder")?;
    let copy = tokio::task::spawn_blocking(move || {
        config.local_copy(&home, &account, &base_url, &repo).path
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok((copy, listed))
}

/// `asked` resolved in the working copy of `issue`, at most `limit` bytes; `Err` is the
/// worker-facing reason why nothing comes.
async fn resolve(issue: &str, asked: &str, limit: u64) -> Result<Resolved, String> {
    let named = inputs::requested(asked).ok_or_else(|| inputs::not_requested(asked))?;
    let (copy, listed) = copy_of(issue).await?;
    let home = gitoodo_core::agent::detect::home_dir().ok_or("no home folder")?;
    let resolved = tokio::task::spawn_blocking(move || {
        inputs::resolve_released(&copy, &home, &[named], &listed, limit, &|key| {
            std::env::var(key).ok()
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Some(reason) = inputs::refusal_code(&resolved) {
        // The path only, never the content (#2542): so a refused fetch shows in the log.
        tracing::info!(event = "dispatch.input_refused", issue = %issue, path = %asked, reason = reason, "a worker's local input was not sent");
    }
    inputs::fetchable(&resolved, asked)?;
    Ok(resolved)
}

/// A worker on this computer: copies `asked` into its `worktree`. Returns what it is told.
///
/// # Errors
/// The worker-facing reason why nothing was copied.
pub async fn local(issue: &str, worktree: &Path, asked: &str) -> Result<String, String> {
    let resolved = resolve(issue, asked, u64::MAX).await?;
    let worktree = worktree.to_path_buf();
    let owned = resolved.clone();
    let files = tokio::task::spawn_blocking(move || inputs::place(&owned, &worktree))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("`{asked}` was not copied: {e}"))?;
    tracing::info!(event = "dispatch.input_fetched", issue = %issue, files, bytes = resolved.total, "a worker fetched a local input");
    Ok(inputs::fetched(&resolved))
}

/// A worker on the worker machine `host` (reached at `link`) asked for `asked` for its worktree
/// `cwd`: only while the lease says the issue's worker runs there, so a machine reads nothing of
/// an issue it was never given. The files go over a connection of their own and are staged
/// there; the machine places them once this returns.
///
/// # Errors
/// The worker-facing reason why nothing was sent.
pub async fn forwarded(
    host: &str,
    link: &Link,
    issue: &str,
    cwd: &str,
    asked: &str,
) -> Result<String, String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let leases = LeaseStore::load(&file_path(&state_dir)).map_err(|e| e.to_string())?;
    if leases.get(issue).is_none_or(|lease| lease.host != host) {
        tracing::info!(event = "satellite.input_refused", host = %host, issue = %issue, "input asked for an issue the machine holds no lease of");
        return Err(format!(
            "{host} holds no lease on {issue}; the input was refused"
        ));
    }
    let resolved = resolve(issue, asked, inputs::MAX_TOTAL_BYTES).await?;
    let owned = resolved.clone();
    let packed = tokio::task::spawn_blocking(move || inputs::archive::pack(&owned))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("`{asked}` could not be packed: {e}"))?;
    let (mut session, _) = gitoodo_core::satellite_client::hello(link).await?;
    let (reader, writer) = session.io();
    inputs::archive::send(reader, writer, cwd, &packed)
        .await
        .map_err(|e| format!("`{asked}` did not reach this machine: {e}"))?;
    tracing::info!(event = "satellite.input_sent", host = %host, issue = %issue, files = resolved.entries.len(), bytes = packed.size, "a worker on a worker machine fetched a local input");
    Ok(inputs::fetched(&resolved))
}
