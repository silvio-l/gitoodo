// Health of the app's parts (#519): app sync, classifier, dispatcher, workers and token access,
// derived from the setup checks, the services' activity records, the worker list, the
// dispatcher's status, the pause switch and the sync state. Pure, so the rules are tested without
// the app.
//
// One state per part, never two stories at once (#735):
// - `running`: works;
// - `needs_you`: blocked on something only the user can do (keychain approval, sign-in, a host
//   to set up); always with the one action that fixes it;
// - `idle`: ready, waits for work (no worker because nothing can start yet is not "stopped");
// - `stopped`: off on purpose or not set up;
// - `off`: an optional step switched off in the settings; not a problem, "All running" holds;
// - `error`: broken, with the action that may fix it.
// A message is shown only while it holds; an error older than the part's last success is gone.
// A fault Gitoodo retries by itself shows only once it lasts (#1491, `persistence.ts`).

import { sleepState, type SleepWait } from "../../core/hostSleep";
import { AGENT_NAME } from "../../core/aiModels";
import type {
  ActivityCause,
  ActivityRecord,
  MachineAccess,
  ServiceActivity,
  ServiceName,
  SetupStatus,
} from "../../core/api";
import type { SyncCause } from "../../core/errors";
import type {
  AgentKind,
  DispatcherStatus,
  DispatcherWorkers,
  HygieneStatus,
  MachineFault,
  StepStatus,
} from "../../core/types";
import {
  buildCleaningCount,
  hostWaitSummary,
  onlyBuildBudget,
  statusWaitCount,
  type HostWaitSummary,
} from "../dashboard/control";
import type { StorageSection } from "../../state/router";
import { diskAlert, type DiskAlert } from "../shell/disk";
import { diskCopes, diskCritical, diskLow } from "./hygiene";
import { lasts, type Streak } from "./persistence";

/**
 * The orchestrator's background steps with a line of their own, in this order, each read as a
 * `StepStatus` (`crates/core/src/step_status.rs`). A new step is one more entry here, its name
 * in `COMPONENT_NAMES` and its reader in `useHealth`.
 */
export const STEP_IDS = ["triage", "resolver"] as const;
export type StepId = (typeof STEP_IDS)[number];

export type ComponentId =
  "app_sync" | "classifier" | "dispatcher" | "workers" | "keychain" | StepId;

export type HealthState = "running" | "needs_you" | "idle" | "stopped" | "off" | "error";

/** Plain-words reason of a failure; the UI translates it, raw texts are never shown. */
export type Problem =
  | ActivityCause
  | "keychain_denied"
  | "token_rejected"
  | "missing_scope"
  | "rate_limited"
  | "service_stopped"
  /**
   * The dispatcher runs but its classifier does not answer ("classifier unreachable, retrying"
   * in its log): it cannot flag or hand over work until the classifier runs.
   */
  | "classifier_down"
  /** Ready issues no host here can take under their `host:`/`os:` labels (#565, #735). */
  | "host_wait"
  /** The worktree folder's disk is below the disk guard: no new local worker (#771). */
  | "disk_low"
  /** The disk is almost full: this machine's running workers are paused (#970). */
  | "disk_critical"
  /** A machine cannot start workers for another reason; it retries by itself (#982). */
  | "start_failed"
  /** A machine has no copy of the repository and could not make one (#965). */
  | "no_checkout"
  /** A worker machine runs an outdated Gitoodo build: it gets no new worker until updated. */
  | "outdated_build"
  /** macOS runs the services only once the user allows them under Login Items (#594). */
  | "login_items_approval"
  /**
   * A worker machine answers, but every agent enabled there is signed out and this computer has
   * no sign-in to stand in (#1259): nothing starts there until someone acts.
   */
  | "host_signed_out"
  /**
   * The workers' desktop control misses a permission on a machine (#1451): `params.permission`
   * names it, `params.host` the worker machine (absent for this computer), `params.stale` an
   * earlier grant that macOS no longer applies after an update (#1452).
   */
  | "desktop_permission"
  /**
   * Desktop control on a worker machine does not work and Gitoodo's own repair did not help:
   * nobody signed in there, the session is locked, or it starts no programs. Only a person at
   * that computer can act; `params.host` names it, `params.permission` the state
   * (`interactive_session` or `session_stuck`). Desktop work for it waits meanwhile.
   */
  | "desktop_session"
  /** A step finds no agent installed that could run its small model. */
  | "step_no_model"
  /** A step's calls fail again and again; `params.reason` is the cause code. */
  | "step_failing"
  /** Triage's calls of the day are used up while issues wait (#1471); `params.until` resumes. */
  | "step_budget"
  /** Issues wait and the first of them has not moved for long (#1471); `count` of them. */
  | "step_stuck";

/** The one action that fixes a problem. */
export type FixAction =
  | { readonly kind: "grant_keychain"; readonly account: string }
  | { readonly kind: "sign_in"; readonly account: string }
  | { readonly kind: "claude_login" }
  | { readonly kind: "restart_service"; readonly service: ServiceName }
  /** Start a service that is not running (loads it again; lifts a switch-off). */
  | { readonly kind: "start_service"; readonly service: ServiceName }
  | { readonly kind: "install_service"; readonly service: ServiceName }
  | { readonly kind: "open_settings" }
  | { readonly kind: "open_hosts" }
  /** Ask the dispatcher for a cleanup round now (#771). */
  | { readonly kind: "clean_up" }
  /**
   * Settings › Storage: what fills the disk, and its build output removed (#970); at `section`
   * when given (#1809).
   */
  | { readonly kind: "open_storage"; readonly section?: StorageSection }
  /** System Settings › General › Login Items, where macOS waits for the approval (#594). */
  | { readonly kind: "open_login_items" }
  /**
   * Asks the system for a desktop permission of the workers (#1450): here for Gitoodo Service
   * (`host` null), else on that worker machine for the person there.
   */
  | {
      readonly kind: "request_desktop_permission";
      readonly host: string | null;
      readonly permission: string;
    }
  /**
   * Checks desktop control on worker machine `host` again (after the person followed the
   * recovery steps); the card goes once the check passes.
   */
  | { readonly kind: "recheck_desktop"; readonly host: string }
  /** Settings › AI with triage's daily limit in view (#1471). */
  | { readonly kind: "open_triage" };

/**
 * Why a part does not run although nothing is broken (#924); the UI translates it. A part that
 * runs, or waits for work that comes by itself, carries none.
 */
