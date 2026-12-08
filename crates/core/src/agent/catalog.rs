//! The live model list of Codex (#341, #963): the models the settings offer and the recommended
//! model come from the installed CLI instead of a list kept by hand. Claude Code and Gemini CLI
//! need no list: their aliases (`opus`, `pro`, …) always run the newest model of that family.
//!
//! Codex answers `model/list` on its app server ([`super::codex_app::list_models`]). The list is
//! kept in `<state dir>/agent-models/codex.json` together with the CLI version and the time it
//! was read, and read again at most once a day or when the CLI version changes. When Codex cannot
//! be asked, the last list stays in use, else the built-in [`CODEX_MODELS`].
//!
//! The recommendation follows new models by rule ([`follow`]): model ids read
//! `gpt-<version>-<family>`; the built-in recommendation names the family (astra, the most
//! capable, for the chats and workers; luna, fast and affordable, for drafts and triage) and the
//! highest version of that family in the list wins. A family that is gone follows the `upgrade`
//! Codex names for the old model, else the CLI's own default model.

use super::AgentKind;
use super::model::{ANTIGRAVITY_MODELS, AgentStep, CODEX_MODELS, recommended};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A list is read again after this long (and whenever the CLI version changes).
pub const MAX_AGE_SECS: i64 = 24 * 60 * 60;

/// After a failed read, Codex is not asked again for this long, so a chat start never waits on
/// a broken CLI twice in a row.
const RETRY_AFTER_SECS: i64 = 10 * 60;

/// One model of the CLI's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedModel {
    /// The id the CLI takes (`-m`, `thread/start`'s `model`).
    pub id: String,
    /// The CLI's own display name; the id when it gives none.
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// Not offered (the CLI hides it); kept only for its `upgrade`.
    #[serde(default)]
    pub hidden: bool,
    /// The CLI's default model.
    #[serde(default)]
    pub is_default: bool,
    /// The model the CLI names as the successor of this one.
    #[serde(default)]
    pub upgrade: Option<String>,
}

/// One page of `model/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPage {
    pub models: Vec<ListedModel>,
    pub next_cursor: Option<String>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect())
}

/// The successor of a model: `upgrade` as an id, or the id inside `upgrade`/`upgradeInfo`.
fn upgrade_of(entry: &Value) -> Option<String> {
    ["upgrade", "upgradeInfo"].iter().find_map(|key| {
        let value = entry.get(*key)?;
        value
            .as_str()
            .map(str::to_owned)
            .or_else(|| text(value, "model"))
            .or_else(|| text(value, "id"))
            .filter(|id| plain_id(id))
    })
}

/// Whether `id` can be passed as a model id (no flag, no spaces or control characters).
#[must_use]
pub fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'))
}

/// Parses the `result` of one `model/list` answer: `data[]` with `id` (or `model`),
/// `displayName`, `description`, `hidden`, `isDefault` and `upgrade`, plus `nextCursor`. Entries
/// without a usable id are dropped; hidden ones are kept, marked.
#[must_use]
pub fn parse_model_page(result: &Value) -> ModelPage {
    let models = result
        .get("data")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let id = text(entry, "id")
                        .or_else(|| text(entry, "model"))
                        .filter(|id| plain_id(id))?;
                    Some(ListedModel {
                        label: text(entry, "displayName").unwrap_or_else(|| id.clone()),
                        description: text(entry, "description").unwrap_or_default(),
                        hidden: entry.get("hidden").and_then(Value::as_bool) == Some(true),
                        is_default: entry.get("isDefault").and_then(Value::as_bool) == Some(true),
                        upgrade: upgrade_of(entry),
                        id,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    ModelPage {
        models,
        next_cursor: text(result, "nextCursor"),
    }
}

/// The list as read from one CLI version, as kept in the cache file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexCatalog {
    /// The CLI's version as `--version` printed it (`codex-cli 0.169.0`).
    pub cli_version: String,
    /// Unix seconds of the read.
    pub read_at: i64,
    /// Every model in the CLI's order, hidden ones included.
    pub models: Vec<ListedModel>,
}

impl CodexCatalog {
    /// Whether the list may stay in use without asking the CLI: read by the same CLI version
    /// (an unknown version does not count as a change) and less than [`MAX_AGE_SECS`] ago.
    #[must_use]
    pub fn is_fresh(&self, version: Option<&str>, now: i64) -> bool {
        let same = version.is_none_or(|v| v.trim() == self.cli_version);
        same && (0..MAX_AGE_SECS).contains(&(now - self.read_at))
    }

    /// The models the settings offer: the CLI's order without the hidden ones.
    pub fn offered(&self) -> impl Iterator<Item = &ListedModel> {
        self.models.iter().filter(|m| !m.hidden)
    }

    /// Whether `id` is offered.
    #[must_use]
    pub fn offers(&self, id: &str) -> bool {
        self.offered().any(|m| m.id == id)
    }
}

/// `gpt-<version>-<family>` split into the version numbers and the family; `None` for an id of
/// another shape.
fn version_family(id: &str) -> Option<(Vec<u32>, &str)> {
    let rest = id.strip_prefix("gpt-")?;
    let (version, family) = rest.split_once('-')?;
    if family.is_empty() || !family.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
        return None;
    }
    let numbers = version
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u32>, _>>()
        .ok()?;
    Some((numbers, family))
}

