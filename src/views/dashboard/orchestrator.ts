// Orchestrator mode (#305): turns the classifier's read model, or the error of fetching it, into
// what the main view shows. Pure, so the mapping is tested without the UI.

import type { IssueModel, ReadModel, Readiness, RepoModel } from "../../core/types";

/**
 * Why the read model is missing; anything unexpected counts as `unknown`. `busy`: the classifier
 * did not answer in time (e.g. during a long first poll), so the picture follows later (#337).
 */
export type OrchestratorFailure =
  "cli_missing" | "start_failed" | "services_off" | "unreachable" | "protocol" | "busy" | "unknown";

/** How long a view waits for the services before it says they are busy (#337). */
const ORCH_TIMEOUT_MS = 45_000;
/** How soon a busy view asks again on its own. */
export const ORCH_BUSY_RETRY_MS = 10_000;
/** How soon a failed view asks again on its own, quietly (#1649). */
export const ORCH_ERROR_RETRY_MS = 30_000;

export type OrchestratorState =
  | { readonly kind: "loading" }
  /** The classifier did not answer in time; the picture follows. */
  | { readonly kind: "busy" }
  /** The classifier answered, but its first poll has not finished yet (#714). */
  | { readonly kind: "polling" }
  | { readonly kind: "error"; readonly reason: OrchestratorFailure }
  | { readonly kind: "empty"; readonly polledAt: string | null }
  | {
      readonly kind: "ready";
      readonly polledAt: string | null;
      readonly repos: readonly RepoModel[];
    };

const FAILURES: readonly OrchestratorFailure[] = [
  "cli_missing",
  "start_failed",
  "services_off",
  "unreachable",
  "protocol",
  "busy",
];

/**
 * Failures the services get over by themselves while the app starts (#1692): they are still
 * starting or restarting after an update. During the start such a failure shows as loading for the
 * retry grace (`src/state/startRetry.ts`); a missing CLI or a protocol mismatch shows at once.
 */
export function retriedAtStart(failure: OrchestratorFailure | null): boolean {
  return failure === "unreachable" || failure === "start_failed" || failure === "services_off";
}

/** Order of the readiness groups: what can start or needs a person first, then work in flight. */
export const READINESS_ORDER: readonly Readiness[] = [
  "ready",
  "needs-human",
  "needs-approval",
  "needs-clarification",
  "stalled",
  "in-progress",
  "in-review",
  "blocked",
  "held",
];

/**
 * The readiness the board shows: a ready issue held while its worker waits for a busy shared
 * resource (`resource_wait`) is not ready to start, so it shows with the blocked ones until then.
 */
export function shownReadiness(issue: Pick<IssueModel, "readiness" | "resource_wait">): Readiness {
  return issue.readiness === "ready" && issue.resource_wait !== undefined
    ? "blocked"
    : issue.readiness;
}

const STATE_ORDER: Readonly<Record<RepoModel["state"], number>> = {
  active: 0,
  paused: 1,
  observed: 2,
  off: 3,
};

/** The failure reason of a rejected `orchestrator_read_model` call. */
export function orchestratorFailure(err: unknown): OrchestratorFailure {
  if (typeof err !== "object" || err === null) return "unknown";
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "orchestrator") return "unknown";
  return FAILURES.find((f) => f === reason) ?? "unknown";
}

/** The state after a failed fetch: `busy` is no error, just a picture that follows (#337). */
export function orchestratorErrorState(err: unknown): OrchestratorState {
  const reason = orchestratorFailure(err);
  return reason === "busy" ? { kind: "busy" } : { kind: "error", reason };
}

/** The rejection of a request that ran into {@link withTimeout}; shaped like the command error. */
export class BusyError extends Error {
  readonly kind = "orchestrator";
  readonly reason = "busy";

  constructor() {
    super("The services did not answer in time.");
    this.name = "BusyError";
  }
}

/**
 * `promise`, or a rejection with a {@link BusyError} once `ms` passed without an answer, so no
 * view waits for the services forever (#337).
 */
export function withTimeout<T>(promise: Promise<T>, ms: number = ORCH_TIMEOUT_MS): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => {
      reject(new BusyError());
    }, ms);
  });
  return Promise.race([promise, timeout]).finally(() => {
    clearTimeout(timer);
  });
}

function byPriority(a: IssueModel, b: IssueModel): number {
  const rank =
    READINESS_ORDER.indexOf(shownReadiness(a)) - READINESS_ORDER.indexOf(shownReadiness(b));
  if (rank !== 0) return rank;
  return (
    Number(b.next_release === true) - Number(a.next_release === true) ||
    b.score - a.score ||
    a.number - b.number
  );
}

/**
 * Whether the board's read model is older than a poll another view just read (#1849): the release
 * view reads the read model every half minute, but the board only on its own occasions, so
 * "Issues hinzufügen" (whose issues come from the board) still offered an issue put into a later
 * release since. A failed board is behind as soon as another view read a model: the services answer
 * again, so its error is outdated (#1649). A pending board reads again on its own and is never
 * behind.
 */
export function boardBehind(state: OrchestratorState, polledAt: string | null): boolean {
  if (polledAt === null) return false;
  if (state.kind === "error") return true;
  if (state.kind !== "ready" && state.kind !== "empty") return false;
  return state.polledAt !== polledAt;
}

/**
 * How soon the board asks again on its own, `null` when it waits for an occasion: a busy or
 * first-polling classifier soon, a failed one now and then, so the error leaves once the services
 * answer again, even on a page without release planning (#1649).
 */
export function boardRetryMs(state: OrchestratorState): number | null {
  if (state.kind === "busy" || state.kind === "polling") return ORCH_BUSY_RETRY_MS;
  return state.kind === "error" ? ORCH_ERROR_RETRY_MS : null;
}

/**
 * Repos that take part (state other than `off`), active first, each with its issues sorted by
 * readiness and then score; `empty` when no repo takes part; `polling` while the classifier's
 * first poll runs (no `polled_at`), so the board never says "no repo takes part" before it read
 * any (#714).
 */
export function orchestratorState(model: ReadModel): OrchestratorState {
  const polledAt = model.polled_at ?? null;
  const repos = model.repos
    .filter((repo) => repo.state !== "off")
    .map((repo) => ({ ...repo, issues: [...repo.issues].sort(byPriority) }))
    .sort(
      (a, b) =>
        STATE_ORDER[a.state] - STATE_ORDER[b.state] || a.full_name.localeCompare(b.full_name),
    );
  if (repos.length > 0) return { kind: "ready", polledAt, repos };
  return polledAt === null ? { kind: "polling" } : { kind: "empty", polledAt };
}

/**
 * What the board says while it has no repo to show (#714): the first poll still runs, the poll
 * waits for the services' keychain access (the classifier then reads no repo at all), or truly no
 * repo takes part. `approvals` are the accounts the classifier reports as waiting for approval.
 */
export type BoardWait = "first_poll" | "keychain" | "no_repos";

export function boardWait(
  state: Extract<OrchestratorState, { kind: "polling" | "empty" }>,
  approvals: readonly string[],
): BoardWait {
  if (approvals.length > 0) return "keychain";
  return state.kind === "polling" ? "first_poll" : "no_repos";
}

/** Issues per readiness of one repo, only the readiness values that occur, in display order. */
export function readinessCounts(
  issues: readonly IssueModel[],
): readonly { readonly readiness: Readiness; readonly count: number }[] {
  return READINESS_ORDER.map((readiness) => ({
    readiness,
    count: issues.filter((i) => shownReadiness(i) === readiness).length,
  })).filter((entry) => entry.count > 0);
}
