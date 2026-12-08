//! The hard stop at an API-key budget (#2373): when the person asked for it, an agent whose runs
//! this calendar month cost its budget starts no new run until the next month or until the
//! person resumes it for the rest of the month. The month is priced like the app's budget card
//! (`src/core/apiBudget.ts`) with the same price list (`prices.json`, shared with
//! `src/core/priceList.ts`): Claude Code's own cost of a run wins over the estimate from its
//! tokens, and a run counts in the local month it was last read.
//!
//! A model without a price adds nothing, so the month's cost is a lower bound: the stop holds as
//! soon as the priced part alone reaches the budget, and never on a guess.
//!
//! Everything here is pure: the dispatcher hands in the ledger, the settings, the billing its
//! logins tell and the time zone ([`holds`]), and asks per agent and machine ([`Holds::held`]).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;

use super::billing::{AgentBillingInfo, Billing};
use super::{AgentBilling, BillingMode, Ledger, MachineBilling, RunSpend, Tokens};
use crate::agent::AgentKind;

/// US dollars per million tokens of each kind, as `prices.json` has them.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub cache_write_long: f64,
}

#[derive(Debug, Deserialize)]
struct Tier {
    above: u32,
    rates: Option<Rates>,
}

#[derive(Debug, Deserialize)]
struct Entry {
    models: Vec<String>,
    /// First local day (`YYYY-MM-DD`) the price holds.
    from: Option<String>,
    /// First local day it no longer holds.
    until: Option<String>,
    tiers: Vec<Tier>,
}

#[derive(Debug, Default, Deserialize)]
struct PriceFile {
    entries: Vec<Entry>,
}

/// The price list; a broken file (caught by the tests) prices nothing, so nothing stops.
static TABLE: LazyLock<PriceFile> =
    LazyLock::new(|| serde_json::from_str(include_str!("prices.json")).unwrap_or_default());

/// The model's id as the table has it: lower case, without a `models/` prefix, a context mark
/// (`[1m]`) or a dated snapshot (`-20251001`); `priceModel` in `src/core/priceList.ts`.
#[must_use]
pub fn price_model(model: &str) -> String {
    let mut name = model.trim().to_lowercase();
    if let Some(rest) = name.strip_prefix("models/") {
        name = rest.to_owned();
    }
    if name.ends_with(']')
        && let Some(open) = name.rfind('[')
    {
        name.truncate(open);
    }
    let bytes = name.as_bytes();
    if bytes.len() > 9 {
        let tail = &bytes[bytes.len() - 9..];
        if tail[0] == b'-' && tail[1..].iter().all(u8::is_ascii_digit) {
            name.truncate(bytes.len() - 9);
        }
    }
    name
}

/// The local date `YYYY-MM-DD` of `at` (unix milliseconds) in `tz`.
fn day_of(at: i64, tz: &TimeZone) -> Option<String> {
    Some(
        Timestamp::from_millisecond(at)
            .ok()?
            .to_zoned(tz.clone())
            .date()
            .to_string(),
    )
}

/// The rates of `model` for prompts above `over` tokens on the local day of `at`; `None` when the
/// list has no price for it.
#[must_use]
pub fn price_of(model: &str, over: u32, at: i64, tz: &TimeZone) -> Option<Rates> {
    let name = price_model(model);
    let day = day_of(at, tz)?;
    let entry = TABLE.entries.iter().find(|e| {
        e.models.contains(&name)
            && e.from.as_deref().is_none_or(|from| day.as_str() >= from)
            && e.until.as_deref().is_none_or(|until| day.as_str() < until)
    })?;
    entry
        .tiers
        .iter()
        .rev()
        .find(|t| over >= t.above)
        .and_then(|t| t.rates)
}

/// What `tokens` cost in millionths of a dollar; `None` for a model without a price.
#[expect(
    clippy::cast_precision_loss,
    reason = "token counts stay far below 2^52"
)]
fn tokens_micros(tokens: &Tokens, at: i64, tz: &TimeZone) -> Option<f64> {
    let r = price_of(&tokens.model, tokens.over, at, tz)?;
    // Dollars per million tokens times tokens is millionths of a dollar.
    Some(
        tokens.input as f64 * r.input
            + tokens.output as f64 * r.output
            + tokens.cache_read as f64 * r.cache_read
            + tokens.cache_write as f64 * r.cache_write
            + tokens.cache_write_long as f64 * r.cache_write_long,
    )
}

