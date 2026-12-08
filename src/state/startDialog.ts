// The start dialog (#1421, docs/startup.md): while Gitoodo is not fully loaded after a start, a
// dialog lies over every page, names each step with its state and progress, and frees the window
// only once the steps that matter are done. A step that hangs or fails says so and offers a way
// out; nothing blocks forever. Pure: the sources go in, the steps come out; `StartDialog.tsx`
// reads the sources and renders them.

import type { ActivityRecord, ServiceActivity, ServiceName, ServiceProcess } from "../core/api";
import type { DispatcherStatusReply, LaunchState } from "../core/types";
import type { ClassifierPass } from "./classifierPass";
import type { LoadStep } from "./loadPanel";

/** The dialog appears only when the start takes longer than this: a fast start never flashes. */
export const DIALOG_DELAY_MS = 400;
/** A failed account or service step is retried silently this long before it counts as failed. */
export const RETRY_GRACE_MS = 30_000;
/** A service that is not running this long after the app's service step counts as failed. */
export const SERVICE_HANG_MS = 60_000;
/** Worker machines that do not answer this long after the dispatcher started are only a note. */
export const MACHINE_GRACE_MS = 30_000;
/** A step that runs longer than this is called slow and may be left behind. */
const STEP_SLOW_MS = 90_000;
/** The first look through the issues may take longer than the other steps. */
export const REVIEW_SLOW_MS = 180_000;

export const START_STEPS = ["accounts", "repos", "services", "review", "machines", "plan"] as const;
export type StartStepId = (typeof START_STEPS)[number];

/** `warn`: not reached, but the rest works without it (the window is free). */
export type StartStepState = "waiting" | "running" | "done" | "error" | "warn";

type StartDetail =
  /** `done` of `total`, e.g. accounts or repositories. */
  | { readonly kind: "count"; readonly done: number; readonly total: number }
  /** What the repository load does right now, as the start panel names it. */
  | { readonly kind: "load"; readonly step: LoadStep }
  /** `name` did not answer; a new try runs. */
  | { readonly kind: "retry"; readonly name: string }
  /** `name` does not answer. */
  | { readonly kind: "failed"; readonly name: string }
  /** These worker machines do not answer. */
  | { readonly kind: "offline"; readonly names: readonly string[] }
  /** A background service does not run. */
  | { readonly kind: "service" }
  /** Past the last counted part: what is left has no count (storing, checking). */
  | { readonly kind: "finishing" };

export interface StartStep {
  readonly id: StartStepId;
  readonly state: StartStepState;
  readonly detail: StartDetail | null;
  /** Runs longer than usual: the dialog offers to go on without it. */
  readonly slow: boolean;
  /** How long it runs, when the source knows (the classifier's start); else the dialog counts. */
  readonly elapsedMs?: number;
}

/** An account that answered with an error, and since when it does (epoch ms). */
interface FailingAccount {
  readonly name: string;
  readonly since: number;
}

export interface StartInput {
  readonly now: number;
  /** Epoch ms the window began loading. */
  readonly openedAt: number;
  readonly accounts: {
    readonly total: number;
    /** Accounts signed in: the forge accepted the token (it listed the repositories) or the
     * account answered. Not the end of the account's whole load: that is the next step. */
    readonly answered: number;
    /** Every account is signed in. */
    readonly complete: boolean;
    readonly failing: readonly FailingAccount[];
  };
  readonly repos: {
    /** `null` while a repository list is not known. */
    readonly total: number | null;
    readonly done: number;
    readonly step: LoadStep;
    /** Every account's load is through (it answered once). */
    readonly complete: boolean;
  };
  /** The app's service step; `undefined` before it answered, `null` before it began. */
  readonly launch: LaunchState | null | undefined;
  /** `null` before the first answer; empty without services (store build). */
  readonly services: readonly ServiceProcess[] | null;
  readonly activity: ServiceActivity | null;
  readonly dispatcher: DispatcherStatusReply | null;
  /** The orchestrator switch is off: the dispatcher stops by design. */
  readonly paused: boolean | null;
  /** How far the classifier's pass is (#1422); absent or not known: only its running time. */
  readonly pass?: ClassifierPass | null | undefined;
}