/// The family of a model id (`astra` of `gpt-6.2-astra`).
#[must_use]
pub fn family(id: &str) -> Option<&str> {
    version_family(id).map(|(_, family)| family)
}

/// The model that follows `builtin` in `models` (see the module docs): the highest version of
/// `builtin`'s family among the offered models; when that family is gone, the offered `upgrade`
/// of `builtin` (or of the newest model of its family the list still names hidden); else the
/// CLI's default model; else the first offered one. `None` only for an empty list.
#[must_use]
pub fn follow(models: &[ListedModel], builtin: &str) -> Option<String> {
    let offered = || models.iter().filter(|m| !m.hidden);
    let offers = |id: &str| offered().any(|m| m.id == id);
    if let Some(wanted) = family(builtin) {
        let newest = offered()
            .filter_map(|m| version_family(&m.id).map(|(v, f)| (v, f, m)))
            .filter(|(_, f, _)| *f == wanted)
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, _, m)| m.id.clone());
        if newest.is_some() {
            return newest;
        }
        // The family is gone: the successor Codex names for the old model, or for the newest
        // model of the family the list still carries (hidden).
        let old = models.iter().find(|m| m.id == builtin).or_else(|| {
            models
                .iter()
                .filter_map(|m| version_family(&m.id).map(|(v, f)| (v, f, m)))
                .filter(|(_, f, _)| *f == wanted)
                .max_by(|a, b| a.0.cmp(&b.0))
                .map(|(_, _, m)| m)
        });
        if let Some(next) = old
            .and_then(|m| m.upgrade.as_deref())
            .filter(|id| offers(id))
        {
            return Some(next.to_owned());
        }
    } else if offers(builtin) {
        return Some(builtin.to_owned());
    }
    offered()
        .find(|m| m.is_default)
        .or_else(|| offered().next())
        .map(|m| m.id.clone())
}

/// Where the settings' list of an agent comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Read from the installed CLI (now or within the last day, same version).
    Cli,
    /// The CLI could not be asked now; its last list stays in use.
    Stale,
    /// Neither the CLI nor a kept list: Gitoodo's built-in list.
    BuiltIn,
    /// Aliases the CLI itself resolves to the newest model of each family (Claude Code, Gemini
    /// CLI); nothing to read.
    Aliases,
    /// The models of the providers set up in the agent itself (OpenCode, Pi, #1821): typed as
    /// the agent names them, empty runs its own default; the ACP agent takes none.
    Own,
}

/// The cache file below the state folder.
#[must_use]
pub fn cache_path(state_dir: &Path) -> PathBuf {
    state_dir.join("agent-models").join("codex.json")
}