export type Note =
  /** Ready issues wait for a worker machine with their system; they start once one is there. */
  | { readonly kind: "machine_wait"; readonly count: number }
  | { readonly kind: "sleep_wait"; readonly waits: readonly SleepWait[] }
  /** The usage limit holds new workers back until `until` (epoch ms, `null` unknown). */
  | { readonly kind: "usage_limit"; readonly until: number | null }
  /** The orchestrator switch is off: nothing new starts. */
  | { readonly kind: "paused" }
  /**
   * Ready issues wait for room for their build and Gitoodo cleans up for them first (#1804):
   * nothing for the person yet.
   */
  | { readonly kind: "build_cleaning"; readonly count: number }
  /** Workers run, but no new one starts while the disk is low (#771). */
  | {
      readonly kind: "disk_low";
      /** The automatic clean-up copes: new workers wait for it, nothing for the person to do. */
      readonly cleaning?: true;
    }
  /**
   * The dispatcher waits for the background services (#924): its own state is fine, the
   * services line names the problem and its fix.
   */
  | { readonly kind: "services_wait" }
  /**
   * What a running step did last (`issue` key, `at` epoch ms, both `null` when nothing yet) and
   * how many issues wait for it.
   */
  | {
      readonly kind: "step_activity";
      readonly issue: string | null;
      readonly at: number | null;
      readonly waiting: number;
      /** The issue it works on right now; then that is said instead of the last one. */
      readonly current: string | null;
      /** Where `current` runs and since when (epoch ms), the resolver's runs. */
      readonly host?: string | null;
      readonly since?: number | null;
      /** What waits is held back by a full disk. */
      readonly held: boolean;
      /** The system slots of the resolver, for the details on hover. */
      readonly system: { readonly total: number; readonly used: number } | null;
      /** What waits waits for a free worker slot (the resolver's runs, #1471). */
      readonly slot?: boolean;
    };

export interface MachineParams {
  readonly host?: string;
  readonly agent?: string;
  readonly repo?: string;
  readonly reason?: string;
  /** For `desktop_permission`: the missing permission (`accessibility`, …). */
  readonly permission?: string;
  /** For `desktop_permission`: granted to an earlier build, no longer applied (#1452). */
  readonly stale?: boolean;
  /** Epoch ms when a held step goes on (`step_budget`). */
  readonly until?: number;
  /** Epoch ms since a step's line stands still (`step_stuck`). */
  readonly since?: number;
  /** What the fault's reason says beyond its kind (`fault::cause_of`), e.g. `start_confirmation`. */
  readonly cause?: string;
  /** The first error line of a worker that dies at once there, and its machine (#3013). */
  readonly exit?: { readonly machine: string; readonly line: string };
}

export interface LastError {
  readonly problem: Problem;
  /** How many items the problem concerns (host waits); absent for one. */
  readonly count?: number;
  /** For `host_wait`: what the waiting issues need, so the window offers the fix (#750). */
  readonly hostWaits?: HostWaitSummary;
  /** A disk warning with a finding from the last pressure pass on the affected machine. */
  readonly diskAlert?: DiskAlert;
  /** Account or issue the error concerns, if known. */
  readonly subject: string | null;
  /**
   * What the text names (#965): the worker machine (`host`, absent for this computer), the
   * agent's product name, the repository and the token-free reason.
   */
  readonly params?: MachineParams;
  /** Epoch ms; `null` when only a live check knows the error. */
  readonly at: number | null;
  readonly action: FixAction;
}

export interface ComponentHealth {
  readonly id: ComponentId;
  readonly state: HealthState;
  /** Epoch ms of the last activity; `null` when none is known. */
  readonly lastActivity: number | null;
  readonly version: string | null;
  /** Shown only while the part is `needs_you` or `error`; an old error is never history. */
  readonly lastError: LastError | null;
  readonly note?: Note | null;
}

export interface Health {
  readonly components: readonly ComponentHealth[];
  /** Components that need you or failed; the header hint shows while this is not empty. */
  readonly failing: readonly ComponentId[];
  /** The orchestrator switch is off (`ControlState.paused`, #735); `null` while unknown. */
  readonly paused?: boolean | null;
}

/** One account's sync error, already classified by `syncCause`. */
export interface AccountSyncError {
  readonly account: string;
  readonly cause: SyncCause;
  /** Consecutive failure streak from `SyncStatus`; absent when unknown (#1491). */
  readonly streak?: Streak;
}

export interface HealthInput {
  /** `null` until the setup checks answered. */
  readonly setup: SetupStatus | null;
  /** Epoch ms when `setup` was read; a later successful poll overrides its errors (#596). */
  readonly setupAt?: number | null;
  readonly activity: ServiceActivity;
  /** `null` until the worker list answered. */
  readonly workers: DispatcherWorkers | null;
  /** The dispatcher's counters (queue, usage limit, host waits); `null` while unknown. */
  readonly dispatcher?: DispatcherStatus | null;
  /** The orchestrator switch is off (`ControlState.paused`); `null` while unknown. */
  readonly paused?: boolean | null;
  /** The dispatcher's last cleanup round (#771); `null` while unknown. */
  readonly hygiene?: HygieneStatus | null;
  /** Machines whose workers miss a desktop permission (#1451); `null` while unknown. */
  readonly desktopAccess?: readonly MachineAccess[] | null;
  readonly sync: {
    readonly lastSuccessAt: number | null;
    readonly running: boolean;
    readonly errors: readonly AccountSyncError[];
  };
  /** Each step's status; a step without one (unknown, direct mode) has no line. */
  readonly steps?: Partial<Record<StepId, StepStatus | null>>;
  /** Installed services still inside the startup retry grace (`useRetryGrace`, #1692). */
  readonly retryingServices?: ReadonlySet<ServiceName>;
  /** Epoch ms of the read, for "recently active"; the clock when absent. */
  readonly now?: number;
}

function epoch(at: string): number | null {
  const ms = Date.parse(at);
  return Number.isNaN(ms) ? null : ms;
}

function newest(records: readonly ActivityRecord[]): ActivityRecord | null {
  return records.at(-1) ?? null;
}

/** What the classifier's newest records say about its errors (#337). */
interface ClassifierCycle {
  /** Error of the newest finished poll or of the poll running now; older ones are history. */
  readonly current: (ActivityRecord & { readonly event: "error" }) | null;
  /** Epoch ms of the newest poll when that poll and everything after it had no error. */
  readonly cleanPollAt: number | null;
}

