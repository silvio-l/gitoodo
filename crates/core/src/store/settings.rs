//! App settings as JSON. Accounts carry no token.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, migrate_chain, write_atomic};
use super::views::{ViewConfig, ViewType, WatchedRepo, default_views};
use crate::model::{AccountId, ForgeKind};
use crate::stale::StaleConfig;
use crate::status::StatusMapping;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

pub const SETTINGS_FILE: &str = "settings.json";
/// Current schema version written by this build.
pub const SCHEMA_VERSION: u32 = 3;
pub const MIN_POLL_SECS: u64 = 30;
pub const MAX_POLL_SECS: u64 = 900;
pub const DEFAULT_POLL_SECS: u64 = 60;
/// Text size steps in percent (#1079, WCAG 1.4.4): the app scales its page by this factor; the
/// first is the default. The setting page offers these, Cmd/Ctrl+= and Cmd/Ctrl+- step through them.
pub const TEXT_SIZES: [u16; 6] = [100, 110, 125, 150, 175, 200];
pub const DEFAULT_TEXT_SIZE: u16 = TEXT_SIZES[0];
pub const MAX_TEXT_SIZE: u16 = TEXT_SIZES[TEXT_SIZES.len() - 1];

/// A configured forge account. The token is stored in the OS keychain under the account id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountConfig {
    pub id: AccountId,
    pub kind: ForgeKind,
    pub label: String,
    /// Server origin exactly as entered, without trailing slash.
    pub base_url: String,
    pub login: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationType {
    /// New open question assigned to me.
    Question,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    De,
    En,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    Hi,
    Es,
    Ar,
    #[default]
    System,
}

/// Appearance of the windows; `System` follows the OS light/dark setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
    #[default]
    System,
}

/// Accent colour of selection and focus (#489). Magenta and red stay reserved for "waiting on
/// me" and failing checks, so they are not offered. Unknown values fall back to the brand teal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    Blue,
    Violet,
    Green,
    Orange,
    Graphite,
    /// Brand teal; also catches unknown values (serde requires it last).
    #[default]
    #[serde(other)]
    Teal,
}

/// First day of the week of every weekly figure (#1679). `Auto` follows the system region
/// (Germany: Monday, US: Sunday); the frontend resolves it. Unknown values fall back to `Auto`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FirstWeekday {
    Monday,
    Saturday,
    Sunday,
    /// The system region's first weekday; also catches unknown values (serde requires it last).
    #[default]
    #[serde(other)]
    Auto,
}

/// Where the app takes its picture from (spec 4). `Direct` polls the forges itself; `Orchestrator`
/// reads the classifier's read model over the local socket and never falls back silently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppMode {
    #[default]
    Direct,
    Orchestrator,
}

/// Saved filter and sort choice of the list views. The shape is owned by the frontend
/// (`src/core/listFilter.ts`, which validates it on load); the core only keeps it, so stale or
/// unknown content never makes the settings file unreadable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListPrefs {
    /// "Fragen an mich".
    pub questions: Option<Value>,
    /// "Leitstand".
    pub dashboard: Option<Value>,
    /// Grouping and folded groups of the "Leitstand" (`src/views/dashboard/groups.ts`).
    pub dashboard_groups: Option<Value>,
    /// Repository sidebar (#758): favourites, repos hidden from it, fold state and how it opens
    /// (`src/views/sidebar/sidebarPrefs.ts`). Keyed by the repo's stable id (account + full name).
    pub sidebar: Option<Value>,
}

