// The worker distribution as one control (#963): every agent with its share of the new workers,
// side by side, always adding up to 100. The core stores the share of every agent but Claude
// Code, which takes the rest (`WorkerPool` in crates/core/src/orchestration/dispatch/pool.rs); a
// file without a distribution arrives as the one the dispatcher follows for it (`effective_pool`).

import type { DispatcherForm } from "../../core/api";
import { AGENTS } from "../../core/aiModels";
import type { AgentKind } from "../../core/types";

/** Share in percent per agent; together they add up to 100. */
export type Shares = Readonly<Record<AgentKind, number>>;

/** The agents whose share the form stores, in the order of {@link AGENTS}, with their field. */
const STORED: readonly (readonly [Exclude<AgentKind, "claude_code">, keyof DispatcherForm])[] = [
  ["codex", "codex_percent"],
  ["antigravity", "antigravity_percent"],
  ["gemini", "gemini_percent"],
  ["opencode", "opencode_percent"],
  ["pi", "pi_percent"],
  ["acp", "acp_percent"],
];

function percent(value: string | null | undefined): number {
  const n = Number((value ?? "").trim());
  return Number.isInteger(n) ? Math.min(100, Math.max(0, n)) : 0;
}

/** Every agent at 0, `single` at 100. */
function only(single: AgentKind): Record<AgentKind, number> {
  const shares = Object.fromEntries(AGENTS.map((kind) => [kind, 0])) as Record<AgentKind, number>;
  shares[single] = 100;
  return shares;
}

/**
 * The shares of the stored form. A core from before the distribution was the one setting may
 * still send it switched off: then every start goes to `single` (the AI settings' workers' agent),
 * as that core's dispatcher does. A share beyond what the agents before it leave is cut to fit,
 * as the core refuses more.
 */
export function poolShares(form: DispatcherForm, single: AgentKind = "claude_code"): Shares {
  if (form.worker_pool_enabled === false) return only(single);
  const shares = only("claude_code");
  let rest = 100;
  for (const [kind, field] of STORED) {
    const stored = form[field] as string | null | undefined;
    const value = Math.min(percent(kind === "codex" ? (stored ?? "50") : stored), rest);
    shares[kind] = value;
    rest -= value;
  }
  shares.claude_code = rest;
  return shares;
}

/**
 * The shares with `kind` set to `value` (0–100), with one point reserved for each other agent
 * that already has a share (#2736). Raising it takes from the largest of the others first.
 * Lowering it gives to the smallest of the others that `takes` (ready and listed) first, so an
 * agent at 0 can get a share again. When none takes, those with a share get it, else the first.
 * Ties go to the agents first in the order of {@link AGENTS}: they get first and give last.
 */
export function withShare(
  shares: Shares,
  kind: AgentKind,
  value: number,
  takes: (kind: AgentKind) => boolean,
): Shares {
  const others = AGENTS.filter((other) => other !== kind);
  const reserved = others.filter((other) => shares[other] > 0).length;
  const own = Math.min(100 - reserved, Math.max(0, Math.round(value)));
  const next = Object.fromEntries(AGENTS.map((other) => [other, 0])) as Record<AgentKind, number>;
  for (const other of others) next[other] = Math.max(0, shares[other]);
  next[kind] = own;
  let rest = 100 - own - others.reduce((sum, other) => sum + next[other], 0);
  // While there is a surplus, the largest share is above its reserved point.
  while (rest < 0) {
    const largest = others.reduce((max, other) => (next[other] >= next[max] ? other : max));
    next[largest] -= 1;
    rest += 1;
  }
  if (rest > 0) {
    const ready = others.filter(takes);
    const holding = others.filter((other) => next[other] > 0);
    const takers = ready.length > 0 ? ready : holding.length > 0 ? holding : others.slice(0, 1);
    // Room left: give one point at a time to the smallest taker, the first on a tie.
    while (rest > 0 && takers.length > 0) {
      const smallest = takers.reduce((min, other) => (next[other] < next[min] ? other : min));
      next[smallest] += 1;
      rest -= 1;
    }
  }
  return next;
}