const at = (record: ActivityRecord): number => Date.parse(record.at);

/** The newest `started` record of a service at or after `since` (any when `since` is null). */
function lastStart(records: readonly ActivityRecord[], since: number | null): number | null {
  let found: number | null = null;
  for (const record of records) {
    if (record.event !== "started") continue;
    const time = at(record);
    if (Number.isNaN(time) || (since !== null && time < since)) continue;
    if (found === null || time > found) found = time;
  }
  return found;
}

/** The first `poll` record after `from` (any when `from` is null). */
function firstPoll(records: readonly ActivityRecord[], from: number | null): number | null {
  let found: number | null = null;
  for (const record of records) {
    if (record.event !== "poll") continue;
    const time = at(record);
    if (Number.isNaN(time) || (from !== null && time < from)) continue;
    if (found === null || time < found) found = time;
  }
  return found;
}

/** The services this start waits for: set up, not switched off, and the dispatcher only while
 * the orchestrator is on. */
function awaitedServices(
  services: readonly ServiceProcess[],
  paused: boolean | null,
): readonly ServiceName[] {
  return services
    .filter((s) => s.state !== "not_installed" && s.state !== "off")
    .filter((s) => !(s.service === "dispatcher" && paused === true))
    .map((s) => s.service);
}

function accountsStep(input: StartInput): StartStep {
  const { now, openedAt, accounts } = input;
  const failed = accounts.failing.find((f) => now - f.since >= RETRY_GRACE_MS);
  if (failed !== undefined) {
    return {
      id: "accounts",
      state: "error",
      detail: { kind: "failed", name: failed.name },
      slow: false,
    };
  }
  const [retrying] = accounts.failing;
  if (retrying !== undefined) {
    return {
      id: "accounts",
      state: "running",
      detail: { kind: "retry", name: retrying.name },
      slow: false,
    };
  }
  if (accounts.complete) return { id: "accounts", state: "done", detail: null, slow: false };
  return {
    id: "accounts",
    state: "running",
    detail: { kind: "count", done: accounts.answered, total: accounts.total },
    slow: now - openedAt >= STEP_SLOW_MS,
  };
}

function reposStep(input: StartInput): StartStep {
  const { now, openedAt, accounts, repos } = input;
  if (repos.complete && (repos.total === null || repos.done >= repos.total)) {
    return { id: "repos", state: "done", detail: null, slow: false };
  }
  // Nothing loads before an account is signed in.
  if (accounts.answered === 0 && !accounts.complete) {
    return { id: "repos", state: "waiting", detail: null, slow: false };
  }
  const detail: StartDetail =
    repos.total === null || repos.total === 0
      ? { kind: "load", step: repos.step }
      : { kind: "count", done: repos.done, total: repos.total };
  return { id: "repos", state: "running", detail, slow: now - openedAt >= STEP_SLOW_MS };
}

/**
 * The steps of this start, in order. Steps that do not apply are left out: without background
 * services (store build, direct mode) only the accounts and repositories; without worker machines
 * no machine step; with the orchestrator off nothing the dispatcher does.
 */
export function startSteps(input: StartInput): readonly StartStep[] {
  return allSteps(input).map(honest);
}

/**
 * A running step whose count is through has work left that the count does not tell (the
 * classifier stores its picture, the last answer is on its way): it says it finishes instead of
 * sitting at 100 %.
 */
function honest(step: StartStep): StartStep {
  const { detail } = step;
  if (step.state !== "running" || detail?.kind !== "count" || detail.done < detail.total) {
    return step;
  }
  return { ...step, detail: { kind: "finishing" } };
}

