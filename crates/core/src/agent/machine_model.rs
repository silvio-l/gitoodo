//! The worker model per machine: each machine runs the model its own agent CLI offers. The
//! settings' list and recommendation come from this computer's CLI ([`super::catalog`]); a worker
//! machine may run an older CLI, or another login whose plan lacks a model, and an id this
//! computer offers then stops the worker there at its first request ("The 'gpt-…' model is not
//! supported when using Codex with a ChatGPT account.").
//!
//! - **Before the start.** Every worker machine reads its own Codex list with the same reader as
//!   this computer and reports it ([`AgentOffer`], `report.agents`). [`pick`] keeps the chosen
//!   model where the machine offers it and otherwise takes the machine's own recommendation, or
//!   the agent's own default (no `--model`). A machine that reports no list (an older build, or
//!   its CLI could not be asked) keeps the chosen id only when its CLI is at least as new as the
//!   one the list came from.
//! - **During the run.** A worker whose screen shows the agent refusing its model
//!   ([`screen_refusal`], the triage classifier's model patterns on the agent's error line) is
//!   ended and started once more on the same machine with the fallback; the refused model is
//!   noted for that machine and agent for [`REFUSED_SECS`] ([`Refusals`]), so the next starts
//!   skip it. Documented in `docs/orchestrator/dispatcher.md` ("Worker model per machine").

use super::AgentKind;
use super::catalog::CodexCatalog;
use crate::triage::agent::CallError;
use serde::{Deserialize, Serialize};

/// How long a model an agent refused on a machine is passed over there.
pub const REFUSED_SECS: i64 = 6 * 60 * 60;

/// What one machine's agent offers, as that machine read it (`report.agents` of a satellite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentOffer {
    pub agent: AgentKind,
    /// The CLI's version number (`0.162.1`); absent when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The model ids the CLI offers, in its order; absent where the agent takes aliases (Claude
    /// Code, Gemini CLI) or no list could be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    /// The workers' recommended model on that list ([`super::catalog::follow`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
}

/// The offer of a Codex whose `--version` printed `version` and whose list is `catalog`.
#[must_use]
pub fn codex_offer(catalog: Option<&CodexCatalog>, version: Option<&str>) -> AgentOffer {
    let version = version
        .map(super::catalog::version_number)
        .filter(|v| !v.is_empty())
        .or_else(|| {
            catalog
                .map(|c| super::catalog::version_number(&c.cli_version))
                .filter(|v| !v.is_empty())
        });
    let builtin =
        super::model::recommended(AgentKind::Codex, super::model::AgentStep::Orchestrator);
    AgentOffer {
        agent: AgentKind::Codex,
        version,
        models: catalog.map(|c| c.offered().map(|m| m.id.clone()).collect()),
        recommended: catalog
            .zip(builtin)
            .and_then(|(c, builtin)| super::catalog::follow(&c.models, builtin)),
    }
}

/// Reports the installed agents independently. Pi provider names and model ids are local
/// to its installation, even when two machines have the same Pi version.
pub async fn read_here() -> Vec<AgentOffer> {
    let (codex, pi) = tokio::join!(read_codex_offer(), read_pi_offer());
    codex.into_iter().chain(pi).collect()
}

async fn read_pi_offer() -> Option<AgentOffer> {
    let dirs = super::detect::search_dirs();
    let pi = super::detect::detect_program_in("pi", &dirs)?;
    read_pi_models(&pi).await.map(|models| AgentOffer {
        agent: AgentKind::Pi,
        version: None,
        models: Some(models),
        recommended: None,
    })
}

