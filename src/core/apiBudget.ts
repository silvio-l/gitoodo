// The monthly budget of an agent billed by API key (#1713): what its runs cost this calendar
// month and whether the budget lasts to the month's end at the current pace. The cost of a run is
// Claude Code's own figure where it reported one (the status line's session cost), else an
// estimate from the run's tokens and the price list (`priceList.ts`); a model without a price
// makes the month's cost unknown rather than too low. The projection is the one of the usage
// windows (`usageForecast.ts`): the month is a window whose 100 % is the budget. Runs on worker
// machines (#1859) count by the billing of the login there (`runBilling`). Pure, so every rule is
// tested without the UI.

import { tokensCost, type SpendTokens } from "./priceList";
import type { AgentKind, Settings } from "./types";
import { forecastWindow, type WindowForecast } from "./usageForecast";

/** One recorded run (`RunSpend` in crates/core/src/agent_spend/mod.rs). */
export interface RunSpend {
  readonly run: string;
  readonly agent: AgentKind;
  /** Start of the run, epoch ms. */
  readonly from: number;
  /** When it was last read, epoch ms. */
  readonly at: number;
  readonly tokens: readonly SpendTokens[];
  /** Claude Code's own cost of the run in millionths of a dollar. */
  readonly cost_micros?: number;
  /** The worker machine it ran on (#1859); absent for this computer. */
  readonly machine?: string;
  /** How the agent's login there was billed; set for runs on a worker machine. */
  readonly billing?: DetectedBilling;
}

/** How a login is billed, as its files tell (`Billing` in agent_spend/billing.rs). */
export type DetectedBilling = "subscription" | "api_key" | "unknown";

/** One agent's billing on one machine (`AgentBillingInfo` in agent_spend/billing.rs). */
interface AgentBillingInfo {
  readonly agent: AgentKind;
  readonly detected: DetectedBilling;
}

/** A worker machine with its logins' billing (`MachineBilling` in agent_spend/mod.rs). */
interface MachineBilling {
  readonly name: string;
  /** Absent: an older build there that reports neither billing nor spend. */
  readonly billing?: readonly AgentBillingInfo[];
}

/** `AgentSpendReply` in src-tauri/src/agent_spend.rs. */
export interface AgentSpendReply {
  readonly runs: readonly RunSpend[];
  /** Each agent's billing on this computer. */
  readonly billing: readonly AgentBillingInfo[];
  /** The worker machines (#1859); absent from older apps. */
  readonly machines?: readonly MachineBilling[];
}

/** The person's choice per agent (`AgentBilling` in agent_spend/mod.rs). */
export type BillingMode = "auto" | "subscription" | "api_key";

export interface AgentBilling {
  readonly mode?: BillingMode;
  /** Monthly budget in US cents; absent: none. */
  readonly budget_cents?: number;
  /** No new run once the month costs the budget (#2373); off by default. */
  readonly stop_at_budget?: boolean;
  /** When the person resumed the stopped agent (epoch ms): no stop for the rest of that month. */
  readonly resumed_at?: number;
}

/** The billing in effect: the person's choice, else what the login files tell. */
export function billingOf(
  mode: BillingMode | undefined,
  detected: DetectedBilling,
): DetectedBilling {
  return mode === "subscription" || mode === "api_key" ? mode : detected;
}

/**
 * The billing a run counts with (#1859): this computer's (`here`) for its own runs; for a run on a
 * worker machine the login there where it tells, else `here` (often the same login, carried over).
 */
export function runBilling(run: RunSpend, here: DetectedBilling): DetectedBilling {
  if (run.machine === undefined) return here;
  return run.billing === "api_key" || run.billing === "subscription" ? run.billing : here;
}

/** `agent`'s billing on each worker machine whose login tells another than `here`. */
export function billingElsewhere(
  reply: AgentSpendReply | null,
  agent: AgentKind,
  here: DetectedBilling,
): readonly { readonly machine: string; readonly billing: DetectedBilling }[] {
  return (reply?.machines ?? []).flatMap((m) => {
    const detected = m.billing?.find((b) => b.agent === agent)?.detected;
    return detected === undefined || detected === "unknown" || detected === here
      ? []
      : [{ machine: m.name, billing: detected }];
  });
}

/** The worker machines that report no spend (an older build there), by name. */
export function unreportedMachines(reply: AgentSpendReply | null): readonly string[] {
  return (reply?.machines ?? []).filter((m) => m.billing === undefined).map((m) => m.name);
}

