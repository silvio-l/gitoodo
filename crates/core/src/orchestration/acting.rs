//! Who the orchestrator acts as (#764): per forge host an optional worker account, recommended a
//! separate worker account. Every forge write of the dispatcher, the classifier, the workers and the
//! satellite delivery resolves its account through [`write_account`]; reads may stay on the
//! account the repo was added under.

use super::config::Config;
use crate::store::settings::AccountConfig;

/// The key of a forge host in [`Config::orchestrator_accounts`]: the origin without trailing
/// slashes, ASCII-lowercased (`https://codeberg.org`).
#[must_use]
pub fn host_key(base_url: &str) -> String {
    base_url.trim().trim_end_matches('/').to_ascii_lowercase()
}

/// How many earlier write logins per forge host [`Config::orchestrator_writers`] keeps.
pub const WRITER_HISTORY: usize = 8;

impl Config {
    /// The configured worker account id of the forge host `base_url`, if any.
    #[must_use]
    pub fn orchestrator_account(&self, base_url: &str) -> Option<&str> {
        self.orchestrator_accounts
            .get(&host_key(base_url))
            .map(String::as_str)
    }

    /// Sets (`Some`) or clears (`None`) the worker account of the forge host `base_url`. The
    /// worker account is trusted without being stored ([`auto_trusted`], #337); a worker login an
    /// older version stored in `trusted_authors` leaves it when another account takes over, so
    /// the trusted set follows the switch. The logins the host's repos were written with before
    /// and after the switch join [`Self::orchestrator_writers`], so leases written before the
    /// switch stay readable.
    pub fn set_orchestrator_account(
        &mut self,
        base_url: &str,
        account: Option<&AccountConfig>,
        accounts: &[AccountConfig],
    ) {
        let key = host_key(base_url);
        let before = self.acting_logins(&key, accounts);
        let previous = self
            .orchestrator_account(&key)
            .and_then(|id| accounts.iter().find(|a| a.id == id))
            .map(|a| a.login.clone());
        match account {
            Some(account) => {
                self.orchestrator_accounts
                    .insert(key.clone(), account.id.clone());
            }
            None => {
                self.orchestrator_accounts.remove(&key);
            }
        }
        let after = self.acting_logins(&key, accounts);
        // The worker login an older version stored as trusted goes with its account; the user's
        // own logins and the account taking over are never removed.
        if let Some(old) = previous.filter(|old| {
            account.is_none_or(|a| !a.login.eq_ignore_ascii_case(old))
                && !accounts.iter().any(|a| {
                    host_key(&a.base_url) == key
                        && self.is_repo_account(&a.id)
                        && a.login.eq_ignore_ascii_case(old)
                })
        }) {
            self.trusted_authors
                .retain(|l| !l.eq_ignore_ascii_case(&old));
        }
        self.remember_writers(&key, before.into_iter().chain(after));
        self.orchestrator_hint_done = true;
    }

    /// The logins the repos of forge host `key` are written with now.
    fn acting_logins(&self, key: &str, accounts: &[AccountConfig]) -> Vec<String> {
        self.repos
            .iter()
            .filter_map(|r| write_account(self, accounts, &r.account_id))
            .filter(|a| host_key(&a.base_url) == key)
            .map(|a| a.login.clone())
            .collect()
    }

    /// Adds `logins` to the write history of host `key`, newest last, without duplicates.
    fn remember_writers(&mut self, key: &str, logins: impl IntoIterator<Item = String>) {
        let list = self.orchestrator_writers.entry(key.to_owned()).or_default();
        for login in logins.into_iter().filter(|l| !l.is_empty()) {
            list.retain(|l| !l.eq_ignore_ascii_case(&login));
            list.push(login);
        }
        let excess = list.len().saturating_sub(WRITER_HISTORY);
        list.drain(..excess);
        if list.is_empty() {
            self.orchestrator_writers.remove(key);
        }
    }

    /// Whether some repo rule was added under `account_id` (an account the user signed in with).
    fn is_repo_account(&self, account_id: &str) -> bool {
        self.repos.iter().any(|r| r.account_id == account_id)
    }