/// Provider-qualified ids advertised by the selected Pi executable on this host.
pub async fn read_pi_models(pi: &std::path::Path) -> Option<Vec<String>> {
    let dirs = super::detect::search_dirs();
    let mut command = tokio::process::Command::new(pi);
    command
        .args(["--offline", "--no-extensions", "--list-models"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    super::env::apply(&mut command, super::detect::launch_env(pi, &dirs));
    let output = tokio::time::timeout(std::time::Duration::from_secs(10), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text
        .lines()
        .skip_while(|line| !line.split_whitespace().take(2).eq(["provider", "model"]));
    lines.next()?;
    let models = lines
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(format!("{}/{}", fields.next()?, fields.next()?))
        })
        .collect();
    Some(models)
}

/// A provider-qualified Pi model belongs to the machine that configured it. A satellite
/// without a matching catalogue must wait instead of repeatedly failing at startup.
pub fn takes_pi_model(offers: Option<&[AgentOffer]>, model: Option<&str>) -> bool {
    let Some(model) = model.filter(|m| m.contains('/')) else {
        return true;
    };
    let base = model
        .rsplit_once(':')
        .filter(|(_, level)| {
            matches!(
                *level,
                "off" | "minimal" | "low" | "medium" | "high" | "xhigh"
            )
        })
        .map_or(model, |(base, _)| base);
    offers
        .unwrap_or_default()
        .iter()
        .filter(|o| o.agent == AgentKind::Pi)
        .filter_map(|o| o.models.as_ref())
        .flatten()
        .any(|m| m.eq_ignore_ascii_case(model) || m.eq_ignore_ascii_case(base))
}

async fn read_codex_offer() -> Option<AgentOffer> {
    let found = super::acp::readiness_at(
        AgentKind::Codex,
        super::acp::worker_binary(AgentKind::Codex),
        None,
        &super::detect::search_dirs(),
        super::detect::home_dir().as_deref(),
        |_| None,
    );
    let path = match found {
        super::acp::AgentReadiness::Ready { path, .. }
        | super::acp::AgentReadiness::NotLoggedIn { path, .. } => path,
        super::acp::AgentReadiness::NotInstalled { .. } => return None,
    };
    let version = super::detect::probe_version(&path).await;
    let refreshed = super::catalog::refresh_codex(&path, version.as_deref()).await;
    Some(codex_offer(refreshed.catalog.as_ref(), version.as_deref()))
}

/// Why a machine's worker does not run the chosen model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The machine's list lacks it.
    NotOffered,
    /// No list from the machine, and its CLI is older than the one the list came from.
    OlderVersion,
    /// Nothing known about the machine's CLI (an older build reports nothing).
    Unknown,
    /// The agent there refused it in a run ([`Refusals`]).
    Refused,
}

impl Why {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotOffered => "not_offered",
            Self::OlderVersion => "older_version",
            Self::Unknown => "unknown",
            Self::Refused => "refused",
        }
    }
}

/// The model a worker runs on one machine: `model` (`None`: the agent's own default, no
/// `--model`), and why it is not the chosen one (`None`: it is).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub model: Option<String>,
    pub why: Option<Why>,
}

impl Pick {
    fn keep(model: Option<&str>) -> Self {
        Self {
            model: model.map(str::to_owned),
            why: None,
        }
    }
}

