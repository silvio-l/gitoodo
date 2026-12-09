//! Test access build (`--features test-access`, issue #188): lets a worker drive the app without
//! a human. Compiled only into that build; release and store builds contain none of it.
//!
//! - **Window mode**: a regular, decorated window that is visible at start and never dismissed on
//!   blur; the app is a normal Dock app, so it appears in the accessibility API.
//! - **Test account**: a fixture forge and an in-memory token store replace the real keychain and
//!   network. No real token is read, stored or needed.
//! - **Notifications**: the permission reads as granted and posts are logged as
//!   `test_notification` instead of reaching the system.
//! - **Showcase** (`GITOODO_TEST_FIXTURE_LANG=de|en`): realistic data in the page language for the
//!   landing page shots instead of the plain fixture ([`crate::test_showcase`]).
//!
//! How to use it: `docs/test-access.md`.

use crate::accounts::{Accounts, AdapterFactory};
use crate::commands::AppState;
use crate::error::CmdError;
use crate::skill;
use crate::test_showcase::{self, Showcase};
use async_trait::async_trait;
use gitoodo_core::forge::maintenance::{ManagedIssue, Milestone, RepoLabel};
use gitoodo_core::forge::release::{
    ForgeRelease, MilestoneEdit, MilestoneSpec, NewRelease, NewTag, ReleasePull, TagRef,
};
use gitoodo_core::forge::repo_delete::{
    Confirmation, DeleteCheck, DeleteOutcome, delete_scope, restore_of,
};
use gitoodo_core::forge::settings::{BranchRules, RepoSettings};
use gitoodo_core::forge::{ForgeAdapter, ForgeError};
use gitoodo_core::metrics::IssueTimes;
use gitoodo_core::metrics::loops::ThreadHead;
use gitoodo_core::model::{
    ChecksState, Comment, FailedCheck, ForgeKind, Issue, IssueKind, IssueQuery, LabelCount,
    MergeMethod, MergeOptions, Mergeable, PullStatus, Repo, User,
};
use gitoodo_core::orchestration::read_model::ReadModel;
use gitoodo_core::orchestration::trust::Permission;
use gitoodo_core::secrets::{
    MemoryStore, SecretStore as _, ServiceEnvStore, Token, service_token_env,
};
use gitoodo_core::store::AccountConfig;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use time::{Duration, OffsetDateTime};

/// Login of the fixture user; the fixture questions are addressed to it.
pub const FIXTURE_LOGIN: &str = "tester";
/// Folder inside the test config dir that stands in for the home folder (skill install, #220).
pub const FIXTURE_HOME: &str = "fixture-home";
const FIXTURE_URL: &str = "http://fixture.test";
const FIXTURE_REPO: &str = "fixture/demo";
/// The commit every showcase branch stands on; tags and releases go on it (#1139).
const SHOWCASE_HEAD: &str = "5c8d12896a960f6d478327cc3a846f2384d7a1ea";
/// Not a secret: it only satisfies the "token is not empty" check of the account form.
const FIXTURE_TOKEN: &str = "fixture-token";

/// Fixed id of the fixture account, so per-account state (folded groups, filters) survives a
/// restart of the test build like it does for a real account.
pub const FIXTURE_ACCOUNT_ID: &str = "acc-fixture";

/// Account state with an in-memory token store and the fixture forge. The store starts with the
/// fixture token under [`FIXTURE_ACCOUNT_ID`]. A token handed in through the launch environment
/// (`GITOODO_TOKEN_<ID>`, as for a headless service) is read too, so an account of the test config
/// reaches its real forge for a check the fixture cannot show (a real test repository, #919). The
/// keychain is never read or written: the store behind the environment is in memory.
pub fn accounts() -> Accounts {
    let forge = fixture_forge().clone();
    let factory: AdapterFactory = Arc::new(move |kind, base_url, token| {
        if fixture_url(base_url) {
            Ok(Box::new(forge.clone()) as Box<dyn ForgeAdapter>)
        } else {
            gitoodo_core::forge::adapter_for(kind, base_url, token)
        }
    });
    let store = ServiceEnvStore::new(MemoryStore::new());
    if let Err(err) = store.set(FIXTURE_ACCOUNT_ID, &Token::new(FIXTURE_TOKEN)) {
        tracing::error!(event = "test_token_failed", error = %err, "storing the fixture token failed");
    }
    Accounts::new(Arc::new(store), factory)
}

/// The one fixture forge of this run, shared by the account adapters and the repo deleter, so a
/// repo deleted through the dialog drops out of the account's repo list.
fn fixture_forge() -> &'static FixtureForge {
    static FORGE: OnceLock<FixtureForge> = OnceLock::new();
    FORGE.get_or_init(FixtureForge::new)
}

/// Where the test build sends a repository delete (#1178): the fixture forge in memory for the
/// fixture account, `None` (the real deleter) only for a forge on this machine, and a refusal for
/// every other host, so neither the rights check nor the delete leaves the machine.
///
/// # Errors
/// The account's forge is neither the fixture nor on this machine.
pub fn repo_deleter(kind: ForgeKind, base_url: &str) -> Result<Option<FixtureDeleter>, CmdError> {
    if fixture_url(base_url) {
        return Ok(Some(FixtureDeleter {
            forge: fixture_forge().clone(),
            kind,
        }));
    }
    if local_url(base_url) {
        return Ok(None);
    }
    tracing::warn!(
        event = "test_delete_refused",
        "the test build deletes repositories only on the fixture forge or a local forge"
    );
    Err(CmdError::ForgeFailure(
        "the test build deletes repositories only on the fixture forge or a forge on localhost"
            .into(),
    ))
}

/// Whether `base_url` points at this machine (`localhost`, `127.0.0.1`, `::1`).
fn local_url(base_url: &str) -> bool {
    url::Url::parse(base_url).is_ok_and(|url| match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    })
}

/// Deletes repositories of the fixture forge in memory; nothing goes over the network.
pub struct FixtureDeleter {
    forge: FixtureForge,
    kind: ForgeKind,
}

impl FixtureDeleter {
    /// The fixture user may delete every fixture repo; a repo it does not list is not found.
    ///
    /// # Errors
    /// Never; the signature matches the real deleter's.
    #[expect(clippy::unused_async, reason = "same signature as the real deleter")]
    pub async fn check(&self, full_name: &str) -> Result<DeleteCheck, ForgeError> {
        let login = login().to_owned();
        let in_org = full_name
            .split_once('/')
            .is_some_and(|(owner, _)| !owner.eq_ignore_ascii_case(&login));
        Ok(DeleteCheck {
            full_name: full_name.to_owned(),
            login,
            missing: Vec::new(),
            scope_unknown: false,
            scope: delete_scope(self.kind, in_org),
            restore: restore_of(self.kind),
            not_found: !self.forge.has_repo(full_name),
        })
    }

    /// Takes `full_name` out of the fixture state when `confirmation` covers it.
    #[expect(clippy::unused_async, reason = "same signature as the real deleter")]
    pub async fn delete(
        &self,
        full_name: &str,
        confirmation: Option<&Confirmation>,
    ) -> DeleteOutcome {
        if !confirmation.is_some_and(|c| c.covers(full_name)) {
            return DeleteOutcome::NotConfirmed;
        }
        if !self.forge.has_repo(full_name) {
            return DeleteOutcome::NotFound;
        }
        self.forge
            .deleted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(full_name.to_owned());
        DeleteOutcome::Deleted { pending: false }
    }
}

/// Whether `base_url` is the fixture forge's (plain fixture or showcase).
fn fixture_url(base_url: &str) -> bool {
    base_url == FIXTURE_URL || test_showcase::current().is_some_and(|s| s.base_url() == base_url)
}

/// Whether the account `id` keeps its place in the test config: only with a token handed in
/// through the launch environment (`env` reads a variable), and never beside the showcase.
fn keeps_real(id: &str, showcase: bool, env: impl Fn(&str) -> Option<String>) -> bool {
    !showcase
        && id != FIXTURE_ACCOUNT_ID
        && env(&service_token_env(id)).is_some_and(|token| !token.trim().is_empty())
}

/// Leaves the fixture account under its fixed id, plus the accounts whose token the launch
/// environment hands in ([`accounts`]). The test config dir persists but the in-memory token
/// store does not, so other accounts of an earlier run would have no token.
pub fn seed(accounts: &Accounts, state: &AppState) {
    let showcase = test_showcase::current().is_some();
    for old in Accounts::list(state) {
        if old.id == FIXTURE_ACCOUNT_ID || keeps_real(&old.id, showcase, |k| std::env::var(k).ok())
        {
            continue;
        }
        if let Err(err) = accounts.remove(state, &old.id) {
            tracing::warn!(event = "test_account_reset_failed", error = %err, "removal failed");
        }
    }
    match state.update(|settings| {
        settings.accounts.retain(|a| a.id != FIXTURE_ACCOUNT_ID);
        settings.accounts.insert(0, fixture_account());
        Ok(())
    }) {
        Ok(()) => tracing::info!(event = "test_account_seeded", "fixture account ready"),
        Err(err) => tracing::error!(event = "test_account_failed", error = %err, "seeding failed"),
    }
    seed_orchestration(state);
    seed_promises();
}

