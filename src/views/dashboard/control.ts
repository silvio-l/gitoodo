// Human control (#568, #566): pure helpers behind the pause switch, the merge gates, the activity
// log and the intake reason, so the mapping is tested without the UI.

import { sleepState, type SleepWait } from "../../core/hostSleep";
import type {
  ControlState,
  DesktopWait,
  DispatcherStatus,
  EmergencyStop,
  DispatcherWorkers,
  ForgeWrite,
  HostWait,
  HostWaitReasonKind,
  IntakeReason,
  IssueModel,
  LinkedPull,
  MachineFaultKind,
  MergeGate,
  RepoModel,
} from "../../core/types";
import { formatBytes, formatDayMonth, t } from "../../i18n";
import type { UnreachCause } from "../../core/hostsApi";

/** Whether the automation runs, as the board's run line and the switch card say it (#735). */
export type RunState = "running" | "paused" | "offline";

/**
 * The one answer to "does the orchestrator run?" (#735, #740): paused when the switch is off,
 * offline when the dispatcher service does not answer or the read model fails, else running.
 * `dispatcher` is the last answer of the dispatcher socket (`null` before the first);
 * "unsupported" (no socket on this platform) says nothing about it, so it does not mean offline.
 */
export function runStateOf(input: {
  readonly paused: boolean;
  readonly dispatcher: DispatcherWorkers["state"] | null;
  readonly modelError: boolean;
}): RunState {
  if (input.paused) return "paused";
  if (input.dispatcher === "offline" || input.modelError) return "offline";
  return "running";
}

/** Key of one pull request in the control state, as `gitoodo_core::control::pull_key` builds it. */
export function pullKey(account: string, repo: string, number: number): string {
  return `${account}/${repo}#${String(number)}`;
}

/** A pull request whose merge is held or vetoed. */
export interface GatedPull {
  readonly key: string;
  readonly gate: Exclude<MergeGate, "open">;
  readonly account: string;
  readonly repo: string;
  readonly number: number;
}

/** Splits a pull key; known repos resolve accounts with a slash, otherwise the first segment is the account. */
export function parsePullKey(
  key: string,
  repos: readonly RepoModel[],
): Omit<GatedPull, "gate"> | null {
  const hash = key.lastIndexOf("#");
  if (hash < 0) return null;
  const number = Number(key.slice(hash + 1));
  if (!Number.isInteger(number) || number <= 0) return null;
  const path = key.slice(0, hash);
  const known = repos.find((r) => path === `${r.account_id}/${r.full_name}`);
  if (known) return { key, account: known.account_id, repo: known.full_name, number };
  const slash = path.indexOf("/");
  if (slash <= 0 || slash === path.length - 1) return null;
  return { key, account: path.slice(0, slash), repo: path.slice(slash + 1), number };
}

/** Held and vetoed pull requests in a stable order (repo, then number); unreadable keys are skipped. */
export function gatedPulls(state: ControlState, repos: readonly RepoModel[]): readonly GatedPull[] {
  const entries = [
    ...state.held.map((key) => ({ key, gate: "held" as const })),
    ...state.vetoed.map((key) => ({ key, gate: "vetoed" as const })),
  ];
  return entries
    .flatMap(({ key, gate }) => {
      const parsed = parsePullKey(key, repos);
      return parsed === null ? [] : [{ ...parsed, gate }];
    })
    .sort((a, b) => a.repo.localeCompare(b.repo) || a.number - b.number);
}

/** The gate of one pull request; a veto wins over a hold. */
export function gateOf(state: ControlState, key: string): MergeGate {
  if (state.vetoed.includes(key)) return "vetoed";
  if (state.held.includes(key)) return "held";
  return "open";
}

/** What a board row offers for its pull request (#583). */
export interface RowMerge {
  readonly key: string;
  readonly gate: MergeGate;
  /** The buttons the row shows, in order. */
  readonly actions: readonly ("hold" | "veto" | "release")[];
  /**
   * Forge auto-merge is on: the forge merges by itself, so a hold or veto no longer stops it; only
   * turning auto-merge off at the forge or closing the pull request does.
   */
  readonly forgeMerges: boolean;
}