/// The kept list, if one is there and readable.
#[must_use]
pub fn load_cache(path: &Path) -> Option<CodexCatalog> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Keeps `catalog` in `path` (best effort; a failure only means the next start asks again).
pub fn save_cache(path: &Path, catalog: &CodexCatalog) {
    let Ok(bytes) = serde_json::to_vec_pretty(catalog) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[derive(Default)]
struct Memory {
    catalog: Option<CodexCatalog>,
    /// Whether `catalog` failed to refresh on its last try (it is then [`Source::Stale`]).
    stale: bool,
    /// Unix seconds of the last failed read, for [`RETRY_AFTER_SECS`].
    failed_at: Option<i64>,
    /// The cache file was read into memory once.
    loaded: bool,
}

static MEMORY: Mutex<Memory> = Mutex::new(Memory {
    catalog: None,
    stale: false,
    failed_at: None,
    loaded: false,
});

fn memory() -> std::sync::MutexGuard<'static, Memory> {
    MEMORY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn default_cache_path() -> Option<PathBuf> {
    crate::paths::state_dir().ok().map(|dir| cache_path(&dir))
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Reads the kept list into memory once per process, so the model choice of a start uses the
/// last list read from the CLI even before this process asked it. The app and the dispatcher call
/// it at start; without it the built-in list applies until the first read.
pub fn warm() {
    let path = default_cache_path();
    let mut memory = memory();
    if memory.loaded {
        return;
    }
    memory.loaded = true;
    if memory.catalog.is_none() {
        memory.catalog = path.as_deref().and_then(load_cache);
    }
}

/// The Codex list in use right now: the last one read (memory), `None` before any.
#[must_use]
pub fn codex_snapshot() -> Option<CodexCatalog> {
    memory().catalog.clone()
}

/// Puts `catalog` in use (tests and callers that read it themselves).
pub fn set_codex_snapshot(catalog: Option<CodexCatalog>) {
    let mut memory = memory();
    memory.catalog = catalog;
    memory.stale = false;
    memory.failed_at = None;
}

/// The model `step` runs on `kind` unless the user chose another one: Codex's follows the list in
/// use ([`follow`] over [`recommended`]); Claude Code's and Gemini CLI's aliases follow by
/// themselves.
#[must_use]
pub fn current_recommended(kind: AgentKind, step: AgentStep) -> Option<String> {
    let builtin = recommended(kind, step)?;
    Some(follow_builtin(kind, builtin))
}

/// `builtin` (a built-in recommendation of `kind`) followed through the list in use.
#[must_use]
pub fn follow_builtin(kind: AgentKind, builtin: &str) -> String {
    if kind != AgentKind::Codex {
        return builtin.to_owned();
    }
    codex_snapshot()
        .and_then(|catalog| follow(&catalog.models, builtin))
        .unwrap_or_else(|| builtin.to_owned())
}

/// The Codex ids offered right now: the list in use, else [`CODEX_MODELS`].
#[must_use]
pub fn codex_ids() -> Vec<String> {
    codex_snapshot().map_or_else(
        || CODEX_MODELS.iter().map(|&id| id.to_owned()).collect(),
        |catalog| catalog.offered().map(|m| m.id.clone()).collect(),
    )
}

/// Whether Codex no longer offers `id` according to a list read from the CLI. With only the
/// built-in list nothing counts as gone (a newer CLI may offer models it does not know).
#[must_use]
pub fn codex_gone(id: &str) -> bool {
    codex_snapshot().is_some_and(|catalog| !catalog.offers(id))
}

/// The models of `agy models` (Antigravity): one `id<TAB>label` line per model; other lines (its
/// "Fetching available models..." and blank lines) are skipped. The CLI's first model is its
/// default.
#[must_use]
pub fn parse_antigravity_models(text: &str) -> Vec<ListedModel> {
    let mut models: Vec<ListedModel> = Vec::new();
    for line in text.lines() {
        let Some((id, label)) = line.split_once('\t') else {
            continue;
        };
        let id = id.trim();
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '/' | ':'));
        if !valid || models.iter().any(|m| m.id == id) {
            continue;
        }
        let label = label.trim();
        models.push(ListedModel {
            id: id.to_owned(),
            label: if label.is_empty() { id } else { label }
                .chars()
                .take(120)
                .collect(),
            description: String::new(),
            hidden: false,
            is_default: models.is_empty(),
            upgrade: None,
        });
    }
    models
}