/**
 * The share a ready agent at 0 % gets back with one click (#2504): an equal part beside the
 * agents that have one, so it takes part again without the person working out a number.
 */
export function comebackShare(shares: Shares, kind: AgentKind): number {
  const others = AGENTS.filter((other) => other !== kind && shares[other] > 0).length;
  return Math.round(100 / (others + 1));
}

/** The form fields that store `shares`; Claude Code has the rest. */
export function sharesForm(
  shares: Shares,
): Pick<
  DispatcherForm,
  | "worker_pool_enabled"
  | "codex_percent"
  | "antigravity_percent"
  | "gemini_percent"
  | "opencode_percent"
  | "pi_percent"
  | "acp_percent"
> {
  return {
    worker_pool_enabled: true,
    codex_percent: String(shares.codex),
    antigravity_percent: String(shares.antigravity),
    gemini_percent: String(shares.gemini),
    opencode_percent: String(shares.opencode),
    pi_percent: String(shares.pi),
    acp_percent: String(shares.acp),
  };
}

/** The agents new workers start on: every one with a share, in the order of {@link AGENTS}. */
export function poolAgents(shares: Shares): AgentKind[] {
  return AGENTS.filter((kind) => shares[kind] > 0);
}

/**
 * The agent most workers start on (`WorkerPool::lead` in the core): the largest share, the first
 * in the order of {@link AGENTS} on a tie.
 */
export function leadAgent(shares: Shares): AgentKind {
  return AGENTS.reduce((lead, kind) => (shares[kind] > shares[lead] ? kind : lead));
}

/** Last non-zero share remembered per agent while switched off (#2505). */
export type RememberedShares = Partial<Readonly<Record<AgentKind, number>>>;

/**
 * Whether `kind` can be switched on or off (#2505):
 * - Off -> on: allowed when `ready`.
 * - On -> off: allowed when another agent can take its share (either another agent already has a
 *   share, or another agent satisfies `takes`). Never leaves the last ready agent switched off.
 */
export function canToggleAgent(
  shares: Shares,
  kind: AgentKind,
  ready: boolean,
  takes: (other: AgentKind) => boolean,
): boolean {
  if (shares[kind] === 0) return ready;
  return AGENTS.some((other) => other !== kind && (shares[other] > 0 || takes(other)));
}

/**
 * Switches `kind` on or off (#2505):
 * - Off: remembers its current non-zero share and sets it to 0; the freed share goes to the
 *   agents that take one and already have a share, only without such to the others that take
 *   one, so switching one off never switches on another that was off.
 * - On: restores the remembered share, or an equal part beside the agents with one
 *   ({@link comebackShare}) when none was remembered. As with any share edit, every other agent
 *   with a share keeps at least 1 %.
 */
export function toggleAgent(
  shares: Shares,
  remembered: RememberedShares,
  kind: AgentKind,
  on: boolean,
  takes: (other: AgentKind) => boolean,
): { readonly shares: Shares; readonly remembered: RememberedShares } {
  if (!on) {
    if (shares[kind] === 0 || !canToggleAgent(shares, kind, true, takes)) {
      return { shares, remembered };
    }
    const holding = (other: AgentKind) => shares[other] > 0 && takes(other);
    const heirs = AGENTS.some((other) => other !== kind && holding(other)) ? holding : takes;
    return {
      shares: withShare(shares, kind, 0, heirs),
      remembered: { ...remembered, [kind]: shares[kind] },
    };
  }
  if (shares[kind] > 0) return { shares, remembered };
  const target = remembered[kind] ?? comebackShare(shares, kind);
  return {
    shares: withShare(shares, kind, target, takes),
    remembered,
  };
}
