//! `gitoodo git-credential <action>`: git's credential helper in the sessions and automations
//! Gitoodo starts (`gitoodo_core::session_git`). For `get` it answers with the orchestrator account
//! of the requested forge host, its token read from the system store right now; for any other host,
//! a missing token or any other action it prints nothing. Nothing is logged, and the token goes to
//! git's pipe only.

use gitoodo_core::orchestration::config::Config;
use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
use gitoodo_core::session_git::{self, MAX_REQUEST};
use gitoodo_core::store::settings::load_settings;
use std::io::{Read as _, Write as _};
use std::process::ExitCode;

/// Runs the helper for `action`. Always succeeds: git goes on without an answer.
pub fn run(action: &str) -> ExitCode {
    let mut request = Vec::new();
    let _ = std::io::stdin()
        .lock()
        .take(MAX_REQUEST as u64)
        .read_to_end(&mut request);
    if action != "get" {
        return ExitCode::SUCCESS;
    }
    if let Some(reply) = answer(&String::from_utf8_lossy(&request)) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(reply.as_bytes());
        let _ = out.flush();
    }
    ExitCode::SUCCESS
}

fn answer(request: &str) -> Option<String> {
    let dir = gitoodo_core::paths::config_dir().ok()?;
    let config = Config::load(&dir).ok()?;
    let accounts = load_settings(&dir).ok()?.settings.accounts;
    let routes = session_git::routes(&config, &accounts);
    let account = session_git::answer(request, &routes)?;
    let token = ServiceEnvStore::new(KeyringStore::new())
        .get(&account.id)
        .ok()
        .flatten()?;
    Some(session_git::reply(
        &session_git::username(account.kind, &account.login),
        token.expose(),
    ))
}