impl ListPrefs {
    /// Drops entries that are not JSON objects (hand-edited files).
    fn normalize(&mut self) {
        for slot in [
            &mut self.questions,
            &mut self.dashboard,
            &mut self.dashboard_groups,
            &mut self.sidebar,
        ] {
            if slot.as_ref().is_some_and(|v| !v.is_object()) {
                *slot = None;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub accounts: Vec<AccountConfig>,
    pub poll_interval_secs: u64,
    pub notifications: BTreeSet<NotificationType>,
    pub language: Language,
    /// Missing in files written before the setting existed; defaults to `System`.
    pub theme: Theme,
    /// Accent colour (#489); missing in older files (= teal).
    pub accent: Accent,
    /// Stronger text and border contrast (#489); missing in older files (= off).
    pub high_contrast: bool,
    /// Reduce motion in the app (#1387): no turning, sliding or shimmering, also while the system
    /// allows motion; missing in older files (= off, the app follows the system preference).
    pub reduce_motion: bool,
    /// Session terminals always expose their lines to assistive technology (#1385), also when the
    /// app does not detect a screen reader itself; missing in older files (= off).
    pub terminal_screen_reader: bool,
    /// First day of the week (#1679); missing in older files (= the system region's).
    pub first_weekday: FirstWeekday,
    /// Text size in percent (#1079): the zoom of every app window, 100..=200; missing in older
    /// files (= 100).
    pub text_size: u16,
    /// Plain-key shortcuts that act beyond the focused control (`?`, digits, `/`, `r`/`o`/`k` in
    /// the question detail; #1045, WCAG 2.1.4); missing in older files (= on).
    pub single_key_shortcuts: bool,
    pub autostart: bool,
    /// Start at login shows only the tray icon, not the window; a start by hand always opens the
    /// window. Missing in older files (= the window opens).
    pub autostart_hidden: bool,
    /// The window docks to the tray icon as a panel instead of being a regular app window;
    /// missing in older files (= the regular window, also for installs from before it existed).
    pub docked: bool,
    /// Accelerator string such as `CommandOrControl+Shift+G`; `None` = off.
    pub global_shortcut: Option<String>,
    /// Configured views in display order.
    pub views: Vec<ViewConfig>,
    /// Repos the user switched off; they are skipped by every poll.
    pub disabled_repos: Vec<WatchedRepo>,
    /// Log verbosity; `None` = build default (`info` in release, `debug` in dev). The
    /// `GITOODO_LOG` environment variable overrides it.
    pub log_level: Option<crate::logging::LogLevel>,
    /// Total disk budget of the log folder in MiB (20 to 500); `None` = 75 MiB.
    pub log_budget_mb: Option<u32>,
    /// Log files older than this many days are deleted (1 to 90); `None` = 14.
    pub log_max_age_days: Option<u32>,
    /// Filter and sort choice per list view; missing in files written before it existed.
    pub list_prefs: ListPrefs,
    /// Chat notification choices. The webhook URL is a secret and lives only in the keychain.
    pub chat: crate::chat::ChatConfig,
    /// Local reminder before the deadline of a question to me.
    pub reminder: crate::reminder::ReminderConfig,
    /// First-run onboarding progress; `None` in files written before onboarding existed.
    pub onboarding: Option<Onboarding>,
    /// The short introduction tour after the onboarding ("Einstiegstour"); `None` in files written
    /// before it existed, so existing installs are never offered it unasked.
    pub tour: Option<Tour>,
    /// Language of the prompts handed to an external AI; missing in older files.
    pub ai: AiConfig,
    /// Label-to-status mapping of the Leitstand per account id; missing in older files.
    pub status_mapping: BTreeMap<AccountId, StatusMapping>,
    /// Stale threshold of the Leitstand (global and per repo); missing in older files.
    pub stale: StaleConfig,
    /// Direct or orchestrator mode (#305); missing in older files (= direct).
    pub app_mode: AppMode,
    /// Allows the native rating request in store builds (#76); on by default, no effect in
    /// direct builds.
    pub rating_prompt: bool,
    /// Offers the local weekly review once a week (#707); on by default, missing in older files.
    pub weekly_review: bool,
    /// The direct macOS build installs a new release by itself (#1569): downloads it once there
    /// is one, checks it like `install.sh` and restarts while the window is closed. On by default
    /// (also in older files); it acts only once the window explained it ([`Self::auto_update_explained`]).
    pub auto_update: bool,
    /// The window showed the one-time explanation of [`Self::auto_update`] and the person
    /// closed it; until then nothing is downloaded by itself. Missing in older files (= not yet).
    pub auto_update_explained: bool,
    /// What "Quit" does with running background services (#737); missing in older files (= ask).
    pub quit_services: crate::service_control::QuitChoice,
    /// Warnings when a coding agent nears its usage limit (#759); missing in older files (= on).
    pub limit_warnings: crate::usage_warnings::WarningConfig,
    /// "Fragen an mich" and every counter take what waits in every repo, not only in the repos
    /// with the autopilot on (#897); off by default, missing in older files.
    pub asked_all_repos: bool,
    /// The language Gitoodo writes in on the forge (#980): intake questions, the fixed lines of
    /// answers and tasks, and the worker brief. Repositories can override it in the
    /// orchestration config; missing in older files (= the app language).
    pub forge_language: crate::forge_language::ForgeLanguage,
    /// The language the window last showed for `language: system` (#980), so the services know
    /// the app language without a window. Kept by the app itself: a save from the window never
    /// changes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_language: Option<Language>,
    /// Who the agents' questions go to, per account id (#1511): the login every worker question
    /// names and "Fragen an mich" lists. Missing means the account's own login (the token's user,
    /// [`crate::addressee::asked_login`]); a repository's `human` overrides it there.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ask_to: BTreeMap<AccountId, String>,
    /// How each coding agent is billed and the monthly budget of an API key (#1713), per agent
    /// id (`claude_code`, `codex`, `gemini`); missing = read from the login, no budget.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agent_billing: BTreeMap<String, crate::agent_spend::AgentBilling>,
}

/// Which language a prompt for an external AI asks for ("Mit KI klären").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiLanguage {
    /// The app's display language.
    #[default]
    App,
    /// The language the issue is written in; the AI detects it.
    Issue,
    /// The free text in `custom_language`.
    Custom,
}

/// Settings for prompts handed to an external AI. Generic so later AI features can share it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub language: AiLanguage,
    /// Free language name, used only with `AiLanguage::Custom`.
    pub custom_language: String,
    /// One-time consent (#338) to talk to the installed agent CLI under the user's own login
    /// about question cards; off until the user agrees once.
    pub agent_consent: bool,
    /// The AI adds a short summary of the discussion to the answer draft (#338); default on.
    pub append_summary: bool,
    /// The model per step (#341): a concrete model of the step's agent, or empty for the step's
    /// current recommendation (an old `"default"` loads as empty).
    pub models: crate::agent::StepModels,
    /// Global issue rules. Absent keeps the old size switch and worker choices; an explicit
    /// table (including blank rows) replaces that rule. Read/write through `worker_model_rules`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_model_rules: Option<crate::agent::issue_model::Table>,
    /// The agent CLI per step (#428); Claude Code unless changed.
    pub agents: crate::agent::worker::StepAgents,
    /// The agents a chat role falls back to when its own cannot take the chat now (#2206);
    /// empty in older files, which run each role on its own agent only.
    #[serde(skip_serializing_if = "is_default_fallbacks")]
    pub fallbacks: crate::agent::role::RoleFallbacks,
    /// Agent session per repo (#433): primer template and last workspace choice per repo.
    pub session: crate::agent_session::SessionConfig,
    /// Triage of new issues (`crate::triage`): its model per agent, the smaller worker model
    /// for small tasks, the daily budget.
    pub triage: crate::triage::TriageSettings,
    /// The Codex models older builds stored by themselves were turned into "follow the
    /// recommendation" once ([`crate::agent::StepModels::follow_old_codex_defaults`]). Missing
    /// in older files (so `false` there); new settings need no move.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub models_follow: bool,
}

fn is_default_fallbacks(fallbacks: &crate::agent::role::RoleFallbacks) -> bool {
    *fallbacks == crate::agent::role::RoleFallbacks::default()
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            language: AiLanguage::default(),
            custom_language: String::new(),
            agent_consent: false,
            append_summary: true,
            models: crate::agent::StepModels::default(),
            worker_model_rules: None,
            agents: crate::agent::worker::StepAgents::default(),
            fallbacks: crate::agent::role::RoleFallbacks::default(),
            session: crate::agent_session::SessionConfig::default(),
            triage: crate::triage::TriageSettings::default(),
            models_follow: true,
        }
    }
}

impl AiConfig {
    /// Effective table for the settings API, including defaults for older settings files.
    #[must_use]
    pub fn worker_model_rules(&self) -> crate::agent::issue_model::Table {
        self.worker_model_rules
            .clone()
            .unwrap_or_else(|| crate::agent::issue_model::Table::inherited(self))
    }

    /// Once per settings file: the Codex models older builds stored on their own (their fixed
    /// recommendation) become unset, so the chats, drafts, workers and triage follow the current
    /// recommendation of the installed CLI. A choice made after that stays.
    pub fn follow_old_codex_defaults(&mut self) {
        if self.models_follow {
            return;
        }
        self.models_follow = true;
        let agents = self.agents;
        self.models
            .follow_old_codex_defaults(|step| agents.get(step));
        if self.triage.models.codex.trim() == crate::triage::plan::OLD_CODEX_TRIAGE {
            self.triage.models.codex.clear();
        }
    }
}