/** The settings of `agent`, or the defaults. */
export function agentBillingOf(settings: Settings, agent: AgentKind): AgentBilling {
  return settings.agent_billing?.[agent] ?? {};
}

/** `settings` with `agent`'s billing changed; an entry back at its defaults is dropped. */
export function withAgentBilling(
  settings: Settings,
  agent: AgentKind,
  billing: AgentBilling,
): Settings {
  const rest = Object.fromEntries(
    Object.entries(settings.agent_billing ?? {}).filter(([id]) => id !== agent),
  );
  const mode = billing.mode ?? "auto";
  const budget = billing.budget_cents;
  const stop = billing.stop_at_budget === true;
  const keep = mode !== "auto" || (budget !== undefined && budget > 0) || stop;
  const entry: AgentBilling = {
    mode,
    ...(budget !== undefined && budget > 0 ? { budget_cents: budget } : {}),
    ...(stop ? { stop_at_budget: true } : {}),
    ...(billing.resumed_at === undefined ? {} : { resumed_at: billing.resumed_at }),
  };
  return { ...settings, agent_billing: keep ? { ...rest, [agent]: entry } : rest };
}

/**
 * A budget typed in dollars ("50", "12.5", "12,50") in cents; `null` for an empty field (no
 * budget), `undefined` for text that is no amount.
 */
export function parseBudget(text: string): number | null | undefined {
  const plain = text.trim().replace(/[$\s]/g, "").replace(",", ".");
  if (plain === "") return null;
  if (!/^\d+(\.\d{1,2})?$/.test(plain)) return undefined;
  const cents = Math.round(Number(plain) * 100);
  return cents > 0 ? cents : null;
}

/** What one run cost. */
export interface RunCost {
  /** US dollars of the priced part. */
  readonly usd: number;
  /** From the price list rather than the agent's own figure. */
  readonly estimated: boolean;
  /** Models of the run without a price. */
  readonly unpriced: readonly string[];
}

/** The cost of `run`: Claude Code's own figure wins over the estimate from its tokens. */
export function runCost(run: RunSpend): RunCost {
  if (run.cost_micros !== undefined && run.cost_micros > 0) {
    return { usd: run.cost_micros / 1_000_000, estimated: false, unpriced: [] };
  }
  let usd = 0;
  const unpriced = new Set<string>();
  for (const tokens of run.tokens) {
    const cost = tokensCost(tokens, run.at);
    if (cost === null) unpriced.add(tokens.model);
    else usd += cost;
  }
  return { usd, estimated: true, unpriced: [...unpriced] };
}

/** The local calendar month around `now`: its start and the next month's start, epoch ms. */
export function monthOf(now: number): { readonly start: number; readonly end: number } {
  const d = new Date(now);
  return {
    start: new Date(d.getFullYear(), d.getMonth(), 1).getTime(),
    end: new Date(d.getFullYear(), d.getMonth() + 1, 1).getTime(),
  };
}

/** What `agent`'s runs cost in [`start`, `end`); a run counts in the month it was last read. */
export interface PeriodSpend {
  readonly usd: number;
  /** Some part is an estimate. */
  readonly estimated: boolean;
  readonly unpriced: readonly string[];
  readonly runs: number;
}

export function periodSpend(
  runs: readonly RunSpend[],
  agent: AgentKind,
  start: number,
  end: number,
): PeriodSpend {
  let usd = 0;
  let estimated = false;
  let count = 0;
  const unpriced = new Set<string>();
  for (const run of runs) {
    if (run.agent !== agent || run.at < start || run.at >= end) continue;
    const cost = runCost(run);
    usd += cost.usd;
    estimated ||= cost.estimated;
    for (const model of cost.unpriced) unpriced.add(model);
    count += 1;
  }
  return { usd, estimated, unpriced: [...unpriced], runs: count };
}

/** An agent billed by API key: its month so far and, with a budget, the projection. */
export interface AgentBudget {
  readonly agent: AgentKind;
  /**
   * Its login on this computer is billed by API key (#1859): it has no limits here. `false` when
   * only worker machines' runs count, the subscription's limits still apply here.
   */
  readonly here: boolean;
  /** The worker machines whose runs count (their login on an API key), by name. */
  readonly machines: readonly string[];
  /** Worker machines that report no spend (an older build): their runs are missing. */
  readonly unreported: readonly string[];
  readonly spent: PeriodSpend;
  /** The monthly budget in dollars; `null`: none set. */
  readonly budgetUsd: number | null;
  /**
   * Whether the budget lasts the month: `null` without a budget or while a model has no price
   * (no projection from a part of the cost).
   */
  readonly forecast: WindowForecast | null;
}