/// The priced cost of `run` in millionths of a dollar: Claude Code's own figure, else the
/// estimate of its priced tokens.
#[expect(clippy::cast_precision_loss, reason = "costs stay far below 2^52")]
fn run_micros(run: &RunSpend, tz: &TimeZone) -> f64 {
    match run.cost_micros {
        Some(own) if own > 0 => own as f64,
        _ => run
            .tokens
            .iter()
            .filter_map(|t| tokens_micros(t, run.at, tz))
            .sum(),
    }
}

/// The local calendar month around `now` (unix milliseconds): its start and the next month's
/// start, unix milliseconds.
#[must_use]
pub fn month_of(now: i64, tz: &TimeZone) -> Option<(i64, i64)> {
    let date = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned(tz.clone())
        .date();
    let first = date.first_of_month();
    let next = first.checked_add(jiff::Span::new().months(1)).ok()?;
    Some((
        first
            .to_zoned(tz.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
        next.to_zoned(tz.clone()).ok()?.timestamp().as_millisecond(),
    ))
}

/// The billing in effect here: the person's choice, else what the login files tell.
#[must_use]
pub const fn billing_of(mode: BillingMode, detected: Billing) -> Billing {
    match mode {
        BillingMode::Subscription => Billing::Subscription,
        BillingMode::ApiKey => Billing::ApiKey,
        BillingMode::Auto => detected,
    }
}

/// The billing a run counts with (#1859, `runBilling` in `apiBudget.ts`): `here` for the main
/// host's own runs; for a worker machine's run its login there where it tells, else `here`.
#[must_use]
pub fn run_billing(run: &RunSpend, here: Billing) -> Billing {
    match (&run.machine, run.billing) {
        (None, _) | (Some(_), None | Some(Billing::Unknown)) => here,
        (Some(_), Some(billing)) => billing,
    }
}

/// What `agent`'s runs billed by API key cost in [`start`, `end`), priced part only, in
/// millionths of a dollar.
#[must_use]
pub fn month_spend(
    ledger: &Ledger,
    agent: AgentKind,
    here: Billing,
    (start, end): (i64, i64),
    tz: &TimeZone,
) -> f64 {
    ledger
        .runs
        .iter()
        .filter(|r| r.agent == agent && r.at >= start && r.at < end)
        .filter(|r| run_billing(r, here) == Billing::ApiKey)
        .map(|r| run_micros(r, tz))
        .sum()
}

/// Whether `settings` stop `agent` at `now`: the stop is on, a budget is set, the month's API-key
/// runs cost it, and the person did not resume it this month. `Some(until)` (unix seconds): the
/// start of the next month, when it ends by itself.
#[must_use]
pub fn hold(
    settings: &AgentBilling,
    ledger: &Ledger,
    agent: AgentKind,
    here: Billing,
    now: i64,
    tz: &TimeZone,
) -> Option<i64> {
    let budget = settings.budget_cents.filter(|c| *c > 0)?;
    if !settings.stop_at_budget {
        return None;
    }
    let month = month_of(now, tz)?;
    if settings
        .resumed_at
        .is_some_and(|at| at >= month.0 && at < month.1)
    {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "budgets stay far below 2^52")]
    let budget_micros = budget as f64 * 10_000.0;
    (month_spend(ledger, agent, here, month, tz) >= budget_micros).then_some(month.1 / 1000)
}

/// The agents stopped at their budget, with the billing of every login that runs them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holds {
    /// Per stopped agent: when the stop ends (unix seconds) and its billing on the main host.
    agents: Vec<(AgentKind, i64, Billing)>,
    /// The worker machines' logins, as last reported.
    machines: Vec<MachineBilling>,
}

impl Holds {
    /// When `agent`'s stop ends (unix seconds) if it holds on `machine` (`None`: the main host).
    /// It holds only where the agent is billed by API key: on the main host by its billing in
    /// effect, on a worker machine by the login there, else (it tells nothing) as here.
    #[must_use]
    pub fn held(&self, agent: AgentKind, machine: Option<&str>) -> Option<i64> {
        let &(_, until, here) = self.agents.iter().find(|(a, _, _)| *a == agent)?;
        let billing = machine.map_or(here, |name| {
            let there = self
                .machines
                .iter()
                .find(|m| m.name == name)
                .and_then(|m| m.billing.as_ref())
                .and_then(|list| list.iter().find(|b| b.agent == agent))
                .map(|b| b.detected);
            match there {
                Some(b @ (Billing::ApiKey | Billing::Subscription)) => b,
                _ => here,
            }
        });
        (billing == Billing::ApiKey).then_some(until)
    }

    /// No agent is stopped.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// How many agents are stopped.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.agents.len()
    }
}