    /// Whether `account_id` is only a worker account: chosen for some host and the account of no
    /// repo rule. The app neither syncs nor lists such an account as a source of repos.
    #[must_use]
    pub fn worker_only(&self, account_id: &str) -> bool {
        self.orchestrator_accounts.values().any(|a| a == account_id)
            && !self.repos.iter().any(|r| r.account_id == account_id)
    }
}

/// The account the orchestrator writes with for a repo added under `repo_account`: the worker
/// account of that forge host when one is set and still connected (same forge kind and origin),
/// otherwise the repo's own account. `None` when `repo_account` itself is not connected.
#[must_use]
pub fn write_account<'a>(
    config: &Config,
    accounts: &'a [AccountConfig],
    repo_account: &str,
) -> Option<&'a AccountConfig> {
    let own = accounts.iter().find(|a| a.id == repo_account)?;
    let chosen = config
        .orchestrator_account(&own.base_url)
        .and_then(|id| accounts.iter().find(|a| a.id == id))
        .filter(|a| a.kind == own.kind && host_key(&a.base_url) == host_key(&own.base_url));
    Some(chosen.unwrap_or(own))
}

/// The logins besides the current write account whose lease comments count for repos added
/// under `own` (#764): `own` itself and every earlier write login of its forge host. A lease
/// comment by any other user is ignored, so nobody can fake one.
#[must_use]
pub fn known_writers(config: &Config, own: &AccountConfig) -> Vec<String> {
    let mut writers = vec![own.login.clone()];
    if let Some(earlier) = config.orchestrator_writers.get(&host_key(&own.base_url)) {
        writers.extend(
            earlier
                .iter()
                .filter(|l| !l.eq_ignore_ascii_case(&own.login))
                .cloned(),
        );
    }
    writers
}

/// The logins of the separate orchestrator accounts that wrote or write for repos added under
/// `own` (#709): the current worker account of its forge host and the earlier ones, without the
/// user's own login. Items they opened do not wait for the user. Empty while the orchestrator has
/// only ever written as the user: then nothing tells their items apart from the user's own.
#[must_use]
pub fn orchestrator_logins(
    config: &Config,
    accounts: &[AccountConfig],
    own: &AccountConfig,
) -> Vec<String> {
    let mut logins: Vec<String> = known_writers(config, own).into_iter().skip(1).collect();
    if let Some(acting) = write_account(config, accounts, &own.id)
        .filter(|a| a.id != own.id)
        .filter(|a| !logins.iter().any(|l| l.eq_ignore_ascii_case(&a.login)))
    {
        logins.push(acting.login.clone());
    }
    logins.retain(|l| !l.eq_ignore_ascii_case(&own.login));
    logins
}

/// The logins on the forge host of `own` that are no person to hand a question to (#943): every
/// connected account there (the user's own ones and the worker accounts) and every earlier write
/// login of the orchestrator ([`known_writers`]). Each once, in that order.
#[must_use]
pub fn own_and_worker_logins(
    config: &Config,
    accounts: &[AccountConfig],
    own: &AccountConfig,
) -> Vec<String> {
    let host = host_key(&own.base_url);
    let mut logins: Vec<String> = Vec::new();
    let connected = accounts
        .iter()
        .filter(|a| a.kind == own.kind && host_key(&a.base_url) == host)
        .map(|a| a.login.clone());
    for login in connected.chain(known_writers(config, own)) {
        if !login.trim().is_empty() && !logins.iter().any(|l| l.eq_ignore_ascii_case(&login)) {
            logins.push(login);
        }
    }
    logins
}

/// The logins trusted automatically for the repos added under `own` (#337, #916): the account the
/// user signed in with (the token owner), the worker account that writes for it now and the
/// logins Gitoodo wrote with before on that forge host ([`known_writers`], the worker accounts
/// the user set up earlier). The user created all of them, so their issues never wait for an
/// approval. Derived at every use from the connected accounts and the write history, never stored
/// in `trusted_authors`, so a renewed token, another worker account or a renamed one changes the
/// set at once and no migration is needed. Nothing else is trusted this way: no other bot and no
/// deleted account (`Ghost`); those go through the approval. The intake and the read model use the same logins (`Target::writers`
/// and the acting account). Each once, in that order.
#[must_use]
pub fn auto_trusted(
    config: &Config,
    accounts: &[AccountConfig],
    own: &AccountConfig,
) -> Vec<String> {
    let worker = write_account(config, accounts, &own.id).map(|a| a.login.clone());
    let mut logins: Vec<String> = Vec::new();
    for login in std::iter::once(own.login.clone())
        .chain(worker)
        .chain(known_writers(config, own))
    {
        if !login.trim().is_empty() && !logins.iter().any(|l| l.eq_ignore_ascii_case(&login)) {
            logins.push(login);
        }
    }
    logins
}