static ANTIGRAVITY: Mutex<Option<CodexCatalog>> = Mutex::new(None);

fn antigravity_memory() -> std::sync::MutexGuard<'static, Option<CodexCatalog>> {
    ANTIGRAVITY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The cache file of Antigravity's list below the state folder.
#[must_use]
pub fn antigravity_cache_path(state_dir: &Path) -> PathBuf {
    state_dir.join("agent-models").join("antigravity.json")
}

/// Antigravity's list in use: the last one `agy models` gave (memory, else the kept file).
#[must_use]
pub fn antigravity_snapshot() -> Option<CodexCatalog> {
    let mut memory = antigravity_memory();
    if memory.is_none() {
        *memory = crate::paths::state_dir()
            .ok()
            .and_then(|dir| load_cache(&antigravity_cache_path(&dir)));
    }
    memory.clone()
}

/// Puts the list `agy models` just gave in use and keeps it (the login check reads it,
/// [`super::login::antigravity_check`]). An empty list changes nothing.
pub fn set_antigravity_models(models: Vec<ListedModel>, cli_version: Option<&str>) {
    if models.is_empty() {
        return;
    }
    let catalog = CodexCatalog {
        cli_version: cli_version.unwrap_or_default().trim().to_owned(),
        read_at: now(),
        models,
    };
    if antigravity_memory()
        .as_ref()
        .is_some_and(|kept| kept.models == catalog.models)
    {
        return;
    }
    if let Ok(dir) = crate::paths::state_dir() {
        save_cache(&antigravity_cache_path(&dir), &catalog);
    }
    *antigravity_memory() = Some(catalog);
}

/// The Antigravity ids offered right now: the list read from the CLI, else
/// [`ANTIGRAVITY_MODELS`].
#[must_use]
pub fn antigravity_ids() -> Vec<String> {
    antigravity_snapshot().map_or_else(
        || ANTIGRAVITY_MODELS.iter().map(|&id| id.to_owned()).collect(),
        |catalog| catalog.offered().map(|m| m.id.clone()).collect(),
    )
}

/// What one refresh decided, before it is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The kept list is fresh; no need to ask.
    Keep,
    /// Ask the CLI.
    Ask,
    /// A read failed a moment ago: keep what there is without asking.
    Wait,
}

/// Whether to ask the CLI now: not when the kept list is fresh for `version`, not again within
/// [`RETRY_AFTER_SECS`] of a failed read, else yes.
#[must_use]
pub fn plan(
    kept: Option<&CodexCatalog>,
    version: Option<&str>,
    failed_at: Option<i64>,
    now: i64,
) -> Plan {
    if kept.is_some_and(|c| c.is_fresh(version, now)) {
        Plan::Keep
    } else if failed_at.is_some_and(|at| (0..RETRY_AFTER_SECS).contains(&(now - at))) {
        Plan::Wait
    } else {
        Plan::Ask
    }
}

/// The result of a refresh: the list in use and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refreshed {
    pub source: Source,
    pub catalog: Option<CodexCatalog>,
}

/// Brings the Codex list up to date for the CLI at `program` (whose `--version` is `version`):
/// keeps a fresh list, else asks the CLI's `model/list` and keeps the answer; when that fails the
/// last list stays in use ([`Source::Stale`]), without one the built-in list
/// ([`Source::BuiltIn`]).
pub async fn refresh_codex(program: &Path, version: Option<&str>) -> Refreshed {
    warm();
    let version = version.map(str::trim).filter(|v| !v.is_empty());
    let (kept, failed_at, stale) = {
        let memory = memory();
        (memory.catalog.clone(), memory.failed_at, memory.stale)
    };
    let at = now();
    match plan(kept.as_ref(), version, failed_at, at) {
        Plan::Keep => {
            return Refreshed {
                source: if stale { Source::Stale } else { Source::Cli },
                catalog: kept,
            };
        }
        Plan::Wait => return fallback(kept),
        Plan::Ask => {}
    }
    match super::codex_app::list_models(program).await {
        Ok(models) if models.iter().any(|m| !m.hidden) => {
            let catalog = CodexCatalog {
                cli_version: version.unwrap_or_default().to_owned(),
                read_at: at,
                models,
            };
            if let Some(path) = default_cache_path() {
                save_cache(&path, &catalog);
            }
            tracing::info!(
                event = "agent.models_read",
                agent = "codex",
                version = %catalog.cli_version,
                models = catalog.offered().count(),
                "read the model list of the installed CLI"
            );
            let mut memory = memory();
            memory.catalog = Some(catalog.clone());
            memory.stale = false;
            memory.failed_at = None;
            Refreshed {
                source: Source::Cli,
                catalog: Some(catalog),
            }
        }
        result => {
            let error = result.err().unwrap_or_else(|| "empty list".to_owned());
            tracing::warn!(
                event = "agent.models_failed",
                agent = "codex",
                error = %error,
                "the model list could not be read; the last one stays in use"
            );
            {
                let mut memory = memory();
                memory.failed_at = Some(at);
                memory.stale = memory.catalog.is_some();
            }
            fallback(kept)
        }
    }
}