/**
 * The classifier writes a poll's errors right before the poll's own record. So the errors after
 * the newest poll (or start) belong to the poll running now, the errors directly before the
 * newest poll to that poll, and a poll without errors before it was clean. Errors before a
 * clean poll or before a restart no longer hold (#337).
 */
function classifierCycle(records: readonly ActivityRecord[]): ClassifierCycle {
  let i = records.length - 1;
  for (; i >= 0; i--) {
    const record = records[i];
    if (record === undefined || record.event === "poll" || record.event === "started") break;
    if (record.event === "error") return { current: record, cleanPollAt: null };
  }
  const boundary = records[i];
  if (boundary?.event !== "poll") return { current: null, cleanPollAt: null };
  const before = records[i - 1];
  if (before?.event === "error") return { current: before, cleanPollAt: null };
  return { current: null, cleanPollAt: epoch(boundary.at) };
}

/** `at` (epoch ms) is later than the setup checks read at `setupAt`. */
function after(at: number | null, setupAt: number | null): boolean {
  return at !== null && setupAt !== null && at > setupAt;
}

/**
 * Identity of the newest record of each service (#596): when it changes, something happened
 * and the slow checks are read again.
 */
export function activityStamp(activity: ServiceActivity): string {
  const stamp = (records: readonly ActivityRecord[]) => {
    const last = newest(records);
    return last === null ? "-" : `${last.at}:${last.event}:${String(records.length)}`;
  };
  return `${stamp(activity.classifier)}|${stamp(activity.dispatcher)}`;
}

/** The action for a cause the services wrote. */
function actionFor(problem: Problem, service: ServiceName, account: string | null): FixAction {
  switch (problem) {
    case "keychain_approval":
    case "keychain_denied":
      return account === null ? { kind: "open_settings" } : { kind: "grant_keychain", account };
    case "token_missing":
    case "token_rejected":
    case "missing_scope":
      return account === null ? { kind: "open_settings" } : { kind: "sign_in", account };
    case "agent_login":
      return { kind: "claude_login" };
    case "agent_missing":
      return { kind: "open_settings" };
    case "host_wait":
      return { kind: "open_hosts" };
    case "disk_low":
    case "disk_critical":
      return { kind: "open_storage" };
    case "start_failed":
      return { kind: "restart_service", service: "dispatcher" };
    case "no_checkout":
      return { kind: "open_settings" };
    case "outdated_build":
    case "host_signed_out":
      return { kind: "open_hosts" };
    case "classifier_down":
      return { kind: "start_service", service: "classifier" };
    case "login_items_approval":
      return { kind: "open_login_items" };
    case "step_no_model":
    case "step_failing":
    case "desktop_permission":
      return { kind: "open_settings" };
    case "desktop_session":
      return { kind: "open_hosts" };
    case "step_budget":
      return { kind: "open_triage" };
    case "step_stuck":
      return { kind: "restart_service", service: "classifier" };
    // A server that does not answer or slows down is retried anyway; a restart does not reach
    // it. What may help is a look at the connection and the server address (#1491).
    case "network":
    case "forge_server":
    case "rate_limited":
      return { kind: "open_settings" };
    // The worker delivers again by itself; the machine it runs on is where to look.
    case "delivery":
      return { kind: "open_hosts" };
    case "other":
    case "service_stopped":
      return { kind: "restart_service", service };
  }
}

/** Live problem of an app-sync cause. */
export function syncProblem(cause: SyncCause): Problem {
  switch (cause.code) {
    case "keychain_access":
      return "keychain_approval";
    case "keychain_denied":
      return "keychain_denied";
    case "token_rejected":
      return "token_rejected";
    case "missing_scope":
      return "missing_scope";
    case "rate_limited":
      return "rate_limited";
    case "unreachable":
    case "tls":
      return "network";
    case "failed":
      return "other";
  }
}

function syncAction(problem: Problem, account: string): FixAction {
  if (problem === "keychain_approval" || problem === "keychain_denied") {
    return { kind: "grant_keychain", account };
  }
  if (problem === "token_rejected" || problem === "missing_scope") {
    return { kind: "sign_in", account };
  }
  return { kind: "open_settings" };
}

function appSync(input: HealthInput): ComponentHealth {
  const now = input.now ?? Date.now();
  // A passing sync fault (server unreachable at boot, brief rate limit) heals on its next retry
  // and shows only once it lasts (#1491); user-actionable causes (token, keychain) show at once.
  const first = input.sync.errors.find((entry) => {
    if (entry.streak === undefined) return true;
    return lasts(syncProblem(entry.cause), entry.streak, now);
  });
  const lastError: LastError | null =
    first === undefined
      ? null
      : (() => {
          const problem = syncProblem(first.cause);
          return {
            problem,
            subject: first.account,
            at: null,
            action: syncAction(problem, first.account),
          };
        })();
  return {
    id: "app_sync",
    state:
      lastError !== null
        ? "error"
        : input.sync.running || input.sync.lastSuccessAt !== null
          ? "running"
          : "stopped",
    lastActivity: input.sync.lastSuccessAt,
    version: input.setup?.app_version ?? null,
    lastError,
  };
}

/** Newest error-like record of a service as a `LastError`. */
function recordedError(records: readonly ActivityRecord[], service: ServiceName): LastError | null {
  for (let i = records.length - 1; i >= 0; i--) {
    const record = records[i];
    if (record === undefined) continue;
    if (record.event === "error") {
      return {
        problem: record.cause,
        subject: record.account,
        at: epoch(record.at),
        action: actionFor(record.cause, service, record.account),
      };
    }
    if (record.event === "start_refused" && record.cause !== "other") {
      return {
        problem: record.cause,
        subject: record.issue,
        ...(record.host === undefined ? {} : { params: { host: record.host } }),
        at: epoch(record.at),
        action: actionFor(record.cause, service, null),
      };
    }
  }
  return null;
}

/**
 * A recorded error is current while no later record shows the service working again: a poll
 * without errors after it, or a worker that started.
 */
function errorIsCurrent(records: readonly ActivityRecord[]): boolean {
  const last = newest(records);
  return last !== null && errorLike(last);
}

function errorLike(record: ActivityRecord): boolean {
  return record.event === "error" || (record.event === "start_refused" && record.cause !== "other");
}

/**
 * The run of failures a service's newest records end with (#1491): the error-like records since
 * its last sign of working (a worker start, a delivery, a poll), of the newest one's cause.
 */