/// Whether the orchestrator writes for `repo_account` with the user's own account: no separate
/// worker account is set for that host (the status window warns about it).
#[must_use]
pub fn acts_as_person(config: &Config, accounts: &[AccountConfig], repo_account: &str) -> bool {
    write_account(config, accounts, repo_account).is_some_and(|a| a.id == repo_account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ForgeKind;
    use crate::orchestration::config::RepoConfig;

    fn account(id: &str, base: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: login.into(),
            base_url: base.into(),
            login: login.into(),
        }
    }

    fn rule(account: &str) -> RepoConfig {
        serde_json::from_value(serde_json::json!({"account_id": account, "full_name": "o/r"}))
            .unwrap()
    }

    #[test]
    fn writes_use_the_hosts_worker_account() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://CODE.example/", "alice-bot"),
            account("gh", "https://github.com", "alice"),
        ];
        let mut config = Config::default();
        config.repos.push(rule("me"));
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        assert_eq!(write_account(&config, &accounts, "me").unwrap().id, "bot");
        assert!(!acts_as_person(&config, &accounts, "me"));
        // Another host keeps its own account.
        assert_eq!(write_account(&config, &accounts, "gh").unwrap().id, "gh");
        assert!(acts_as_person(&config, &accounts, "gh"));
        assert!(config.worker_only("bot"));
        assert!(!config.worker_only("me"));
    }

    #[test]
    fn without_a_choice_or_a_connected_bot_the_repo_account_writes() {
        let accounts = [account("me", "https://code.example", "alice")];
        let mut config = Config::default();
        assert_eq!(write_account(&config, &accounts, "me").unwrap().id, "me");
        // The chosen account was removed: back to the repo's own account.
        config
            .orchestrator_accounts
            .insert(host_key("https://code.example"), "gone".into());
        assert_eq!(write_account(&config, &accounts, "me").unwrap().id, "me");
        assert!(write_account(&config, &accounts, "unknown").is_none());
        // An account of another host is never used, even if misconfigured.
        let other = [
            accounts[0].clone(),
            account("x", "https://other.example", "x"),
        ];
        config
            .orchestrator_accounts
            .insert(host_key("https://code.example"), "x".into());
        assert_eq!(write_account(&config, &other, "me").unwrap().id, "me");
    }

    #[test]
    fn the_worker_login_is_trusted_without_being_stored() {
        let bot = account("bot", "https://code.example", "Alice-Bot");
        let mut fresh = Config::default();
        fresh.set_orchestrator_account("https://code.example", Some(&bot), &[]);
        assert!(fresh.trusted_authors.is_empty(), "derived, not stored");
        assert!(fresh.orchestrator_hint_done);
        fresh.set_orchestrator_account("https://code.example", None, &[]);
        assert!(fresh.orchestrator_account("https://code.example").is_none());
        // The field round-trips and stays absent when unset.
        let json = serde_json::to_value(Config::default()).unwrap();
        assert!(json.get("orchestrator_accounts").is_none());
        assert!(json.get("orchestrator_writers").is_none());
    }

    #[test]
    fn orchestrator_logins_name_only_separate_accounts() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://code.example", "alice-bot"),
        ];
        let mut config = Config::default();
        config.repos.push(rule("me"));
        // Acting as the user: nothing is told apart.
        assert!(orchestrator_logins(&config, &accounts, &accounts[0]).is_empty());
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        assert_eq!(
            orchestrator_logins(&config, &accounts, &accounts[0]),
            ["alice-bot"]
        );
        // Back to the own account: the worker account's earlier items still do not wait for the user.
        config.set_orchestrator_account("https://code.example", None, &accounts);
        assert_eq!(
            orchestrator_logins(&config, &accounts, &accounts[0]),
            ["alice-bot"]
        );
    }

    #[test]
    fn own_and_worker_logins_cover_the_host_and_its_earlier_writers() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://code.example/", "alice-bot"),
            account("bot2", "https://code.example", "alice-bot2"),
            account("other", "https://elsewhere.example", "carol"),
        ];
        let mut config = Config::default();
        config.repos.push(rule("me"));
        config.set_orchestrator_account("https://code.example", Some(&accounts[2]), &accounts);
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        // A worker account that was removed later is still known from the write history.
        let left = &accounts[..2];
        assert_eq!(
            own_and_worker_logins(&config, left, &left[0]),
            ["alice", "alice-bot", "alice-bot2"]
        );
        // Logins of another host never count.
        assert_eq!(
            own_and_worker_logins(&config, &accounts, &accounts[3]),
            ["carol"]
        );
    }

    #[test]
    fn a_switch_keeps_the_earlier_write_logins_of_the_host() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://code.example", "alice-bot"),
            account("bot2", "https://code.example", "alice-bot2"),
            account("other", "https://elsewhere.example", "carol"),
        ];
        let mut config = Config::default();
        config.repos.push(rule("me"));
        config.repos.push(rule("other"));
        // Own account → bot → second bot → own account again.
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        config.set_orchestrator_account("https://code.example", Some(&accounts[2]), &accounts);
        config.set_orchestrator_account("https://code.example", None, &accounts);
        let writers = known_writers(&config, &accounts[0]);
        assert_eq!(writers, ["alice", "alice-bot", "alice-bot2"]);
        // Another host knows only its own account: logins never cross hosts.
        assert_eq!(known_writers(&config, &accounts[3]), ["carol"]);
        // The history is bounded.
        let mut busy = Config::default();
        busy.repos.push(rule("me"));
        for n in 0..20 {
            let bot = account(&format!("b{n}"), "https://code.example", &format!("bot{n}"));
            let all = [accounts[0].clone(), bot.clone()];
            busy.set_orchestrator_account("https://code.example", Some(&bot), &all);
        }
        let kept = &busy.orchestrator_writers["https://code.example"];
        assert_eq!(kept.len(), WRITER_HISTORY);
        assert_eq!(kept.last().map(String::as_str), Some("bot19"));
    }

    #[test]
    fn the_token_owner_the_worker_and_the_earlier_workers_are_trusted() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://code.example", "gitoodo-worker"),
            account("bot2", "https://code.example", "gitoodo-worker-2"),
            account("foreign", "https://code.example", "some-agent"),
            account("other", "https://elsewhere.example", "carol"),
        ];
        let mut config = Config::default();
        config.repos.push(rule("me"));
        // Without a worker account only the token owner.
        assert_eq!(auto_trusted(&config, &accounts, &accounts[0]), ["alice"]);
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        assert_eq!(
            auto_trusted(&config, &accounts, &accounts[0]),
            ["alice", "gitoodo-worker"]
        );
        // An older version stored the worker as trusted; another worker takes over: the stored
        // entry goes, the user's own entries stay, and the earlier worker stays trusted through the
        // write history (#916), not through `trusted_authors`.
        config.trusted_authors = vec!["gitoodo-worker".into(), "friend".into()];
        config.set_orchestrator_account("https://code.example", Some(&accounts[2]), &accounts);
        assert_eq!(
            auto_trusted(&config, &accounts, &accounts[0]),
            ["alice", "gitoodo-worker-2", "gitoodo-worker"]
        );
        assert_eq!(config.trusted_authors, ["friend"]);
        // A renamed worker (same account, new login after a token renewal) is read at use.
        let mut renamed = accounts.clone();
        renamed[2].login = "gitoodo-bot".into();
        assert_eq!(
            auto_trusted(&config, &renamed, &renamed[0]),
            ["alice", "gitoodo-bot", "gitoodo-worker", "gitoodo-worker-2"]
        );
        // An earlier worker whose account was removed from Gitoodo stays trusted: it wrote for
        // the user before.
        assert!(
            auto_trusted(&config, &accounts[..1], &accounts[0]).contains(&"gitoodo-worker".into())
        );
        // A connected account that never wrote for the repos, another host and a deleted account
        // are never trusted automatically.
        let trusted = auto_trusted(&config, &accounts, &accounts[0]);
        assert!(
            !trusted
                .iter()
                .any(|l| l == "some-agent" || l == "carol" || l == "Ghost")
        );
    }
}
