// Usage limits of the coding agents (#307, #759): what the status bar and its popover show for a
// dispatcher status reply at a given time. One view per agent the dispatcher meters; an agent
// without a value says why (not signed in, rate-limited, no limits reported ...). Pure, so the
// rules are tested without the UI.

import { AGENT_NAME } from "./aiModels";
import type {
  AgentKind,
  DispatcherStatusReply,
  MachineUsage,
  ProviderUsage,
  UsageWindow,
} from "./types";

/** One usage window as shown: percent in effect now, reset time in epoch ms. */
export interface WindowView {
  readonly percent: number;
  readonly resetsAt: number | null;
}

/** `ok` = new workers start; `throttled` = at the threshold; `locked` = limit reached. */
type UsageTone = "ok" | "throttled" | "locked";

export type UsageView =
  /** Direct mode or a platform without a dispatcher socket: nothing in the footer. */
  | { readonly kind: "hidden" }
  /** Orchestrator mode, no dispatcher listening: a quiet hint. */
  | { readonly kind: "offline" }
  | {
      readonly kind: "ready";
      readonly tone: UsageTone;
      readonly stale: boolean;
      readonly fiveHour: WindowView | null;
      readonly sevenDay: WindowView | null;
      /** Epoch ms when work resumes, while locked. */
      readonly lockedUntil: number | null;
      /** Epoch ms of the last report; `null` before the first one. */
      readonly updatedAt: number | null;
      readonly thresholdPercent: number;
      readonly workers: number;
      readonly maxWorkers: number;
      readonly queued: number;
    };

type Ready = Extract<UsageView, { kind: "ready" }>;

/** Why an agent shows no value; times in epoch ms. */
export type UsageReason =
  | { readonly kind: "not_signed_in" }
  | { readonly kind: "rate_limited"; readonly until: number }
  | { readonly kind: "failed"; readonly retryAt: number | null }
  | { readonly kind: "not_installed" }
  | { readonly kind: "unsupported" }
  /** No value and no known problem yet: the first query is still on its way. */
  | { readonly kind: "waiting" };

/** An agent paused at its usage limit: no new worker until `until` (epoch ms; `null` unknown). */
export interface Pause {
  readonly until: number | null;
}

/** One worker machine's windows of an agent, for its own sign-in. */
export interface MachineWindows {
  readonly name: string;
  readonly fiveHour: WindowView | null;
  readonly sevenDay: WindowView | null;
  /** Epoch ms when it resumes there, while paused. */
  readonly lockedUntil: number | null;
}

export interface AgentView {
  readonly id: AgentKind;
  readonly name: string;
  /**
   * Gemini CLI signed in with a Google account, which Google no longer serves: one line pointing
   * to Antigravity instead of the windows.
   */
  readonly subscriptionEnded: boolean;
  /** The worker machines' own windows of this agent, by name. */
  readonly machines: readonly MachineWindows[];
  readonly view: Ready;
  /** Paused at its usage limit (locked, or a window full); `null` while it is not. */
  readonly paused: Pause | null;
  /** No window to show: the popover shows `reason` instead of the rows. */
  readonly empty: boolean;
  /**
   * Why there is no fresh value: always set when `empty` (`waiting` before the first answer);
   * with values only when the last query failed, so the stale note can say why.
   */
  readonly reason: UsageReason | null;
}

const SECOND = 1000;
/** A value older than this is marked as possibly out of date: the dispatcher's own limit
 * (`STALE_AFTER_SECS`, the poll interval plus one retry). */
const STALE_MS = 20 * 60 * SECOND;

/** A window whose reset passed starts over, as on the dispatcher (`Window::effective_percent`). */
function windowView(window: UsageWindow | null, now: number): WindowView | null {
  if (window === null) return null;
  const resetsAt = window.resets_at === null ? null : window.resets_at * SECOND;
  if (resetsAt !== null && resetsAt <= now) return { percent: 0, resetsAt: null };
  return { percent: window.percent, resetsAt };
}

/**
 * Footer state for `reply` (or `null` before the first answer) at `now` (epoch ms), for the agent
 * the dispatcher meters by. A lock whose time has passed no longer counts: the next poll brings
 * the dispatcher's own view.
 */