export function recordStreak(records: readonly ActivityRecord[]): Streak {
  const last = newest(records);
  if (last === null || !errorLike(last) || !("cause" in last)) return { since: null, failures: 0 };
  let failures = 0;
  let since: number | null = null;
  for (let i = records.length - 1; i >= 0; i--) {
    const record = records[i];
    if (record === undefined || !errorLike(record)) break;
    if ("cause" in record && record.cause === last.cause) {
      failures += 1;
      since = epoch(record.at) ?? since;
    }
  }
  return { since, failures };
}

/**
 * The classifier's polls that failed in a row up to now (#1491): a poll failed when errors came
 * right before its record; errors after the newest poll belong to the poll running now. A clean
 * poll or a start ends the run.
 */
export function classifierStreak(records: readonly ActivityRecord[]): Streak {
  let failures = 0;
  let since: number | null = null;
  let i = records.length - 1;
  const errors = () => {
    let found = false;
    while (i >= 0 && records[i]?.event === "error") {
      since = epoch(records[i]?.at ?? "") ?? since;
      found = true;
      i -= 1;
    }
    return found;
  };
  if (errors()) failures += 1;
  while (i >= 0 && records[i]?.event === "poll") {
    i -= 1;
    if (!errors()) break;
    failures += 1;
  }
  return { since, failures };
}

function classifier(input: HealthInput): ComponentHealth {
  const { setup } = input;
  const records = input.activity.classifier;
  const setupAt = input.setupAt ?? null;
  const live = setup?.classifier ?? null;
  const last = newest(records);
  if (live === null && setup?.service_off === true) {
    // Switched off by the user (#737): stopped on purpose, older errors are not current.
    return {
      id: "classifier",
      state: "stopped",
      lastActivity: last === null ? null : epoch(last.at),
      version: last?.version ?? null,
      lastError: null,
    };
  }
  const cycle = classifierCycle(records);
  const current: LastError | null =
    cycle.current === null
      ? null
      : {
          problem: cycle.current.cause,
          subject: cycle.current.account,
          at: epoch(cycle.current.at),
          action: actionFor(cycle.current.cause, "classifier", cycle.current.account),
        };
  // The setup checks run once a minute; a clean poll logged after them shows the service working
  // again right away, so their errors are no longer current (#596).
  const recovered = after(cycle.cleanPollAt, setupAt);
  // Once the services can read a token again, the classifier reads the account on its next poll
  // (the app asks it to poll at once); the approval it reported before is no longer the problem.
  const granted = (account: string) =>
    setup?.token_access.some((e) => e.account === account && e.access === "readable") === true;
  const approval = recovered
    ? undefined
    : live?.approvals_needed.find((account) => !granted(account));
  const liveErrors = (live?.errors ?? []).filter(
    (error) => !(live?.approvals_needed ?? []).some((a) => granted(a) && error.startsWith(`${a}:`)),
  );
  // An error logged after the checks is newer than what they read.
  let failing =
    !recovered &&
    (live === null
      ? current !== null
      : approval !== undefined || liveErrors.length > 0 || after(current?.at ?? null, setupAt));
  // A passing fault (a poll that could not reach the server) heals with the next poll (#1491).
  if (
    failing &&
    current !== null &&
    approval === undefined &&
    !lasts(current.problem, classifierStreak(records), input.now ?? Date.now())
  ) {
    failing = false;
  }
  let lastError: LastError | null = failing ? current : null;
  if (approval !== undefined) {
    lastError = {
      problem: "keychain_approval",
      subject: approval,
      at: current?.subject === approval ? current.at : null,
      action: { kind: "grant_keychain", account: approval },
    };
  }
  if (failing && lastError === null) {
    // The live check knows an error the records do not (an older classifier).
    lastError = {
      problem: "other",
      subject: null,
      at: null,
      action: { kind: "restart_service", service: "classifier" },
    };
  }
  const installed = setup?.service === "installed";
  const serviceRetrying = input.retryingServices?.has("classifier") === true;
  if (setup !== null && live === null && installed && !recovered && !serviceRetrying) {
    // Installed but not answering: the service is down. An error from before is not the reason.
    lastError = current ?? {
      problem: "service_stopped",
      subject: null,
      at: null,
      action: { kind: "restart_service", service: "classifier" },
    };
    failing = true;
  }
  if (live === null && setup?.login_items_approval === true) {
    // Not an outage: macOS holds the services back until the user allows them (#594).
    lastError = {
      problem: "login_items_approval",
      subject: null,
      at: null,
      action: { kind: "open_login_items" },
    };
    failing = true;
  }
  return {
    id: "classifier",
    state: failing ? "error" : live !== null || recovered ? "running" : "stopped",
    lastActivity: last === null ? null : epoch(last.at),
    version: live?.version ?? last?.version ?? null,
    lastError,
  };
}

/**
 * The classifier carries the dispatcher's dependency (#924): while the dispatcher runs and the
 * classifier does not answer, the services line names that with the action that starts it; an
 * error of its own stays.
 */
function withDependency(input: HealthInput, part: ComponentHealth): ComponentHealth {
  const { setup, workers } = input;
  if (part.state === "error" || part.state === "needs_you") return part;
  const running =
    workers?.state === "running" || (workers === null && setup?.dispatcher_running === true);
  const dependency = running ? classifierDown(input, part) : null;
  return dependency === null ? part : { ...part, state: "error", lastError: dependency };
}

/**
 * The dispatcher's dependency on the classifier: once the checks answered, a classifier that
 * does not answer and was not switched off on purpose is "not running", with the action that
 * starts it (or installs it, when it is not registered at all). `null` while it answers.
 */
function classifierDown(input: HealthInput, classifierPart: ComponentHealth): LastError | null {
  const { setup } = input;
  if (setup?.classifier !== null || setup.service_off === true) return null;
  if (input.retryingServices?.has("classifier") === true) return null;
  // A clean poll after the checks shows it working again (#596).
  if (classifierPart.state === "running") return null;
  if (setup.service === "unsupported") return null;
  return {
    problem: "classifier_down",
    subject: null,
    at: null,
    action:
      setup.service === "missing"
        ? { kind: "install_service", service: "classifier" }
        : { kind: "start_service", service: "classifier" },
  };
}