function allSteps(input: StartInput): readonly StartStep[] {
  const { now, launch, services, activity, dispatcher, paused } = input;
  const steps: StartStep[] = [accountsStep(input), reposStep(input)];
  if (services === null) {
    // Not answered yet: the service steps follow once it is known which exist.
    steps.push({ id: "services", state: "waiting", detail: null, slow: false });
    return steps;
  }
  const awaited = awaitedServices(services, paused);
  if (awaited.length === 0) return steps;

  // What the services wrote before the app restarted them belongs to the old run.
  const since = launch?.restarted_at ?? null;
  const launchDone = launch?.done_at ?? null;
  const records = (service: ServiceName) => activity?.[service] ?? [];
  const startOf = (service: ServiceName) => lastStart(records(service), since);
  const up = (service: ServiceName) =>
    launchDone !== null &&
    services.some((s) => s.service === service && s.state === "running") &&
    (since === null || startOf(service) !== null);
  const down = awaited.filter((s) => !up(s));
  let servicesDoneAt: number | null = null;
  if (down.length === 0) {
    servicesDoneAt = launchDone;
    steps.push({ id: "services", state: "done", detail: null, slow: false });
  } else if (
    launchDone !== null
      ? now - launchDone >= SERVICE_HANG_MS
      : now - (launch?.started_at ?? input.openedAt) >= 2 * SERVICE_HANG_MS
  ) {
    // Up for a minute after the app's service step, or that step itself never ends.
    steps.push({ id: "services", state: "error", detail: { kind: "service" }, slow: false });
  } else {
    steps.push({ id: "services", state: "running", detail: null, slow: false });
  }

  // The first look through the issues: the classifier's first full pass since it started.
  let reviewDoneAt: number | null = null;
  if (awaited.includes("classifier")) {
    const started = startOf("classifier");
    // The end of its pass: a `poll` record since it started, or the read model's `polled_at`,
    // which a restarted classifier clears until its first pass in this run is through (#1422).
    const record = firstPoll(records("classifier"), started ?? since);
    const passEnd = input.pass?.complete === true ? (input.pass.polledAt ?? now) : null;
    const poll = record ?? passEnd;
    if (poll !== null && up("classifier")) {
      reviewDoneAt = poll;
      steps.push({ id: "review", state: "done", detail: null, slow: false });
    } else if (!up("classifier")) {
      steps.push({ id: "review", state: "waiting", detail: null, slow: false });
    } else {
      const from = started ?? servicesDoneAt ?? now;
      const ms = Math.max(0, now - from);
      // "12/33 (36 %)" once the classifier names its repositories, else its running time.
      const pass = input.pass;
      steps.push({
        id: "review",
        state: "running",
        detail:
          pass === null || pass === undefined || pass.complete
            ? null
            : pass.finishing
              ? { kind: "finishing" }
              : pass.total > 0
                ? { kind: "count", done: Math.min(pass.done, pass.total), total: pass.total }
                : null,
        slow: ms >= REVIEW_SLOW_MS,
        elapsedMs: ms,
      });
    }
  }

  if (!awaited.includes("dispatcher")) return steps;
  const dispatcherStart = startOf("dispatcher") ?? (up("dispatcher") ? launchDone : null);
  const machines = dispatcher?.status?.machines ?? [];
  if (machines.length > 0) {
    const online = machines.filter((m) => m.online);
    if (online.length === machines.length) {
      steps.push({ id: "machines", state: "done", detail: null, slow: false });
    } else if (dispatcherStart !== null && now - dispatcherStart >= MACHINE_GRACE_MS) {
      steps.push({
        id: "machines",
        state: "warn",
        detail: { kind: "offline", names: machines.filter((m) => !m.online).map((m) => m.name) },
        slow: false,
      });
    } else {
      steps.push({
        id: "machines",
        state: "running",
        detail: { kind: "count", done: online.length, total: machines.length },
        slow: false,
      });
    }
  }

  // Handing out the work: a dispatcher round that began after the first look through the issues
  // (or, without the classifier, after the dispatcher started).
  const basis = awaited.includes("classifier") ? reviewDoneAt : dispatcherStart;
  const round = dispatcher?.status?.last_round;
  if (basis === null || !up("dispatcher")) {
    steps.push({ id: "plan", state: "waiting", detail: null, slow: false });
  } else if (round !== undefined && round >= Math.floor(basis / 1000)) {
    steps.push({ id: "plan", state: "done", detail: null, slow: false });
  } else {
    // "2 of 3 slots filled": the slots the queue can fill, of the workers allowed.
    const status = dispatcher?.status;
    const toFill =
      status === null || status === undefined
        ? 0
        : Math.min(status.max_workers, status.workers + status.queued);
    steps.push({
      id: "plan",
      state: "running",
      detail:
        status !== null && status !== undefined && toFill > 0
          ? { kind: "count", done: Math.min(status.workers, toFill), total: toFill }
          : null,
      slow: now - basis >= STEP_SLOW_MS,
    });
  }
  return steps;
}