/// With `GITOODO_TEST_PROMISES=1` (#2349) the showcase repos keep [`PROMISES`]; the first promise
/// was last green on the head, the second on [`PROMISES_OLD`] (its paths changed since, see
/// `changed_files`), the third never. Only the test state dir is written.
fn seed_promises() {
    use gitoodo_core::promises::{CheckRun, Outcome, Report, store};
    let (Some(show), true) = (test_showcase::current(), promises_on()) else {
        return;
    };
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let read = gitoodo_core::promises::parse(PROMISES);
    let run = |i: usize| {
        read.promises.get(i).map(|p| CheckRun {
            promise: p.text.clone(),
            command: p.check.clone(),
            outcome: Outcome::Passed,
            code: Some(0),
        })
    };
    for repo in show.repos() {
        let key = store::key(FIXTURE_ACCOUNT_ID, &repo.full_name);
        for (pull, commit, i) in [(41, PROMISES_OLD, 1), (57, SHOWCASE_HEAD, 0)] {
            let report = Report {
                commit: commit.to_owned(),
                runs: run(i).into_iter().collect(),
            };
            store::record(&state_dir, &key, pull, &report, 0);
        }
    }
}

fn promises_on() -> bool {
    std::env::var("GITOODO_TEST_PROMISES").is_ok_and(|v| v == "1")
}

/// The showcase repos' `.gitoodo/promises.md` (#2349), with `GITOODO_TEST_PROMISES=1`.
const PROMISES: &str = "# Promises\n\n- merge: hold\n\n\
     ## Access tokens never reach the logs, error texts or the frontend.\n\n\
     - check: make test-secrets\n- paths: src/secrets/**, src/logging.rs\n\n\
     ## Every payment is booked exactly once, also when the provider retries.\n\n\
     - check: make test-payments\n- paths: src/billing/**, migrations/*.sql\n\n\
     ## Every visible text exists in all six languages.\n\n\
     - check: npm test -- src/i18n\n- paths: src/i18n/**\n";

/// The commit the second showcase promise was last green on.
const PROMISES_OLD: &str = "9be04d27a1c5f3e8b6d2a4c7e1f0b9d8c3a2e5f4";

pub(crate) fn fixture_account() -> AccountConfig {
    let show = test_showcase::current();
    AccountConfig {
        id: FIXTURE_ACCOUNT_ID.into(),
        kind: ForgeKind::Gitea,
        label: show.map_or("Test account", Showcase::account_label).into(),
        base_url: show.map_or(FIXTURE_URL, Showcase::base_url).into(),
        login: login().into(),
    }
}

/// Login of the fixture user: [`FIXTURE_LOGIN`], or the showcase user.
pub fn login() -> &'static str {
    test_showcase::current().map_or(FIXTURE_LOGIN, Showcase::login)
}

/// The showcase repos are orchestrated (active) on `main`, so board, workers, chat and the
/// readiness checklist have something to show. Only the test config dir is written.
fn seed_orchestration(state: &AppState) {
    use gitoodo_core::orchestration::config::Config;
    let Some(show) = test_showcase::current() else {
        return;
    };
    let result = Config::load(state.dir()).and_then(|mut config| {
        config.repos = show
            .repos()
            .iter()
            .filter_map(|repo| {
                serde_json::from_value(serde_json::json!({
                    "account_id": FIXTURE_ACCOUNT_ID,
                    "full_name": repo.full_name,
                    "state": "active",
                    "releases": true
                }))
                .ok()
            })
            .collect();
        "main".clone_into(&mut config.dispatch.base_branch);
        config.dispatch.max_workers = 4;
        config.save(state.dir())
    });
    if let Err(err) = result {
        tracing::warn!(event = "test_showcase_seed_failed", error = %err, "orchestration not seeded");
    }
}

/// An empty home folder with `.claude/skills` inside, so the skill is not installed and the
/// skills folder panel has a fixture folder to start in. The real home is never touched.
pub fn reset_home(base: &Path) -> PathBuf {
    let home = base.join(FIXTURE_HOME);
    if let Err(err) = fs::remove_dir_all(&home) {
        if err.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(event = "test_home_reset_failed", error = %err, "reset failed");
        }
    }
    if let Err(err) = fs::create_dir_all(skill::default_skills_dir(&home)) {
        tracing::warn!(event = "test_home_failed", error = %err, "fixture home not created");
    }
    home
}