/// The machine a worker starts on.
#[derive(Debug, Clone, Copy)]
pub enum Machine<'a> {
    /// This computer: the settings' list is its own; `recommended` is its recommendation.
    Here { recommended: Option<&'a str> },
    /// A worker machine with what it reported (`None`: nothing, an older build).
    Worker(Option<&'a AgentOffer>),
}

/// The model a worker of `kind` runs on `machine` when `chosen` is the model from the settings
/// (`None`: the agent's default already). `list_version` is the CLI version this computer's list
/// came from; `refused` says whether the agent refused a model on that machine lately.
///
/// - Claude Code and Gemini CLI take aliases every version knows: the chosen one, unless refused.
/// - Codex here: the chosen one, unless refused; then this computer's recommendation.
/// - Codex on a worker machine with a list: the chosen one where it is offered and not refused,
///   else the machine's recommendation where that is offered and not refused, else the default.
/// - Codex on a worker machine without a list: the chosen one when its CLI is at least as new as
///   `list_version`, else the default (an older CLI, or nothing known).
#[must_use]
pub fn pick(
    kind: AgentKind,
    chosen: Option<&str>,
    list_version: Option<&str>,
    machine: Machine<'_>,
    refused: &dyn Fn(&str) -> bool,
) -> Pick {
    let Some(chosen) = chosen else {
        return Pick::keep(None);
    };
    let usable = |id: &str| !refused(id);
    if kind != AgentKind::Codex {
        return if usable(chosen) {
            Pick::keep(Some(chosen))
        } else {
            Pick {
                model: None,
                why: Some(Why::Refused),
            }
        };
    }
    let offer = match machine {
        Machine::Here { recommended } => {
            if usable(chosen) {
                return Pick::keep(Some(chosen));
            }
            return Pick {
                model: recommended
                    .filter(|r| *r != chosen && usable(r))
                    .map(str::to_owned),
                why: Some(Why::Refused),
            };
        }
        Machine::Worker(None) => {
            return Pick {
                model: None,
                why: Some(Why::Unknown),
            };
        }
        Machine::Worker(Some(offer)) => offer,
    };
    if let Some(models) = &offer.models {
        let offered = |id: &str| models.iter().any(|m| m == id);
        if offered(chosen) && usable(chosen) {
            return Pick::keep(Some(chosen));
        }
        let why = if offered(chosen) {
            Why::Refused
        } else {
            Why::NotOffered
        };
        return Pick {
            model: offer
                .recommended
                .as_deref()
                .filter(|r| *r != chosen && offered(r) && usable(r))
                .map(str::to_owned),
            why: Some(why),
        };
    }
    let version = |v: Option<&str>| v.and_then(super::worker::codex_version);
    match (version(offer.version.as_deref()), version(list_version)) {
        (Some(there), Some(here)) if there >= here && usable(chosen) => Pick::keep(Some(chosen)),
        (Some(there), Some(here)) if there >= here => Pick {
            model: None,
            why: Some(Why::Refused),
        },
        (Some(_), Some(_)) => Pick {
            model: None,
            why: Some(Why::OlderVersion),
        },
        _ => Pick {
            model: None,
            why: Some(Why::Unknown),
        },
    }
}

/// A machine whose workers do not run the chosen model, for the settings' note (`status.
/// machine_models`): names and model ids only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineModel {
    /// The machine's name for people (this computer: its own name).
    pub host: String,
    /// This computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    pub agent: AgentKind,
    /// The model chosen in the settings.
    pub chosen: String,
    /// The model its workers run instead; absent: the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses: Option<String>,
    pub why: Why,
    /// The agent's version there, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The models agents refused per machine, each until [`REFUSED_SECS`] after the refusal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refusals {
    entries: Vec<Refusal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    host: String,
    agent: AgentKind,
    model: String,
    until: i64,
}

impl Refusals {
    /// Notes that `agent` on `host` refused `model` at `now`.
    pub fn note(&mut self, host: &str, agent: AgentKind, model: &str, now: i64) {
        self.entries.retain(|r| r.until > now);
        self.entries
            .retain(|r| !(r.host == host && r.agent == agent && r.model == model));
        self.entries.push(Refusal {
            host: host.to_owned(),
            agent,
            model: model.to_owned(),
            until: now + REFUSED_SECS,
        });
    }

    /// Whether `agent` on `host` refused `model` within [`REFUSED_SECS`] before `now`.
    #[must_use]
    pub fn refused(&self, host: &str, agent: AgentKind, model: &str, now: i64) -> bool {
        self.entries
            .iter()
            .any(|r| r.host == host && r.agent == agent && r.model == model && r.until > now)
    }

    /// The machines and agents with a refusal in force at `now`.
    #[must_use]
    pub fn held(&self, now: i64) -> Vec<(String, AgentKind)> {
        let mut held: Vec<(String, AgentKind)> = Vec::new();
        for r in self.entries.iter().filter(|r| r.until > now) {
            if !held.iter().any(|(h, a)| *h == r.host && *a == r.agent) {
                held.push((r.host.clone(), r.agent));
            }
        }
        held
    }
}