function dispatcher(input: HealthInput, classifierPart: ComponentHealth): ComponentHealth {
  const { setup, workers } = input;
  const records = input.activity.dispatcher;
  const running =
    workers?.state === "running" || (workers === null && setup?.dispatcher_running === true);
  const installed = setup?.dispatcher_service === "installed";
  if (!running && setup?.dispatcher_service_off === true) {
    // Switched off by the user (#737): stopped on purpose, older errors are not current.
    const last = newest(records);
    return {
      id: "dispatcher",
      state: "stopped",
      lastActivity: last === null ? null : epoch(last.at),
      version: last?.version ?? null,
      lastError: null,
    };
  }
  if (!running && setup?.login_items_approval === true) {
    // macOS holds it back with the classifier; the services line has the fix (#594, #924).
    const last = newest(records);
    return {
      id: "dispatcher",
      state: "stopped",
      lastActivity: last === null ? null : epoch(last.at),
      version: last?.version ?? null,
      lastError: null,
      note: { kind: "services_wait" },
    };
  }
  let lastError = errorIsCurrent(records) ? recordedError(records, "dispatcher") : null;
  // A fault the dispatcher or a worker retries (a delivery that timed out, a forge that did not
  // answer) shows only once it lasts (#1491).
  if (
    lastError !== null &&
    !lasts(lastError.problem, recordStreak(records), input.now ?? Date.now())
  ) {
    lastError = null;
  }
  let failing = lastError !== null;
  const serviceRetrying = input.retryingServices?.has("dispatcher") === true;
  if (!running && installed && workers !== null && !serviceRetrying) {
    lastError ??= {
      problem: "service_stopped",
      subject: null,
      at: null,
      action: { kind: "restart_service", service: "dispatcher" },
    };
    failing = true;
  }
  // It runs, but nothing moves without the classifier: it waits, and the services line names
  // the problem with its fix (#924), so the dispatcher's own state is no error.
  const waits = running && !failing && classifierDown(input, classifierPart) !== null;
  const last = newest(records);
  // The heartbeat is the sign of life (#871): an idle dispatcher finishes a round every few
  // seconds, so "last active" is never the age of its last worker start.
  const beat =
    running && input.dispatcher?.last_round !== undefined
      ? input.dispatcher.last_round * 1000
      : null;
  const recorded = last === null ? null : epoch(last.at);
  return {
    id: "dispatcher",
    state: failing ? "error" : running ? "running" : "stopped",
    lastActivity: beat === null ? recorded : Math.max(beat, recorded ?? 0),
    version: last?.version ?? null,
    lastError,
    note: waits ? { kind: "services_wait" } : null,
  };
}

function workerList(input: HealthInput): ComponentHealth {
  const list = input.workers?.workers ?? [];
  let started: number | null = null;
  for (const record of input.activity.dispatcher) {
    if (record.event === "worker_started") started = epoch(record.at);
  }
  const part = (state: HealthState, extra: Partial<ComponentHealth> = {}): ComponentHealth => ({
    id: "workers",
    state,
    lastActivity: started,
    version: null,
    lastError: null,
    note: null,
    ...extra,
  });
  const status = input.dispatcher ?? null;
  const low = diskLow(input.hygiene ?? null, status);
  // While the automatic clean-up copes, the low disk is a note, never "needs you".
  const copes = diskCopes(status);
  const lowNote = copes
    ? ({ kind: "disk_low", cleaning: true } as const)
    : { kind: "disk_low" as const };
  // Only waits the user can end need them (#750); free slots and the usage window come by
  // themselves. Such waits show even while other workers run.
  const waiting = input.paused === true ? null : hostWaitSummary(status);
  // Issues waiting for a system nobody connected yet start by themselves once one is. Waits
  // "Asked of me" lists per issue with their ways out count there, not here (#919).
  const summary =
    waiting !== null && statusWaitCount(waiting) > 0
      ? { ...waiting, unknown: [], osMismatch: 0, loginExpired: 0 }
      : null;
  // A machine that cannot start workers needs the user even while others run (#982).
  const fault = input.paused === true ? null : machineFault(status, input.now ?? Date.now());
  if (fault !== null && input.workers?.state === "running") {
    return part("needs_you", { lastError: fault });
  }
  // Desktop work waits for a permission only the person can grant (#1451), also while other
  // workers run; the one action asks the system for it.
  const access =
    input.paused === true
      ? null
      : desktopAccessProblem(activeDesktopAccess(input.desktopAccess, status));
  if (access !== null) return part("needs_you", { lastError: access });
  const disk =
    input.paused === true || input.hygiene?.unlinked_files === undefined
      ? null
      : diskAlert(status, input.hygiene);
  if (disk?.unlinkedFile !== undefined) {
    return part("needs_you", {
      lastError: {
        problem: disk.level === "critical" ? "disk_critical" : "disk_low",
        diskAlert: disk,
        subject: null,
        at: null,
        action: { kind: "open_storage" },
      },
    });
  }
  // Workers paused on a full disk wait for the user even while they count as running (#970).
  if (diskCritical(status) && input.paused !== true) {
    return part("needs_you", {
      lastError: {
        problem: "disk_critical",
        subject: null,
        at: null,
        action: { kind: "open_storage" },
      },
    });
  }
  const sleepNote =
    waiting?.sleepWaits === undefined
      ? null
      : ({ kind: "sleep_wait", waits: waiting.sleepWaits } as const);
  if (list.length > 0 && summary === null) {
    return part("running", { note: low ? lowNote : sleepNote });
  }
  // Without a running dispatcher the dispatcher's own row says why; no worker can start.
  if (input.workers?.state !== "running") return part("stopped");
  if (input.paused === true) return part("stopped", { note: { kind: "paused" } });
  if (low && copes) {
    // New workers wait for the automatic clean-up, which copes: nothing for the person.
    return part("idle", { note: lowNote });
  }
  if (low) {
    // No new local worker until space is free again; a cleanup round may free it (#771).
    return part("needs_you", {
      lastError: { problem: "disk_low", subject: null, at: null, action: { kind: "open_storage" } },
    });
  }
  if (summary !== null) {
    return part("needs_you", {
      lastError: {
        problem: "host_wait",
        count: statusWaitCount(summary),
        hostWaits: summary,
        subject: null,
        at: null,
        // A full build budget is settled on the Storage page, not among the machines (#1804).
        action: onlyBuildBudget(summary) ? { kind: "open_storage" } : { kind: "open_hosts" },
      },
    });
  }
  if (status?.throttled === true || (status?.locked_until ?? null) !== null) {
    const until = status?.locked_until ?? null;
    return part("idle", {
      note: { kind: "usage_limit", until: until === null ? null : until * 1000 },
    });
  }
  const cleaning = buildCleaningCount(status);
  if (cleaning > 0) return part("idle", { note: { kind: "build_cleaning", count: cleaning } });
  if (sleepNote !== null) return part("idle", { note: sleepNote });
  const machineWaits = status?.host_wait_reasons?.no_platform ?? 0;
  // Ready issues that wait for a machine with their system say so (#871); issues waiting for a free
  // slot start by themselves and need no word (#924).
  return part("idle", {
    note: machineWaits > 0 ? { kind: "machine_wait", count: machineWaits } : null,
  });
}

