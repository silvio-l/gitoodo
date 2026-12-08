//! A session's `git push` authenticates as the orchestrator account of the forge host, not with
//! the login the machine's own credential helper (the keychain) holds for it
//! (`gitoodo_core::session_git`, `gitoodo git-credential`). Real `git credential fill` with the
//! session's environment and the built `gitoodo` as helper; the "keychain" is a helper in a
//! temporary global git configuration, the token comes from the service environment.
//!
//! Everything runs in temporary folders; nothing here touches an installed Gitoodo or the user's
//! keychain (`GITOODO_TEST_FAKE_KEYCHAIN`).

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::session_git;
use gitoodo_core::store::settings::{AccountConfig, Settings, save_settings};
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

const TOKEN: &str = "bot-token-value-1234";
const KEYCHAIN_LOGIN: &str = "keychain-login";

fn account(id: &str, base_url: &str, login: &str) -> AccountConfig {
    AccountConfig {
        id: id.into(),
        kind: ForgeKind::Gitea,
        label: id.into(),
        base_url: base_url.into(),
        login: login.into(),
    }
}

struct Machine {
    dir: tempfile::TempDir,
    config: Config,
    accounts: Vec<AccountConfig>,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        let accounts = vec![
            account("own", "http://forge.test:3300", "person"),
            account("bot", "http://forge.test:3300", "gitoodo-worker"),
        ];
        let mut config = Config::default();
        config.set_orchestrator_account("http://forge.test:3300", Some(&accounts[1]), &accounts);
        config.save(&config_dir).unwrap();
        let settings = Settings {
            accounts: accounts.clone(),
            ..Settings::default()
        };
        save_settings(&config_dir, &settings).unwrap();
        // The machine's own helper: answers every host, like a keychain with an old login.
        std::fs::write(
            dir.path().join("gitconfig"),
            format!(
                "[credential]\n\thelper = \"!f() {{ echo username={KEYCHAIN_LOGIN}; echo password=keychain-secret; }}; f\"\n"
            ),
        )
        .unwrap();
        Self {
            dir,
            config,
            accounts,
        }
    }

    fn session_env(&self) -> Vec<(String, String)> {
        session_git::session_env(
            &self.config,
            &self.accounts,
            Path::new(env!("CARGO_BIN_EXE_gitoodo")),
            |_| None,
        )
    }

    /// `git credential fill` for `host` with `env` on top of an isolated git configuration.
    fn fill(&self, host: &str, env: &[(String, String)]) -> String {
        let home = self.dir.path();
        let mut command = Command::new("git");
        command
            .args(["credential", "fill"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GITOODO_CONFIG_DIR", home.join("config"))
            .env("GITOODO_STATE_DIR", home.join("state"))
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env(gitoodo_core::secrets::service_token_env("bot"), TOKEN)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!("protocol=http\nhost={host}\npath=o/r.git\n\n").as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

#[test]
fn a_session_pushes_as_the_orchestrator_account_and_other_hosts_keep_the_keychain() {
    let machine = Machine::new();
    let env = machine.session_env();
    assert!(!env.is_empty());
    assert!(
        env.iter()
            .all(|(k, v)| !k.contains(TOKEN) && !v.contains(TOKEN)),
        "the token never travels in the environment: {env:?}"
    );

    // Without the session's configuration the keychain's login answers (the reported bug).
    let before = machine.fill("forge.test:3300", &[]);
    assert!(
        before.contains(&format!("username={KEYCHAIN_LOGIN}")),
        "{before}"
    );

    let ours = machine.fill("forge.test:3300", &env);
    assert!(ours.contains("username=gitoodo-worker\n"), "{ours}");
    assert!(ours.contains(&format!("password={TOKEN}\n")), "{ours}");
    assert!(!ours.contains(KEYCHAIN_LOGIN), "{ours}");

    // Another host, or the same host on another port, keeps the machine's own helper.
    for other in ["other.test:3300", "forge.test"] {
        let answer = machine.fill(other, &env);
        assert!(
            answer.contains(&format!("username={KEYCHAIN_LOGIN}")),
            "{other}: {answer}"
        );
        assert!(!answer.contains(TOKEN), "{other}: {answer}");
    }
}

#[test]
fn without_an_orchestrator_account_the_session_environment_stays_empty() {
    let machine = Machine::new();
    let env = session_git::session_env(
        &Config::default(),
        &machine.accounts,
        Path::new(env!("CARGO_BIN_EXE_gitoodo")),
        |_| None,
    );
    assert!(env.is_empty());
}

#[test]
fn the_helper_answers_nothing_for_another_host_or_action() {
    let machine = Machine::new();
    let home = machine.dir.path();
    for (action, request) in [
        ("get", "protocol=http\nhost=other.test:3300\n\n"),
        ("get", "protocol=https\nhost=forge.test:3300\n\n"),
        ("store", "protocol=http\nhost=forge.test:3300\n\n"),
        ("erase", "protocol=http\nhost=forge.test:3300\n\n"),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
            .args(["git-credential", action])
            .env("GITOODO_CONFIG_DIR", home.join("config"))
            .env("GITOODO_STATE_DIR", home.join("state"))
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env(gitoodo_core::secrets::service_token_env("bot"), TOKEN)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{action}");
        assert!(output.stdout.is_empty(), "{action} {request:?}");
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains(TOKEN),
            "{action}"
        );
    }
}
