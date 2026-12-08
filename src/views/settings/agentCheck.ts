// Agent precheck before the orchestrator counts as set up (#714): the workers run the headless
// program of the agent picked for the orchestrator step, so the setup in the onboarding and the
// setup assistant only say "done" once that program is installed and signed in. Pure, so the
// gating is table-tested; the list comes from the existing `agent_list` command.

import type { AgentList } from "../../core/agent";
import type { AgentKind } from "../../core/types";

export type AgentCheck =
  | { readonly state: "checking"; readonly kind: AgentKind }
  | { readonly state: "ready"; readonly kind: AgentKind; readonly version: string | null }
  | {
      readonly state: "not_installed" | "not_logged_in";
      readonly kind: AgentKind;
      /** The install or login command, `null` when the core knows none. */
      readonly fix: string | null;
    }
  /** The list could not be read or has no row for the agent. */
  | { readonly state: "unknown"; readonly kind: AgentKind }
  /** The store build runs no agent; the orchestrator is not offered there (#355). */
  | { readonly state: "store"; readonly kind: AgentKind };

/** The worker agent's state from the agent list; `null` while it loads, `"failed"` after an error. */
export function agentCheck(list: AgentList | null | "failed", kind: AgentKind): AgentCheck {
  if (list === null) return { state: "checking", kind };
  if (list === "failed") return { state: "unknown", kind };
  if (list.store_build) return { state: "store", kind };
  const row = list.workers.find((w) => w.kind === kind);
  if (row === undefined) return { state: "unknown", kind };
  if (row.state === "ready") return { state: "ready", kind, version: row.version };
  return { state: row.state, kind, fix: row.fix };
}

/**
 * The agent the precheck names (#963): the first of the worker agents with a share that is
 * ready, else the first of them (the one to fix). Workers can start once any of them can.
 */
export function checkedAgent(
  list: AgentList | null | "failed",
  agents: readonly AgentKind[],
): AgentKind {
  const first = agents[0] ?? "claude_code";
  if (list === null || list === "failed") return first;
  return (
    agents.find((kind) => list.workers.some((w) => w.kind === kind && w.state === "ready")) ?? first
  );
}

/** Whether workers can start with this agent; only a confirmed ready agent counts. */
export function agentReady(check: AgentCheck): boolean {
  return check.state === "ready";
}

/**
 * What the onboarding's setup says once its run finished: `partial` when a part failed, `agent`
 * while the worker agent is not confirmed ready (missing, signed out, unknown or still checked),
 * and "done" only when everything is set up and a worker can actually start.
 */
export type SetupOutcome = "done" | "agent" | "partial";

export function setupOutcome(ok: boolean, check: AgentCheck): SetupOutcome {
  if (!ok) return "partial";
  return agentReady(check) ? "done" : "agent";
}