fn fallback(kept: Option<CodexCatalog>) -> Refreshed {
    Refreshed {
        source: if kept.is_some() {
            Source::Stale
        } else {
            Source::BuiltIn
        },
        catalog: kept,
    }
}

/// [`refresh_codex`] for the Codex the workers start (the program set for it under Settings →
/// Dispatcher, else the one found on this machine), with its `--version`. Nothing happens when
/// Codex is not installed.
pub async fn refresh_codex_worker(configured: Option<&str>) {
    let found = super::acp::readiness_at(
        AgentKind::Codex,
        super::acp::worker_binary(AgentKind::Codex),
        configured,
        &super::detect::search_dirs(),
        super::detect::home_dir().as_deref(),
        |_| None,
    );
    let path = match found {
        super::acp::AgentReadiness::Ready { path, .. }
        | super::acp::AgentReadiness::NotLoggedIn { path, .. } => path,
        super::acp::AgentReadiness::NotInstalled { .. } => return,
    };
    // Nothing to ask while the kept list is young: the version check costs a process start.
    let young =
        codex_snapshot().is_some_and(|c| (0..RETRY_AFTER_SECS).contains(&(now() - c.read_at)));
    if young {
        return;
    }
    let version = super::detect::probe_version(&path).await;
    refresh_codex(&path, version.as_deref()).await;
}

/// One model of the settings' picker: the id the CLI takes and, where the CLI names it, its
/// display name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelChoice {
    pub id: String,
    pub label: Option<String>,
}

/// The recommendation per step, as it applies now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recommendations {
    pub chat: String,
    pub drafting: String,
    pub orchestrator: String,
    /// The triage model ([`crate::triage::plan::current_recommended_model`]).
    pub triage: String,
}

/// The model list of one agent for the settings: the models in the CLI's order, the
/// recommendations, and where the list comes from and when it was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentModels {
    pub kind: AgentKind,
    pub source: Source,
    /// The CLI version that gave the list (`0.169.0`), for [`Source::Cli`] and [`Source::Stale`].
    pub cli_version: Option<String>,
    /// Unix seconds of the read, for [`Source::Cli`] and [`Source::Stale`].
    pub read_at: Option<i64>,
    pub models: Vec<ModelChoice>,
    pub recommended: Recommendations,
}