/// WebKit data store of an isolated test instance (#1191): the first 16 bytes of the config
/// folder's SHA-256, so the same folder finds its page storage again and another one never shares
/// it.
#[cfg(any(target_os = "macos", test))]
pub fn data_store_id(config_dir: &Path) -> [u8; 16] {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(config_dir.to_string_lossy().as_bytes());
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

/// What a notification would have shown and where its click leads (#939); goes to the log so a
/// worker can assert it.
pub fn record_notification(title: &str, body: &str, target: Option<&str>) {
    tracing::info!(
        event = "test_notification",
        title,
        body,
        target = target.unwrap_or(""),
        "notification (test build, not posted)"
    );
}

/// Extra wait before the readiness checklist answers (`GITOODO_TEST_READINESS_DELAY_MS`), so the
/// slow-forge state of the checklist can be seen in the real app (#337).
pub fn readiness_delay() -> std::time::Duration {
    let ms = std::env::var("GITOODO_TEST_READINESS_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    std::time::Duration::from_millis(ms)
}

/// Whether the readiness checklist fails as if the forge were unreachable
/// (`GITOODO_TEST_READINESS_FAIL=1`), for the real-app check of its error state (#337).
pub fn readiness_fails() -> bool {
    std::env::var("GITOODO_TEST_READINESS_FAIL").as_deref() == Ok("1")
}

/// Takes the one failure a `GITOODO_TEST_*=1` switch arms: true for the first call only, so a
/// retry succeeds. For the real-app checks of failure and retry paths (#1218).
fn fail_once(var: &str, armed: &AtomicBool) -> bool {
    std::env::var(var).as_deref() == Ok("1") && armed.swap(false, Ordering::Relaxed)
}

/// Whether this fixture write (a comment, closing a milestone) fails with a server error
/// (`GITOODO_TEST_WRITE_FAIL=1`): the first one does, every later one goes through, so a repeated
/// apply shows whether the first attempt wrote anything.
pub fn write_fails() -> bool {
    static ARMED: AtomicBool = AtomicBool::new(true);
    fail_once("GITOODO_TEST_WRITE_FAIL", &ARMED)
}

/// Whether this chat message fails to reach the scripted chat (`GITOODO_TEST_CHAT_SEND_FAIL=1`):
/// the first one does, later ones are answered.
pub fn chat_send_fails() -> bool {
    static ARMED: AtomicBool = AtomicBool::new(true);
    fail_once("GITOODO_TEST_CHAT_SEND_FAIL", &ARMED)
}

/// Pause between the events of a scripted chat turn (`GITOODO_TEST_CHAT_PAUSE_MS`, at most one
/// minute; default 250 ms), to watch a long turn in the real app.
pub fn chat_pause() -> std::time::Duration {
    let ms = std::env::var("GITOODO_TEST_CHAT_PAUSE_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(250, |ms| ms.min(60_000));
    std::time::Duration::from_millis(ms)
}

/// Hours the reminder clock runs ahead (`GITOODO_TEST_CLOCK_HOURS`) from the second reminder check
/// on. The first check arms the reminder at real time; after "sync now" the clock is ahead, so the
/// reminder falls due without waiting a day.
pub fn clock_shift() -> Duration {
    static CHECKS: AtomicUsize = AtomicUsize::new(0);
    if CHECKS.fetch_add(1, Ordering::Relaxed) == 0 {
        return Duration::ZERO;
    }
    let hours = std::env::var("GITOODO_TEST_CLOCK_HOURS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    Duration::hours(hours)
}

fn repo() -> Repo {
    Repo {
        full_name: FIXTURE_REPO.into(),
        owner: "fixture".into(),
        size_kb: None,
        forge_id: 1,
        html_url: format!("{FIXTURE_URL}/{FIXTURE_REPO}"),
    }
}

/// `YYYY-MM-DD` `days` from today (negative: in the past).
fn day_offset(days: i64) -> String {
    let date = (OffsetDateTime::now_utc() + Duration::days(days)).date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn issue(number: u64, title: &str, body: String, labels: &[&str]) -> Issue {
    Issue {
        repo: FIXTURE_REPO.into(),
        number,
        kind: IssueKind::Issue,
        title: title.into(),
        body,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        assignees: vec![FIXTURE_LOGIN.into()],
        author: "agent".into(),
        last_commenter: Some("agent".into()),
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::now_utc(),
        html_url: format!("{FIXTURE_URL}/{FIXTURE_REPO}/issues/{number}"),
    }
}

/// A question block with one yes/no question and the given deadline.
fn deadline_question(id: &str, deadline: &str) -> String {
    format!(
        "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n\
         @{FIXTURE_LOGIN} **Tester**\n\
         Fixture question whose deadline has passed.\n\
         Deadline: {deadline}\n\
         1. Still wanted? (yes/no)\n\
         \x20  Recommendation: no\n\
         <!-- /gitoodo:questions -->"
    )
}

fn fixture_issues(extra: u64) -> Vec<Issue> {
    let question = format!(
        "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n\
         @{FIXTURE_LOGIN} **Tester** (Antwort z. B. `1b` oder `1 yes`)\n\
         Fixture question of the test account.\n\
         Deadline: {}\n\
         1. Which channel?\n\
         \x20  a) stable – safe\n\
         \x20  b) beta – earlier\n\
         \x20  Recommendation: a\n\
         2. Ship it? (yes/no)\n\
         \x20  Recommendation: yes\n\
         <!-- /gitoodo:questions -->",
        day_offset(1)
    );
    let mut issues = vec![
        issue(
            1,
            "Choose the release channel",
            question,
            &["needs-human", "in-review"],
        ),
        issue(
            2,
            "A free-form question",
            "Plain text without a question block.".into(),
            &["needs-human"],
        ),
        // Deadline in the past: the list shows the overdue label (#73).
        issue(
            3,
            "An overdue question",
            deadline_question("q3", &day_offset(-2)),
            &["needs-human"],
        ),
    ];
    // Many open questions (#237): `GITOODO_TEST_EXTRA_QUESTIONS` free-form ones after the three.
    issues.extend((4..4 + extra.min(200)).map(|number| {
        issue(
            number,
            &format!("Extra question {number}"),
            "Plain text without a question block.".into(),
            &["needs-human"],
        )
    }));
    issues
}

/// Scale mode requires both positive inputs; incomplete/invalid input keeps the default fixture.
#[derive(Debug, Default, PartialEq, Eq)]
struct FixtureSize {
    extra: u64,
    scale: Option<(u64, u64)>,
}

impl FixtureSize {
    fn from_inputs(extra: Option<&str>, repos: Option<&str>, per_repo: Option<&str>) -> Self {
        let positive =
            |value: Option<&str>| value.and_then(|v| v.parse::<u64>().ok()).filter(|v| *v > 0);
        Self {
            extra: positive(extra).unwrap_or(0).min(200),
            scale: positive(repos)
                .zip(positive(per_repo))
                .map(|(repos, per_repo)| (repos.min(300), per_repo.min(20))),
        }
    }
}

/// Real adapter data for scale navigation; no frontend state or external account is involved.
fn scale_fixture(repos: u64, per_repo: u64) -> (Vec<Repo>, HashMap<String, Vec<Issue>>) {
    let (repositories, issues) = scale_rows(
        repos,
        per_repo,
        std::env::var("GITOODO_TEST_VARIED").as_deref() == Ok("1"),
    );
    if std::env::var("GITOODO_TEST_SIMILAR_NAMES").as_deref() == Ok("1") {
        similar_names(repositories, issues)
    } else {
        (repositories, issues)
    }
}

/// Owners of the similar-name fixture: one short, one long, one that reads like the first.
const SIMILAR_OWNERS: [&str; 3] = ["fixture", "fixture-platform-engineering", "fixture-archive"];

/// Long name stems of the similar-name fixture; they share their start, so a cut name hides the
/// part that tells them apart.
const SIMILAR_STEMS: [&str; 4] = [
    "customer-portal-backend-service",
    "customer-portal-backend-service-integration-tests",
    "customer-portal-frontend",
    "customer-portal-backend-service-legacy",
];

/// Clarity checks with many repos (#1165): repo `i` becomes `<owner>/<stem>-<nnn>` with the owner
/// cycling through [`SIMILAR_OWNERS`], so every name exists under three owners and names differ
/// only at their end. Issues keep their numbers and follow their repo.
fn similar_names(
    repos: Vec<Repo>,
    mut issues: HashMap<String, Vec<Issue>>,
) -> (Vec<Repo>, HashMap<String, Vec<Issue>>) {
    let mut renamed = HashMap::new();
    let repos = repos
        .into_iter()
        .enumerate()
        .map(|(index, mut repo)| {
            let owner = SIMILAR_OWNERS[index % SIMILAR_OWNERS.len()];
            let slot = index / SIMILAR_OWNERS.len();
            let stem = SIMILAR_STEMS[slot % SIMILAR_STEMS.len()];
            let full_name = format!("{owner}/{stem}-{:03}", slot + 1);
            let mut rows = issues.remove(&repo.full_name).unwrap_or_default();
            for row in &mut rows {
                row.title = row.title.replace(&repo.full_name, &full_name);
                row.html_url = format!("{FIXTURE_URL}/{full_name}/issues/{}", row.number);
                row.repo.clone_from(&full_name);
            }
            repo.html_url = format!("{FIXTURE_URL}/{full_name}");
            repo.owner = owner.into();
            repo.full_name.clone_from(&full_name);
            renamed.insert(full_name, rows);
            repo
        })
        .collect();
    (repos, renamed)
}

/// Standard status labels the varied fixture cycles through after its one waiting issue.
const VARIED_STATUSES: [&str; 4] = ["ready", "in-progress", "in-review", "blocked"];

/// `varied` (#337, comparing groups): repo `n` keeps `per_repo - n` issues (at least one) and only
/// its first issue waits for a human, so groups differ in state and count.
fn scale_rows(repos: u64, per_repo: u64, varied: bool) -> (Vec<Repo>, HashMap<String, Vec<Issue>>) {
    let templates = fixture_issues(0);
    let mut repositories = Vec::new();
    let mut issues = HashMap::new();
    let statuses = ["ready", "in-progress", "in-review", "blocked", "ready"];
    for index in 0..repos {
        let full_name = format!("fixture/scale-{:03}", index + 1);
        let repository = Repo {
            html_url: format!("{FIXTURE_URL}/{full_name}"),
            full_name: full_name.clone(),
            owner: "fixture".into(),
            size_kb: None,
            forge_id: index + 1,
        };
        let count = if varied {
            per_repo.saturating_sub(index).max(1)
        } else {
            per_repo
        };
        let rows = (0..count)
            .map(|offset| {
                let mut row = templates[offset as usize % templates.len()].clone();
                row.number = index * per_repo + offset + 1;
                row.repo.clone_from(&full_name);
                row.title = format!("{}: {}", repository.full_name, row.title);
                row.html_url = format!("{}/issues/{}", repository.html_url, row.number);
                row.labels = if varied && offset > 0 {
                    vec![VARIED_STATUSES[offset as usize % VARIED_STATUSES.len()].into()]
                } else {
                    vec![
                        "needs-human".into(),
                        statuses[offset as usize % statuses.len()].into(),
                    ]
                };
                row
            })
            .collect();
        issues.insert(full_name, rows);
        repositories.push(repository);
    }
    (repositories, issues)
}

/// Appended to every title with `GITOODO_TEST_LONG_TEXT=1`: prose that must wrap plus a token
/// without break opportunities.
const LONG_TITLE_SUFFIX: &str = " – please decide before the next release whether the configuration \
    migration keeps the legacy notification channels for every account \
    Donaudampfschifffahrtsgesellschaftskapitänsmützenabzeichenhersteller";

/// With `GITOODO_TEST_LONG_TEXT=1` the showcase's board, sessions and release issues take the
/// long titles too (#1161); otherwise the model stays as it is.
pub fn long_model_titles(mut model: ReadModel) -> ReadModel {
    if std::env::var("GITOODO_TEST_LONG_TEXT").as_deref() == Ok("1") {
        lengthen_model_titles(&mut model);
    }
    model
}

fn lengthen_model_titles(model: &mut ReadModel) {
    for issue in model.repos.iter_mut().flat_map(|r| r.issues.iter_mut()) {
        issue.title.push_str(LONG_TITLE_SUFFIX);
    }
}

/// A forge that lives in memory: seeded repos and issues, comments kept until the app exits.
#[derive(Clone)]
struct FixtureForge {
    repos: Arc<Vec<Repo>>,
    issues: Arc<HashMap<String, Vec<Issue>>>,
    /// Seeded numbers are globally unique; every access first validates repo and issue kind.
    comments: Arc<Mutex<Vec<(u64, Comment)>>>,
    /// Numbers closed through the app; they drop out of every list until the app exits.
    closed: Arc<Mutex<Vec<u64>>>,
    /// Labels changed through the app (issue number to its labels), until the app exits.
    labels: Arc<Mutex<HashMap<u64, Vec<String>>>>,
    /// Pull request labels changed through the app (the care controls, #2378), by repo and number.
    pull_labels: Arc<Mutex<HashMap<(String, u64), Vec<String>>>>,
    /// Repos deleted through the removal dialog; they drop out until the app exits.
    deleted: Arc<Mutex<Vec<String>>>,
    /// The showcase data, when `GITOODO_TEST_FIXTURE_LANG` switched it on.
    showcase: Option<&'static Showcase>,
}

impl FixtureForge {
    fn new() -> Self {
        // The showcase takes long titles too (#1161): its board, questions and release carry
        // data in every view, which the default fixture without a dispatcher does not.
        let forge = match test_showcase::current() {
            Some(show) => Self::showcase(show),
            None => Self::with_size(FixtureSize::from_inputs(
                std::env::var("GITOODO_TEST_EXTRA_QUESTIONS")
                    .ok()
                    .as_deref(),
                std::env::var("GITOODO_TEST_REPOS").ok().as_deref(),
                std::env::var("GITOODO_TEST_ISSUES_PER_REPO")
                    .ok()
                    .as_deref(),
            )),
        };
        if std::env::var("GITOODO_TEST_LONG_TEXT").as_deref() == Ok("1") {
            forge.with_long_titles()
        } else {
            forge
        }
    }

    /// Long-string layout checks (#337): every title gains a long sentence and one unbroken word,
    /// so clipping, wrapping and ellipses show at the minimum window size.
    fn with_long_titles(self) -> Self {
        let issues = self
            .issues
            .iter()
            .map(|(repo, rows)| {
                let rows = rows
                    .iter()
                    .map(|row| {
                        let mut row = row.clone();
                        row.title = format!("{}{LONG_TITLE_SUFFIX}", row.title);
                        row
                    })
                    .collect();
                (repo.clone(), rows)
            })
            .collect();
        Self {
            issues: Arc::new(issues),
            ..self
        }
    }

    fn with_size(size: FixtureSize) -> Self {
        let (repos, issues) = match size.scale {
            Some((repos, per_repo)) => scale_fixture(repos, per_repo),
            None => (
                vec![repo()],
                HashMap::from([(FIXTURE_REPO.into(), fixture_issues(size.extra))]),
            ),
        };
        Self {
            repos: Arc::new(repos),
            issues: Arc::new(issues),
            comments: Arc::new(Mutex::new(Vec::new())),
            closed: Arc::new(Mutex::new(Vec::new())),
            labels: Arc::new(Mutex::new(HashMap::new())),
            pull_labels: Arc::new(Mutex::new(HashMap::new())),
            deleted: Arc::new(Mutex::new(Vec::new())),
            showcase: None,
        }
    }

    /// The showcase repos and their open issues (`GITOODO_TEST_FIXTURE_LANG`).
    fn showcase(show: &'static Showcase) -> Self {
        let repos = show.repos();
        let issues = repos
            .iter()
            .map(|r| r.full_name.clone())
            .zip(show.issues())
            .collect();
        Self {
            repos: Arc::new(repos),
            issues: Arc::new(issues),
            comments: Arc::new(Mutex::new(show.notes())),
            showcase: Some(show),
            ..Self::with_size(FixtureSize::default())
        }
    }

    /// The showcase and the index of `repo` among its repos.
    fn showcase_repo(&self, repo: &Repo) -> Option<(&'static Showcase, usize)> {
        let show = self.showcase?;
        let index = self
            .repos
            .iter()
            .position(|r| r.full_name == repo.full_name)?;
        Some((show, index))
    }

    /// Seeded comments of a showcase thread of last week (weekly review).
    fn thread_comments(&self, repo: &Repo, number: u64) -> Option<Vec<Comment>> {
        let (show, index) = self.showcase_repo(repo)?;
        show.threads(index)
            .into_iter()
            .find(|(head, _)| head.number == number)
            .map(|(_, comments)| comments)
    }

    /// `issue` with the labels changed through the app.
    fn edited(&self, mut issue: Issue) -> Issue {
        if let Some(labels) = self
            .labels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&issue.number)
        {
            issue.labels.clone_from(labels);
        }
        issue
    }

    fn edit_labels(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        edit: impl FnOnce(&mut Vec<String>),
    ) -> Result<(), ForgeError> {
        if kind == IssueKind::Pull {
            let current = self.find_pull(repo, number)?.labels;
            let mut labels = self
                .pull_labels
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            edit(
                labels
                    .entry((repo.full_name.clone(), number))
                    .or_insert(current),
            );
            return Ok(());
        }
        let current = self.find_issue(repo, number, kind)?.labels.clone();
        let mut labels = self.labels.lock().unwrap_or_else(PoisonError::into_inner);
        edit(labels.entry(number).or_insert(current));
        Ok(())
    }

    /// The release plan of a showcase repository (#1552, #1540).
    fn release_plan(
        &self,
        repo: &Repo,
    ) -> Result<std::sync::MutexGuard<'static, test_showcase::Plan>, ForgeError> {
        let (show, index) = self.require_showcase(repo)?;
        show.plan(index).ok_or(ForgeError::NotFound)
    }

    /// The showcase index of `repo`, or the trait's "not supported" for the plain fixture.
    fn require_showcase(&self, repo: &Repo) -> Result<(&'static Showcase, usize), ForgeError> {
        self.showcase_repo(repo).ok_or_else(unsupported)
    }

    fn is_deleted(&self, full_name: &str) -> bool {
        self.deleted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|d| d == full_name)
    }

    /// Whether the fixture lists `full_name` (seeded and not deleted).
    fn has_repo(&self, full_name: &str) -> bool {
        self.repos.iter().any(|r| r.full_name == full_name) && !self.is_deleted(full_name)
    }

    fn repo_issues(&self, repo: &Repo) -> Result<&[Issue], ForgeError> {
        if self.is_deleted(&repo.full_name) {
            return Err(ForgeError::NotFound);
        }
        self.issues
            .get(&repo.full_name)
            .map(Vec::as_slice)
            .ok_or(ForgeError::NotFound)
    }

    fn find_issue(&self, repo: &Repo, number: u64, kind: IssueKind) -> Result<&Issue, ForgeError> {
        self.repo_issues(repo)?
            .iter()
            .find(|i| i.number == number && i.kind == kind)
            .ok_or(ForgeError::NotFound)
    }

    /// The open pull requests of `repo` with the labels changed through the app.
    fn pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        let mut pulls = if let Some((show, index)) = self.showcase_repo(repo) {
            show.pulls(index)
        } else {
            let first = self
                .repo_issues(repo)?
                .first()
                .ok_or(ForgeError::NotFound)?;
            fixture_pulls(repo, first.number)
        };
        let changed = self
            .pull_labels
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for pull in &mut pulls {
            if let Some(labels) = changed.get(&(repo.full_name.clone(), pull.number)) {
                pull.labels.clone_from(labels);
            }
        }
        Ok(pulls)
    }

    fn find_pull(&self, repo: &Repo, number: u64) -> Result<PullStatus, ForgeError> {
        self.pulls(repo)?
            .into_iter()
            .find(|p| p.number == number)
            .ok_or(ForgeError::NotFound)
    }

    /// An open pull request read as an item, for the item view.
    fn pull_item(&self, repo: &Repo, number: u64) -> Result<Issue, ForgeError> {
        let pull = self.find_pull(repo, number)?;
        Ok(Issue {
            repo: repo.full_name.clone(),
            number,
            kind: IssueKind::Pull,
            title: pull.title,
            body: pull.body,
            labels: pull.labels,
            assignees: Vec::new(),
            author: pull.author,
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: pull.updated_at.unwrap_or_else(OffsetDateTime::now_utc),
            html_url: pull.html_url,
        })
    }

    /// The fixture issues in this repo that are still open.
    fn open_issues(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        let closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .repo_issues(repo)?
            .iter()
            .filter(|i| !closed.contains(&i.number))
            .cloned()
            .map(|i| self.edited(i))
            .collect())
    }
}