/** The states of a worker machine's session that only a person there can end (Windows). */
export const SESSION_FAULTS: readonly string[] = ["session_stuck", "interactive_session"];

function activeDesktopAccess(
  access: readonly MachineAccess[] | null | undefined,
  status: DispatcherStatus | null,
): readonly MachineAccess[] | null {
  if (access === null || access === undefined) return null;
  return access.flatMap((entry) => {
    if (entry.host === undefined || sleepState(status?.host_sleep?.[entry.host]) === undefined) {
      return [entry];
    }
    const missing = entry.missing.filter((name) => !SESSION_FAULTS.includes(name));
    return missing.length === 0 ? [] : [{ ...entry, missing }];
  });
}

/**
 * The first missing desktop permission of the workers (#1451): a worker machine whose desktop
 * session does not work first (it holds work, and only someone at it can help), then this
 * computer's, else a worker machine's; `null` while none is missing.
 */
export function desktopAccessProblem(access: readonly MachineAccess[] | null): LastError | null {
  const machines = access ?? [];
  for (const machine of machines) {
    const fault = SESSION_FAULTS.find((name) => machine.missing.includes(name));
    if (machine.host !== undefined && fault !== undefined) {
      return {
        problem: "desktop_session",
        subject: null,
        params: { host: machine.host, permission: fault },
        at: null,
        action: { kind: "recheck_desktop", host: machine.host },
      };
    }
  }
  const entry = machines.find((m) => m.host === undefined) ?? machines[0];
  const permission = entry?.missing[0];
  if (entry === undefined || permission === undefined) return null;
  const host = entry.host ?? null;
  const stale = entry.stale?.includes(permission) === true;
  return {
    problem: "desktop_permission",
    subject: null,
    params: {
      ...(host === null ? {} : { host }),
      permission,
      ...(stale ? { stale } : {}),
    },
    at: null,
    action: { kind: "request_desktop_permission", host, permission },
  };
}

function keychain(input: HealthInput): ComponentHealth {
  const access = input.setup?.token_access ?? [];
  let lastError: LastError | null = null;
  for (const entry of access) {
    if (entry.access === "needsPrompt") {
      lastError = {
        problem: "keychain_approval",
        subject: entry.account,
        at: null,
        action: { kind: "grant_keychain", account: entry.account },
      };
      break;
    }
    if (entry.access === "missing") {
      lastError = {
        problem: "token_missing",
        subject: entry.account,
        at: null,
        action: { kind: "sign_in", account: entry.account },
      };
      break;
    }
    if (entry.access === "failed") {
      lastError = {
        problem: "other",
        subject: entry.account,
        at: null,
        action: { kind: "grant_keychain", account: entry.account },
      };
      break;
    }
  }
  const readable = access.some((entry) => entry.access === "readable");
  return {
    id: "keychain",
    state: lastError !== null ? "error" : readable ? "running" : "stopped",
    lastActivity: null,
    version: null,
    lastError,
  };
}

/**
 * The machine fault the workers row shows (#982): this computer's first, else a worker
 * machine's. A worker machine that does not answer stays quiet (#965): nobody can fix it from
 * here, it is retried by itself, the other machines keep working, and Settings › Worker machines
 * shows it offline.
 */
/** `fault::NOTICED_FAILURES`: start confirmations in a row before they are said (#1703). */
const START_CONFIRMATION_NOTICED = 3;

/**
 * `fault::CAUSE_LOCAL_GIT_NETWORK` (#2068): a worker machine's copy failed because git on this
 * computer cannot reach the forge. Retried quietly like any copy fault before it is said.
 */
const LOCAL_GIT_NETWORK = "local_git_network";

function machineFault(status: DispatcherStatus | null, now: number): LastError | null {
  // A pause the first retries end is nobody's business (#1491); one that lasts is. A start
  // confirmation counts only once it came back three times in a row (#1703): Gitoodo trusts every
  // worktree itself, so one prompt is a passing race, and time without a start proves nothing.
  const faults = (status?.machine_faults ?? []).filter(
    (f) =>
      faultNeedsYou(f, status) &&
      (f.cause === "start_confirmation"
        ? f.failures >= START_CONFIRMATION_NOTICED
        : (f.cause !== undefined && f.cause !== LOCAL_GIT_NETWORK) ||
          lasts(
            machineFaultParts(f).problem,
            { since: f.since * 1000, failures: f.failures },
            now,
          )),
  );
  const fault = faults.find((f) => f.local) ?? faults[0];
  if (fault === undefined) {
    // A worker machine left without any signed-in agent (#1259): said before a start fails
    // there, with the way to its transfer and sign-in actions.
    const host = status?.stranded?.find(
      (name) => sleepState(status.host_sleep?.[name]) === undefined,
    );
    if (host === undefined) return null;
    return {
      problem: "host_signed_out",
      subject: null,
      params: { host },
      at: null,
      action: { kind: "open_hosts" },
    };
  }
  const { problem, params } = machineFaultParts(fault);
  // The Claude sign-in only helps a Claude Code fault on this computer (#963): another agent or
  // a worker machine signs in its own way, which the settings name.
  const claude =
    fault.local &&
    (fault.agent === undefined ? /claude/i.test(fault.reason) : fault.agent === "claude_code");
  // Only this computer's service restarts help; a worker machine is fixed there (#965). A copy
  // git here could not fetch (#2068) is fixed here: a dispatcher still running a replaced
  // program gets its network back with a restart.
  const action: FixAction =
    fault.cause === LOCAL_GIT_NETWORK
      ? { kind: "restart_service", service: "dispatcher" }
      : !fault.local
        ? { kind: "open_hosts" }
        : problem === "agent_login" && !claude
          ? { kind: "open_settings" }
          : actionFor(problem, "dispatcher", null);
  return { problem, subject: null, params, at: fault.since * 1000, action };
}

