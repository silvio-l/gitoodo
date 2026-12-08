// The coding agents page (#2206): which agents are the person's own, how they are ordered and
// grouped, which role runs on which agent with which fallbacks, and where each agent can work.
// Pure, so every rule is tested without the UI; the page only renders what this module decides.

import type { AgentRow } from "../../core/agent";
import { AGENTS, stepAgent, takesTools } from "../../core/aiModels";
import type { AgentView } from "../../core/agentUsage";
import type { AgentSpendReply, DetectedBilling } from "../../core/apiBudget";
import { billingOf } from "../../core/apiBudget";
import type { AgentId, HostEntry } from "../../core/hostsApi";
import type { AgentKind, AiConfig, DispatcherStatus, RoleFallbacks } from "../../core/types";
import { loginRow } from "./hosts";
import { poolAgents, type Shares } from "./workerPool";

/**
 * One card of the page: an agent, or Google's agents together under `antigravity` (#2206):
 * Antigravity is the way of Google's subscriptions, Gemini CLI its variant with an API key.
 */
export type CardId = Exclude<AgentKind, "gemini">;

/** The cards in the order of every agent list ({@link AGENTS}), Google's at Antigravity's place. */
export const CARDS: readonly CardId[] = AGENTS.filter((kind): kind is CardId => kind !== "gemini");

/** The card an agent sits on. */
export function cardOf(kind: AgentKind): CardId {
  return kind === "gemini" ? "antigravity" : kind;
}

/** The agents of a card, its main agent first. */
export function cardAgents(card: CardId): readonly AgentKind[] {
  return card === "antigravity" ? ["antigravity", "gemini"] : [card];
}

/** Whether an agent counts as the person's own: installed here (signed in or not yet). */
function installed(row: AgentRow | undefined): boolean {
  return row !== undefined && row.state !== "not_installed";
}

/** The roles of the page, in the order of its role list. */
export type Role = "workers" | "chat" | "drafting" | "titles";

/** The chat roles that have an agent and a fallback order of their own. */
export type ChatRole = Extract<Role, "chat" | "drafting">;

/**
 * The roles each agent has now: the workers by their share of the pool (or the orchestrator
 * step's agent while the pool is off), the chats by their step, the task titles by the chat's.
 */
export function rolesOf(ai: AiConfig | undefined, shares: Shares | null): Map<AgentKind, Role[]> {
  const roles = new Map<AgentKind, Role[]>();
  const add = (kind: AgentKind, role: Role) => {
    roles.set(kind, [...(roles.get(kind) ?? []), role]);
  };
  const workers = shares === null ? [stepAgent(ai, "orchestrator")] : poolAgents(shares);
  for (const kind of workers) add(kind, "workers");
  add(stepAgent(ai, "chat"), "chat");
  add(stepAgent(ai, "drafting"), "drafting");
  add(stepAgent(ai, "chat"), "titles");
  return roles;
}

/**
 * Where the cards go: "your agents" are those with an agent installed here, or with a role (so a
 * picked agent that went missing stays in view with its fix); the rest is offered collapsed. Your
 * agents come by use: those with a role first, ready before signed out, then the usual order.
 */
export function placeCards(
  rows: readonly AgentRow[],
  roles: ReadonlyMap<AgentKind, readonly Role[]>,
): { readonly yours: readonly CardId[]; readonly more: readonly CardId[] } {
  const row = (kind: AgentKind) => rows.find((candidate) => candidate.kind === kind);
  const own = (card: CardId) =>
    cardAgents(card).some((kind) => installed(row(kind)) || (roles.get(kind)?.length ?? 0) > 0);
  const used = (card: CardId) => cardAgents(card).some((kind) => roles.has(kind));
  const ready = (card: CardId) => cardAgents(card).some((kind) => row(kind)?.state === "ready");
  const rank = (card: CardId) => (used(card) ? 0 : 2) + (ready(card) ? 0 : 1);
  const yours = CARDS.filter(own)
    .map((card, index) => ({ card, index }))
    .sort((a, b) => rank(a.card) - rank(b.card) || a.index - b.index)
    .map(({ card }) => card);
  return { yours, more: CARDS.filter((card) => !own(card)) };
}