export function usageView(
  orchestrator: boolean,
  reply: DispatcherStatusReply | null,
  now: number,
): UsageView {
  if (!orchestrator || reply === null || reply.state === "unsupported") return { kind: "hidden" };
  const status = reply.status;
  if (reply.state === "offline" || status === null) return { kind: "offline" };
  const lockedUntil =
    status.locked_until !== null && status.locked_until * SECOND > now
      ? status.locked_until * SECOND
      : null;
  let tone: UsageTone = "ok";
  if (lockedUntil !== null) tone = "locked";
  else if (status.throttled) tone = "throttled";
  const { usage } = status;
  return {
    kind: "ready",
    tone,
    stale: usage.stale,
    fiveHour: windowView(usage.five_hour, now),
    sevenDay: windowView(usage.seven_day, now),
    lockedUntil,
    updatedAt: usage.updated_at === null ? null : usage.updated_at * SECOND,
    thresholdPercent: status.threshold_percent,
    workers: status.workers,
    maxWorkers: status.max_workers,
    queued: status.queued,
  };
}

function reason(provider: ProviderUsage): UsageReason | null {
  const problem = provider.usage.problem;
  if (problem === undefined) return null;
  switch (problem.kind) {
    case "rate_limited":
      return { kind: "rate_limited", until: problem.until * SECOND };
    case "failed":
      return {
        kind: "failed",
        retryAt: problem.retry_at === null ? null : problem.retry_at * SECOND,
      };
    default:
      return { kind: problem.kind };
  }
}

/**
 * Whether `provider` is paused at its usage limit at `now`: its lock (end known), the agent's own
 * "blocked", or a full window that has not reset yet (end = the latest such reset; unknown when
 * one has no reset time). An agent that is not ready waits for another reason.
 */
function pauseOf(provider: ProviderUsage, now: number): Pause | null {
  if (!provider.ready) return null;
  if (provider.locked_until !== null && provider.locked_until * SECOND > now) {
    return { until: provider.locked_until * SECOND };
  }
  const { usage } = provider;
  const full = [usage.five_hour, usage.seven_day, ...Object.values(usage.models)].filter(
    (w): w is UsageWindow =>
      w !== null && w.percent >= 100 && (w.resets_at === null || w.resets_at * SECOND > now),
  );
  if (full.length === 0 && !provider.blocked) return null;
  const resets = full.map((w) => w.resets_at);
  const known = resets.filter((r): r is number => r !== null);
  return {
    until: known.length === 0 || known.length < resets.length ? null : Math.max(...known) * SECOND,
  };
}

/** What "Resume now" found for one agent: free again, still at the limit, or not asked yet. */
export type ResumeResult =
  | { readonly kind: "free" }
  | { readonly kind: "still"; readonly until: number | null }
  /** The usage source asks to wait; the check runs at `until` (epoch ms) by itself. */
  | { readonly kind: "rate_limited"; readonly until: number };

/** The outcome of "Resume now" for `agent` in the status `reply` that answered it. */
export function resumeResult(
  reply: DispatcherStatusReply,
  agent: AgentKind,
  now: number,
): ResumeResult {
  const provider = reply.status?.providers?.find((p) => p.agent === agent);
  const paused = provider === undefined ? null : pauseOf(provider, now);
  if (provider === undefined || paused === null) return { kind: "free" };
  const problem = provider.usage.problem;
  if (problem?.kind === "rate_limited" && problem.until * SECOND > now) {
    return { kind: "rate_limited", until: problem.until * SECOND };
  }
  return { kind: "still", until: paused.until };
}

/**
 * Whether `provider` takes part: it takes new workers, or it is installed and so usable for own
 * sessions. The dispatcher lists every agent (#963); one that is neither stays out of the views.
 */
function takesPart(provider: ProviderUsage): boolean {
  return (
    provider.subscription_ended === true ||
    provider.share === undefined ||
    provider.share > 0 ||
    provider.ready
  );
}

/** Agents without a usage source (#1821): they never show a value. */
const NO_USAGE: readonly AgentKind[] = ["opencode", "pi", "acp"];

/** The agents with a usage source that "Check limits now" asks. */
const METERED: readonly AgentKind[] = ["claude_code", "codex", "antigravity"];