fn context_files_on() -> bool {
    std::env::var("GITOODO_TEST_CONTEXT_FILES").is_ok_and(|v| v == "1")
}

fn no_file_access() -> ForgeError {
    ForgeError::Rejected {
        status: 501,
        message: "not supported by this adapter".to_owned(),
    }
}

/// Invented context files of every showcase repo (#2241).
const CONTEXT_FILES: &[(&str, &str)] = &[
    (
        "CLAUDE.md",
        "# Project rules\n\n## Build\n\n- Build with `make` from the repository root.\n- Run \
         `make check` before every pull request; it runs the linters and the unit tests.\n- The \
         integration tests need the local database: `make db` starts it.\n\n## Style\n\n- \
         Keep functions short and name them after what they return.\n- Write commit messages \
         in English, in the imperative.\n\n## Security\n\n- Never commit credentials; the \
         deploy key is in the team vault, entry `deploy`.\n",
    ),
    (
        "AGENTS.md",
        "# Agents\n\n- Read CLAUDE.md first.\n- Ask before changing the database schema.\n",
    ),
];

#[async_trait]
impl ForgeAdapter for FixtureForge {
    async fn current_user(&self) -> Result<User, ForgeError> {
        Ok(User {
            login: login().into(),
            display_name: Some(
                self.showcase
                    .map_or_else(|| "Tester".to_owned(), Showcase::display_name),
            ),
            avatar_url: None,
        })
    }

    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(Vec::new())
    }

    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        Ok(self
            .repos
            .iter()
            .filter(|r| !self.is_deleted(&r.full_name))
            .cloned()
            .collect())
    }

    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        let open = self.open_issues(repo)?;
        let comments = self.comments.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(open
            .into_iter()
            .filter(|i| query.labels.iter().all(|l| i.labels.contains(l)))
            .filter(|i| {
                query
                    .assignee
                    .as_ref()
                    .is_none_or(|a| i.assignees.contains(a))
            })
            .filter(|i| query.kind.is_none_or(|k| k == i.kind))
            .map(|mut i| {
                let own: Vec<_> = comments.iter().filter(|(n, _)| *n == i.number).collect();
                i.comments = u32::try_from(own.len()).unwrap_or(u32::MAX);
                if let Some((_, last)) = own.last() {
                    i.last_commenter = Some(last.author.clone());
                }
                i
            })
            .collect())
    }

    async fn get_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Issue, ForgeError> {
        if kind == IssueKind::Pull && self.find_issue(repo, number, kind).is_err() {
            return self.pull_item(repo, number);
        }
        let mut issue = self.edited(self.find_issue(repo, number, kind)?.clone());
        issue.open = !self
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&number);
        let comments = self.list_comments(repo, number, kind).await?;
        issue.comments = u32::try_from(comments.len()).unwrap_or(u32::MAX);
        if let Some(last) = comments.last() {
            issue.last_commenter = Some(last.author.clone());
        }
        Ok(issue)
    }

    async fn list_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        if let Some(seeded) = self.thread_comments(repo, number) {
            return Ok(seeded);
        }
        if kind == IssueKind::Pull && self.find_issue(repo, number, kind).is_err() {
            // An open pull request of the fixture has no comments.
            self.find_pull(repo, number)?;
            return Ok(Vec::new());
        }
        self.find_issue(repo, number, kind)?;
        let comments = self.comments.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(comments
            .iter()
            .filter(|(n, _)| *n == number)
            .map(|(_, c)| c.clone())
            .collect())
    }

    async fn post_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        let issue = self.find_issue(repo, number, kind)?;
        if write_fails() {
            return Err(ForgeError::server(502));
        }
        let mut comments = self.comments.lock().unwrap_or_else(PoisonError::into_inner);
        let id = u64::try_from(comments.len()).unwrap_or(0) + 1;
        let comment = Comment {
            id,
            author: login().into(),
            body: body.into(),
            created_at: OffsetDateTime::now_utc(),
            html_url: format!("{}#comment-{id}", issue.html_url),
        };
        comments.push((number, comment.clone()));
        Ok(comment)
    }

    async fn close_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        self.find_issue(repo, number, kind)?;
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(number);
        Ok(())
    }

    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError> {
        let issues = self.open_issues(repo)?;
        Ok(labels
            .iter()
            .map(|label| LabelCount {
                label: label.clone(),
                open: u32::try_from(issues.iter().filter(|i| i.labels.contains(label)).count())
                    .unwrap_or(0),
                url: format!("{}/issues?labels={label}", repo.html_url),
            })
            .collect())
    }

    /// Two open pull requests so the dashboard pull section has rows (#337).
    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        self.pulls(repo)
    }

    async fn add_labels(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        self.edit_labels(repo, number, kind, |set| {
            for label in labels {
                if !set.contains(label) {
                    set.push(label.clone());
                }
            }
        })
    }

    async fn remove_label(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        self.edit_labels(repo, number, kind, |set| set.retain(|l| l != label))
    }

    /// Last week's closed issues, merged pulls and answered questions (weekly review).
    async fn recent_threads(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
    ) -> Result<Vec<ThreadHead>, ForgeError> {
        let (show, index) = self.require_showcase(repo)?;
        Ok(show
            .threads(index)
            .into_iter()
            .map(|(head, _)| head)
            .filter(|head| head.closed_at.is_some_and(|c| c >= since))
            .collect())
    }

    /// Eight weeks of closed issues for the overview's throughput chart.
    async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
    ) -> Result<Vec<IssueTimes>, ForgeError> {
        let (show, index) = self.require_showcase(repo)?;
        Ok(show
            .closed_times(index)
            .into_iter()
            .filter(|t| t.closed_at.is_some_and(|c| c >= since))
            .collect())
    }

    /// The showcase team has write access (in the plain fixture the test user); everybody else
    /// is unknown (untrusted).
    async fn user_permission(&self, repo: &Repo, login: &str) -> Result<Permission, ForgeError> {
        let Some((show, _)) = self.showcase_repo(repo) else {
            if !self.has_repo(&repo.full_name) {
                return Err(ForgeError::NotFound);
            }
            return Ok(if login == FIXTURE_LOGIN {
                Permission::Write
            } else {
                Permission::Unknown
            });
        };
        Ok(if show.trusted(login) {
            Permission::Write
        } else {
            Permission::Unknown
        })
    }

    /// A well kept repo with one open point: branches stay after a merge.
    async fn repo_settings(&self, repo: &Repo) -> Result<RepoSettings, ForgeError> {
        self.require_showcase(repo)?;
        Ok(RepoSettings {
            default_branch: Some("main".into()),
            ssh_clone_url: None,
            delete_branch_after_merge: Some(false),
            can_admin: Some(true),
            can_manage_labels: Some(true),
            required_checks_project_wide: None,
            ci_enabled: Some(true),
            custom_ci_config: false,
        })
    }

    async fn branch_rules(&self, repo: &Repo, branch: &str) -> Result<BranchRules, ForgeError> {
        self.require_showcase(repo)?;
        Ok(BranchRules {
            protected: branch == "main",
            required_checks: Some(branch == "main"),
            ..BranchRules::default()
        })
    }

    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        self.require_showcase(repo)?;
        Ok(MergeOptions {
            methods: vec![MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase],
            auto_merge: true,
            linear: false,
        })
    }

    /// The release milestones of the showcase (#1552), as the release dialogs left them.
    async fn milestones(&self, repo: &Repo) -> Result<Vec<Milestone>, ForgeError> {
        Ok(self.release_plan(repo)?.milestones.clone())
    }

    /// Open issues and the merged ones of the next release, each with its milestone.
    async fn managed_issues(&self, repo: &Repo) -> Result<Vec<ManagedIssue>, ForgeError> {
        let (show, index) = self.require_showcase(repo)?;
        let mut issues = self.open_issues(repo)?;
        issues.extend(show.merged_issues(index));
        let plan = self.release_plan(repo)?.clone();
        Ok(issues
            .into_iter()
            .map(|issue| {
                let milestone = plan.milestone_of(issue.number);
                ManagedIssue {
                    milestone: milestone.map(|m| m.id),
                    milestone_title: milestone.map(|m| m.title.clone()),
                    created_at: issue.updated_at,
                    closed_at: (!issue.open).then_some(issue.updated_at),
                    issue_type: None,
                    issue,
                }
            })
            .collect())
    }

    async fn milestone_issues(
        &self,
        repo: &Repo,
        milestone: &Milestone,
    ) -> Result<Vec<ManagedIssue>, ForgeError> {
        let issues = self.managed_issues(repo).await?;
        Ok(issues
            .into_iter()
            .filter(|i| i.milestone == Some(milestone.id))
            .collect())
    }

    async fn set_milestone(
        &self,
        repo: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        let mut plan = self.release_plan(repo)?;
        match milestone {
            Some(id) if plan.milestones.iter().any(|m| m.id == id) => {
                plan.member.insert(number, id);
            }
            Some(_) => return Err(ForgeError::NotFound),
            None => {
                plan.member.remove(&number);
            }
        }
        Ok(())
    }

    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        self.release_plan(repo)?.create(title, "", None);
        Ok(())
    }

    async fn create_milestone_with(
        &self,
        repo: &Repo,
        spec: &MilestoneSpec,
    ) -> Result<Milestone, ForgeError> {
        Ok(self
            .release_plan(repo)?
            .create(&spec.title, &spec.description, spec.due.clone()))
    }

    async fn edit_milestone(
        &self,
        repo: &Repo,
        milestone: &Milestone,
        edit: &MilestoneEdit,
    ) -> Result<Milestone, ForgeError> {
        let mut plan = self.release_plan(repo)?;
        let found = plan
            .milestones
            .iter_mut()
            .find(|m| m.id == milestone.id)
            .ok_or(ForgeError::NotFound)?;
        if let Some(title) = &edit.title {
            found.title.clone_from(title);
        }
        if let Some(description) = &edit.description {
            found.description.clone_from(description);
        }
        if edit.clear_due {
            found.due = None;
        } else if let Some(due) = &edit.due {
            found.due = Some(due.clone());
        }
        if let Some(open) = edit.open {
            found.open = open;
        }
        Ok(found.clone())
    }

    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        if write_fails() {
            return Err(ForgeError::server(502));
        }
        let mut plan = self.release_plan(repo)?;
        let found = plan
            .milestones
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or(ForgeError::NotFound)?;
        found.open = false;
        Ok(())
    }

    async fn delete_milestone(&self, repo: &Repo, milestone: &Milestone) -> Result<(), ForgeError> {
        self.release_plan(repo)?.delete(milestone.id);
        Ok(())
    }

    /// The showcase starts with one earlier tag per planning repository and no forge releases;
    /// completing a release adds them (#1139), so a whole release runs in the test app from
    /// planning to the tag.
    async fn tag(&self, repo: &Repo, name: &str) -> Result<Option<TagRef>, ForgeError> {
        let plan = self.release_plan(repo)?;
        Ok(plan.tags.iter().find(|t| t.name == name).cloned())
    }

    async fn tag_names(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        let plan = self.release_plan(repo)?;
        Ok(plan.tags.iter().map(|t| t.name.clone()).collect())
    }

    async fn create_tag(&self, repo: &Repo, new: &NewTag) -> Result<TagRef, ForgeError> {
        if write_fails() {
            return Err(ForgeError::server(502));
        }
        let mut plan = self.release_plan(repo)?;
        if let Some(found) = plan.tags.iter().find(|t| t.name == new.name) {
            return Ok(found.clone());
        }
        let tag = TagRef {
            name: new.name.clone(),
            commit: new.commit.clone(),
        };
        plan.tags.push(tag.clone());
        Ok(tag)
    }

    async fn tag_date(&self, repo: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        let _ = name;
        self.release_plan(repo)?;
        Ok(None)
    }

    async fn release_by_tag(
        &self,
        repo: &Repo,
        tag: &str,
    ) -> Result<Option<ForgeRelease>, ForgeError> {
        let plan = self.release_plan(repo)?;
        Ok(plan.releases.iter().find(|r| r.tag == tag).cloned())
    }

    async fn create_release(
        &self,
        repo: &Repo,
        new: &NewRelease,
    ) -> Result<ForgeRelease, ForgeError> {
        if write_fails() {
            return Err(ForgeError::server(502));
        }
        let mut plan = self.release_plan(repo)?;
        if !plan.tags.iter().any(|t| t.name == new.tag) {
            let commit = new
                .target
                .clone()
                .unwrap_or_else(|| SHOWCASE_HEAD.to_owned());
            plan.tags.push(TagRef {
                name: new.tag.clone(),
                commit,
            });
        }
        let id = u64::try_from(plan.releases.len()).unwrap_or(0) + 1;
        let created = ForgeRelease {
            id,
            tag: new.tag.clone(),
            name: new.name.clone(),
            body: new.body.clone(),
            draft: new.draft,
            prerelease: new.prerelease,
            html_url: format!("{FIXTURE_URL}/{}/releases/tag/{}", repo.full_name, new.tag),
        };
        plan.releases.push(created.clone());
        Ok(created)
    }

    /// The showcase's merged pull requests are not linked to a milestone: the notes list the
    /// release's closed issues.
    async fn merged_pulls(
        &self,
        repo: &Repo,
        milestone: &Milestone,
    ) -> Result<Vec<ReleasePull>, ForgeError> {
        let _ = milestone;
        self.release_plan(repo)?;
        Ok(Vec::new())
    }

    /// The showcase repos' context files (#2241), for the token count in the repository settings;
    /// only with `GITOODO_TEST_CONTEXT_FILES=1`, so the other features keep a forge without file
    /// access.
    async fn root_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
    ) -> Result<Vec<gitoodo_core::forge::release::RepoEntry>, ForgeError> {
        let _ = git_ref;
        self.require_showcase(repo)?;
        if !context_files_on() {
            return Err(no_file_access());
        }
        Ok(CONTEXT_FILES
            .iter()
            .map(|(name, _)| gitoodo_core::forge::release::RepoEntry {
                name: (*name).to_owned(),
                dir: false,
                link: false,
            })
            .collect())
    }

    async fn file_at(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<gitoodo_core::forge::release::RepoFile>, ForgeError> {
        let _ = git_ref;
        self.require_showcase(repo)?;
        if path == gitoodo_core::promises::FILE_PATH && promises_on() {
            return Ok(Some(gitoodo_core::forge::release::RepoFile {
                content: PROMISES.to_owned(),
                sha: format!("blob-{path}"),
            }));
        }
        if !context_files_on() {
            return Err(no_file_access());
        }
        Ok(CONTEXT_FILES
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, content)| gitoodo_core::forge::release::RepoFile {
                content: (*content).to_owned(),
                sha: format!("blob-{path}"),
            }))
    }

    /// What changed since the commit the second showcase promise was last green on (#2349).
    async fn changed_files(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, ForgeError> {
        let _ = head;
        self.require_showcase(repo)?;
        if !promises_on() {
            return Err(unsupported());
        }
        Ok(Some(if base == PROMISES_OLD {
            vec![
                "src/billing/refunds.rs".to_owned(),
                "migrations/0042_refund_ledger.sql".to_owned(),
                "README.md".to_owned(),
            ]
        } else {
            Vec::new()
        }))
    }

    /// Every branch of the showcase stands on one invented commit.
    async fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
        let _ = branch;
        self.release_plan(repo)?;
        Ok(Some(SHOWCASE_HEAD.to_owned()))
    }

    /// The label catalogue without its last two labels, so the checklist offers to add them; the
    /// whole catalogue while the dispatcher idles (`GITOODO_TEST_SHOWCASE_IDLE=1`, #1649).
    async fn repo_labels(&self, repo: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
        self.require_showcase(repo)?;
        let mut catalog = gitoodo_core::orchestration::config::Profile::default().catalog();
        if !crate::test_showcase::idle() {
            catalog.truncate(catalog.len().saturating_sub(2));
        }
        Ok(catalog
            .into_iter()
            .zip(1..)
            .map(|(spec, id)| RepoLabel { id, spec })
            .collect())
    }
}