/// Where the first-run onboarding stands. `step` indexes the frontend's step list; the core only
/// stores it. The other fields keep the choices of a run in progress across a restart (#1116), so
/// a resumed run ends the way it would have: the mode picked on the mode step, whether the
/// orchestrator step set everything up, and the usage switch on the last step before "Finish".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    pub done: bool,
    pub step: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<AppMode>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub set_up: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<bool>,
}

/// Whether the introduction tour is still to be offered once (`Pending`, set when an onboarding run
/// finishes) or was started, finished or skipped (`Seen`). The frontend decides; the core stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tour {
    Pending,
    Seen,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            accounts: Vec::new(),
            poll_interval_secs: DEFAULT_POLL_SECS,
            notifications: BTreeSet::from([NotificationType::Question]),
            language: Language::System,
            theme: Theme::System,
            accent: Accent::Teal,
            high_contrast: false,
            reduce_motion: false,
            terminal_screen_reader: false,
            first_weekday: FirstWeekday::Auto,
            text_size: DEFAULT_TEXT_SIZE,
            single_key_shortcuts: true,
            autostart: false,
            autostart_hidden: false,
            docked: false,
            global_shortcut: None,
            views: default_views(),
            disabled_repos: Vec::new(),
            log_level: None,
            log_budget_mb: None,
            log_max_age_days: None,
            list_prefs: ListPrefs::default(),
            chat: crate::chat::ChatConfig::default(),
            reminder: crate::reminder::ReminderConfig::default(),
            onboarding: None,
            tour: None,
            ai: AiConfig::default(),
            status_mapping: BTreeMap::new(),
            stale: StaleConfig::default(),
            app_mode: AppMode::Direct,
            rating_prompt: true,
            weekly_review: true,
            auto_update: true,
            auto_update_explained: false,
            quit_services: crate::service_control::QuitChoice::Ask,
            limit_warnings: crate::usage_warnings::WarningConfig::default(),
            asked_all_repos: false,
            forge_language: crate::forge_language::ForgeLanguage::App,
            window_language: None,
            ask_to: BTreeMap::new(),
            agent_billing: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Poll interval, always within 30 s to 15 min.
    #[must_use]
    pub fn poll_interval(&self) -> Duration {
        Duration::from_secs(self.poll_interval_secs.clamp(MIN_POLL_SECS, MAX_POLL_SECS))
    }

    /// The app's language as the services see it: the setting, else what the window resolved
    /// "System" to, else English.
    #[must_use]
    pub fn app_locale(&self) -> crate::forge_language::Locale {
        use crate::forge_language::Locale;
        Locale::of_language(self.language)
            .or_else(|| self.window_language.and_then(Locale::of_language))
            .unwrap_or(Locale::En)
    }

    /// Names of the settings that differ from `other`; never their values (shortcuts, labels and
    /// URLs stay out of the log).
    #[must_use]
    pub fn changed_keys(&self, other: &Self) -> Vec<&'static str> {
        let checks = [
            ("accounts", self.accounts != other.accounts),
            (
                "poll_interval_secs",
                self.poll_interval_secs != other.poll_interval_secs,
            ),
            ("notifications", self.notifications != other.notifications),
            ("language", self.language != other.language),
            ("autostart", self.autostart != other.autostart),
            (
                "autostart_hidden",
                self.autostart_hidden != other.autostart_hidden,
            ),
            ("docked", self.docked != other.docked),
            (
                "global_shortcut",
                self.global_shortcut != other.global_shortcut,
            ),
            ("views", self.views != other.views),
            (
                "disabled_repos",
                self.disabled_repos != other.disabled_repos,
            ),
            ("log_level", self.log_level != other.log_level),
            ("log_budget_mb", self.log_budget_mb != other.log_budget_mb),
            (
                "log_max_age_days",
                self.log_max_age_days != other.log_max_age_days,
            ),
            ("theme", self.theme != other.theme),
            ("accent", self.accent != other.accent),
            ("high_contrast", self.high_contrast != other.high_contrast),
            ("reduce_motion", self.reduce_motion != other.reduce_motion),
            (
                "terminal_screen_reader",
                self.terminal_screen_reader != other.terminal_screen_reader,
            ),
            ("first_weekday", self.first_weekday != other.first_weekday),
            ("text_size", self.text_size != other.text_size),
            (
                "single_key_shortcuts",
                self.single_key_shortcuts != other.single_key_shortcuts,
            ),
            ("list_prefs", self.list_prefs != other.list_prefs),
            ("chat", self.chat != other.chat),
            ("reminder", self.reminder != other.reminder),
            ("onboarding", self.onboarding != other.onboarding),
            ("tour", self.tour != other.tour),
            ("ai", self.ai != other.ai),
            (
                "status_mapping",
                self.status_mapping != other.status_mapping,
            ),
            ("stale", self.stale != other.stale),
            ("app_mode", self.app_mode != other.app_mode),
            ("rating_prompt", self.rating_prompt != other.rating_prompt),
            ("weekly_review", self.weekly_review != other.weekly_review),
            ("auto_update", self.auto_update != other.auto_update),
            (
                "auto_update_explained",
                self.auto_update_explained != other.auto_update_explained,
            ),
            ("quit_services", self.quit_services != other.quit_services),
            (
                "limit_warnings",
                self.limit_warnings != other.limit_warnings,
            ),
            (
                "asked_all_repos",
                self.asked_all_repos != other.asked_all_repos,
            ),
            (
                "forge_language",
                self.forge_language != other.forge_language,
            ),
            (
                "window_language",
                self.window_language != other.window_language,
            ),
            ("ask_to", self.ask_to != other.ask_to),
            ("agent_billing", self.agent_billing != other.agent_billing),
        ];
        checks
            .into_iter()
            .filter_map(|(key, changed)| changed.then_some(key))
            .collect()
    }

    /// Brings hand-edited or old values into range.
    pub fn normalize(&mut self) {
        self.poll_interval_secs = self.poll_interval_secs.clamp(MIN_POLL_SECS, MAX_POLL_SECS);
        self.text_size = self.text_size.clamp(DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE);
        self.limit_warnings.normalize();
        self.agent_billing
            .retain(|id, _| matches!(id.as_str(), "claude_code" | "codex" | "gemini"));
        for billing in self.agent_billing.values_mut() {
            if billing.budget_cents == Some(0) {
                billing.budget_cents = None;
            }
        }
        for account in &mut self.accounts {
            let trimmed = account.base_url.trim_end_matches('/').len();
            account.base_url.truncate(trimmed);
        }
        let accounts: BTreeSet<&str> = self.accounts.iter().map(|a| a.id.as_str()).collect();
        self.list_prefs.normalize();
        self.disabled_repos
            .retain(|r| accounts.contains(r.account_id.as_str()));
        self.status_mapping.retain(|id, mapping| {
            accounts.contains(id.as_str()) && {
                mapping.normalize();
                !mapping.0.is_empty()
            }
        });
        self.stale.normalize();
        self.chat.normalize();
        // Settings from before concrete models (#341) stored "default": the recommendation runs.
        self.ai.models.normalize();
        self.ai.follow_old_codex_defaults();
        // Own triage rules: cleaned and cut to their limit, also in a file edited by hand.
        self.ai.triage.rules = crate::triage::rules::cut(&self.ai.triage.rules);
        self.stale
            .repos
            .retain(|id, _| accounts.contains(id.as_str()));
        if self
            .global_shortcut
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            self.global_shortcut = None;
        }
        // At least one "waiting for me" view always remains (#145).
        if !self
            .views
            .iter()
            .any(|v| matches!(v.config, ViewType::WaitingForMe(_)))
        {
            self.views.insert(0, ViewConfig::waiting_for_me());
        }
    }
}