/** Each worker machine's windows of `agent` at `now`; a passed reset drops its window. */
function machineWindows(
  rows: readonly MachineUsage[],
  agent: AgentKind,
  now: number,
): MachineWindows[] {
  const live = (w: UsageWindow | undefined) => {
    const view = windowView(w ?? null, now);
    return view === null || (w?.resets_at != null && w.resets_at * SECOND <= now) ? null : view;
  };
  return rows
    .filter((row) => row.agent === agent)
    .map((row) => ({
      name: row.name,
      fiveHour: live(row.five_hour),
      sevenDay: live(row.seven_day),
      lockedUntil:
        row.locked_until !== undefined && row.locked_until * SECOND > now
          ? row.locked_until * SECOND
          : null,
    }))
    .filter((m) => m.fiveHour !== null || m.sevenDay !== null || m.lockedUntil !== null);
}

/**
 * One view per agent the dispatcher meters, each on its own: never apply one agent's lock or
 * percentages to another. A window whose reset passed is dropped (its value is unknown until the
 * next report); a value older than [`STALE_MS`] or from the future is stale. An agent without
 * limits (Gemini CLI) is listed with the reason `unsupported`, not left out.
 */
export function agentViews(reply: DispatcherStatusReply | null, now: number): readonly AgentView[] {
  const status = reply?.status;
  if (status === undefined || status === null) return [];
  return (status.providers ?? []).filter(takesPart).flatMap((provider) => {
    const { usage } = provider;
    const passed = (w: UsageWindow | null) =>
      w !== null && w.resets_at !== null && w.resets_at * SECOND <= now;
    const windows = [usage.five_hour, usage.seven_day, ...Object.values(usage.models)];
    const stale =
      usage.stale ||
      usage.updated_at === null ||
      usage.updated_at * SECOND > now ||
      now - usage.updated_at * SECOND > STALE_MS ||
      windows.some(passed);
    const view = usageView(
      true,
      {
        state: "running",
        status: {
          ...status,
          usage: { ...usage, stale },
          locked_until: provider.locked_until,
          throttled:
            provider.blocked ||
            !provider.ready ||
            windows.some((w) => w !== null && w.percent >= status.threshold_percent),
        },
      },
      now,
    );
    if (view.kind !== "ready") return [];
    const fiveHour = passed(usage.five_hour) ? null : view.fiveHour;
    const sevenDay = passed(usage.seven_day) ? null : view.sevenDay;
    const paused = pauseOf(provider, now);
    const empty = fiveHour === null && sevenDay === null;
    const fallback: UsageReason = NO_USAGE.includes(provider.agent)
      ? { kind: "unsupported" }
      : { kind: "waiting" };
    return [
      {
        id: provider.agent,
        name: AGENT_NAME[provider.agent],
        subscriptionEnded: provider.subscription_ended === true,
        machines: machineWindows(status.machine_usage ?? [], provider.agent, now),
        view: { ...view, fiveHour, sevenDay, tone: paused === null ? view.tone : "locked" },
        paused,
        empty,
        reason: empty ? (reason(provider) ?? fallback) : reason(provider),
      },
    ];
  });
}

/** The highest percent an agent shows now, for the compact label with several agents. */
export function highestPercent(agent: AgentView): number | null {
  const values = [agent.view.fiveHour, agent.view.sevenDay].flatMap((w) =>
    w === null ? [] : [w.percent],
  );
  return values.length === 0 ? null : Math.max(...values);
}

/** Agents that can never show a value (`unsupported`, `not_installed`) stay out of the label. */
export function inLabel(agent: AgentView): boolean {
  return (
    !agent.subscriptionEnded &&
    agent.reason?.kind !== "unsupported" &&
    agent.reason?.kind !== "not_installed"
  );
}

/**
 * Whether the popover shows `agent` as one compact line: it can never show a value (no limits
 * reported, not installed) or its sign-in is no longer served.
 */
export function compactLine(agent: AgentView): boolean {
  return (
    agent.subscriptionEnded ||
    (agent.empty &&
      agent.paused === null &&
      agent.machines.length === 0 &&
      (agent.reason?.kind === "unsupported" || agent.reason?.kind === "not_installed"))
  );
}

/** A warning threshold list as the settings edit it: at most four whole numbers 1–100, none twice; empty = no warning for that window. */
export function thresholdsValid(values: readonly number[]): boolean {
  return (
    values.length <= 4 &&
    values.every((v) => Number.isInteger(v) && v >= 1 && v <= 100) &&
    new Set(values).size === values.length
  );
}