/// The stops at `now` of every agent in `settings` (by agent id, `Settings::agent_billing`), with
/// the billing the main host's logins tell (`detected`) and the ledger's worker machines.
#[must_use]
pub fn holds(
    settings: &BTreeMap<String, AgentBilling>,
    ledger: &Ledger,
    detected: &[AgentBillingInfo],
    now: i64,
    tz: &TimeZone,
) -> Holds {
    let agents = detected
        .iter()
        .filter_map(|info| {
            let own = settings.get(info.agent.id())?;
            let here = billing_of(own.mode, info.detected);
            hold(own, ledger, info.agent, here, now, tz).map(|until| (info.agent, until, here))
        })
        .collect();
    Holds {
        agents,
        machines: ledger.machines.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    /// 2026-11-20 09:00 UTC.
    const NOW: i64 = 1_795_165_200_000;
    /// 2026-12-01 00:00 UTC.
    const DEC: i64 = 1_796_083_200_000;

    fn run(at: i64, cost_micros: u64) -> RunSpend {
        RunSpend {
            run: format!("r{at}"),
            agent: AgentKind::Codex,
            from: at - 10,
            at,
            tokens: Vec::new(),
            cost_micros: Some(cost_micros),
            machine: None,
            billing: None,
        }
    }

    fn stop(budget_cents: u64) -> AgentBilling {
        AgentBilling {
            mode: BillingMode::Auto,
            budget_cents: Some(budget_cents),
            stop_at_budget: true,
            resumed_at: None,
        }
    }

    fn ledger(runs: Vec<RunSpend>) -> Ledger {
        Ledger {
            runs,
            machines: Vec::new(),
        }
    }

    #[test]
    fn the_shared_price_list_parses_and_matches_the_app() {
        assert!(TABLE.entries.len() > 20, "prices.json failed to parse");
        // Same figures as src/core/priceList.test.ts.
        let at = NOW;
        let opus = price_of("claude-opus-5-5-20261001", 0, at, &utc()).unwrap();
        assert!(opus.input > 0.0 && opus.output > opus.input);
        assert_eq!(
            price_of("models/Claude-Opus-5-5[1m]", 0, at, &utc()),
            Some(opus)
        );
        assert_eq!(price_of("no-such-model", 0, at, &utc()), None);
        assert_eq!(price_model("models/gemini-3-pro[1m]"), "gemini-3-pro");
        assert_eq!(price_model("claude-haiku-5-5-20261001"), "claude-haiku-5-5");
    }

    #[test]
    fn tokens_are_priced_per_million() {
        let rates = price_of("gpt-6-astra", 0, NOW, &utc()).unwrap();
        let mut r = run(NOW, 0);
        r.cost_micros = None;
        r.tokens = vec![Tokens {
            model: "gpt-6-astra".into(),
            input: 1_000_000,
            ..Tokens::default()
        }];
        let spent = month_spend(
            &ledger(vec![r]),
            AgentKind::Codex,
            Billing::ApiKey,
            month_of(NOW, &utc()).unwrap(),
            &utc(),
        );
        assert!((spent - rates.input * 1_000_000.0).abs() < 1e-6);
    }

    #[test]
    fn the_month_is_the_local_calendar_month() {
        let (start, end) = month_of(NOW, &utc()).unwrap();
        assert_eq!(end, DEC);
        assert_eq!(start, 1_793_491_200_000, "2026-11-01 00:00 UTC");
        let berlin = TimeZone::fixed(jiff::tz::offset(1));
        assert_eq!(month_of(NOW, &berlin).unwrap().1, DEC - 3_600_000);
    }

    #[test]
    fn it_stops_once_the_month_costs_the_budget_until_the_next_month() {
        let spent = ledger(vec![
            run(NOW - 1000, 30_000_000),
            run(NOW - 500, 20_000_000),
        ]);
        let here = Billing::ApiKey;
        let agent = AgentKind::Codex;
        assert_eq!(
            hold(&stop(5000), &spent, agent, here, NOW, &utc()),
            Some(DEC / 1000)
        );
        assert_eq!(hold(&stop(5001), &spent, agent, here, NOW, &utc()), None);
        // In the new month the old runs no longer count: it goes on by itself.
        assert_eq!(
            hold(&stop(5000), &spent, agent, here, DEC + 1, &utc()),
            None
        );
    }

    #[test]
    fn it_never_stops_without_the_setting_a_budget_or_an_api_key() {
        let spent = ledger(vec![run(NOW - 1000, 90_000_000)]);
        let agent = AgentKind::Codex;
        let off = AgentBilling {
            stop_at_budget: false,
            ..stop(5000)
        };
        assert_eq!(
            hold(&off, &spent, agent, Billing::ApiKey, NOW, &utc()),
            None
        );
        let no_budget = AgentBilling {
            budget_cents: None,
            ..stop(5000)
        };
        assert_eq!(
            hold(&no_budget, &spent, agent, Billing::ApiKey, NOW, &utc()),
            None
        );
        assert_eq!(
            hold(&stop(0), &spent, agent, Billing::ApiKey, NOW, &utc()),
            None
        );
        assert_eq!(
            hold(
                &stop(5000),
                &spent,
                agent,
                Billing::Subscription,
                NOW,
                &utc()
            ),
            None,
            "runs on a subscription cost no budget"
        );
        let other = AgentKind::ClaudeCode;
        assert_eq!(
            hold(&stop(5000), &spent, other, Billing::ApiKey, NOW, &utc()),
            None
        );
    }

    #[test]
    fn resuming_lasts_for_the_rest_of_the_month() {
        let spent = ledger(vec![run(NOW - 1000, 90_000_000)]);
        let resumed = |at| AgentBilling {
            resumed_at: Some(at),
            ..stop(5000)
        };
        let (agent, here) = (AgentKind::Codex, Billing::ApiKey);
        assert_eq!(
            hold(&resumed(NOW - 60_000), &spent, agent, here, NOW, &utc()),
            None
        );
        // A resume in the month before does not carry over.
        let mut later = spent.clone();
        later.runs.push(run(DEC + 1000, 90_000_000));
        assert_eq!(
            hold(&resumed(NOW), &later, agent, here, DEC + 2000, &utc()),
            Some(1_798_761_600),
            "until 2027-01-01"
        );
    }

    #[test]
    fn unpriced_models_never_make_it_stop_on_a_guess() {
        let mut r = run(NOW - 1000, 0);
        r.cost_micros = None;
        r.tokens = vec![Tokens {
            model: "no-such-model".into(),
            input: 1_000_000_000,
            ..Tokens::default()
        }];
        let (agent, here) = (AgentKind::Codex, Billing::ApiKey);
        assert_eq!(
            hold(&stop(1), &ledger(vec![r.clone()]), agent, here, NOW, &utc()),
            None
        );
        // The priced part alone reaching the budget stops it.
        let mut both = ledger(vec![r]);
        both.runs.push(run(NOW - 500, 50_000_000));
        assert!(hold(&stop(5000), &both, agent, here, NOW, &utc()).is_some());
    }

    #[test]
    fn worker_machines_share_the_spend_and_stop_where_their_login_is_on_a_key() {
        let mut sat = run(NOW - 1000, 60_000_000);
        sat.machine = Some("sat".into());
        sat.billing = Some(Billing::ApiKey);
        let machine = |name: &str, detected| MachineBilling {
            name: name.into(),
            billing: Some(vec![AgentBillingInfo {
                agent: AgentKind::Codex,
                detected,
            }]),
        };
        let spent = Ledger {
            runs: vec![sat],
            machines: vec![
                machine("sat", Billing::ApiKey),
                machine("plan", Billing::Subscription),
                machine("blind", Billing::Unknown),
            ],
        };
        let settings = BTreeMap::from([("codex".to_owned(), stop(5000))]);
        let detected = |billing| {
            vec![AgentBillingInfo {
                agent: AgentKind::Codex,
                detected: billing,
            }]
        };
        // The main host is on a subscription: the satellite's key spend still stops the satellite.
        let holds = holds(
            &settings,
            &spent,
            &detected(Billing::Subscription),
            NOW,
            &utc(),
        );
        assert_eq!(holds.held(AgentKind::Codex, Some("sat")), Some(DEC / 1000));
        assert_eq!(holds.held(AgentKind::Codex, None), None);
        assert_eq!(holds.held(AgentKind::Codex, Some("plan")), None);
        assert_eq!(holds.held(AgentKind::Codex, Some("blind")), None);
        assert_eq!(holds.held(AgentKind::ClaudeCode, None), None);

        let on_key = super::holds(&settings, &spent, &detected(Billing::ApiKey), NOW, &utc());
        assert_eq!(on_key.held(AgentKind::Codex, None), Some(DEC / 1000));
        assert_eq!(
            on_key.held(AgentKind::Codex, Some("blind")),
            Some(DEC / 1000)
        );
        assert_eq!(
            on_key.held(AgentKind::Codex, Some("unknown-machine")),
            Some(DEC / 1000)
        );
        assert_eq!(on_key.held(AgentKind::Codex, Some("plan")), None);
    }
}