/// What the trait's defaults return for a call the plain fixture does not support.
fn unsupported() -> ForgeError {
    ForgeError::Rejected {
        status: 501,
        message: "not supported by this adapter".to_owned(),
    }
}

/// One green pull request linked to the repo's first issue and one with failing checks/conflict,
/// both the test user's own. The first can be handed over to Gitoodo's care, the second is a
/// draft, which Gitoodo does not take (#2378).
fn fixture_pulls(repo: &Repo, linked_issue: u64) -> Vec<PullStatus> {
    let pull = |number: u64, title: &str, linked: Vec<u64>, checks, mergeable| PullStatus {
        body: String::new(),
        head_branch: format!("feature/{number}"),
        labels: Vec::new(),
        author: FIXTURE_LOGIN.into(),
        by_orchestrator: false,
        author_gone: false,
        outside_care: false,
        orphan: None,
        number,
        title: title.into(),
        html_url: format!("{FIXTURE_URL}/{}/pulls/{number}", repo.full_name),
        linked_issues: linked,
        checks,
        failed_checks: if checks == ChecksState::Failure {
            vec![
                FailedCheck {
                    name: "ci/test".into(),
                    description: Some("Failing after 2m".into()),
                    url: Some(format!(
                        "{FIXTURE_URL}/{}/actions/runs/{number}",
                        repo.full_name
                    )),
                },
                FailedCheck {
                    name: "ci/lint".into(),
                    description: None,
                    url: None,
                },
            ]
        } else {
            Vec::new()
        },
        mergeable,
        updated_at: Some(OffsetDateTime::now_utc()),
        draft: false,
        fork: false,
    };
    vec![
        pull(
            10,
            "Pick the stable channel",
            vec![linked_issue],
            ChecksState::Success,
            Mergeable::Yes,
        ),
        PullStatus {
            draft: true,
            ..pull(
                11,
                "Rework the release notes",
                Vec::new(),
                ChecksState::Failure,
                Mergeable::Conflict,
            )
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The release line of the dashboard names the showcase's next release, in both languages,
    /// instead of "could not be read" (#1184).
    #[tokio::test]
    async fn the_release_line_names_the_next_showcase_release() {
        for lang in [test_showcase::Lang::De, test_showcase::Lang::En] {
            let show: &'static Showcase = Box::leak(Box::new(Showcase::new(lang)));
            let forge = FixtureForge::showcase(show);
            let name = forge.repos[0].full_name.clone();
            let planned = gitoodo_core::answer::planned_milestone(&forge, &name, "v")
                .await
                .unwrap();
            assert_eq!(planned.title.as_deref(), Some("1.4"));
        }
    }

    /// A release session reads the milestone, its issues and its merged pull requests (#1146);
    /// the showcase answers all three, so the session starts in the test build.
    #[tokio::test]
    async fn a_release_session_gathers_the_next_showcase_release() {
        use gitoodo_core::orchestration::release_run::session;
        let show: &'static Showcase = Box::leak(Box::new(Showcase::new(test_showcase::Lang::En)));
        let forge = FixtureForge::showcase(show);
        let repo = forge.repos[0].clone();
        let next = forge.milestones(&repo).await.unwrap()[0].clone();
        assert!(forge.merged_pulls(&repo, &next).await.unwrap().is_empty());
        let gathered = session::gather(
            &forge,
            ForgeKind::Gitea,
            &repo,
            &gitoodo_core::orchestration::version::VersionConfig::default(),
            next.id,
        )
        .await
        .unwrap();
        assert_eq!(gathered.milestone.title, next.title);
        assert!(!gathered.items.is_empty());
        assert!(!gathered.notes.is_empty());
    }

    #[test]
    fn each_config_folder_has_its_own_stable_page_storage() {
        let a = data_store_id(Path::new("/tmp/a/cfg"));
        assert_eq!(a, data_store_id(Path::new("/tmp/a/cfg")));
        assert_ne!(a, data_store_id(Path::new("/tmp/b/cfg")));
    }

    #[test]
    fn long_titles_reach_the_showcase_board() {
        let show = Showcase::new(test_showcase::Lang::En);
        let base = show.read_model(FIXTURE_ACCOUNT_ID);
        let mut long = base.clone();
        lengthen_model_titles(&mut long);
        let titles = |m: &ReadModel| {
            m.repos
                .iter()
                .flat_map(|r| r.issues.iter().map(|i| (i.number, i.title.clone())))
                .collect::<Vec<_>>()
        };
        let (before, after) = (titles(&base), titles(&long));
        assert!(!before.is_empty());
        assert_eq!(before.len(), after.len());
        for ((n, b), (m, a)) in before.iter().zip(&after) {
            assert_eq!(n, m);
            assert_eq!(a, &format!("{b}{LONG_TITLE_SUFFIX}"));
        }
    }

    #[test]
    fn long_titles_extend_every_title_and_keep_the_rest() {
        let base = FixtureForge::with_size(FixtureSize::default());
        let long = base.clone().with_long_titles();
        let before = &base.issues[FIXTURE_REPO];
        let after = &long.issues[FIXTURE_REPO];
        assert_eq!(before.len(), after.len());
        for (b, a) in before.iter().zip(after) {
            assert_eq!(a.title, format!("{}{LONG_TITLE_SUFFIX}", b.title));
            assert_eq!(
                (a.number, &a.body, &a.labels),
                (b.number, &b.body, &b.labels)
            );
        }
    }

    #[test]
    fn the_fixture_account_keeps_its_id_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(dir.path().to_path_buf()).unwrap();
        state
            .update(|s| {
                s.accounts.push(AccountConfig {
                    id: "acc-old".into(),
                    ..fixture_account()
                });
                Ok(())
            })
            .unwrap();
        seed(&accounts(), &state);
        seed(
            &accounts(),
            &AppState::load(dir.path().to_path_buf()).unwrap(),
        );
        let restarted = AppState::load(dir.path().to_path_buf()).unwrap();
        let ids: Vec<_> = Accounts::list(&restarted)
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, [FIXTURE_ACCOUNT_ID]);
    }

    #[test]
    fn only_an_account_with_a_token_in_the_launch_environment_stays() {
        let env = |key: &str| (key == "GITOODO_TOKEN_ACC_E2E").then(|| "secret".to_owned());
        assert!(keeps_real("acc-e2e", false, env));
        assert!(!keeps_real("acc-other", false, env));
        assert!(
            !keeps_real("acc-e2e", true, env),
            "never beside the showcase"
        );
        assert!(!keeps_real("acc-e2e", false, |_| Some("  ".to_owned())));
    }

    #[test]
    fn only_the_fixture_address_reaches_the_fixture_forge() {
        assert!(fixture_url(FIXTURE_URL));
        assert!(!fixture_url("http://forge.example:3300"));
    }

    #[test]
    fn a_repo_delete_never_leaves_the_machine() {
        assert!(matches!(
            repo_deleter(ForgeKind::Gitea, FIXTURE_URL),
            Ok(Some(_))
        ));
        for local in [
            "http://localhost:3300",
            "http://127.0.0.1:3300/",
            "http://[::1]:3000",
        ] {
            assert!(
                matches!(repo_deleter(ForgeKind::Gitea, local), Ok(None)),
                "{local}"
            );
        }
        for remote in [
            "https://git.kiezwerk.dev",
            "http://192.168.50.222:3300",
            "https://localhost.example.com",
            "not a url",
        ] {
            assert!(
                matches!(
                    repo_deleter(ForgeKind::Gitea, remote),
                    Err(CmdError::ForgeFailure(_))
                ),
                "{remote}"
            );
        }
    }

    #[tokio::test]
    async fn the_fixture_deleter_deletes_in_memory_only_after_the_confirmation() {
        let forge = FixtureForge::with_size(FixtureSize::default());
        let deleter = FixtureDeleter {
            forge: forge.clone(),
            kind: ForgeKind::Gitea,
        };
        let check = deleter.check(FIXTURE_REPO).await.unwrap();
        assert!(check.missing.is_empty());
        assert!(!check.not_found);
        assert!(deleter.check("fixture/other").await.unwrap().not_found);

        assert_eq!(
            deleter.delete(FIXTURE_REPO, None).await,
            DeleteOutcome::NotConfirmed
        );
        assert_eq!(forge.list_repos().await.unwrap().len(), 1);

        let names = [FIXTURE_REPO.to_owned()];
        let confirmation = gitoodo_core::forge::repo_delete::confirm(FIXTURE_REPO, &names);
        assert!(confirmation.is_some());
        assert_eq!(
            deleter.delete(FIXTURE_REPO, confirmation.as_ref()).await,
            DeleteOutcome::Deleted { pending: false }
        );
        assert!(forge.list_repos().await.unwrap().is_empty());
        assert!(deleter.check(FIXTURE_REPO).await.unwrap().not_found);
        assert_eq!(
            deleter.delete(FIXTURE_REPO, confirmation.as_ref()).await,
            DeleteOutcome::NotFound
        );
    }

    #[tokio::test]
    async fn the_fixture_answers_the_waiting_for_me_query() {
        let forge = FixtureForge::with_size(FixtureSize::default());
        let query = IssueQuery {
            labels: vec!["needs-human".into()],
            assignee: Some(FIXTURE_LOGIN.into()),
            kind: Some(IssueKind::Issue),
        };
        let issues = forge.list_issues(&repo(), &query).await.unwrap();
        assert_eq!(issues.len(), 3);
        assert!(issues[0].body.contains("Deadline: "));
    }

    /// The care controls of the item view (#2378) work against the fixture: its first pull
    /// request is handed over and withdrawn by label, the draft is refused.
    #[tokio::test]
    async fn the_fixture_pull_requests_take_and_refuse_a_care_order() {
        use gitoodo_core::care_order::{self, MergeBy, Own, Refusal};
        use gitoodo_core::orchestration::config::Profile;
        let forge = FixtureForge::with_size(FixtureSize::default());
        let profile = Profile::default();
        let own = Own {
            branch_prefix: "gitoodo",
            logins: &[],
        };
        let state = care_order::state(&forge, &repo(), 10, &profile, own)
            .await
            .unwrap();
        assert!(state.may_change);
        assert_eq!((state.order, state.refusal), (None, None));
        let handed = care_order::change(&forge, &repo(), 10, Some(MergeBy::Person), &profile, own)
            .await
            .unwrap();
        assert_eq!(handed.order, Some(MergeBy::Person));
        let item = forge.get_issue(&repo(), 10, IssueKind::Pull).await.unwrap();
        assert_eq!(item.labels, ["gitoodo:care"]);
        assert!(
            forge
                .list_comments(&repo(), 10, IssueKind::Pull)
                .await
                .unwrap()
                .is_empty()
        );
        care_order::change(&forge, &repo(), 10, None, &profile, own)
            .await
            .unwrap();
        assert!(
            forge.open_pulls(&repo()).await.unwrap()[0]
                .labels
                .is_empty()
        );
        let draft = care_order::state(&forge, &repo(), 11, &profile, own)
            .await
            .unwrap();
        assert_eq!(draft.refusal, Some(Refusal::Draft));
    }

    #[test]
    fn the_third_question_is_overdue() {
        let overdue = fixture_issues(0).remove(2);
        assert!(
            overdue
                .body
                .contains(&format!("Deadline: {}", day_offset(-2)))
        );
    }

    #[test]
    fn the_fixture_home_starts_without_the_skill() {
        let base =
            std::env::temp_dir().join(format!("gitoodo-fixture-home-{}", std::process::id()));
        let skills = reset_home(&base).join(".claude").join("skills");
        assert!(skills.is_dir());
        assert!(!crate::skill::is_installed(&skills));
        std::fs::remove_dir_all(&base).ok();
    }

    #[tokio::test]
    async fn a_posted_answer_shows_up_as_a_comment() {
        let forge = FixtureForge::with_size(FixtureSize::default());
        forge
            .post_comment(&repo(), 1, IssueKind::Issue, "1a")
            .await
            .unwrap();
        let comments = forge
            .list_comments(&repo(), 1, IssueKind::Issue)
            .await
            .unwrap();
        assert_eq!(comments.len(), 1);
        let listed = forge
            .list_issues(&repo(), &IssueQuery::default())
            .await
            .unwrap();
        assert_eq!(listed[0].comments, 1);
    }

    #[test]
    fn fixture_size_requires_explicit_scale_inputs_and_bounds_both_modes() {
        for (extra, repos, per_repo, expected_extra, expected_scale) in [
            (None, None, None, 0, None),
            (Some("999"), None, None, 200, None),
            (Some("-1"), None, None, 0, None),
            (None, Some("300"), None, 0, None),
            (None, Some("invalid"), Some("5"), 0, None),
            (None, Some("0"), Some("5"), 0, None),
            (None, Some("300"), Some("5"), 0, Some((300, 5))),
            (None, Some("999"), Some("999"), 0, Some((300, 20))),
        ] {
            let size = FixtureSize::from_inputs(extra, repos, per_repo);
            assert_eq!(size.extra, expected_extra);
            assert_eq!(size.scale, expected_scale);
            if size.scale.is_none() {
                let forge = FixtureForge::with_size(size);
                assert_eq!(forge.repos.len(), 1);
                assert_eq!(
                    forge.repo_issues(&repo()).unwrap().len() as u64,
                    3 + expected_extra
                );
            }
        }
    }

    #[test]
    fn varied_fixture_differs_per_repo_and_waits_once() {
        let (repos, issues) = scale_rows(3, 5, true);
        let counts: Vec<usize> = repos.iter().map(|r| issues[&r.full_name].len()).collect();
        assert_eq!(counts, [5, 4, 3]);
        for repo in &repos {
            let waiting = issues[&repo.full_name]
                .iter()
                .filter(|i| i.labels.iter().any(|l| l == "needs-human"))
                .count();
            assert_eq!(waiting, 1);
        }
        let (_, flat) = scale_rows(3, 5, false);
        assert!(flat.values().all(|rows| rows.len() == 5));
    }

    #[test]
    fn similar_names_are_unique_long_and_share_their_start() {
        use std::collections::HashSet;

        let (repos, issues) = scale_rows(60, 3, true);
        let (repos, issues) = similar_names(repos, issues);
        let names: HashSet<_> = repos.iter().map(|r| r.full_name.clone()).collect();
        assert_eq!(names.len(), 60);
        assert_eq!(
            repos[0].full_name,
            "fixture/customer-portal-backend-service-001"
        );
        assert_eq!(
            repos[4].full_name,
            "fixture-platform-engineering/customer-portal-backend-service-integration-tests-002"
        );
        assert_eq!(repos[2].owner, "fixture-archive");
        let short: HashSet<_> = repos
            .iter()
            .map(|r| r.full_name.split_once('/').unwrap().1)
            .collect();
        assert_eq!(short.len(), 20, "every name exists under three owners");
        for repo in &repos {
            let rows = &issues[&repo.full_name];
            assert!(!rows.is_empty());
            assert!(rows.iter().all(|i| i.repo == repo.full_name
                && i.title.starts_with(&repo.full_name)
                && i.html_url.starts_with(&repo.html_url)));
        }
    }

    #[tokio::test]
    async fn scale_fixture_scopes_1500_issues_and_mutations_to_300_repos() {
        use std::collections::HashSet;

        let forge = FixtureForge::with_size(FixtureSize::from_inputs(
            Some("200"),
            Some("300"),
            Some("5"),
        ));
        let repos = forge.list_repos().await.unwrap();
        assert_eq!(repos.len(), 300);
        assert_eq!(
            repos
                .iter()
                .map(|r| &r.full_name)
                .collect::<HashSet<_>>()
                .len(),
            300
        );
        assert_eq!(
            repos
                .iter()
                .map(|r| r.forge_id)
                .collect::<HashSet<_>>()
                .len(),
            300
        );
        let query = IssueQuery {
            labels: vec!["needs-human".into()],
            assignee: Some(FIXTURE_LOGIN.into()),
            kind: Some(IssueKind::Issue),
        };
        let mut numbers = HashSet::new();
        let mut urls = HashSet::new();
        let ready_query = IssueQuery {
            labels: vec!["ready".into()],
            ..query.clone()
        };
        for repo in &repos {
            let issues = forge.list_issues(repo, &query).await.unwrap();
            assert_eq!(issues.len(), 5);
            assert_eq!(
                forge.list_issues(repo, &ready_query).await.unwrap().len(),
                2
            );
            for issue in &issues {
                assert_eq!(issue.repo, repo.full_name);
                assert_eq!(
                    issue.html_url,
                    format!("{}/issues/{}", repo.html_url, issue.number)
                );
                assert!(numbers.insert(issue.number));
                assert!(urls.insert(issue.html_url.clone()));
                assert_eq!(
                    forge
                        .get_issue(repo, issue.number, issue.kind)
                        .await
                        .unwrap(),
                    *issue
                );
            }
            let counts = forge.label_counts(repo, &query.labels).await.unwrap();
            assert_eq!(counts[0].open, 5);
            assert!(
                counts[0]
                    .url
                    .starts_with(&format!("{}/issues?", repo.html_url))
            );
            let pulls = forge.open_pulls(repo).await.unwrap();
            assert_eq!(pulls[0].linked_issues, [issues[0].number]);
            assert!(
                pulls
                    .iter()
                    .all(|p| p.html_url.starts_with(&format!("{}/pulls/", repo.html_url)))
            );
        }
        assert_eq!(numbers.len(), 1500);
        assert_eq!(urls.len(), 1500);
        assert_mutations_stay_in_repo(&forge, &repos[0], &repos[1], &query).await;
    }

    async fn assert_mutations_stay_in_repo(
        forge: &FixtureForge,
        first: &Repo,
        other: &Repo,
        query: &IssueQuery,
    ) {
        let number = forge.repo_issues(first).unwrap()[0].number;
        let kind = IssueKind::Issue;
        assert!(matches!(
            forge.get_issue(other, number, kind).await,
            Err(ForgeError::NotFound)
        ));
        assert!(matches!(
            forge.list_comments(other, number, kind).await,
            Err(ForgeError::NotFound)
        ));
        assert!(matches!(
            forge.post_comment(other, number, kind, "wrong repo").await,
            Err(ForgeError::NotFound)
        ));
        assert!(matches!(
            forge.close_issue(other, number, kind).await,
            Err(ForgeError::NotFound)
        ));
        let comment = forge.post_comment(first, number, kind, "1a").await.unwrap();
        assert!(
            comment
                .html_url
                .starts_with(&format!("{}/issues/{number}#", first.html_url))
        );
        assert_eq!(
            forge.list_comments(first, number, kind).await.unwrap(),
            [comment]
        );
        assert_eq!(
            forge.get_issue(first, number, kind).await.unwrap().comments,
            1
        );
        assert!(
            forge
                .list_issues(other, query)
                .await
                .unwrap()
                .iter()
                .all(|i| i.comments == 0)
        );
        forge.close_issue(first, number, kind).await.unwrap();
        assert!(!forge.get_issue(first, number, kind).await.unwrap().open);
        assert_eq!(forge.list_issues(first, query).await.unwrap().len(), 4);
        assert_eq!(forge.list_issues(other, query).await.unwrap().len(), 5);
        assert_eq!(
            forge.label_counts(first, &query.labels).await.unwrap()[0].open,
            4
        );
        assert_eq!(
            forge.label_counts(other, &query.labels).await.unwrap()[0].open,
            5
        );
    }
}