/** What a card's status says: ready, signed out, paused at its limit, missing, or Gemini's end. */
export type CardStatus =
  | { readonly kind: "ready"; readonly version: string | null }
  | { readonly kind: "not_logged_in"; readonly fix: string | null }
  | { readonly kind: "not_installed"; readonly fix: string | null }
  /** Paused at its usage limit; `until` epoch ms, `null` while the reset is unknown. */
  | { readonly kind: "limit"; readonly until: number | null }
  /** Gemini CLI signed in with a Google account, which Google no longer serves. */
  | { readonly kind: "subscription_ended" }
  /** Not checked yet. */
  | { readonly kind: "checking" };

/** The status of one agent from its row here and, in orchestrator mode, its usage view. */
export function agentStatus(row: AgentRow | undefined, usage: AgentView | undefined): CardStatus {
  if (row === undefined) return { kind: "checking" };
  if (row.notice === "subscription_ended" || usage?.subscriptionEnded === true) {
    return { kind: "subscription_ended" };
  }
  if (row.state === "not_installed") return { kind: "not_installed", fix: row.fix };
  if (row.state === "not_logged_in") return { kind: "not_logged_in", fix: row.fix };
  if (usage?.paused !== null && usage?.paused !== undefined) {
    return { kind: "limit", until: usage.paused.until };
  }
  return { kind: "ready", version: row.version };
}

/** How an agent's sign-in here is billed: the person's choice, else what its files tell. */
export function billingHere(
  kind: AgentKind,
  spend: AgentSpendReply | null,
  mode: "auto" | "subscription" | "api_key" | undefined,
): DetectedBilling | null {
  const detected = spend?.billing.find((entry) => entry.agent === kind)?.detected;
  if (detected === undefined && (mode === undefined || mode === "auto")) return null;
  return billingOf(mode, detected ?? "unknown");
}

/**
 * Where an agent stands on one worker machine (#2206): switched off there, not installed, signed
 * out, ready with its own sign-in, using this computer's sign-in, or receiving it now; `unknown`
 * before the machine's first check.
 */
export type MachineState =
  "ready" | "uses_this" | "transfer" | "signed_out" | "not_installed" | "off" | "unknown";

export interface MachineLine {
  readonly name: string;
  readonly state: MachineState;
}

export const AGENT_ID: Readonly<Record<AgentKind, AgentId>> = {
  claude_code: "claude",
  codex: "codex",
  antigravity: "antigravity",
  gemini: "gemini",
  opencode: "opencode",
  pi: "pi",
  acp: "acp",
};

/**
 * Whether `kind` matters on a worker machine (#2505): installed there by its last check, or
 * switched off there. Its row on the coding agents page then carries the machine switches, even
 * without a share and though it is not the person's own; the ACP agent runs here only.
 */
export function onWorkerMachines(kind: AgentKind, hosts: readonly HostEntry[]): boolean {
  if (kind === "acp") return false;
  const id = AGENT_ID[kind];
  return hosts.some(
    (host) =>
      host.agents_off.includes(id) ||
      (host.checked?.agents.some((agent) => agent.agent === id && agent.installed) ?? false),
  );
}

/**
 * One line per worker machine for `kind`: its last check there, the machine's agent switch and
 * what the dispatcher says about the sign-in handed on from here. The ACP agent runs here only.
 */
export function machineLines(
  kind: AgentKind,
  hosts: readonly HostEntry[],
  status: DispatcherStatus | null | undefined,
): MachineLine[] {
  if (kind === "acp") return [];
  const id = AGENT_ID[kind];
  return hosts.map((host) => {
    const line = (state: MachineState): MachineLine => ({ name: host.name, state });
    if (host.agents_off.includes(id)) return line("off");
    const login = loginRow(status, host.name, id, host.login_transfer_off ?? []);
    if (login?.kind === "used") return line("uses_this");
    if (login?.kind === "send") return line("transfer");
    const report = host.checked?.agents.find((agent) => agent.agent === id);
    if (report === undefined) return line("unknown");
    if (!report.installed) return line("not_installed");
    // Signed out there by the dispatcher's own word, though the last check found a sign-in.
    const signedOut = (status?.signed_out?.[host.name] ?? []).includes(kind);
    return line(report.ready && !signedOut ? "ready" : "signed_out");
  });
}