/// How many of the last screen lines are looked at: the agent's error sits right above its
/// input box and footer.
const LOOK_LINES: usize = 16;

/// The longest error a refusal is read from, in lines (a long JSON message wraps).
const ERROR_LINES: usize = 6;

/// Whether the lines of `screen` (a worker's visible rows or its recent plain output) end with
/// `kind` refusing its model: an error line of the agent (Codex: `■ …`; Claude Code: `⎿ API
/// Error …` or its note on the selected model) near the end, which the triage classifier
/// ([`crate::triage::agent::cause`]) reads as [`CallError::Model`]. A wrapped message is read
/// joined. Text the agent only shows (a diff, a file) never starts with such a mark, so it
/// does not count. Gemini CLI, OpenCode, Pi and an ACP agent run headless and exit on such an
/// error; they are not read here.
#[must_use]
pub fn screen_refusal(kind: AgentKind, screen: &str) -> bool {
    if kind == AgentKind::Gemini {
        return false;
    }
    let lines: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = &lines[lines.len().saturating_sub(LOOK_LINES)..];
    tail.iter().enumerate().any(|(at, line)| {
        if !error_line(kind, line) {
            return false;
        }
        let rest = &tail[at..tail.len().min(at + ERROR_LINES)];
        // A message wrapped at a blank reads with one; one wrapped inside a word without.
        [rest.join(" "), rest.join("")].iter().any(|text| {
            matches!(
                crate::triage::agent::cause(kind, text),
                Some(CallError::Model)
            )
        })
    })
}

/// Whether the last output of a run that exited without its result (Gemini CLI, Antigravity,
/// OpenCode, Pi, an ACP agent) is its refusal of the model (#2269): an error line near the end
/// whose message ([`crate::triage::agent::cause`]) reads as [`CallError::Model`]. Such an agent
/// exits on the error instead of showing it at a prompt ([`screen_refusal`]); the run's end
/// reads it, so the worker gets the machine's fallback model like the others.
#[must_use]
pub fn exit_refusal(kind: AgentKind, output: &str) -> bool {
    if !matches!(
        kind,
        AgentKind::Gemini
            | AgentKind::Antigravity
            | AgentKind::OpenCode
            | AgentKind::Pi
            | AgentKind::Acp
    ) {
        return false;
    }
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = &lines[lines.len().saturating_sub(LOOK_LINES)..];
    tail.iter().enumerate().any(|(at, line)| {
        if (kind == AgentKind::Antigravity && !error_line(kind, line))
            || !line.to_lowercase().contains("error")
        {
            return false;
        }
        let rest = &tail[at..tail.len().min(at + ERROR_LINES)];
        [rest.join(" "), rest.join("")].iter().any(|text| {
            matches!(
                crate::triage::agent::cause(kind, text),
                Some(CallError::Model)
            )
        })
    })
}

/// Whether `line` (trimmed) starts an error the agent shows for its request.
fn error_line(kind: AgentKind, line: &str) -> bool {
    match kind {
        AgentKind::Codex => line.starts_with('■'),
        AgentKind::ClaudeCode => {
            let rest = line.trim_start_matches(['⎿', ' ']);
            line.starts_with('⎿')
                && (rest.starts_with("API Error") || rest.contains("the selected model"))
        }
        // Antigravity shows an error of its request as a line of its own, read by the run's
        // hooks and its screen; headless agents exit with their error, which the run's end
        // reads ([`exit_refusal`]).
        AgentKind::Antigravity => {
            let Some(rest) = line.strip_prefix(['✕', '✖']) else {
                return false;
            };
            let rest = rest.trim_start_matches([' ', '[']).to_ascii_lowercase();
            rest.starts_with("api error:") || rest.starts_with("error:")
        }
        AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => false,
    }
}