fn rename_key(object: &mut Map<String, Value>, from: &str, to: &str) {
    if let Some(value) = object.remove(from) {
        object.entry(to).or_insert(value);
    }
}

/// v0 (pre-release layout) to v1: renamed keys and `notify: bool` became a type list.
fn v0_to_v1(mut value: Value) -> Value {
    let Some(root) = value.as_object_mut() else {
        return value;
    };
    rename_key(root, "interval", "poll_interval_secs");
    rename_key(root, "lang", "language");
    rename_key(root, "shortcut", "global_shortcut");
    if let Some(notify) = root.remove("notify").and_then(|v| v.as_bool()) {
        let types: Vec<Value> = if notify {
            vec!["question".into()]
        } else {
            Vec::new()
        };
        root.entry("notifications").or_insert(Value::Array(types));
    }
    if let Some(Value::Array(accounts)) = root.get_mut("accounts") {
        for account in accounts.iter_mut().filter_map(Value::as_object_mut) {
            rename_key(account, "url", "base_url");
            rename_key(account, "user", "login");
        }
    }
    value
}

/// v1 to v2: the single `dashboard` block became a list of views. The default "waiting for me"
/// view is added; a dashboard with watched repos is kept as an agent dashboard view.
fn v1_to_v2(mut value: Value) -> Value {
    let Some(root) = value.as_object_mut() else {
        return value;
    };
    let mut views = serde_json::to_value(default_views()).unwrap_or_default();
    if let (Some(Value::Object(dash)), Some(list)) =
        (root.remove("dashboard"), views.as_array_mut())
    {
        let repos: Vec<Value> = dash
            .get("repos")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !repos.is_empty() {
            let mut view =
                serde_json::to_value(ViewConfig::agent_dashboard("dashboard", "Dashboard"))
                    .unwrap_or_default();
            if let Some(obj) = view.as_object_mut() {
                obj.insert(
                    "repos".into(),
                    serde_json::json!({"mode":"selection","repos":repos}),
                );
                if let Some(labels) = dash.get("labels") {
                    obj.insert("labels".into(), labels.clone());
                }
            }
            list.push(view);
        }
    }
    root.insert("views".into(), views);
    value
}

/// v2 to v3: the "Eingang" (unread forge notifications) is gone (#189). Inbox views, the
/// "inbox" notification type, the saved inbox list filter and the per-view notification source
/// flag are dropped; everything else stays.
fn v2_to_v3(mut value: Value) -> Value {
    let Some(root) = value.as_object_mut() else {
        return value;
    };
    if let Some(Value::Array(views)) = root.get_mut("views") {
        views.retain(|v| v.get("type").and_then(Value::as_str) != Some("inbox"));
        for view in views.iter_mut().filter_map(Value::as_object_mut) {
            view.remove("include_notifications");
        }
    }
    if let Some(Value::Array(types)) = root.get_mut("notifications") {
        types.retain(|t| t.as_str() != Some("inbox"));
    }
    if let Some(Value::Object(prefs)) = root.get_mut("list_prefs") {
        prefs.remove("inbox");
    }
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1, v1_to_v2, v2_to_v3];

/// Migrates a settings document (carrying its `schema_version`) to the current schema in memory.
pub(super) fn migrate_value(value: Value) -> Result<Value, StoreError> {
    migrate_chain(value, STEPS)
}

/// Result of [`load_settings`].
#[derive(Debug)]
pub struct LoadOutcome {
    pub settings: Settings,
    /// `true` when the file was corrupt, moved to `settings.json.corrupt` and replaced by defaults.
    pub recovered: bool,
}

/// Loads (and migrates) `<dir>/settings.json`. Does not write; call [`save_settings`] to persist
/// a migrated result.
///
/// # Errors
/// I/O failure, or a file written by a newer schema version (left untouched).
pub fn load_settings(dir: &Path) -> Result<LoadOutcome, StoreError> {
    let (mut settings, recovered) = load_versioned::<Settings>(&dir.join(SETTINGS_FILE), STEPS)?;
    settings.schema_version = SCHEMA_VERSION;
    settings.normalize();
    migrate_legacy_labels(&mut settings);
    Ok(LoadOutcome {
        settings,
        recovered,
    })
}

/// Rewrites legacy label names in saved views to catalog names (#467): the detection is
/// catalog-only, so stored `an:mensch` & co. would silently stop matching. Idempotent: catalog
/// names and custom labels map to themselves; duplicates created by the rewrite are dropped.
fn migrate_legacy_labels(settings: &mut Settings) {
    fn rewrite(labels: &mut Vec<String>) {
        let mut out: Vec<String> = Vec::with_capacity(labels.len());
        for label in labels.iter() {
            let mapped = crate::orchestration::catalog::alias(label).to_string();
            if !out.contains(&mapped) {
                out.push(mapped);
            }
        }
        *labels = out;
    }
    for view in &mut settings.views {
        match &mut view.config {
            ViewType::WaitingForMe(f) => {
                rewrite(&mut f.labels_include);
                rewrite(&mut f.labels_exclude);
            }
            ViewType::AgentDashboard(d) => rewrite(&mut d.labels),
        }
    }
}

