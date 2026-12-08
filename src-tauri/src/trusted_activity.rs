//! "Not active" marks of the trusted authors in the dispatcher settings (#943): which listed
//! logins opened no issue or pull request and wrote no comment in any configured repository for
//! 90 days. The forge reads and the cache live in `gitoodo_core::trusted_activity`; nothing is
//! removed here, the settings only offer the removal.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::trusted_activity::{ActivityCache, QUIET_DAYS, Source};
use tauri::State;

/// The configured repositories per account id, in the order of the rules, each once.
fn repos_by_account(config: &Config) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for rule in &config.repos {
        let at = match out.iter().position(|(id, _)| *id == rule.account_id) {
            Some(at) => at,
            None => {
                out.push((rule.account_id.clone(), Vec::new()));
                out.len() - 1
            }
        };
        let repos = &mut out[at].1;
        if !repos.contains(&rule.full_name) {
            repos.push(rule.full_name.clone());
        }
    }
    out
}

/// The `logins` that provably did not act in any configured repository for 90 days; empty when
/// that cannot be known (an account without a token, a forge that cannot list it, too much to
/// read).
#[tauri::command]
pub async fn quiet_trusted_authors(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    cache: State<'_, ActivityCache>,
    logins: Vec<String>,
) -> Result<Vec<String>, CmdError> {
    if logins.iter().all(|l| l.trim().is_empty()) {
        return Ok(Vec::new());
    }
    let config = orchestration(&state)?;
    let mut adapters: Vec<(Box<dyn ForgeAdapter>, Vec<String>)> = Vec::new();
    for (account, repos) in repos_by_account(&config) {
        // An account that is gone or cannot be read leaves the answer unknown.
        let Ok(adapter) = adapter_of(&accounts, &state, &account) else {
            return Ok(Vec::new());
        };
        adapters.push((adapter, repos));
    }
    let sources: Vec<Source<'_>> = adapters
        .iter()
        .map(|(adapter, repos)| Source {
            adapter: adapter.as_ref(),
            repos: repos.clone(),
        })
        .collect();
    let since = time::OffsetDateTime::now_utc() - time::Duration::days(QUIET_DAYS);
    Ok(cache.quiet_logins(&sources, &logins, since).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repos_are_grouped_per_account_in_rule_order() {
        let mut config = Config::default();
        for (account, repo) in [("a", "o/x"), ("b", "o/y"), ("a", "o/z"), ("a", "o/x")] {
            config.repos.push(
                serde_json::from_value(
                    serde_json::json!({"account_id": account, "full_name": repo}),
                )
                .unwrap(),
            );
        }
        assert_eq!(
            repos_by_account(&config),
            [
                ("a".to_owned(), vec!["o/x".to_owned(), "o/z".to_owned()]),
                ("b".to_owned(), vec!["o/y".to_owned()]),
            ]
        );
    }
}