/** A step that runs this long gets a progress bar and its running time; fast steps stay clean. */
export const BAR_AFTER_MS = 2_000;

/**
 * Since when each step runs (epoch ms), carried from the last render: a step keeps its time while
 * it runs and loses it once it stops. Unchanged steps keep the same map.
 */
export function runningSince(
  current: ReadonlyMap<StartStepId, number>,
  steps: readonly StartStep[],
  now: number,
): ReadonlyMap<StartStepId, number> {
  const running = steps.filter((s) => s.state === "running").map((s) => s.id);
  const same = running.length === current.size && running.every((id) => current.has(id));
  if (same) return current;
  return new Map(running.map((id) => [id, current.get(id) ?? now]));
}

/** How long `step` runs: what its source knows, else since the dialog saw it start. */
export function elapsedOf(
  step: StartStep,
  since: ReadonlyMap<StartStepId, number>,
  now: number,
): number | null {
  if (step.state !== "running") return null;
  if (step.elapsedMs !== undefined) return step.elapsedMs;
  const from = since.get(step.id);
  return from === undefined ? null : Math.max(0, now - from);
}

/** Whether `step` still holds the window: not done, not a mere note and not left behind. */
export function holds(step: StartStep, skipped: ReadonlySet<StartStepId>): boolean {
  return !skipped.has(step.id) && step.state !== "done" && step.state !== "warn";
}

/** Whether a way out shows for `step`: it failed or runs longer than usual. */
export function stuck(step: StartStep): boolean {
  return step.state === "error" || step.slow;
}

/** Steps that only follow from the background services: going on without them skips these too. */
const AFTER_SERVICES: readonly StartStepId[] = ["services", "review", "machines", "plan"];

/** The steps the user leaves behind with "go on without this step" on `id`. */
export function skipWith(id: StartStepId): readonly StartStepId[] {
  return id === "services" ? AFTER_SERVICES : [id];
}

/**
 * Updates when each failing account began to fail: kept while it fails, dropped once it answers
 * again, `now` for a new one.
 */
export function failingSince(
  previous: ReadonlyMap<string, number>,
  failing: readonly string[],
  now: number,
): ReadonlyMap<string, number> {
  const next = new Map<string, number>();
  for (const name of failing) next.set(name, previous.get(name) ?? now);
  return next;
}

/**
 * Whether the dialog shows, decided on every change and tick: it waits {@link DIALOG_DELAY_MS}
 * while the start holds the window, and once the start is through (or the user went on without
 * it) it never comes back in this window.
 */
export interface DialogGate {
  /** Epoch ms since the start holds the window without a break; `null` when it does not. */
  readonly heldSince: number | null;
  readonly shown: boolean;
  /** The start is over for good. */
  readonly over: boolean;
  /** The user closed the dialog: the start goes on in the background, the status bar says how far. */
  readonly dismissed: boolean;
}

export const closedDialog: DialogGate = {
  heldSince: null,
  shown: false,
  over: false,
  dismissed: false,
};

/** `held`: some step still holds the window; `active`: there is something to load (accounts). */
export function stepDialog(
  gate: DialogGate,
  held: boolean,
  active: boolean,
  now: number,
): DialogGate {
  if (gate.over) return gate;
  if (!active) return gate;
  if (!held) return { heldSince: null, shown: false, over: true, dismissed: gate.dismissed };
  const since = gate.heldSince ?? now;
  return {
    heldSince: since,
    shown: !gate.dismissed && now - since >= DIALOG_DELAY_MS,
    over: false,
    dismissed: gate.dismissed,
  };
}

/** The user closes the dialog (button, close, Escape): loading goes on, the window is free. */
export function dismissDialog(gate: DialogGate): DialogGate {
  return { ...gate, shown: false, dismissed: true };
}

/** The status bar's chip opens it again while the start still runs. */
export function reopenDialog(gate: DialogGate): DialogGate {
  if (gate.over) return gate;
  return { ...gate, dismissed: false, shown: gate.heldSince !== null };
}