/** The merge controls of one in-review row; an open gate under forge auto-merge offers nothing. */
export function rowMerge(
  state: ControlState,
  account: string,
  repo: string,
  pull: LinkedPull,
): RowMerge {
  const key = pullKey(account, repo, pull.number);
  const gate = gateOf(state, key);
  const forgeMerges = pull.auto_merge;
  const actions: RowMerge["actions"] =
    gate !== "open" ? ["release"] : forgeMerges ? [] : ["hold", "veto"];
  return { key, gate, actions, forgeMerges };
}

/** A positive whole number typed by a person ("#12", " 12 "), or null. */
export function parsePullNumber(text: string): number | null {
  const trimmed = text.trim().replace(/^[#!]/, "");
  if (!/^\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  return n > 0 && Number.isSafeInteger(n) ? n : null;
}

/** Repositories that occur in the log, sorted, for the filter. */
export function writeRepos(records: readonly ForgeWrite[]): readonly string[] {
  return [...new Set(records.map((r) => r.repo))].sort((a, b) => a.localeCompare(b));
}

/** The records of one repository (all with `null`), order kept (newest first). */
export function filterWrites(
  records: readonly ForgeWrite[],
  repo: string | null,
): readonly ForgeWrite[] {
  return repo === null ? records : records.filter((r) => r.repo === repo);
}

/**
 * Web link of an item of `repo`, derived from an issue link the read model already has (the
 * forge's own URL shape); GitHub, Forgejo and Gitea redirect an issue link to its pull request.
 */
export function itemUrl(
  repos: readonly RepoModel[],
  repo: string,
  item: number | null | undefined,
): string | null {
  if (item === null || item === undefined) return null;
  const sample = repos.find((r) => r.full_name === repo)?.issues[0]?.html_url;
  if (sample === undefined) return null;
  const match = /\/\d+\/?$/.exec(sample);
  return match === null ? null : `${sample.slice(0, match.index)}/${String(item)}`;
}

const WAIT_KEYS = {
  unknown_host: "waitUnknownHost",
  no_platform: "waitNoPlatform",
  os_mismatch: "waitOsMismatch",
  test_machine: "waitTestMachine",
  offline: "waitOffline",
  sleeping: "waitSleeping",
  machine_paused: "waitMachinePaused",
  disk_low: "waitDiskLow",
  build_budget: "waitBuildBudget",
  update_pending: "waitUpdatePending",
  agent_missing: "waitAgentMissing",
  usage_gate: "waitUsageGate",
  login_expired: "waitLoginExpired",
  low_memory: "waitLowMemory",
  at_capacity: "waitAtCapacity",
  host_limit: "waitHostLimit",
  global_limit: "waitGlobalLimit",
  tool_missing: "waitToolMissing",
  repo_share: "waitRepoShare",
} as const satisfies Record<HostWaitReasonKind, string>;

/** The commands of a `tool_missing` wait for a sentence: `labctl, gh`. */
const toolList = (tools: readonly string[] | undefined): string => (tools ?? []).join(", ");

/** The `control.*` text key for a wait reason, or null for files without one. */
export function waitReasonKey(
  reason: HostWaitReasonKind | undefined,
): (typeof WAIT_KEYS)[HostWaitReasonKind] | null {
  return reason === undefined ? null : WAIT_KEYS[reason];
}

/** The text of an offline machine whose cause is known: it names the step (#2538). */
const OFFLINE_KEYS = {
  name_unresolved: "waitOfflineName",
  no_answer: "waitOfflineAsleep",
  ssh_closed: "waitOfflineSsh",
  login_refused: "waitOfflineLogin",
  host_key_changed: "waitOfflineHostKey",
  satellite_failed: "waitOfflineSatellite",
} as const satisfies Partial<Record<UnreachCause, string>>;
export const OFFLINE_BY_CAUSE: Readonly<
  Partial<Record<UnreachCause, (typeof OFFLINE_KEYS)[keyof typeof OFFLINE_KEYS]>>
> = OFFLINE_KEYS;

type WaitKey =
  | (typeof WAIT_KEYS)[HostWaitReasonKind]
  | (typeof OFFLINE_KEYS)[keyof typeof OFFLINE_KEYS]
  | "waitRepoShareRelease"
  | "waitRepoShareFavored";

/** A `YYYY-MM-DD` due date as day and month, e.g. "23. Nov."; the text itself when it is none. */
function dueDay(due: string): string {
  const at = Date.parse(`${due}T00:00:00`);
  return Number.isNaN(at) ? due : formatDayMonth(new Date(at));
}

/**
 * The `control.*` text of a wait and its values, or null for files without a reason. A machine
 * at the user's own maximum (#967) is named with that number; without the number (an older
 * file) it reads like any full machine.
 */
export function waitMessage(
  wait: Pick<
    HostWait,
    "host" | "os" | "reason" | "limit" | "tools" | "held_by" | "release" | "favored" | "cause"
  >,
): {
  readonly key: WaitKey;
  readonly values: {
    readonly target: string;
    readonly max?: number;
    readonly tools?: string;
    readonly title?: string;
    readonly repo?: string;
    readonly due?: string;
  };
} | null {
  const key = waitReasonKey(wait.reason);
  if (key === null) return null;
  // The slot goes to a release due soon (#1850): the text names it and its date.
  if (key === "waitRepoShare" && wait.release !== undefined) {
    const { title, repo, due } = wait.release;
    return {
      key: "waitRepoShareRelease",
      values: { target: hostWaitTarget(wait), title, repo, due: dueDay(due) },
    };
  }
  // A repository of a higher weight takes the slot (#2363): the text names it.
  if (key === "waitRepoShare" && wait.favored !== undefined) {
    return {
      key: "waitRepoShareFavored",
      values: { target: hostWaitTarget(wait), repo: wait.favored },
    };
  }
  // An offline, paused or full machine is named itself, not by the labels (#1643).
  const held = wait.held_by ?? [];
  const target = held.length > 0 ? held.join(", ") : hostWaitTarget(wait);
  const offline =
    key === "waitOffline" && wait.cause !== undefined ? OFFLINE_BY_CAUSE[wait.cause] : undefined;
  if (offline !== undefined) return { key: offline, values: { target } };
  if (key === "waitToolMissing") return { key, values: { target, tools: toolList(wait.tools) } };
  if (key !== "waitHostLimit") return { key, values: { target } };
  const { limit } = wait;
  return limit === undefined
    ? { key: "waitAtCapacity", values: { target } }
    : { key, values: { target: limit.host, max: limit.max } };
}

/**
 * What a running worker waits for at its test desktop (#986, #995): another worker's turn, that
 * someone works there, or a permission (#1451; "Asked of me" has the request). Calm: the worker
 * goes on by itself; `holder` is for the tooltip.
 */
export function desktopWaitMessage(wait: Pick<DesktopWait, "target" | "reason">): {
  readonly key:
    | "waitDesktop"
    | "waitDesktopHere"
    | "waitDesktopPerson"
    | "waitDesktopPersonHere"
    | "waitDesktopPermission"
    | "waitDesktopPermissionHere";
  readonly values: { readonly target: string };
} {
  const here = wait.target === "local" || wait.target === "";
  const values = { target: wait.target };
  if (wait.reason === "permission") {
    return { key: here ? "waitDesktopPermissionHere" : "waitDesktopPermission", values };
  }
  if (wait.reason === "person") {
    return { key: here ? "waitDesktopPersonHere" : "waitDesktopPerson", values };
  }
  return { key: here ? "waitDesktopHere" : "waitDesktop", values };
}

/**
 * The sentence after a desktop wait when the dispatcher found no other machine for the desktop
 * tests (it moves a long-waiting worker to a free desktop elsewhere when there is one); `null`
 * otherwise.
 */
export function desktopWaitNote(wait: Pick<DesktopWait, "no_other">): "waitDesktopNoOther" | null {
  return wait.no_other === true ? "waitDesktopNoOther" : null;
}

/**
 * Whether only the user can end the wait (set up, rename, start or sign in a host). A missing
 * platform (`no_platform`) ends once such a machine is connected and is no problem.
 */
export function waitNeedsUser(reason: HostWaitReasonKind | undefined): boolean | null {
  if (reason === undefined) return null;
  return (
    reason === "unknown_host" ||
    reason === "os_mismatch" ||
    reason === "test_machine" ||
    reason === "offline" ||
    reason === "disk_low" ||
    reason === "build_budget" ||
    reason === "agent_missing" ||
    reason === "login_expired" ||
    reason === "tool_missing"
  );
}

/**
 * A wait "Asked of me" lists as a question with its ways out (#919): an unknown `host:` name, a
 * named machine with another system than `os:`, an expired agent login, a command no machine
 * that would take it has (`tool:` labels), and any wait that became a lasting blockade (#2532).
 * Each counts once there, per issue, and not again as a part of the status
 * ([`statusWaitCount`]).
 */
export function askedWait(wait: Pick<HostWait, "reason" | "escalated"> | undefined): boolean {
  const reason = wait?.reason;
  return (
    wait?.escalated === true ||
    reason === "unknown_host" ||
    reason === "os_mismatch" ||
    reason === "login_expired" ||
    reason === "tool_missing"
  );
}

/** What a host-waiting issue waits for, e.g. `win / windows`; the label values only. */
export function hostWaitTarget(wait: Pick<HostWait, "os" | "host">): string {
  return [wait.host, wait.os]
    .filter((part): part is string => part !== undefined && part !== "")
    .join(" / ");
}

/** One `host:` name no machine here answers to and the ready issues it pins (#750). */
interface UnknownHost {
  readonly host: string;
  readonly count: number;
}

/** A system no worker machine runs and the ready issues that need it. */
interface MissingPlatform {
  /** `macos`, `linux`, `windows` (or an `os:` value outside those). */
  readonly platform: string;
  readonly count: number;
}

/**
 * The host waits the user can end, by what they need (#750), plus the calm ones that wait for a
 * machine with a system nobody connected yet. Waits for a free slot, memory or the usage window
 * end by themselves and are not in here.
 */
export interface HostWaitSummary {
  /** Issues pinned to unknown `host:` names, the largest group first. */
  readonly unknown: readonly UnknownHost[];
  /**
   * Issues needing a system no worker machine runs (`host:win`, `os:linux`), the largest group
   * first. They start once such a machine is connected, so they are not the user's problem.
   */
  readonly platforms: readonly MissingPlatform[];
  /** Issues whose machine is set up but does not answer. */
  readonly offline: number;
  readonly sleepWaits?: readonly SleepWait[];
  /** The machines that do not answer, the one holding the most issues first (#1643). */
  readonly offlineMachines: readonly string[];
  /** Why the offline machines were not reached, by machine (#2569). */
  readonly offlineCauses: Readonly<Record<string, UnreachCause>>;
  /** Issues whose machine answers but whose disk is nearly full (#1643). */
  readonly diskLow: number;
  /** Those machines, the one holding the most issues first. */
  readonly diskMachines: readonly string[];
  /**
   * Issues whose repository's build does not fit into the build budget of the machine that
   * would take them (#1804); not a full disk.
   */
  readonly buildBudget: number;
  /** Those machines, the one holding the most issues first. */
  readonly buildMachines: readonly string[];
  /** Issues whose `os:` label no machine here has. */
  readonly osMismatch: number;
  /** Issues whose machine lacks the coding agent or its sign-in. */
  readonly agentMissing: number;
  /** Issues whose machine's agent login expired (#994); asked per issue on "Asked of me". */
  readonly loginExpired: number;
  /** Waits an older dispatcher counted without a reason. */
  readonly unexplained: number;
  /**
   * Of `offline`, `diskLow`, `buildBudget` and `agentMissing`: those that became a lasting
   * blockade (#2532). "Asked of me" lists them per issue, so the status leaves them out.
   */
  readonly escalated: number;
  /**
   * Waits that end by themselves as a rule (a missing system, a paused machine) but became a
   * lasting blockade (#2532): now the user's too.
   */
  readonly escalatedCalm: number;
}

/** All issues in a summary the user must act on (the calm platform waits are not). */
export function userWaitCount(summary: HostWaitSummary): number {
  return (
    summary.unknown.reduce((sum, group) => sum + group.count, 0) +
    summary.offline +
    summary.diskLow +
    summary.buildBudget +
    summary.osMismatch +
    summary.agentMissing +
    summary.loginExpired +
    summary.unexplained +
    summary.escalatedCalm
  );
}

/**
 * The waits the status counts as its part (#919): those "Asked of me" does not list per issue
 * ([`askedWait`]), so no wait counts twice in "needs you".
 */
export function statusWaitCount(summary: HostWaitSummary): number {
  return (
    summary.offline +
    summary.diskLow +
    summary.buildBudget +
    summary.agentMissing +
    summary.unexplained -
    summary.escalated
  );
}

/**
 * Whether every wait of a summary is the build budget (#1804): its fix is on the Storage page
 * (a higher budget, removing build output), not among the worker machines.
 */
export function onlyBuildBudget(summary: HostWaitSummary): boolean {
  return summary.buildBudget > 0 && statusWaitCount(summary) === summary.buildBudget;
}

/** The machine names of a reason's count map, the one holding the most issues first. */
function machinesOf(counts: Readonly<Record<string, number>> | undefined): readonly string[] {
  return Object.entries(counts ?? {})
    .filter(([, count]) => count > 0)
    .sort(([a, x], [b, y]) => y - x || a.localeCompare(b))
    .map(([name]) => name);
}

/**
 * Whether issues wait for room for their build while the clean-up for them is still owed or
 * runs (#1804): the dispatcher frees space first, the wait is announced only after. An older
 * dispatcher without the fields counts as done.
 */
function buildCleanupPending(status: DispatcherStatus | null | undefined): boolean {
  const cleanup = status?.disk?.cleanup;
  return cleanup?.build_held === true && (cleanup.running || cleanup.build_done !== true);
}

/** Issues that wait for room for their build while Gitoodo cleans up for them (#1804). */
export function buildCleaningCount(status: DispatcherStatus | null | undefined): number {
  return buildCleanupPending(status) ? (status?.host_wait_reasons?.build_budget ?? 0) : 0;
}

/** The waits the user must end, or `null` when none needs them (#735, #750). */
export function hostWaitSummary(
  status: DispatcherStatus | null | undefined,
): HostWaitSummary | null {
  if (status === null || status === undefined) return null;
  const waits = status.host_waits ?? 0;
  if (waits === 0) return null;
  const reasons = status.host_wait_reasons;
  if (reasons === undefined) {
    // An older dispatcher gives no reasons: only when every ready issue waits is it the user's.
    return waits >= status.queued
      ? {
          unknown: [],
          platforms: [],
          offline: 0,
          offlineMachines: [],
          offlineCauses: {},
          diskLow: 0,
          diskMachines: [],
          buildBudget: 0,
          buildMachines: [],
          osMismatch: 0,
          agentMissing: 0,
          loginExpired: 0,
          unexplained: waits,
          escalated: 0,
          escalatedCalm: 0,
        }
      : null;
  }
  const unknown = Object.entries(status.unknown_hosts ?? {})
    .filter(([, count]) => count > 0)
    .map(([host, count]) => ({ host, count }))
    .sort((a, b) => b.count - a.count || a.host.localeCompare(b.host));
  const named = unknown.reduce((sum, group) => sum + group.count, 0);
  // Lasting blockades (#2532) are listed per issue on "Asked of me".
  const escalated = status.host_wait_escalated ?? {};
  const platforms = Object.entries(status.missing_platforms ?? {})
    .filter(([, count]) => count > 0)
    .map(([platform, count]) => ({ platform, count }))
    .sort((a, b) => b.count - a.count || a.platform.localeCompare(b.platform));
  const offlineByHost = status.host_wait_machines?.offline ?? {};
  const stillOffline: Record<string, number> = {};
  let sleepingFromOffline = 0;
  const sleepingOfflineWaits: SleepWait[] = [];
  for (const [host, count] of Object.entries(offlineByHost)) {
    if (count <= 0) continue;
    const state = sleepState(status.host_sleep?.[host]);
    if (state === undefined) {
      stillOffline[host] = count;
    } else {
      sleepingFromOffline += count;
      sleepingOfflineWaits.push({ host, state });
    }
  }
  const sleeping = machinesOf(status.host_wait_machines?.sleeping);
  const sleepWaits: SleepWait[] = sleeping.flatMap((host) => {
    const sleep = status.host_sleep?.[host];
    const state = sleep === undefined ? "sleeping" : sleepState(sleep);
    return state === undefined ? [] : [{ host, state }];
  });
  for (const wait of sleepingOfflineWaits) {
    if (!sleepWaits.some((existing) => existing.host === wait.host)) {
      sleepWaits.push(wait);
    }
  }
  if (sleepWaits.length === 0 && (reasons.sleeping ?? 0) > 0) {
    sleepWaits.push({ host: null, state: "sleeping" });
  }
  const offline = Math.max(0, (reasons.offline ?? 0) - sleepingFromOffline);
  const offlineCauses = Object.fromEntries(
    Object.entries(status.host_wait_offline_causes ?? {}).filter(
      ([host]) => sleepState(status.host_sleep?.[host]) === undefined,
    ),
  );
  const summary: HostWaitSummary = {
    unknown,
    platforms,
    offline,
    ...(sleepWaits.length === 0 ? {} : { sleepWaits }),
    offlineMachines: offline === 0 ? [] : machinesOf(stillOffline),
    offlineCauses,
    diskLow: reasons.disk_low ?? 0,
    diskMachines: machinesOf(status.host_wait_machines?.disk_low),
    // Not yet the user's while the clean-up for them is owed or runs (#1804).
    buildBudget: buildCleanupPending(status) ? 0 : (reasons.build_budget ?? 0),
    buildMachines: buildCleanupPending(status)
      ? []
      : machinesOf(status.host_wait_machines?.build_budget),
    osMismatch: reasons.os_mismatch ?? 0,
    agentMissing: reasons.agent_missing ?? 0,
    loginExpired: reasons.login_expired ?? 0,
    unexplained: Math.max(0, (reasons.unknown_host ?? 0) - named),
    escalated:
      Math.min(offline, escalated.offline ?? 0) +
      (escalated.disk_low ?? 0) +
      (buildCleanupPending(status) ? 0 : (escalated.build_budget ?? 0)) +
      (escalated.agent_missing ?? 0),
    escalatedCalm: (escalated.no_platform ?? 0) + (escalated.machine_paused ?? 0),
  };
  return userWaitCount(summary) > 0 || platforms.length > 0 || sleepWaits.length > 0
    ? summary
    : null;
}

/** Whether a summary holds a wait only the user can end (not just calm platform waits). */
export function needsUser(summary: HostWaitSummary | null): summary is HostWaitSummary {
  return summary !== null && userWaitCount(summary) > 0;
}

/** What holds new work back while the orchestrator is on (#735); `null` when nothing does. */
export type PauseReason =
  | { readonly kind: "host_wait"; readonly summary: HostWaitSummary }
  | { readonly kind: "usage_limit"; readonly until: number | null }
  /** The worktree folder's disk is below the disk guard: no new local worker (#771). */
  | { readonly kind: "disk_low" }
  /** This computer cannot start workers and retries by itself (#982). */
  | { readonly kind: "machine_fault"; readonly fault: MachineFaultKind };

export function pauseReason(status: DispatcherStatus | null): PauseReason | null {
  if (status === null) return null;
  // Nothing starts here until space is free again; the user can clean up at once.
  if (status.disk_low === true) return { kind: "disk_low" };
  // A failed start pauses this computer until a retry works (#982).
  const fault = status.machine_faults?.find((f) => f.local);
  if (fault !== undefined) return { kind: "machine_fault", fault: fault.kind };
  // Only waits the user can end are worth the card's attention (#750); issues waiting for a
  // system nobody connected yet are not (the card names them calmly, see `calmPlatforms`).
  const summary = hostWaitSummary(status);
  if (needsUser(summary)) return { kind: "host_wait", summary };
  if (status.throttled || status.locked_until !== null) {
    return {
      kind: "usage_limit",
      until: status.locked_until === null ? null : status.locked_until * 1000,
    };
  }
  return null;
}

/**
 * The calm platform waits when nothing else about hosts needs the user, so the card can name
 * them in one quiet line; `null` otherwise.
 */
export function calmPlatforms(status: DispatcherStatus | null): HostWaitSummary | null {
  const summary = hostWaitSummary(status);
  return summary !== null && summary.platforms.length > 0 && !needsUser(summary) ? summary : null;
}

/**
 * Whether the machine an issue waits for is set up on this device: `true`/`false` for a named
 * `host:` target, `null` for an `os:`-only wait or while the names are unknown (#735). `hosts`
 * holds every name a machine here answers to, this one's name and aliases included.
 */
export function hostKnown(
  wait: Pick<HostWait, "host">,
  hosts: readonly string[] | null,
): boolean | null {
  const host = (wait.host ?? "").trim().toLowerCase();
  if (host === "" || hosts === null) return null;
  // Like `dispatch::host::names_host`: without case, and "local" is always this machine.
  return host === "local" || hosts.some((name) => name.trim().toLowerCase() === host);
}

/** The text key suffix for an intake reason, or null when the read model carries none. */
export function reasonKey(
  reason: IntakeReason | undefined,
):
  | "reasonTrusted"
  | "reasonApproved"
  | "reasonUntrusted"
  | "reasonFollowUp"
  | "reasonIncomplete"
  | "reasonBacklog"
  | null {
  switch (reason) {
    case "trusted_author":
      return "reasonTrusted";
    case "approved":
      return "reasonApproved";
    case "untrusted_author":
      return "reasonUntrusted";
    case "follow_up":
      return "reasonFollowUp";
    case "incomplete":
      return "reasonIncomplete";
    case "backlog":
      return "reasonBacklog";
    default:
      return null;
  }
}

/**
 * The approval an issue waits for (#1677), as the item sheet shows it: whose (a stranger's or a
 * worker's proposal), and whether the classifier already asked for it on the issue (`asked`,
 * the issue waits for a human), so it is answered in the approvals; otherwise the sheet approves
 * it at once. `null` while the issue waits for no approval.
 */
export interface ApprovalWait {
  readonly kind: "author" | "followUp";
  /** The author's login, `""` when the read model does not name it. */
  readonly author: string;
  /** The author's account was deleted (`Ghost`): nobody can tell who wrote it. */
  readonly deleted: boolean;
  readonly asked: boolean;
}

export function approvalWait(
  issue: Pick<IssueModel, "reason" | "readiness" | "author">,
): ApprovalWait | null {
  const kind =
    issue.reason === "untrusted_author"
      ? "author"
      : issue.reason === "follow_up"
        ? "followUp"
        : null;
  if (kind === null) return null;
  const author = (issue.author ?? "").trim();
  return {
    kind,
    author,
    deleted: kind === "author" && author.toLowerCase() === "ghost",
    asked: issue.readiness === "needs-human",
  };
}

/**
 * The text key suffix of the sentence that says why `wait` needs an approval: it names the
 * author where known (`{author}`), and a deleted account as such, not as "Ghost".
 */
export function approvalHintKey(
  wait: ApprovalWait,
):
  | "reasonFollowUpHint"
  | "reasonUntrustedHintDeleted"
  | "reasonUntrustedHintNamed"
  | "reasonUntrustedHint" {
  if (wait.kind === "followUp") return "reasonFollowUpHint";
  if (wait.deleted) return "reasonUntrustedHintDeleted";
  return wait.author === "" ? "reasonUntrustedHint" : "reasonUntrustedHintNamed";
}

/**
 * The finished note on a run's card after the emergency brake ended one of its processes
 * (#2997): no question, only what happened and how much space it gave back.
 */
export function emergencyStopLine(stop: Pick<EmergencyStop, "program" | "freed">): string {
  return stop.freed > 0
    ? t("control.emergencyStopFreed", { program: stop.program, freed: formatBytes(stop.freed) })
    : t("control.emergencyStop", { program: stop.program });
}