/** Why one agent takes no new session (#988); `until` in epoch ms. */
type AgentGate =
  | {
      readonly kind: "limit";
      readonly window: "five_hour" | "week" | null;
      readonly until: number | null;
    }
  | { readonly kind: "checking" }
  /** Stopped at its monthly API-key budget (#2373) until `until`, the next month's start. */
  | { readonly kind: "budget"; readonly until: number }
  | { readonly kind: "not_signed_in" }
  | { readonly kind: "not_installed" };

export interface AgentGateView {
  readonly id: AgentKind;
  readonly name: string;
  readonly gate: AgentGate;
}

function agentGate(provider: ProviderUsage, now: number): AgentGate | null {
  const wait = provider.wait;
  if (wait === undefined) return null;
  switch (wait.kind) {
    case "not_ready":
      return provider.usage.problem?.kind === "not_signed_in"
        ? { kind: "not_signed_in" }
        : { kind: "not_installed" };
    case "checking":
      return { kind: "checking" };
    case "budget":
      return { kind: "budget", until: wait.until * SECOND };
    case "limit": {
      const until = wait.until === null ? null : wait.until * SECOND;
      return {
        kind: "limit",
        window: wait.window,
        until: until !== null && until > now ? until : null,
      };
    }
  }
}

/**
 * Why each agent takes no new worker right now, whatever waits in the queue: the start dialog of
 * an own session (#991) names an agent's limit before the person picks it. Empty without a
 * running dispatcher.
 */
export function agentGates(
  reply: DispatcherStatusReply | null,
  now: number,
): readonly AgentGateView[] {
  const status = reply?.state === "running" ? reply.status : null;
  return (status?.providers ?? []).flatMap((provider) => {
    const gate = agentGate(provider, now);
    return gate === null ? [] : [{ id: provider.agent, name: AGENT_NAME[provider.agent], gate }];
  });
}

/**
 * Why nothing starts although issues wait (#988): one entry per agent while every agent the
 * dispatcher gives new workers waits for its usage (a limit, or its first values after a restart) and the
 * queue holds ready issues; `null` otherwise, also for older dispatchers without the reasons.
 */
export function usageGates(
  reply: DispatcherStatusReply | null,
  now: number,
): readonly AgentGateView[] | null {
  const status = reply?.state === "running" ? reply.status : null;
  if (status === null || !status.throttled || status.queued === 0) {
    return null;
  }
  // Only the agents that take new workers count: one with share 0 holds nothing back.
  const workers = (status.providers ?? []).filter((p) => p.share === undefined || p.share > 0);
  const gates = agentGates(reply, now).filter((g) => workers.some((p) => p.agent === g.id));
  return gates.length === 0 || gates.length < workers.length ? null : gates;
}

/**
 * Shortest time between two "Check limits now": the dispatcher asks each usage source at most
 * every 30 seconds, so a second click within that would find nothing new.
 */
export const CHECK_PAUSE_MS = 30 * SECOND;

/** Whether "Check limits now" may run again: never before, or `CHECK_PAUSE_MS` after the last. */
export function checkAllowed(lastAt: number | null, now: number): boolean {
  return lastAt === null || now - lastAt >= CHECK_PAUSE_MS;
}

/**
 * The agents "Check limits now" asks: every one with a usage source (Claude Code, Codex and
 * Antigravity); the others report none. An older dispatcher without an agent list meters Claude
 * Code only.
 */
export function meteredAgents(agents: readonly AgentView[]): readonly AgentKind[] {
  if (agents.length === 0) return ["claude_code"];
  return agents.map((a) => a.id).filter((id) => METERED.includes(id));
}

/**
 * The command line of `agent`'s own sign-in that "Sign in with another account" opens at a usage
 * limit (src-tauri `setup::sign_in_command`), or `null`: only Claude Code and Codex, whose account
 * switch the dispatcher follows (#1274) by resuming the workers paused at the old account.
 */
export function signInCommand(agent: AgentKind): string | null {
  switch (agent) {
    case "claude_code":
      return "claude /login";
    case "codex":
      return "codex login";
    default:
      return null;
  }
}