/// `args` of a worker with its `--model` replaced by `model`, or dropped for `None` (the agent's
/// default). The value goes where it was; a command line without one gets it before the
/// prompt (`--` for Codex, else the last argument).
#[must_use]
pub fn with_model(args: &[String], model: Option<&str>) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut placed = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--model" && i + 1 < args.len() {
            if let Some(model) = model {
                out.extend(["--model".to_owned(), model.to_owned()]);
            }
            placed = true;
            i += 2;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    if !placed && let Some(model) = model {
        let at = out
            .iter()
            .position(|a| a == "--")
            .unwrap_or(out.len().saturating_sub(1));
        out.splice(at..at, ["--model".to_owned(), model.to_owned()]);
    }
    out
}

/// The `--model` of a worker's `args`; `None` when it runs the agent's default.
#[must_use]
pub fn model_of(args: &[String]) -> Option<&str> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args[..end]
        .windows(2)
        .find(|w| w[0] == "--model")
        .map(|w| w[1].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::catalog::ListedModel;

    #[test]
    fn pi_placement_requires_the_selected_provider_on_the_worker_machine() {
        let offers = [AgentOffer {
            agent: AgentKind::Pi,
            version: None,
            models: Some(vec!["other/qwen".into()]),
            recommended: None,
        }];
        assert!(!takes_pi_model(Some(&offers), Some("strata/qwen")));
        assert!(!takes_pi_model(None, Some("strata/qwen")));
        assert!(takes_pi_model(Some(&offers), Some("other/qwen:medium")));
        assert!(takes_pi_model(None, None));
    }

    fn offer(version: Option<&str>, models: Option<&[&str]>, rec: Option<&str>) -> AgentOffer {
        AgentOffer {
            agent: AgentKind::Codex,
            version: version.map(str::to_owned),
            models: models.map(|m| m.iter().map(|&s| s.to_owned()).collect()),
            recommended: rec.map(str::to_owned),
        }
    }

    const NONE: &dyn Fn(&str) -> bool = &|_| false;

    fn codex(chosen: &str, machine: Machine<'_>, refused: &dyn Fn(&str) -> bool) -> Pick {
        pick(
            AgentKind::Codex,
            Some(chosen),
            Some("0.169.0"),
            machine,
            refused,
        )
    }

    #[test]
    fn a_machine_that_offers_the_model_runs_it() {
        let there = offer(
            Some("0.169.0"),
            Some(&["gpt-6.2-astra", "gpt-6-astra"]),
            Some("gpt-6.2-astra"),
        );
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&there)), NONE),
            Pick::keep(Some("gpt-6.2-astra"))
        );
    }

    /// hpbox: Codex 0.162.1 there does not offer the model this computer's 0.169.0 recommends.
    #[test]
    fn a_machine_without_the_model_runs_its_own_recommendation_or_the_default() {
        let there = offer(
            Some("0.162.1"),
            Some(&["gpt-6.1-sol", "gpt-6-astra", "gpt-6-luna"]),
            Some("gpt-6-astra"),
        );
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&there)), NONE),
            Pick {
                model: Some("gpt-6-astra".to_owned()),
                why: Some(Why::NotOffered)
            }
        );
        // Its recommendation refused there too: the agent's default.
        let refused = |m: &str| m == "gpt-6-astra";
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&there)), &refused),
            Pick {
                model: None,
                why: Some(Why::NotOffered)
            }
        );
        // A recommendation the list does not carry is not trusted either.
        let odd = offer(Some("0.162.1"), Some(&["gpt-6-luna"]), Some("gpt-6-astra"));
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&odd)), NONE).model,
            None
        );
    }

    #[test]
    fn a_machine_without_a_list_keeps_the_model_only_on_a_cli_as_new() {
        let newer = offer(Some("0.170.0"), None, None);
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&newer)), NONE),
            Pick::keep(Some("gpt-6.2-astra"))
        );
        let same = offer(Some("0.169.0"), None, None);
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&same)), NONE).why,
            None
        );
        let older = offer(Some("0.162.1"), None, None);
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&older)), NONE),
            Pick {
                model: None,
                why: Some(Why::OlderVersion)
            }
        );
        // No version there, or none for this computer's list: nothing to compare.
        let blind = offer(None, None, None);
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(Some(&blind)), NONE).why,
            Some(Why::Unknown)
        );
        assert_eq!(
            pick(
                AgentKind::Codex,
                Some("gpt-6.2-astra"),
                None,
                Machine::Worker(Some(&newer)),
                NONE
            )
            .model,
            None
        );
    }

    /// An older build reports nothing: its Codex may be any version, so it runs its default.
    #[test]
    fn a_machine_that_reports_nothing_runs_the_agents_default() {
        assert_eq!(
            codex("gpt-6.2-astra", Machine::Worker(None), NONE),
            Pick {
                model: None,
                why: Some(Why::Unknown)
            }
        );
    }

    #[test]
    fn this_computer_keeps_its_choice_until_its_agent_refuses_it() {
        let here = Machine::Here {
            recommended: Some("gpt-6.2-astra"),
        };
        assert_eq!(
            codex("gpt-6.2-sol", here, NONE),
            Pick::keep(Some("gpt-6.2-sol"))
        );
        let refused = |m: &str| m == "gpt-6.2-sol";
        assert_eq!(
            codex("gpt-6.2-sol", here, &refused).model.as_deref(),
            Some("gpt-6.2-astra")
        );
        let both = |m: &str| m.starts_with("gpt-6.2");
        assert_eq!(codex("gpt-6.2-sol", here, &both).model, None);
    }

    #[test]
    fn aliases_stay_unless_refused_and_no_choice_stays_none() {
        for kind in [AgentKind::ClaudeCode, AgentKind::Gemini] {
            let p = pick(kind, Some("opus"), None, Machine::Worker(None), NONE);
            assert_eq!(p, Pick::keep(Some("opus")));
            let refused = |m: &str| m == "opus";
            let p = pick(kind, Some("opus"), None, Machine::Worker(None), &refused);
            assert_eq!(p.model, None);
            assert_eq!(p.why, Some(Why::Refused));
        }
        assert_eq!(
            pick(AgentKind::Codex, None, None, Machine::Worker(None), NONE),
            Pick::keep(None)
        );
    }

    #[test]
    fn a_refusal_holds_for_its_machine_and_agent_for_a_while() {
        let mut refusals = Refusals::default();
        refusals.note("hpbox", AgentKind::Codex, "gpt-6.2-astra", 1_000);
        assert!(refusals.refused("hpbox", AgentKind::Codex, "gpt-6.2-astra", 1_001));
        assert!(!refusals.refused("ubu", AgentKind::Codex, "gpt-6.2-astra", 1_001));
        assert!(!refusals.refused("hpbox", AgentKind::ClaudeCode, "gpt-6.2-astra", 1_001));
        assert!(!refusals.refused("hpbox", AgentKind::Codex, "gpt-6-astra", 1_001));
        assert_eq!(
            refusals.held(1_001),
            vec![("hpbox".to_owned(), AgentKind::Codex)]
        );
        let later = 1_000 + REFUSED_SECS;
        assert!(!refusals.refused("hpbox", AgentKind::Codex, "gpt-6.2-astra", later));
        assert!(refusals.held(later).is_empty());
    }

    /// The screen of the Codex worker for marketcrow#71 on hpbox, wrapped as its terminal showed
    /// it.
    const HPBOX: &str = "• Hook failed\n  └ hook exited with code 1\n\n■ {\"type\":\"error\",\"status\":400,\"error\":{\"type\":\"invalid_request_error\",\"message\":\"The 'gpt-6.2-astra' model is not supported when\n  using Codex with a ChatGPT account.\",\"code\":\"model_not_found\"}}\n\n› Ask Codex to do anything\n\n  gpt-6.2-astra medium · 100% left · ~\\gitoodo\\worktrees\\marketcrow\\71\n";

    #[test]
    fn the_refusal_on_the_hp840_screen_is_read() {
        assert!(screen_refusal(AgentKind::Codex, HPBOX));
        // The same message unwrapped, as the output stream carries it.
        assert!(screen_refusal(
            AgentKind::Codex,
            &HPBOX.replace("when\n  using", "when using")
        ));
        // Wrapped inside a word.
        assert!(screen_refusal(
            AgentKind::Codex,
            "■ {\"error\":{\"message\":\"x\",\"code\":\"model_not_\n  found\"}}\n› Ask Codex to do anything"
        ));
    }

    #[test]
    fn other_screens_are_no_refusal() {
        // The same words in a diff or a file the agent shows: no error mark.
        let diff = "  42 +    \"model_not_found\",\n  43 +    \"not supported when using\",\n› Ask Codex to do anything";
        assert!(!screen_refusal(AgentKind::Codex, diff));
        // An error that is no model refusal: a usage limit, a sign-in.
        assert!(!screen_refusal(
            AgentKind::Codex,
            "■ You've hit your usage limit. Try again at 3:05 PM.\n› Ask Codex to do anything"
        ));
        assert!(!screen_refusal(
            AgentKind::Codex,
            "■ {\"error\":{\"message\":\"Please log in again\"}}"
        ));
        // Far above the end, it is an old message the agent went past.
        let old = format!("{HPBOX}{}", "worked on it\n".repeat(LOOK_LINES));
        assert!(!screen_refusal(AgentKind::Codex, &old));
        assert!(!screen_refusal(AgentKind::Gemini, HPBOX));
    }

    #[test]
    fn a_headless_agent_that_exits_on_its_model_is_read() {
        let gemini = "Loaded cached credentials.\nError when talking to Gemini API ModelNotFoundError: Requested entity was not found.\n    at classifyGoogleError (file:///x.js:1:2)\n";
        assert!(exit_refusal(AgentKind::Gemini, gemini));
        let opencode = "> build\nError: ProviderModelNotFoundError: invalid model x/y\n";
        assert!(exit_refusal(AgentKind::OpenCode, opencode));
        assert!(exit_refusal(
            AgentKind::Pi,
            "Error: 404 model `pi-x` does not exist\n"
        ));
        assert!(exit_refusal(
            AgentKind::Pi,
            r#"Error: Model "strata/example" not found. Use --list-models to see available models."#
        ));
        // No error line, another error, or an agent read at its prompt instead.
        assert!(!exit_refusal(
            AgentKind::OpenCode,
            "I changed the invalid model handling in src/a.rs\n"
        ));
        assert!(!exit_refusal(
            AgentKind::Gemini,
            "Error: You have exhausted your daily quota.\n"
        ));
        assert!(!exit_refusal(AgentKind::Codex, HPBOX));
        assert!(!exit_refusal(AgentKind::ClaudeCode, gemini));
    }

    #[test]
    fn claude_codes_model_note_is_read() {
        let screen = "> work on it\n  ⎿  There's an issue with the selected model (claude-x). It may not exist or you may not have access to it. Run /model to pick a different model.\n\n> \n";
        assert!(screen_refusal(AgentKind::ClaudeCode, screen));
        let api = "  ⎿  API Error: 404 {\"type\":\"error\",\"error\":{\"type\":\"not_found_error\",\"message\":\"model: claude-x\"}}\n> ";
        // "model: claude-x" alone names no refusal the classifier knows.
        assert!(!screen_refusal(AgentKind::ClaudeCode, api));
        let tool = "  ⎿  src/a.rs:3: \"model_not_found\",\n> ";
        assert!(!screen_refusal(AgentKind::ClaudeCode, tool));
    }

    #[test]
    fn the_model_of_a_command_line_is_replaced_dropped_or_added() {
        let s = |v: &[&str]| v.iter().map(|&a| a.to_owned()).collect::<Vec<_>>();
        let codex = s(&[
            "--enable",
            "hooks",
            "--model",
            "gpt-6.2-astra",
            "--",
            "do --model x",
        ]);
        assert_eq!(model_of(&codex), Some("gpt-6.2-astra"));
        assert_eq!(
            with_model(&codex, Some("gpt-6-astra")),
            s(&[
                "--enable",
                "hooks",
                "--model",
                "gpt-6-astra",
                "--",
                "do --model x"
            ])
        );
        let default = with_model(&codex, None);
        assert_eq!(default, s(&["--enable", "hooks", "--", "do --model x"]));
        assert_eq!(model_of(&default), None);
        assert_eq!(
            with_model(&default, Some("m")),
            s(&["--enable", "hooks", "--model", "m", "--", "do --model x"])
        );
        let claude = s(&["--settings", "{}", "prompt"]);
        assert_eq!(
            with_model(&claude, Some("sonnet")),
            s(&["--settings", "{}", "--model", "sonnet", "prompt"])
        );
    }

    #[test]
    fn antigravity_model_refusals_are_read_both_at_the_prompt_and_on_exit() {
        let error = "✕ [API Error: Unknown model gemini-retired]";
        assert!(screen_refusal(AgentKind::Antigravity, error));
        assert!(exit_refusal(AgentKind::Antigravity, error));
        assert!(screen_refusal(
            AgentKind::Antigravity,
            "✖ Error: model does not exist"
        ));
        assert!(exit_refusal(
            AgentKind::Antigravity,
            "✖ Error: model does not exist"
        ));
        // Unmarked tool or file output never counts as an Antigravity CLI refusal.
        assert!(!screen_refusal(
            AgentKind::Antigravity,
            "Error: model does not exist"
        ));
        assert!(!exit_refusal(
            AgentKind::Antigravity,
            "Error: model does not exist"
        ));
        assert!(!screen_refusal(
            AgentKind::Antigravity,
            "API Error: unknown model"
        ));
        assert!(!exit_refusal(
            AgentKind::Antigravity,
            "API Error: unknown model"
        ));
        assert!(!screen_refusal(
            AgentKind::Antigravity,
            "+ ✕ [API Error: Unknown model gemini-retired]"
        ));
        assert!(!exit_refusal(
            AgentKind::Antigravity,
            "+ ✕ [API Error: Unknown model gemini-retired]"
        ));
        assert!(!screen_refusal(
            AgentKind::Antigravity,
            "+ Error: unknown model in a diff"
        ));
        assert!(!exit_refusal(
            AgentKind::Antigravity,
            "+ Error: unknown model in a diff"
        ));
        assert!(!screen_refusal(
            AgentKind::Antigravity,
            "✕ [API Error: quota exceeded]"
        ));
    }

    #[test]
    fn a_codex_offer_is_built_from_the_list_read_there() {
        let listed = |id: &str, hidden: bool| ListedModel {
            id: id.to_owned(),
            label: id.to_owned(),
            description: String::new(),
            hidden,
            is_default: false,
            upgrade: None,
        };
        let catalog = CodexCatalog {
            cli_version: "codex-cli 0.162.1".to_owned(),
            read_at: 0,
            models: vec![
                listed("gpt-6.1-sol", false),
                listed("gpt-6-astra", false),
                listed("gpt-5-astra", true),
            ],
        };
        let offer = codex_offer(Some(&catalog), None);
        assert_eq!(offer.version.as_deref(), Some("0.162.1"));
        assert_eq!(
            offer.models,
            Some(vec!["gpt-6.1-sol".to_owned(), "gpt-6-astra".to_owned()])
        );
        assert_eq!(offer.recommended.as_deref(), Some("gpt-6-astra"));
        let bare = codex_offer(None, Some("codex-cli 0.170.0"));
        assert_eq!(bare.version.as_deref(), Some("0.170.0"));
        assert_eq!(bare.models, None);
    }
}
