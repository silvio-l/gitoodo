// Steering from the overview (#352): which actions a worker, an issue or a repo offers, how a
// failed command reads, and what the view assumes until the next read model confirms a change.
// Pure, so the rules are tested without the UI.

import type { IssueModel, RepoModel, SteeringReason, Steered } from "../../core/types";
import { workerKey } from "./terminal";

export type SteerAction = Steered["action"];
export type WorkerAction = Extract<SteerAction, "hold" | "unhold" | "cancel" | "restart">;
export type BoostAction = Extract<SteerAction, "boost" | "unboost">;
export type RepoAction = Extract<SteerAction, "pause" | "resume">;

/** Readiness values that mean someone already works on the issue; a boost changes nothing. */
const IN_FLIGHT: ReadonlySet<IssueModel["readiness"]> = new Set(["in-progress", "in-review"]);

/**
 * Actions for the worker of an issue (#884): pause or continue, restart, cancel; the gentle one
 * first, the final one last. Only a worker this host's dispatcher runs can be steered.
 */
export function workerActions(running: boolean, held = false): readonly WorkerAction[] {
  return running ? [held ? "unhold" : "hold", "restart", "cancel"] : [];
}

/**
 * Boost toggle of an issue: `unboost` while boosted, `boost` while it waits in the queue, nothing
 * while a worker holds it (the queue order no longer matters then). A lease left behind (expired,
 * or the issue flagged) holds nothing.
 */
export function boostAction(issue: IssueModel, boosted: boolean): BoostAction | null {
  if (boosted) return "unboost";
  // A lease the core still counts (`active`) holds the issue; one left behind does not.
  if (IN_FLIGHT.has(issue.readiness) || issue.lease?.active === true) return null;
  return "boost";
}

/** Pause an active repo, resume a paused one; observed repos are not dispatched anyway. */
export function repoAction(state: RepoModel["state"]): RepoAction | null {
  if (state === "active") return "pause";
  if (state === "paused") return "resume";
  return null;
}

/** Stop, restart and cancel end the worker's process, so they ask once before they run. */
export function needsConfirm(action: SteerAction): action is "stop" | "restart" | "cancel" {
  return action === "stop" || action === "restart" || action === "cancel";
}

/** Why a steering command failed; `unknown` covers every other error. */
export interface SteerFailure {
  readonly reason: SteeringReason | "unknown";
  /** The dispatcher's own words for a `refused` action (English, from the dispatcher). */
  readonly detail: string | null;
}

const REASONS: readonly SteeringReason[] = [
  "direct_mode",
  "dispatcher_offline",
  "refused",
  "invalid_state",
  "half_typed",
  "invalid_instruction",
];

export function steerFailure(err: unknown): SteerFailure {
  if (typeof err !== "object" || err === null) return { reason: "unknown", detail: null };
  const { kind, reason, message } = err as { kind?: unknown; reason?: unknown; message?: unknown };
  if (kind !== "steering") return { reason: "unknown", detail: null };
  const known = REASONS.find((r) => r === reason) ?? "unknown";
  const detail =
    known === "refused" && typeof message === "string" && message.trim() !== ""
      ? message.trim()
      : null;
  return { reason: known, detail };
}

/** Where the last action on one target stands. */
export type SteerPhase =
  | { readonly kind: "pending"; readonly action: SteerAction }
  | { readonly kind: "done"; readonly action: SteerAction }
  | { readonly kind: "failed"; readonly action: SteerAction; readonly failure: SteerFailure };

/** Key of a repo target, distinct from worker keys (no `#`). */
export function repoKey(repo: Pick<RepoModel, "account_id" | "full_name">): string {
  return `${repo.account_id}/${repo.full_name}`;
}

/** What the view assumes after a successful boost or pause until the read model shows it too. */
export interface Overrides {
  readonly boosted: ReadonlyMap<string, boolean>;
  readonly repoState: ReadonlyMap<string, RepoModel["state"]>;
}

export const NO_OVERRIDES: Overrides = { boosted: new Map(), repoState: new Map() };

/** The overrides after `action` succeeded on `key`; worker actions show in the worker list instead. */
export function applySuccess(overrides: Overrides, key: string, action: SteerAction): Overrides {
  if (action === "boost" || action === "unboost") {
    const boosted = new Map(overrides.boosted).set(key, action === "boost");
    return { ...overrides, boosted };
  }
  if (action === "pause" || action === "resume") {
    const repoState = new Map(overrides.repoState).set(
      key,
      action === "pause" ? "paused" : "active",
    );
    return { ...overrides, repoState };
  }
  return overrides;
}

/** Overrides the read model does not confirm yet; confirmed or vanished targets drop out. */
export function pruneOverrides(overrides: Overrides, repos: readonly RepoModel[]): Overrides {
  const boosted = new Map<string, boolean>();
  const repoState = new Map<string, RepoModel["state"]>();
  for (const repo of repos) {
    const wanted = overrides.repoState.get(repoKey(repo));
    if (wanted !== undefined && wanted !== repo.state) repoState.set(repoKey(repo), wanted);
    for (const issue of repo.issues) {
      const key = workerKey(repo.account_id, repo.full_name, issue.number);
      const want = overrides.boosted.get(key);
      if (want !== undefined && want !== (issue.boosted ?? false)) boosted.set(key, want);
    }
  }
  return { boosted, repoState };
}