/**
 * The budget of `agent` at `now`, of the runs that `counts` (all by default). Last month's spend
 * blends into the pace as the finished weeks do for a weekly limit, but only when the record
 * reaches back over that whole month.
 */
export function agentBudget(
  runs: readonly RunSpend[],
  agent: AgentKind,
  budgetCents: number | null,
  now: number,
  counts: (run: RunSpend) => boolean = () => true,
): AgentBudget {
  const month = monthOf(now);
  const counted = runs.filter(counts);
  const spent = periodSpend(counted, agent, month.start, month.end);
  const budgetUsd = budgetCents === null || budgetCents <= 0 ? null : budgetCents / 100;
  const base = { agent, here: true, machines: [], unreported: [], spent, budgetUsd };
  if (budgetUsd === null || spent.unpriced.length > 0) {
    return { ...base, forecast: null };
  }
  const length = month.end - month.start;
  const last = monthOf(month.start - 1);
  const recorded = runs.some((r) => r.from < last.start);
  const before = periodSpend(counted, agent, last.start, last.end);
  const pastPace =
    recorded && before.unpriced.length === 0
      ? ((before.usd / budgetUsd) * 100) / (last.end - last.start)
      : null;
  const window = { percent: (spent.usd / budgetUsd) * 100, resets_at: month.end / 1000 };
  return { ...base, forecast: forecastWindow(window, length, now, pastPace) };
}

/**
 * Every agent billed by API key (the person's choice, else its login files), here or on a worker
 * machine (#1859), with its month and budget: the runs of every machine whose login is on an API
 * key count. Agents billed otherwise everywhere are left out: their limits are the subscription's.
 */
export function apiBudgets(
  reply: AgentSpendReply | null,
  settings: Settings | null,
  now: number,
): readonly AgentBudget[] {
  if (reply === null) return [];
  const unreported = unreportedMachines(reply);
  const out: AgentBudget[] = [];
  for (const { agent, detected } of reply.billing) {
    const own = settings === null ? {} : agentBillingOf(settings, agent);
    const here = billingOf(own.mode, detected);
    const counts = (run: RunSpend) => runBilling(run, here) === "api_key";
    const machines = new Set<string>();
    for (const run of reply.runs) {
      if (run.agent === agent && run.machine !== undefined && counts(run))
        machines.add(run.machine);
    }
    for (const m of billingElsewhere(reply, agent, here)) {
      if (m.billing === "api_key") machines.add(m.machine);
    }
    if (here !== "api_key" && machines.size === 0) continue;
    out.push({
      ...agentBudget(reply.runs, agent, own.budget_cents ?? null, now, counts),
      here: here === "api_key",
      machines: [...machines].sort(),
      unreported,
    });
  }
  return out;
}

/** An agent stopped at its budget (#2373): no new run until `until` (epoch ms, next month). */
export interface BudgetStop {
  readonly agent: AgentKind;
  readonly until: number;
  readonly spentUsd: number;
  readonly budgetUsd: number;
}

/**
 * The agents stopped at their budget at `now`, by the dispatcher's rule (`hold` in
 * crates/core/src/agent_spend/budget.rs): the stop is on, a budget is set, the month's priced
 * API-key runs cost it, and the person did not resume the agent this month.
 */
export function budgetStops(
  reply: AgentSpendReply | null,
  settings: Settings | null,
  now: number,
): readonly BudgetStop[] {
  if (settings === null) return [];
  const month = monthOf(now);
  return apiBudgets(reply, settings, now).flatMap((b) => {
    const own = agentBillingOf(settings, b.agent);
    const resumed =
      own.resumed_at !== undefined && own.resumed_at >= month.start && own.resumed_at < month.end;
    if (own.stop_at_budget !== true || b.budgetUsd === null || resumed) return [];
    return b.spent.usd >= b.budgetUsd
      ? [{ agent: b.agent, until: month.end, spentUsd: b.spent.usd, budgetUsd: b.budgetUsd }]
      : [];
  });
}