/** Starts that failed this often in a row say so; fewer are retried quietly (#1466). */
const NOTICED_FAILURES = 3;

/** Whether the reason is a worker machine's other build, also from an older dispatcher. */
function isOutdated(fault: MachineFault): boolean {
  return fault.kind === "outdated" || /\boutdated build\b/.test(fault.reason);
}

/**
 * Whether a machine fault asks the user to act (#1466). A worker machine that does not answer
 * is retried by itself and shows offline (#965); another build there is updated by Gitoodo and
 * only counts once that update is stuck; a failed start or copy without a known cause is retried
 * quietly until it failed [`NOTICED_FAILURES`] times. A missing or signed-out agent and a start
 * confirmation need the user at once.
 */
function faultNeedsYou(fault: MachineFault, status: DispatcherStatus | null): boolean {
  if (
    !fault.local &&
    (fault.kind === "unreachable" || sleepState(status?.host_sleep?.[fault.host]) !== undefined)
  ) {
    return false;
  }
  if (isOutdated(fault)) {
    const update = status?.machine_updates?.find((u) => u.host === fault.host);
    return update !== undefined && !UPDATING.has(update.phase);
  }
  if (fault.cause !== undefined && fault.cause !== LOCAL_GIT_NETWORK) return true;
  if (
    fault.kind === "start_failed" ||
    fault.kind === "no_checkout" ||
    fault.kind === "unreachable"
  ) {
    return fault.failures >= NOTICED_FAILURES;
  }
  return true;
}

/** Update phases Gitoodo carries through by itself (`satellite_update::Phase`). */
const UPDATING: ReadonlySet<string> = new Set(["updating", "waiting", "retrying"]);

/** A machine fault as the problem and the values its text names (#982, #965). */
export function machineFaultParts(fault: MachineFault): {
  problem: Problem;
  params: MachineParams;
} {
  const problem: Problem =
    fault.kind === "agent_missing"
      ? "agent_missing"
      : fault.kind === "agent_login"
        ? "agent_login"
        : isOutdated(fault)
          ? "outdated_build"
          : fault.kind === "no_checkout"
            ? "no_checkout"
            : "start_failed";
  const params: MachineParams = {
    ...(fault.local ? {} : { host: fault.host }),
    ...(fault.agent === undefined ? {} : { agent: AGENT_NAME[fault.agent] }),
    ...(fault.repo === undefined ? {} : { repo: fault.repo }),
    ...(fault.cause === undefined ? {} : { cause: fault.cause }),
    reason: readableReason(fault.reason),
    ...(fault.log_line === undefined
      ? {}
      : { exit: { machine: fault.host, line: fault.log_line } }),
  };
  return { problem, params };
}

/**
 * The fault that keeps new workers off the worker machine `host`, if any (#965): its last start
 * failed for a reason of that machine. A machine that did not answer shows offline anyway, and an
 * outdated build shows as "Needs update" with its own button.
 */
export function hostFault(
  status: DispatcherStatus | null | undefined,
  host: string,
): MachineFault | null {
  return (
    (status?.machine_faults ?? []).find(
      (f) => !f.local && f.host === host && f.kind !== "unreachable" && !isOutdated(f),
    ) ?? null
  );
}

/**
 * The fault reason without the transport and step prefixes, for the tooltip of a machine's row;
 * the texts themselves never show it (#1466): it is English, and a debug form like `Err("…")`
 * of an older dispatcher is cut down to its message.
 */