/// The version number of a `--version` line: `codex-cli 0.169.0` → `0.169.0`.
#[must_use]
pub fn version_number(line: &str) -> String {
    line.split_whitespace()
        .rev()
        .find(|part| part.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(line)
        .trim()
        .to_owned()
}

/// The settings' list of `kind`. Codex takes `codex` (a list read from the CLI, `source` says
/// how fresh) or, without one, the built-in list; Claude Code and Gemini CLI offer their aliases.
#[must_use]
pub fn agent_models(kind: AgentKind, source: Source, codex: Option<&CodexCatalog>) -> AgentModels {
    let builtin = |ids: &[&str]| -> Vec<ModelChoice> {
        ids.iter()
            .map(|&id| ModelChoice {
                id: id.to_owned(),
                label: None,
            })
            .collect()
    };
    let pick = |builtin: &str| match (kind, codex) {
        (AgentKind::Codex, Some(c)) => {
            follow(&c.models, builtin).unwrap_or_else(|| builtin.to_owned())
        }
        _ => builtin.to_owned(),
    };
    let step = |step| recommended(kind, step).map(pick).unwrap_or_default();
    let recommended = Recommendations {
        chat: step(AgentStep::Chat),
        drafting: step(AgentStep::Drafting),
        orchestrator: step(AgentStep::Orchestrator),
        triage: pick(crate::triage::plan::recommended_model(kind)),
    };
    let (source, cli_version, read_at, models) = match (kind, codex) {
        (AgentKind::ClaudeCode, _) => (Source::Aliases, None, None, builtin(&super::model::MODELS)),
        (AgentKind::Gemini, _) => (
            Source::Aliases,
            None,
            None,
            builtin(&super::model::GEMINI_MODELS),
        ),
        (AgentKind::Codex, Some(c)) => (
            source,
            Some(version_number(&c.cli_version)).filter(|v| !v.is_empty()),
            Some(c.read_at),
            c.offered()
                .map(|m| ModelChoice {
                    id: m.id.clone(),
                    label: Some(m.label.clone()).filter(|l| *l != m.id),
                })
                .collect(),
        ),
        (AgentKind::Codex, None) => (Source::BuiltIn, None, None, builtin(&CODEX_MODELS)),
        (AgentKind::Antigravity, _) => match antigravity_snapshot() {
            Some(c) => (
                Source::Cli,
                Some(version_number(&c.cli_version)).filter(|v| !v.is_empty()),
                Some(c.read_at),
                c.offered()
                    .map(|m| ModelChoice {
                        id: m.id.clone(),
                        label: Some(m.label.clone()).filter(|l| *l != m.id),
                    })
                    .collect(),
            ),
            None => (Source::BuiltIn, None, None, builtin(&ANTIGRAVITY_MODELS)),
        },
        (AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp, _) => {
            (Source::Own, None, None, Vec::new())
        }
    };
    AgentModels {
        kind,
        source,
        cli_version,
        read_at,
        models,
        recommended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model(id: &str) -> ListedModel {
        ListedModel {
            id: id.into(),
            label: id.to_uppercase(),
            description: String::new(),
            hidden: false,
            is_default: false,
            upgrade: None,
        }
    }

    fn ids(models: &[ListedModel]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn a_page_reads_ids_names_flags_and_the_cursor() {
        let page = parse_model_page(&json!({
            "data": [
                {"id": "gpt-6.2-sol", "model": "gpt-6.2-sol", "displayName": "GPT-6.2-Sol",
                 "description": "Fast, go-to model", "hidden": false, "isDefault": true,
                 "upgrade": null, "supportedReasoningEfforts": []},
                {"model": "gpt-6.2-astra", "displayName": "GPT-6.2-Astra"},
                {"id": "gpt-5-old", "hidden": true, "upgrade": "gpt-6.2-sol"},
                {"id": "--flag"},
                {"displayName": "no id"},
                {"id": "gpt-6-luna", "upgradeInfo": {"model": "gpt-6.2-luna"}}
            ],
            "nextCursor": "page-2"
        }));
        assert_eq!(
            ids(&page.models),
            ["gpt-6.2-sol", "gpt-6.2-astra", "gpt-5-old", "gpt-6-luna"]
        );
        assert_eq!(page.models[0].label, "GPT-6.2-Sol");
        assert!(page.models[0].is_default);
        assert_eq!(page.models[0].description, "Fast, go-to model");
        assert!(page.models[2].hidden);
        assert_eq!(page.models[2].upgrade.as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(page.models[3].upgrade.as_deref(), Some("gpt-6.2-luna"));
        assert_eq!(page.models[3].label, "gpt-6-luna");
        assert_eq!(page.next_cursor.as_deref(), Some("page-2"));
        let last = parse_model_page(&json!({"data": [], "nextCursor": null}));
        assert_eq!(last.next_cursor, None);
        assert!(parse_model_page(&json!({})).models.is_empty());
    }

    #[test]
    fn hidden_models_are_not_offered() {
        let mut hidden = model("gpt-6-secret");
        hidden.hidden = true;
        let catalog = CodexCatalog {
            cli_version: "codex-cli 0.169.0".into(),
            read_at: 0,
            models: vec![model("gpt-6.2-sol"), hidden],
        };
        assert!(catalog.offers("gpt-6.2-sol"));
        assert!(!catalog.offers("gpt-6-secret"));
        assert_eq!(catalog.offered().count(), 1);
    }

    #[test]
    fn the_newest_model_of_the_recommended_family_wins() {
        let today = [
            "gpt-6.2-sol",
            "gpt-6.2-astra",
            "gpt-6.1-terra",
            "gpt-6.1-sol",
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6-luna",
            "gpt-5.6-sol",
            "gpt-5.6-terra",
            "gpt-5.6-luna",
        ]
        .map(model);
        assert_eq!(
            follow(&today, "gpt-6-astra").as_deref(),
            Some("gpt-6.2-astra")
        );
        assert_eq!(follow(&today, "gpt-6-luna").as_deref(), Some("gpt-6-luna"));
        // A newer release is picked up without an app update; 6.10 is newer than 6.9.
        let mut later = today.to_vec();
        later.push(model("gpt-6.9-astra"));
        later.push(model("gpt-6.10-astra"));
        later.push(model("gpt-7-luna"));
        assert_eq!(
            follow(&later, "gpt-6-astra").as_deref(),
            Some("gpt-6.10-astra")
        );
        assert_eq!(follow(&later, "gpt-6-luna").as_deref(), Some("gpt-7-luna"));
        // A hidden newer model is not recommended.
        let mut hidden = model("gpt-8-astra");
        hidden.hidden = true;
        later.push(hidden);
        assert_eq!(
            follow(&later, "gpt-6-astra").as_deref(),
            Some("gpt-6.10-astra")
        );
    }

    #[test]
    fn a_family_that_is_gone_follows_its_upgrade_then_the_default() {
        let mut old = model("gpt-6-astra");
        old.hidden = true;
        old.upgrade = Some("gpt-7-nova".into());
        let mut default = model("gpt-7-sol");
        default.is_default = true;
        let list = vec![model("gpt-7-nova"), default.clone(), old];
        assert_eq!(follow(&list, "gpt-6-astra").as_deref(), Some("gpt-7-nova"));
        // Without an upgrade (or one the list does not offer): the CLI's default model.
        let list = vec![model("gpt-7-nova"), default.clone()];
        assert_eq!(follow(&list, "gpt-6-astra").as_deref(), Some("gpt-7-sol"));
        let mut gone = model("gpt-6-astra");
        gone.hidden = true;
        gone.upgrade = Some("gpt-9-missing".into());
        let list = vec![model("gpt-7-nova"), default, gone];
        assert_eq!(follow(&list, "gpt-6-astra").as_deref(), Some("gpt-7-sol"));
        // No default either: the first offered model; nothing at all: none.
        assert_eq!(
            follow(&[model("gpt-7-nova")], "gpt-6-astra").as_deref(),
            Some("gpt-7-nova")
        );
        assert_eq!(follow(&[], "gpt-6-astra"), None);
    }

    #[test]
    fn a_list_is_fresh_for_a_day_and_the_same_version() {
        let catalog = CodexCatalog {
            cli_version: "codex-cli 0.169.0".into(),
            read_at: 1_000_000,
            models: vec![model("gpt-6.2-sol")],
        };
        let v = Some("codex-cli 0.169.0");
        assert!(catalog.is_fresh(v, 1_000_000));
        assert!(catalog.is_fresh(v, 1_000_000 + MAX_AGE_SECS - 1));
        assert!(!catalog.is_fresh(v, 1_000_000 + MAX_AGE_SECS));
        // A clock set back does not keep a list forever.
        assert!(!catalog.is_fresh(v, 999_000));
        assert!(!catalog.is_fresh(Some("codex-cli 0.170.0"), 1_000_010));
        assert!(catalog.is_fresh(None, 1_000_010));
        assert_eq!(plan(Some(&catalog), v, None, 1_000_010), Plan::Keep);
        assert_eq!(
            plan(Some(&catalog), Some("codex-cli 0.170.0"), None, 1_000_010),
            Plan::Ask
        );
        assert_eq!(plan(None, v, None, 5), Plan::Ask);
        // Not again right after a failed read; again after the pause.
        assert_eq!(plan(None, v, Some(100), 100 + 60), Plan::Wait);
        assert_eq!(plan(None, v, Some(100), 100 + RETRY_AFTER_SECS), Plan::Ask);
    }

    #[test]
    fn the_cache_file_round_trips_and_a_broken_one_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = cache_path(dir.path());
        assert_eq!(load_cache(&path), None);
        let catalog = CodexCatalog {
            cli_version: "codex-cli 0.169.0".into(),
            read_at: 42,
            models: vec![model("gpt-6.2-sol")],
        };
        save_cache(&path, &catalog);
        assert_eq!(load_cache(&path), Some(catalog));
        std::fs::write(&path, "{").unwrap();
        assert_eq!(load_cache(&path), None);
    }

    #[test]
    fn falls_back_to_the_last_list_then_the_built_in_one() {
        let kept = CodexCatalog {
            cli_version: "codex-cli 0.169.0".into(),
            read_at: 1,
            models: vec![model("gpt-6.2-sol")],
        };
        assert_eq!(fallback(Some(kept.clone())).source, Source::Stale);
        assert_eq!(fallback(Some(kept.clone())).catalog, Some(kept));
        assert_eq!(fallback(None).source, Source::BuiltIn);
    }

    #[test]
    fn the_settings_list_names_its_source_and_the_recommendations() {
        let mut sol = model("gpt-6.2-sol");
        sol.label = "GPT-6.2-Sol".into();
        let mut hidden = model("gpt-6-secret");
        hidden.hidden = true;
        let catalog = CodexCatalog {
            cli_version: "codex-cli 0.169.0".into(),
            read_at: 1_700_000_000,
            models: vec![sol, model("gpt-6.2-astra"), hidden, model("gpt-6-luna")],
        };
        let live = agent_models(AgentKind::Codex, Source::Cli, Some(&catalog));
        assert_eq!(live.source, Source::Cli);
        assert_eq!(live.cli_version.as_deref(), Some("0.169.0"));
        assert_eq!(live.read_at, Some(1_700_000_000));
        let ids: Vec<_> = live.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gpt-6.2-sol", "gpt-6.2-astra", "gpt-6-luna"]);
        assert_eq!(live.models[0].label.as_deref(), Some("GPT-6.2-Sol"));
        assert_eq!(live.recommended.chat, "gpt-6.2-astra");
        assert_eq!(live.recommended.orchestrator, "gpt-6.2-astra");
        assert_eq!(live.recommended.drafting, "gpt-6-luna");
        assert_eq!(live.recommended.triage, "gpt-6-luna");
        let built_in = agent_models(AgentKind::Codex, Source::Stale, None);
        assert_eq!(built_in.source, Source::BuiltIn);
        assert_eq!(built_in.models.len(), CODEX_MODELS.len());
        assert_eq!(built_in.cli_version, None);
        let claude = agent_models(AgentKind::ClaudeCode, Source::Cli, Some(&catalog));
        assert_eq!(claude.source, Source::Aliases);
        assert_eq!(claude.recommended.chat, "opus");
        assert_eq!(claude.recommended.triage, "haiku");
        assert_eq!(version_number("codex-cli 0.169.0"), "0.169.0");
        assert_eq!(version_number("0.40.1"), "0.40.1");
    }

    #[test]
    fn ids_of_other_shapes_have_no_family() {
        assert_eq!(family("gpt-6.2-astra"), Some("astra"));
        assert_eq!(family("gpt-6-luna"), Some("luna"));
        assert_eq!(family("opus"), None);
        assert_eq!(family("gpt-x-astra"), None);
        assert_eq!(family("o9-mini"), None);
        // A built-in id of another shape stays when the list offers it.
        assert_eq!(
            follow(&[model("o9-mini"), model("gpt-7-sol")], "o9-mini").as_deref(),
            Some("o9-mini")
        );
    }
}