/** The stored fallbacks of a chat role, without repeats and without the role's own agent. */
export function fallbackOrder(ai: AiConfig | undefined, role: ChatRole): AgentKind[] {
  const own = stepAgent(ai, role);
  const stored = ai?.fallbacks?.[role] ?? (["pi"] as AgentKind[]);
  return stored.filter(
    (kind, index) =>
      kind !== own &&
      stored.indexOf(kind) === index &&
      AGENTS.includes(kind) &&
      (role !== "chat" || takesTools(kind)),
  );
}

/** The AI settings with a chat role's fallbacks replaced; an empty list drops the entry. */
export function withFallbacks(ai: AiConfig, role: ChatRole, order: readonly AgentKind[]): AiConfig {
  const rest: RoleFallbacks = { ...ai.fallbacks };
  const next: RoleFallbacks = { ...rest, [role]: [...order] };
  return { ...ai, fallbacks: next };
}

/**
 * The agents a role can still add as a fallback: not its own, not listed yet, installed here
 * (an agent that is not cannot stand in), and for the orchestrator chat only those with tools.
 */
export function fallbackChoices(
  ai: AiConfig | undefined,
  role: ChatRole,
  rows: readonly AgentRow[],
): AgentKind[] {
  const own = stepAgent(ai, role);
  const listed = fallbackOrder(ai, role);
  return AGENTS.filter(
    (kind) =>
      kind !== own &&
      !listed.includes(kind) &&
      installed(rows.find((row) => row.kind === kind)) &&
      (role !== "chat" || takesTools(kind)),
  );
}

/** The order with the entry at `index` moved by `delta` places; out of range changes nothing. */
export function moveInOrder(
  order: readonly AgentKind[],
  index: number,
  delta: -1 | 1,
): AgentKind[] {
  const target = index + delta;
  if (index < 0 || index >= order.length || target < 0 || target >= order.length) {
    return [...order];
  }
  const next = [...order];
  const [moved] = next.splice(index, 1);
  if (moved !== undefined) next.splice(target, 0, moved);
  return next;
}

/**
 * The AI settings with every Gemini CLI role moved to Antigravity (#2206): a Google subscription
 * runs there since Google stopped serving Gemini CLI with one. The worker model of Antigravity
 * stays its own choice; fallbacks keep their place.
 */
export function movedToAntigravity(ai: AiConfig): AiConfig {
  const swap = (kind: AgentKind): AgentKind => (kind === "gemini" ? "antigravity" : kind);
  const agents = {
    chat: swap(stepAgent(ai, "chat")),
    drafting: swap(stepAgent(ai, "drafting")),
    orchestrator: swap(stepAgent(ai, "orchestrator")),
  };
  const fallbacks = Object.fromEntries(
    Object.entries(ai.fallbacks ?? {}).map(([role, list]) => [
      role,
      [...new Set((list as readonly AgentKind[]).map(swap))],
    ]),
  ) as RoleFallbacks;
  const moved: AiConfig = { ...ai, agents };
  return ai.fallbacks === undefined ? moved : { ...moved, fallbacks };
}

/** The worker pool with Gemini CLI's share added to Antigravity's (#2206). */
export function sharesToAntigravity(shares: Shares): Shares {
  return { ...shares, antigravity: shares.antigravity + shares.gemini, gemini: 0 };
}

/** Whether any role or worker share still uses Gemini CLI. */
export function geminiInUse(ai: AiConfig | undefined, shares: Shares | null): boolean {
  return rolesOf(ai, shares).has("gemini");
}