export function readableReason(reason: string): string {
  return reason
    .replace(/^cannot (re)?start on [^:]+: /, "")
    .replace(/^Err\("(.*)"\)$/s, "$1")
    .replace(/\\"/g, '"')
    .replace(/^satellite: /, "")
    .replace(/^(checkout|worktree): /, "")
    .replace(/^outdated build: /, "");
}

/** Problems only the user can solve; a part blocked by one needs you rather than failed. */
const USER_PROBLEMS: ReadonlySet<Problem> = new Set<Problem>([
  "keychain_approval",
  "keychain_denied",
  "token_missing",
  "token_rejected",
  "missing_scope",
  "agent_login",
  "agent_missing",
  "host_wait",
  "disk_low",
  "disk_critical",
  "start_failed",
  "no_checkout",
  "outdated_build",
  "login_items_approval",
  "host_signed_out",
  "desktop_permission",
  "desktop_session",
  "step_no_model",
  "step_budget",
]);

/**
 * After its last issue a step reads as running this long; then it is ready and waits. Issues
 * waiting longer than this with nothing moving are a problem (#1471), never "running".
 */
export const STEP_RECENT_MS = 10 * 60_000;

/**
 * Triage's own reasons to hold (#1471): the cap the user chose used up in every repository where
 * issues wait (only the user can raise it), or a line whose first issue has not moved for longer
 * than [`STEP_RECENT_MS`] while nothing explains it (no usage threshold, no cap); `null`
 * otherwise.
 */
function triageHold(status: StepStatus, now: number): LastError | null {
  const detail = status.triage;
  if (detail === undefined || (status.current ?? null) !== null) return null;
  const waiting = detail.repos.filter((r) => r.waiting > 0);
  if (waiting.length === 0) return null;
  if (waiting.every((r) => r.exhausted)) {
    return {
      problem: "step_budget",
      subject: null,
      params: { until: detail.resets_at * 1000 },
      at: null,
      action: { kind: "open_triage" },
    };
  }
  const last = status.last_at === null ? 0 : status.last_at * 1000;
  const stuck = waiting.filter(
    (r) =>
      !r.exhausted &&
      (r.held ?? "") === "" &&
      r.waiting_since > 0 &&
      now - Math.max(r.waiting_since * 1000, last) > STEP_RECENT_MS,
  );
  if (stuck.length === 0 || status.held === true) return null;
  const since = Math.min(...stuck.map((r) => r.waiting_since)) * 1000;
  return {
    problem: "step_stuck",
    count: stuck.reduce((sum, r) => sum + r.waiting, 0),
    subject: null,
    params: { since },
    at: since,
    action: { kind: "restart_service", service: "classifier" },
  };
}

/**
 * A step fault's detail as its cause code and, after a colon, the agent it concerns (#1407:
 * `login:codex`: triage passed over Codex, which is not signed in).
 */
export function stepFaultParams(detail: string): MachineParams {
  const [reason = "", agent] = detail.split(":", 2);
  const name = agent === undefined ? undefined : AGENT_NAME[agent as AgentKind];
  return name === undefined ? { reason } : { reason, agent: name };
}

/**
 * A step's part (#837): off when switched off everywhere, disturbed while a fault holds (with
 * the cause and the way to the settings), running while issues wait or it worked recently,
 * else ready. `null` without a status.
 */
export function stepPart(
  id: StepId,
  status: StepStatus | null | undefined,
  now: number,
  system?: StepStatus["system"],
): ComponentHealth | null {
  if (status === null || status === undefined) return null;
  const lastActivity = status.last_at === null ? null : status.last_at * 1000;
  const base = { id, lastActivity, version: null };
  if (!status.on) return { ...base, state: "off", lastError: null, note: null };
  const fault = status.fault;
  if (fault !== null) {
    return {
      ...base,
      state: "error",
      note: null,
      lastError: {
        problem: fault.kind === "no_model" ? "step_no_model" : "step_failing",
        subject: null,
        params: stepFaultParams(fault.detail),
        at: fault.since * 1000,
        action: { kind: "open_settings" },
      },
    };
  }
  const hold = id === "triage" ? triageHold(status, now) : null;
  if (hold !== null) return { ...base, state: "error", note: null, lastError: hold };
  const current = status.current ?? null;
  // What waits behind a full disk does not run: ready, and the line says why it waits.
  const held = status.held === true && status.waiting > 0;
  // "Running" only while it works or just worked (#1471): issues that merely wait are not.
  const running =
    current !== null || (lastActivity !== null && now - lastActivity < STEP_RECENT_MS);
  return {
    ...base,
    state: running ? "running" : "idle",
    lastError: null,
    note:
      running || held || status.waiting > 0
        ? {
            kind: "step_activity",
            issue: status.last_issue,
            at: lastActivity,
            waiting: status.waiting,
            current,
            ...(current !== null && (status.current_host ?? null) !== null
              ? { host: status.current_host }
              : {}),
            ...(current !== null && (status.current_since ?? null) !== null
              ? { since: (status.current_since ?? 0) * 1000 }
              : {}),
            held,
            system: system ?? null,
            // The system slots are a priority within the total (#1531): a waiting attempt waits
            // for the next free worker slot, whether or not a system slot is in use.
            ...(id === "resolver" && status.waiting > 0 && !held ? { slot: true } : {}),
          }
        : null,
  };
}

/**
 * The one state a part shows (#735): an error the user must solve reads "needs you", and a
 * message stays only while the part is blocked or broken.
 */
function settle(part: ComponentHealth): ComponentHealth {
  const blocked = part.state === "error" || part.state === "needs_you";
  if (!blocked) return part.lastError === null ? part : { ...part, lastError: null };
  const problem = part.lastError?.problem;
  const state = problem !== undefined && USER_PROBLEMS.has(problem) ? "needs_you" : "error";
  return state === part.state ? part : { ...part, state };
}

/** The longest the classifier's first poll after a start may take before its findings show anyway. */
export const WARMUP_MAX_MS = 5 * 60_000;
/** The dispatcher records no polls; this long after its start its findings wait. */
export const DISPATCHER_WARMUP_MS = 2 * 60_000;

/**
 * Problems read live from this computer (a service down, an approval, a full disk), which no
 * first cycle changes: they show during the warm-up too. Down services have their own grace.
 */
const SHOWN_WHILE_WARMING: ReadonlySet<Problem> = new Set<Problem>([
  "classifier_down",
  "service_stopped",
  "login_items_approval",
  "keychain_approval",
  "disk_critical",
]);

/**
 * Whether the services are still warming up after a start (#2589): the classifier has not
 * finished its first poll since its newest start (at most `WARMUP_MAX_MS`), or the dispatcher
 * started less than `DISPATCHER_WARMUP_MS` ago. What they report until then is the state the
 * stopped services left behind, which their first round renews or clears.
 */
function warmingUp(activity: ServiceActivity, now: number): boolean {
  const started = (records: readonly ActivityRecord[]): number | null => {
    for (let i = records.length - 1; i >= 0; i--) {
      if (records[i]?.event === "started") return i;
    }
    return null;
  };
  const c = started(activity.classifier);
  if (c !== null) {
    const at = epoch(activity.classifier[c]?.at ?? "");
    const polled = activity.classifier.slice(c + 1).some((r) => r.event === "poll");
    if (!polled && at !== null && now - at < WARMUP_MAX_MS) return true;
  }
  const d = started(activity.dispatcher);
  if (d !== null) {
    const at = epoch(activity.dispatcher[d]?.at ?? "");
    if (at !== null && now - at < DISPATCHER_WARMUP_MS) return true;
  }
  return false;
}

/** During the warm-up a part's finding is held back (#2589): the part shows as working. */
function warm(part: ComponentHealth): ComponentHealth {
  if (part.state !== "error" && part.state !== "needs_you") return part;
  const problem = part.lastError?.problem;
  if (problem !== undefined && SHOWN_WHILE_WARMING.has(problem)) return part;
  return { ...part, state: "running", lastError: null };
}

export function health(input: HealthInput): Health {
  const warming = warmingUp(input.activity, input.now ?? Date.now());
  const classifierPart = withDependency(input, classifier(input));
  const components = [
    appSync(input),
    classifierPart,
    dispatcher(input, classifierPart),
    workerList(input),
    keychain(input),
    // The system slots both steps share, as the dispatcher reports them with the resolver.
    ...STEP_IDS.map((id) =>
      stepPart(id, input.steps?.[id], input.now ?? Date.now(), input.steps?.resolver?.system),
    ),
  ]
    .filter((part): part is ComponentHealth => part !== null)
    .map(settle)
    .map((part) => (warming ? warm(part) : part));
  return {
    components,
    failing: components
      .filter((c) => c.state === "error" || c.state === "needs_you")
      .map((c) => c.id),
    paused: input.paused ?? null,
  };
}

/**
 * The parts that need the user at a repository of `account` (#885): those whose fix concerns that
 * account or no account at all (an agent login, a service). `null` stands for all repos.
 */
export function attentionParts(health: Health, account: string | null): readonly ComponentHealth[] {
  return health.components.filter((part) => {
    if (part.state !== "error" && part.state !== "needs_you") return false;
    const action = part.lastError?.action;
    if (action === undefined) return false;
    if (account === null || !("account" in action)) return true;
    return action.account === account;
  });
}