/// Atomically writes `<dir>/settings.json`.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_settings(dir: &Path, settings: &Settings) -> Result<(), StoreError> {
    let mut to_write = settings.clone();
    to_write.schema_version = SCHEMA_VERSION;
    let bytes = serde_json::to_vec_pretty(&to_write)?;
    write_atomic(&dir.join(SETTINGS_FILE), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::views::ViewType;

    const V0: &str = r#"{
        "accounts": [{"id":"a1","kind":"gitea","label":"NAS","url":"http://nas:3000/","user":"silvio"}],
        "interval": 10,
        "notify": false,
        "lang": "de",
        "autostart": true,
        "shortcut": "Ctrl+G"
    }"#;

    #[test]
    fn agent_billing_keeps_known_agents_and_real_budgets() {
        use crate::agent_spend::{AgentBilling, BillingMode};
        let mut settings: Settings = serde_json::from_str(
            r#"{"agent_billing":{"gemini":{"mode":"api_key","budget_cents":5000},
                "codex":{"budget_cents":0},"other":{"mode":"api_key"}}}"#,
        )
        .unwrap();
        settings.normalize();
        assert_eq!(
            settings.agent_billing.get("gemini"),
            Some(&AgentBilling {
                mode: BillingMode::ApiKey,
                budget_cents: Some(5000),
                stop_at_budget: false,
                resumed_at: None,
            })
        );
        assert_eq!(settings.agent_billing["codex"].budget_cents, None);
        assert_eq!(settings.agent_billing["codex"].mode, BillingMode::Auto);
        assert!(!settings.agent_billing.contains_key("other"));
        // Older files have none; an empty map is not written.
        assert!(
            !serde_json::to_string(&Settings::default())
                .unwrap()
                .contains("agent_billing")
        );
    }

    #[test]
    fn language_values_match_the_frontend_tags() {
        for (lang, tag) in [
            (Language::ZhHans, "\"zh-Hans\""),
            (Language::Hi, "\"hi\""),
            (Language::Es, "\"es\""),
            (Language::Ar, "\"ar\""),
            (Language::System, "\"system\""),
        ] {
            assert_eq!(serde_json::to_string(&lang).unwrap(), tag);
            assert_eq!(serde_json::from_str::<Language>(tag).unwrap(), lang);
        }
    }

    #[test]
    fn saved_views_with_legacy_labels_are_rewritten_to_catalog_names_once() {
        use crate::store::views::{DashboardConfig, IssueFilterConfig};
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            views: vec![
                ViewConfig {
                    id: "w".into(),
                    name: "w".into(),
                    config: ViewType::WaitingForMe(IssueFilterConfig {
                        labels_include: vec!["an:mensch".into(), "custom".into()],
                        labels_exclude: vec!["status:review".into(), "in-review".into()],
                        ..IssueFilterConfig::default()
                    }),
                },
                ViewConfig {
                    id: "d".into(),
                    name: "d".into(),
                    config: ViewType::AgentDashboard(DashboardConfig {
                        labels: vec!["status:bereit".into(), "an:mensch".into()],
                        ..DashboardConfig::default()
                    }),
                },
            ],
            ..Settings::default()
        };
        save_settings(dir.path(), &settings).unwrap();
        let first = load_settings(dir.path()).unwrap().settings;
        let ViewType::WaitingForMe(f) = &first.views[0].config else {
            panic!("waiting view");
        };
        assert_eq!(f.labels_include, ["needs-human", "custom"]);
        assert_eq!(f.labels_exclude, ["in-review"]);
        let ViewType::AgentDashboard(d) = &first.views[1].config else {
            panic!("dashboard view");
        };
        assert_eq!(d.labels, ["ready", "needs-human"]);
        save_settings(dir.path(), &first).unwrap();
        assert_eq!(
            load_settings(dir.path()).unwrap().settings.views,
            first.views
        );
    }

    #[test]
    fn migrates_v0_fixture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), V0).unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(!out.recovered);
        let s = out.settings;
        assert_eq!(s.schema_version, SCHEMA_VERSION);
        assert_eq!(s.accounts[0].base_url, "http://nas:3000");
        assert_eq!(s.accounts[0].login, "silvio");
        assert_eq!(s.accounts[0].kind, ForgeKind::Gitea);
        assert_eq!(s.poll_interval(), Duration::from_secs(MIN_POLL_SECS));
        assert!(s.notifications.is_empty());
        assert_eq!(s.language, Language::De);
        assert_eq!(s.theme, Theme::System);
        assert!(s.autostart);
        assert_eq!(s.global_shortcut.as_deref(), Some("Ctrl+G"));
        assert_eq!(s.views, default_views());
    }

    #[test]
    fn status_mapping_is_per_account_and_roundtrips() {
        use crate::status::Status;
        let dir = tempfile::tempdir().unwrap();
        let json = r#"{"accounts":[{"id":"a1","kind":"gitea","label":"NAS","base_url":"http://nas","login":"s"}],
            "status_mapping":{"a1":{" Warten ":"blocked"},"gone":{"x":"open"},"a1b":{}}}"#;
        std::fs::write(dir.path().join(SETTINGS_FILE), json).unwrap();
        let s = load_settings(dir.path()).unwrap().settings;
        assert_eq!(s.status_mapping.len(), 1);
        assert_eq!(s.status_mapping["a1"].0["Warten"], Status::Blocked);
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().settings, s);
    }

    #[test]
    fn older_settings_load_without_status_mapping() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), V0).unwrap();
        assert!(
            load_settings(dir.path())
                .unwrap()
                .settings
                .status_mapping
                .is_empty()
        );
    }

    #[test]
    fn stale_threshold_roundtrips_and_older_files_get_the_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), V0).unwrap();
        let old = load_settings(dir.path()).unwrap().settings;
        assert_eq!(old.stale, StaleConfig::default());
        let json = r#"{"accounts":[{"id":"a1","kind":"gitea","label":"NAS","base_url":"http://nas","login":"s"}],
            "stale":{"days":5,"repos":{"a1":{"acme/app":9},"gone":{"x":1}}}}"#;
        std::fs::write(dir.path().join(SETTINGS_FILE), json).unwrap();
        let s = load_settings(dir.path()).unwrap().settings;
        assert_eq!(s.stale.days, 5);
        assert_eq!(s.stale.days_for("a1", "acme/app"), 9);
        assert_eq!(s.stale.repos.len(), 1);
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().settings, s);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(!out.recovered);
        assert_eq!(out.settings, Settings::default());
    }

    #[test]
    fn theme_defaults_to_system_when_missing_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            format!(r#"{{"schema_version":{SCHEMA_VERSION},"language":"en"}}"#),
        )
        .unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(!out.recovered);
        assert_eq!(out.settings.theme, Theme::System);

        for theme in [Theme::Light, Theme::Dark, Theme::System] {
            let s = Settings {
                theme,
                ..Settings::default()
            };
            save_settings(dir.path(), &s).unwrap();
            assert_eq!(load_settings(dir.path()).unwrap().settings.theme, theme);
        }
    }

    #[test]
    fn accent_and_high_contrast_default_when_missing_and_roundtrip() {
        let old: Settings = serde_json::from_str(r#"{"language":"en","theme":"dark"}"#).unwrap();
        assert_eq!(old.accent, Accent::Teal);
        assert!(!old.high_contrast);
        let unknown: Settings = serde_json::from_str(r#"{"accent":"magenta"}"#).unwrap();
        assert_eq!(unknown.accent, Accent::Teal);

        let dir = tempfile::tempdir().unwrap();
        for accent in [
            Accent::Teal,
            Accent::Blue,
            Accent::Violet,
            Accent::Green,
            Accent::Orange,
            Accent::Graphite,
        ] {
            let s = Settings {
                accent,
                high_contrast: true,
                ..Settings::default()
            };
            save_settings(dir.path(), &s).unwrap();
            let back = load_settings(dir.path()).unwrap().settings;
            assert_eq!(back.accent, accent);
            assert!(back.high_contrast);
        }
        let s = Settings {
            accent: Accent::Blue,
            high_contrast: true,
            ..Settings::default()
        };
        assert_eq!(
            s.changed_keys(&Settings::default()),
            vec!["accent", "high_contrast"]
        );
    }

    #[test]
    fn reduce_motion_defaults_off_and_roundtrips() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(!old.reduce_motion);
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            reduce_motion: true,
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert!(load_settings(dir.path()).unwrap().settings.reduce_motion);
        assert_eq!(s.changed_keys(&Settings::default()), vec!["reduce_motion"]);
    }

    #[test]
    fn terminal_screen_reader_defaults_off_and_roundtrips() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(!old.terminal_screen_reader);

        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            terminal_screen_reader: true,
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert!(
            load_settings(dir.path())
                .unwrap()
                .settings
                .terminal_screen_reader
        );
        assert_eq!(
            s.changed_keys(&Settings::default()),
            vec!["terminal_screen_reader"]
        );
    }

    #[test]
    fn first_weekday_defaults_to_auto_when_missing_or_unknown_and_roundtrips() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(old.first_weekday, FirstWeekday::Auto);
        let unknown: Settings = serde_json::from_str(r#"{"first_weekday":"friday"}"#).unwrap();
        assert_eq!(unknown.first_weekday, FirstWeekday::Auto);

        let dir = tempfile::tempdir().unwrap();
        for (day, json) in [
            (FirstWeekday::Auto, "auto"),
            (FirstWeekday::Monday, "monday"),
            (FirstWeekday::Saturday, "saturday"),
            (FirstWeekday::Sunday, "sunday"),
        ] {
            assert_eq!(serde_json::to_value(day).unwrap(), json);
            let s = Settings {
                first_weekday: day,
                ..Settings::default()
            };
            save_settings(dir.path(), &s).unwrap();
            assert_eq!(
                load_settings(dir.path()).unwrap().settings.first_weekday,
                day
            );
        }
        let s = Settings {
            first_weekday: FirstWeekday::Sunday,
            ..Settings::default()
        };
        assert_eq!(s.changed_keys(&Settings::default()), vec!["first_weekday"]);
    }

    #[test]
    fn text_size_defaults_to_100_clamps_and_survives_a_roundtrip() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(old.text_size, 100);
        let mut big: Settings = serde_json::from_str(r#"{"text_size":400}"#).unwrap();
        big.normalize();
        assert_eq!(big.text_size, 200);
        let mut small: Settings = serde_json::from_str(r#"{"text_size":50}"#).unwrap();
        small.normalize();
        assert_eq!(small.text_size, 100);
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            text_size: 150,
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().settings.text_size, 150);
        assert_eq!(s.changed_keys(&Settings::default()), vec!["text_size"]);
    }

    #[test]
    fn single_key_shortcuts_are_on_when_missing_and_off_survives_a_roundtrip() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(old.single_key_shortcuts);
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            single_key_shortcuts: false,
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert!(
            !load_settings(dir.path())
                .unwrap()
                .settings
                .single_key_shortcuts
        );
        assert_eq!(
            s.changed_keys(&Settings::default()),
            vec!["single_key_shortcuts"]
        );
    }

    #[test]
    fn rating_prompt_is_on_when_missing_and_off_survives_a_roundtrip() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(old.rating_prompt);
        let off = Settings {
            rating_prompt: false,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.rating_prompt);
        assert_eq!(
            off.changed_keys(&Settings::default()),
            vec!["rating_prompt"]
        );
    }

    #[test]
    fn quit_services_asks_when_missing_and_a_stored_choice_survives_a_roundtrip() {
        use crate::service_control::QuitChoice;
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(old.quit_services, QuitChoice::Ask);
        let stop = Settings {
            quit_services: QuitChoice::StopAll,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&stop).unwrap()).unwrap();
        assert_eq!(back.quit_services, QuitChoice::StopAll);
        assert_eq!(
            stop.changed_keys(&Settings::default()),
            vec!["quit_services"]
        );
    }

    #[test]
    fn auto_update_is_on_but_unexplained_when_missing() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(old.auto_update);
        assert!(!old.auto_update_explained);
        let off = Settings {
            auto_update: false,
            auto_update_explained: true,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.auto_update);
        assert!(back.auto_update_explained);
        assert_eq!(
            off.changed_keys(&Settings::default()),
            vec!["auto_update", "auto_update_explained"]
        );
    }

    #[test]
    fn weekly_review_is_on_when_missing_and_off_survives_a_roundtrip() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert!(old.weekly_review);
        let off = Settings {
            weekly_review: false,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.weekly_review);
        assert_eq!(
            off.changed_keys(&Settings::default()),
            vec!["weekly_review"]
        );
    }

    #[test]
    fn app_mode_defaults_to_direct_when_missing_and_roundtrips() {
        let old: Settings = serde_json::from_str(r#"{"language":"en"}"#).unwrap();
        assert_eq!(old.app_mode, AppMode::Direct);
        let s = Settings {
            app_mode: AppMode::Orchestrator,
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""app_mode":"orchestrator""#));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.app_mode, AppMode::Orchestrator);
        assert_eq!(s.changed_keys(&Settings::default()), vec!["app_mode"]);
    }

    #[test]
    fn save_then_load_roundtrips_without_leftover_temp() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings {
            language: Language::En,
            global_shortcut: Some("Alt+Space".into()),
            ..Settings::default()
        };
        s.accounts.push(AccountConfig {
            id: "a".into(),
            kind: ForgeKind::GitHub,
            label: "gh".into(),
            base_url: "https://api.github.com".into(),
            login: "me".into(),
        });
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().settings, s);
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![SETTINGS_FILE.to_string()]);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_returned() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), "{ not json").unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(out.recovered);
        assert_eq!(out.settings, Settings::default());
        let backup = std::fs::read_to_string(dir.path().join("settings.json.corrupt")).unwrap();
        assert_eq!(backup, "{ not json");
        assert!(!dir.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn wrongly_typed_content_counts_as_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"schema_version":2,"autostart":"yes"}"#,
        )
        .unwrap();
        assert!(load_settings(dir.path()).unwrap().recovered);
    }

    #[test]
    fn newer_schema_is_rejected_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), r#"{"schema_version":99}"#).unwrap();
        let err = load_settings(dir.path()).unwrap_err();
        assert!(matches!(
            err,
            StoreError::UnsupportedVersion {
                found: 99,
                supported: 3
            }
        ));
        assert!(dir.path().join(SETTINGS_FILE).exists());
    }

    const V1: &str = r#"{
        "schema_version": 1,
        "autostart": true,
        "dashboard": {
            "repos": [{"account_id":"a1","full_name":"o/r"}],
            "labels": ["x"]
        }
    }"#;

    #[test]
    fn migrates_v1_dashboard_into_views() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SETTINGS_FILE), V1).unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(!out.recovered);
        let s = out.settings;
        assert_eq!(s.schema_version, SCHEMA_VERSION);
        assert!(s.autostart);
        assert_eq!(s.views.len(), 2);
        assert_eq!(s.views[0], ViewConfig::waiting_for_me());
        let ViewType::AgentDashboard(d) = &s.views[1].config else {
            panic!("wrong type");
        };
        assert_eq!(d.labels, ["x"]);
        assert!(d.repos.covers("a1", "o/r"));
        assert!(!d.repos.covers("a1", "o/other"));
    }

    #[test]
    fn installs_from_before_the_window_choice_get_the_regular_window() {
        // Nobody chose the docked panel before it became optional: it was the only mode. Every
        // install gets the regular window, and start at login opens it.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            format!(r#"{{"schema_version":{SCHEMA_VERSION},"autostart":true}}"#),
        )
        .unwrap();
        let s = load_settings(dir.path()).unwrap().settings;
        assert!(s.autostart);
        assert!(!s.docked);
        assert!(!s.autostart_hidden);
        let chosen = Settings {
            docked: true,
            autostart_hidden: true,
            ..Settings::default()
        };
        let back: Settings =
            serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
        assert!(back.docked && back.autostart_hidden);
        assert_eq!(
            Settings::default().changed_keys(&chosen),
            ["autostart_hidden", "docked"]
        );
    }

    #[test]
    fn migrates_v1_without_watched_repos_to_default_view_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"schema_version":1,"dashboard":{"repos":[]}}"#,
        )
        .unwrap();
        let s = load_settings(dir.path()).unwrap().settings;
        assert_eq!(s.views, default_views());
    }

    #[test]
    fn views_survive_save_and_load_and_file_has_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.views.push(ViewConfig::agent_dashboard("dash", "Dash"));
        save_settings(dir.path(), &s).unwrap();
        let raw: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(SETTINGS_FILE)).unwrap())
                .unwrap();
        assert_eq!(raw["schema_version"], SCHEMA_VERSION);
        assert_eq!(raw["views"][1]["type"], "agent_dashboard");
        assert_eq!(load_settings(dir.path()).unwrap().settings, s);
    }

    #[test]
    fn changed_keys_names_only_what_differs() {
        let a = Settings::default();
        assert!(a.changed_keys(&a.clone()).is_empty());
        let b = Settings {
            autostart: true,
            global_shortcut: Some("Alt+Space".into()),
            ..Settings::default()
        };
        assert_eq!(a.changed_keys(&b), ["autostart", "global_shortcut"]);
    }

    #[test]
    fn onboarding_missing_in_old_files_and_roundtrips() {
        let s: Settings = serde_json::from_str(r#"{"schema_version":2}"#).unwrap();
        assert_eq!(s.onboarding, None);

        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            onboarding: Some(Onboarding {
                done: false,
                step: 2,
                ..Onboarding::default()
            }),
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(
            load_settings(dir.path()).unwrap().settings.onboarding,
            s.onboarding
        );
    }

    #[test]
    fn onboarding_run_choices_roundtrip_and_stay_out_when_unset() {
        let plain = serde_json::to_string(&Onboarding {
            done: false,
            step: 4,
            ..Onboarding::default()
        })
        .unwrap();
        assert_eq!(plain, r#"{"done":false,"step":4}"#);
        let old: Onboarding = serde_json::from_str(r#"{"done":false,"step":12}"#).unwrap();
        assert_eq!(old.mode, None);
        assert!(!old.set_up);
        assert_eq!(old.share, None);

        let run = Onboarding {
            done: false,
            step: 12,
            mode: Some(AppMode::Orchestrator),
            set_up: true,
            share: Some(false),
        };
        let json = serde_json::to_string(&run).unwrap();
        assert!(json.contains(r#""mode":"orchestrator""#));
        assert!(json.contains(r#""set_up":true"#));
        assert!(json.contains(r#""share":false"#));
        assert_eq!(serde_json::from_str::<Onboarding>(&json).unwrap(), run);
    }

    #[test]
    fn tour_missing_in_old_files_and_roundtrips() {
        let s: Settings = serde_json::from_str(r#"{"schema_version":2}"#).unwrap();
        assert_eq!(s.tour, None);
        let pending: Settings =
            serde_json::from_str(r#"{"schema_version":2,"tour":"pending"}"#).unwrap();
        assert_eq!(pending.tour, Some(Tour::Pending));

        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            tour: Some(Tour::Seen),
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(
            load_settings(dir.path()).unwrap().settings.tour,
            Some(Tour::Seen)
        );
        assert_eq!(s.changed_keys(&Settings::default()), ["tour"]);
    }

    #[test]
    fn ai_defaults_to_app_language_and_roundtrips() {
        let s: Settings = serde_json::from_str(r#"{"schema_version":2}"#).unwrap();
        assert_eq!(s.ai.language, AiLanguage::App);
        assert!(!s.ai.agent_consent);
        assert!(s.ai.append_summary);
        assert_eq!(s.ai.models, crate::agent::StepModels::default());

        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            ai: AiConfig {
                language: AiLanguage::Custom,
                custom_language: "Plattdeutsch".into(),
                ..AiConfig::default()
            },
            ..Settings::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).unwrap().settings.ai, s.ai);
        assert_eq!(s.changed_keys(&Settings::default()), ["ai"]);
    }

    #[test]
    fn stored_default_models_load_unset_and_run_the_recommendation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version":2,"ai":{
                "models":{"chat":"default","drafting":"default","orchestrator":""},
                "agents":{"chat":"claude_code","drafting":"gemini","orchestrator":"codex"}}}"#,
        )
        .unwrap();
        let ai = load_settings(dir.path()).unwrap().settings.ai;
        assert_eq!(ai.models.chat, "");
        assert_eq!(ai.models.drafting, "");
        assert_eq!(ai.models.orchestrator, "");
        let run = |step| crate::agent::worker::model_for(ai.agents.get(step), &ai.models, step);
        assert_eq!(run(crate::agent::AgentStep::Chat).as_deref(), Some("opus"));
        assert_eq!(
            run(crate::agent::AgentStep::Drafting).as_deref(),
            Some("flash")
        );
    }

    #[test]
    fn codex_models_older_builds_stored_follow_the_recommendation_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version":3,"ai":{
                "models":{"chat":"gpt-6-astra","drafting":"gpt-6-luna","orchestrator":"opus",
                    "workers":{"codex":"gpt-6-astra"}},
                "agents":{"chat":"codex","drafting":"codex","orchestrator":"claude_code"},
                "triage":{"models":{"claude_code":"haiku","codex":"gpt-6-luna","gemini":"flash"}}}}"#,
        )
        .unwrap();
        let mut s = load_settings(dir.path()).unwrap().settings;
        assert!(s.ai.models_follow);
        assert_eq!(s.ai.models.chat, "");
        assert_eq!(s.ai.models.drafting, "");
        assert_eq!(s.ai.models.orchestrator, "opus");
        assert_eq!(s.ai.models.workers.codex, "");
        assert_eq!(s.ai.triage.models.codex, "");
        assert_eq!(s.ai.triage.models.gemini, "flash");
        // A choice made afterwards stays: the move ran once.
        s.ai.models.chat = "gpt-6-astra".into();
        save_settings(dir.path(), &s).unwrap();
        let again = load_settings(dir.path()).unwrap().settings;
        assert_eq!(again.ai.models.chat, "gpt-6-astra");
    }

    #[test]
    fn interval_is_clamped_both_ways() {
        let mut s = Settings {
            poll_interval_secs: 100_000,
            ..Settings::default()
        };
        s.normalize();
        assert_eq!(s.poll_interval(), Duration::from_secs(MAX_POLL_SECS));
    }

    #[test]
    fn disabled_repos_default_empty_and_drop_unknown_accounts() {
        let s: Settings = serde_json::from_str(r#"{"schema_version":2}"#).unwrap();
        assert!(s.disabled_repos.is_empty());

        let mut s = Settings::default();
        s.accounts.push(AccountConfig {
            id: "a1".into(),
            kind: ForgeKind::Gitea,
            label: "NAS".into(),
            base_url: "http://nas".into(),
            login: "me".into(),
        });
        for account in ["a1", "gone"] {
            s.disabled_repos.push(WatchedRepo {
                account_id: account.into(),
                full_name: "o/r".into(),
            });
        }
        s.normalize();
        assert_eq!(s.disabled_repos.len(), 1);
        assert_eq!(s.disabled_repos[0].account_id, "a1");
    }

    #[test]
    fn list_prefs_default_when_missing_and_roundtrip() {
        let s: Settings = serde_json::from_str(r#"{"schema_version":2}"#).unwrap();
        assert_eq!(s.list_prefs, ListPrefs::default());

        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.list_prefs.questions = Some(serde_json::json!({"sort": "urgency", "future": [1]}));
        s.list_prefs.dashboard_groups =
            Some(serde_json::json!({"pulls": {"folded": false, "collapsed": ["a/o/demo"]}}));
        save_settings(dir.path(), &s).unwrap();
        let loaded = load_settings(dir.path()).unwrap().settings;
        assert_eq!(loaded.list_prefs, s.list_prefs);
        assert_eq!(s.changed_keys(&Settings::default()), ["list_prefs"]);
    }

    #[test]
    fn sidebar_prefs_roundtrip_and_count_as_list_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.list_prefs.sidebar = Some(serde_json::json!({
            "favorites": ["a1/me/one"],
            "hidden": ["a1/me/two"],
            "startup": "remember",
            "expanded": ["fav", "repo:a1/me/one"],
        }));
        save_settings(dir.path(), &s).unwrap();
        let loaded = load_settings(dir.path()).unwrap().settings;
        assert_eq!(loaded.list_prefs.sidebar, s.list_prefs.sidebar);
        assert_eq!(s.changed_keys(&Settings::default()), ["list_prefs"]);

        // Files written before the slot existed load without it; a hand-edited non-object drops.
        let old: Settings = serde_json::from_str(r#"{"list_prefs":{"questions":{}}}"#).unwrap();
        assert_eq!(old.list_prefs.sidebar, None);
        let mut broken: Settings =
            serde_json::from_str(r#"{"list_prefs":{"sidebar":["a1/me/one"]}}"#).unwrap();
        broken.normalize();
        assert_eq!(broken.list_prefs.sidebar, None);
    }

    #[test]
    fn list_prefs_that_are_not_objects_are_dropped() {
        let mut s: Settings = serde_json::from_str(
            r#"{"list_prefs":{"questions":5,"dashboard":{"sort":"project"},"dashboard_groups":[]}}"#,
        )
        .unwrap();
        s.normalize();
        assert_eq!(s.list_prefs.questions, None);
        assert_eq!(s.list_prefs.dashboard_groups, None);
        assert!(s.list_prefs.dashboard.is_some());
    }

    #[test]
    fn settings_with_the_old_notification_source_load_without_loss() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"schema_version":2,"language":"en","autostart":true,
                "notifications":["question","inbox"],
                "list_prefs":{"inbox":{"sort":"x"},"questions":{"sort":"urgency"}},
                "views":[
                  {"id":"waiting-for-me","name":"W","type":"waiting_for_me",
                   "counts_in_tray":true,"include_notifications":false},
                  {"id":"inbox","name":"Inbox","type":"inbox"},
                  {"id":"dash","name":"D","type":"agent_dashboard"}]}"#,
        )
        .unwrap();
        let out = load_settings(dir.path()).unwrap();
        assert!(!out.recovered);
        let s = out.settings;
        assert_eq!(s.language, Language::En);
        assert!(s.autostart);
        assert_eq!(
            s.notifications,
            BTreeSet::from([NotificationType::Question])
        );
        assert!(s.list_prefs.questions.is_some());
        let ids: Vec<&str> = s.views.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["waiting-for-me", "dash"]);
    }

    #[test]
    fn normalize_keeps_at_least_one_waiting_view() {
        let mut settings = Settings {
            views: Vec::new(),
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(settings.views, [ViewConfig::waiting_for_me()]);
        let before = settings.views.clone();
        settings.normalize();
        assert_eq!(settings.views, before);
    }
}
