// Pure helpers of the hosts page (#357): chip state per host and the title of each named error.

import {
  hostErrorReason,
  type DesktopUse,
  type HostProbe,
  type HostState,
  type MachineFacts,
} from "../../core/hostsApi";
import type {
  AgentKind,
  DispatcherStatus,
  DispatcherStatusReply,
  HostSleep,
  LoginUnavailable,
  MachineUpdate,
  MachineUpdatePhase,
} from "../../core/types";
import type { AgentId, UnreachCause } from "../../core/hostsApi";
import type { SleepState } from "../../core/hostSleep";
import type { MessageKey } from "../../i18n";

/** What a row shows while (or after) the host is contacted. */
export type Probe =
  | { readonly phase: "checking" | "waking" }
  | { readonly phase: "sleeping"; readonly wakeable?: boolean }
  | { readonly phase: "done"; readonly state: HostState }
  | { readonly phase: "failed"; readonly reason: string | null; readonly message: string };

export type Chip =
  SleepState | "checking" | "online" | "mismatch" | "updating" | "missing" | "offline" | "error";

/**
 * Who keeps a machine's build current (#1181): the dispatcher by itself (`auto`), the user
 * because no dispatcher runs (`manual`), or the user after the automatic update gave up
 * (`stuck`, with what failed); `unknown` until the dispatcher's status was read.
 */
export type Upkeep =
  | { readonly kind: "unknown" }
  /**
   * `building`: the update is being built on the machine right now (#1435), `step` the crates
   * compiled so far once there is one (#1466).
   */
  | { readonly kind: "auto"; readonly building?: boolean; readonly step?: number }
  | { readonly kind: "manual" }
  | { readonly kind: "stuck"; readonly update: MachineUpdate };

const MANUAL: Upkeep = { kind: "manual" };
const AUTOMATIC: ReadonlySet<MachineUpdatePhase> = new Set(["updating", "waiting", "retrying"]);

/**
 * The upkeep of machine `name`: `orchestrator` is the app mode (`null` while unread), `reply`
 * the dispatcher's last status (`null` while unread, its `status` `null` while none runs).
 */
export function upkeepOf(
  orchestrator: boolean | null,
  reply: DispatcherStatusReply | null,
  name: string,
): Upkeep {
  if (orchestrator === false) return MANUAL;
  if (orchestrator === null || reply === null) return { kind: "unknown" };
  const status = reply.status;
  if (status === null) return MANUAL;
  const update = status.machine_updates?.find((u) => u.host === name);
  if (update === undefined || AUTOMATIC.has(update.phase)) {
    if (update?.building !== true) return { kind: "auto" };
    return update.build_step === undefined
      ? { kind: "auto", building: true }
      : { kind: "auto", building: true, step: update.build_step };
  }
  return { kind: "stuck", update };
}

/** What a stuck automatic update shows in the row's problem box; `null` while none is stuck. */
export function upkeepProblem(upkeep: Upkeep): {
  readonly reason: string | null;
  readonly message: string;
} | null {
  if (upkeep.kind !== "stuck") return null;
  const { update } = upkeep;
  const reason =
    update.phase === "newer"
      ? "version_mismatch"
      : (update.reason ?? (update.phase === "no_build" ? "no_build" : null));
  return { reason, message: update.message ?? "" };
}

export function checkedProbe(result: HostProbe): Probe {
  if (result.state === "sleeping") {
    return result.wakeable === undefined
      ? { phase: "sleeping" }
      : { phase: "sleeping", wakeable: result.wakeable };
  }
  if (result.state === "waking") return { phase: "waking" };
  return { phase: "done", state: result };
}

export function chipOf(probe: Probe, upkeep: Upkeep = MANUAL, sleep?: SleepState): Chip {
  if (sleep !== undefined) return sleep;
  if (probe.phase === "failed") return "error";
  if (probe.phase !== "done") return probe.phase;
  switch (probe.state.state) {
    case "online":
      return "online";
    case "version_mismatch":
      // The dispatcher updates it by itself: nothing to do but wait.
      if (probe.state.updating === true || upkeep.kind === "auto") return "updating";
      // Whether it does is read in a moment; no "Update" button flashing up meanwhile.
      return upkeep.kind === "unknown" ? "checking" : "mismatch";
    case "unreachable":
      // Reached, but its service did not start: not "offline" (#2538).
      return probe.state.cause === "satellite_failed" ? "error" : "offline";
    case "protocol":
      return "error";
    case "missing":
      return "missing";
  }
}

export const CHIP_LABELS: Readonly<Record<Chip, MessageKey>> = {
  checking: "hosts.stateChecking",
  sleeping: "hosts.stateSleeping",
  waking: "hosts.stateWaking",
  online: "hosts.stateOnline",
  mismatch: "hosts.stateMismatch",
  updating: "hosts.stateUpdating",
  missing: "hosts.stateMissing",
  offline: "hosts.stateOffline",
  error: "hosts.stateError",
};

/** Every reason `src-tauri/src/hosts.rs` names, with its title. */
const ERROR_TITLES: Readonly<Record<string, MessageKey>> = {
  wake_failed: "hosts.errWakeFailed",
  unsupported: "hosts.errUnsupported",
  invalid_name: "hosts.errInvalidName",
  invalid_target: "hosts.errInvalidTarget",
  duplicate: "hosts.errDuplicate",
  local_name: "hosts.errLocalName",
  platform_name: "hosts.errPlatformName",
  invalid_port: "hosts.errInvalidPort",
  unknown_host: "hosts.errUnknownHost",
  cli_missing: "hosts.errCliMissing",
  cli_version: "hosts.errCliVersion",
  unreachable: "hosts.errUnreachable",
  command_failed: "hosts.errCommandFailed",
  version_mismatch: "hosts.errVersionMismatch",
  protocol: "hosts.errProtocol",
  tool_missing: "hosts.errToolMissing",
  platform_mismatch: "hosts.errPlatformMismatch",
  binary_missing: "hosts.errBinaryMissing",
  upload_failed: "hosts.errUploadFailed",
  checksum_mismatch: "hosts.errChecksumMismatch",
  activate_failed: "hosts.errActivateFailed",
  host_key_changed: "hosts.errHostKeyChanged",
  host_key_unconfirmed: "hosts.errHostKeyUnconfirmed",
  auth_failed: "hosts.errAuthFailed",
  key_setup_failed: "hosts.errKeySetupFailed",
  keychain: "hosts.errKeychain",
  invalid_agent: "hosts.errInvalidAgent",
  no_build: "hosts.errNoBuild",
  download_failed: "hosts.errDownloadFailed",
  no_toolchain: "hosts.errNoToolchain",
  build_failed: "hosts.errBuildFailed",
  no_source: "hosts.errNoSource",
  still_outdated: "hosts.errStillOutdated",
  setup_incomplete: "hosts.errSetupIncomplete",
  desktop_permission: "hosts.errDesktopPermission",
  desktop_update: "hosts.errDesktopUpdate",
  desktop_install: "hosts.errDesktopInstall",
  not_installed: "hosts.errDesktopMissing",
};

/** Translated title of a reason; unknown reasons get the generic one. */
export function errorTitle(reason: string | null): MessageKey {
  if (reason === null || !Object.hasOwn(ERROR_TITLES, reason)) return "hosts.errOther";
  return ERROR_TITLES[reason] ?? "hosts.errOther";
}

/** How a machine is reached: its ssh target and stored port (`null`: ssh's own default). */
export interface Reach {
  readonly target: string;
  readonly port: number | null;
}

/** The command a person runs to check a machine by hand, with its port (#1335). */
export function checkCommand(reach: Reach): string {
  return reach.port === null
    ? `ssh ${reach.target} gitoodo --version`
    : `ssh -p ${String(reach.port)} ${reach.target} gitoodo --version`;
}

/** Every reason an automatic update of a worker machine fails with (`satellite_update.rs`). */
export const UPDATE_REASONS = [
  "tool_missing",
  "unreachable",
  "platform_mismatch",
  "binary_missing",
  "upload_failed",
  "checksum_mismatch",
  "activate_failed",
  "no_build",
  "command_failed",
  "download_failed",
  "still_outdated",
  "no_toolchain",
  "build_failed",
  "no_source",
] as const;

/** A failed call as a named problem:the stable reason and the technical text. */
export function failureOf(err: unknown): {
  readonly reason: string | null;
  readonly message: string;
} {
  const message =
    typeof err === "object" &&
    err !== null &&
    typeof (err as { message?: unknown }).message === "string"
      ? (err as { message: string }).message
      : String(err);
  return { reason: hostErrorReason(err), message };
}

/**
 * Whether the row offers "Install"/"Update" for its finished probe `state` (the desktop part
 * aside): not for an unreachable machine, nor while the build is being updated by itself.
 */
export function installOffered(state: HostState, upkeep: Upkeep): boolean {
  if (state.state === "unreachable") return false;
  if (state.state === "version_mismatch") {
    return state.updating !== true && (upkeep.kind === "manual" || upkeep.kind === "stuck");
  }
  return state.state !== "online";
}

/** The technical text of a state that is not online. */
export function stateMessage(state: HostState): string | null {
  // Not installed or outdated is no fault: the chip says so and "Install"/"Update" is the next
  // step, no problem box.
  return state.state === "online" || state.state === "missing" || state.state === "version_mismatch"
    ? null
    : state.message;
}

/** The version a machine runs, for the chip's tooltip; `null` when it did not say. */
export function stateVersion(state: HostState): string | null {
  return state.state === "online" || state.state === "version_mismatch" ? state.version : null;
}

/** The reason a state that is not online stands for (same names as the add errors). */
export function stateReason(state: HostState): string | null {
  return state.state === "online" ? null : state.state;
}

/** Why a state that is not online was not reached (#2538); `null` where it does not say. */
export function stateCause(state: HostState): UnreachCause | null {
  return state.state === "unreachable" ? (state.cause ?? null) : null;
}

interface HostProblem {
  readonly reason: string | null;
  readonly message: string;
  readonly cause?: UnreachCause | null;
}

/** The problem a finished probe stands for, if the host is not online. */
function probeProblem(probe: Probe): HostProblem | null {
  if (probe.phase === "failed") return { reason: probe.reason, message: probe.message };
  if (probe.phase !== "done") return null;
  const message = stateMessage(probe.state);
  return message === null
    ? null
    : { reason: stateReason(probe.state), message, cause: stateCause(probe.state) };
}

/**
 * What a row's problem box shows: a sleeping or waking machine hides passive reachability,
 * upkeep and desktop rollout errors, while errors of manual actions on the row (saving a
 * setting, removing the machine) remain visible (`wake_failed` has its own quiet status line
 * while resting).
 */
export function rowProblem({
  resting,
  outdated,
  problem,
  upkeep,
  probe,
  desktop,
}: {
  readonly resting: boolean;
  readonly outdated: boolean;
  readonly problem: HostProblem | null;
  readonly upkeep: Upkeep;
  readonly probe: Probe;
  readonly desktop: HostProblem | null;
}): HostProblem | null {
  const activeProblem =
    problem?.reason === "wake_failed" &&
    probe.phase === "done" &&
    probe.state.state !== "unreachable"
      ? null
      : problem;
  if (resting) return activeProblem?.reason === "wake_failed" ? null : activeProblem;
  return (
    activeProblem ?? (outdated ? upkeepProblem(upkeep) : null) ?? probeProblem(probe) ?? desktop
  );
}

function sleepCompatibleProbe(probe: Probe): boolean {
  if (probe.phase === "done") {
    if (probe.state.state !== "unreachable") return false;
    const { cause } = probe.state;
    return cause === undefined || cause === "no_answer" || cause === "name_unresolved";
  }
  return probe.phase !== "failed" || probe.reason === null || probe.reason === "unreachable";
}

function isWakeable(probe: Probe, fleetSleep?: HostSleep): boolean {
  if (fleetSleep?.wakeable !== undefined) return fleetSleep.wakeable;
  if (probe.phase === "sleeping" && probe.wakeable !== undefined) return probe.wakeable;
  return true;
}

/** Whether a finished probe shows the machine is no longer stuck after a failed wake. */
export function clearsWakeFailure(probe: Probe): boolean {
  if (probe.phase === "sleeping" || probe.phase === "waking") return true;
  if (probe.phase !== "done") return false;
  return !sleepCompatibleProbe(probe);
}

/**
 * Reconciles a rejected `hosts_wake` call with the immediate passive follow-up probe: if the
 * machine is already online (or answered with a non-unreachable state), no `wake_failed` problem
 * is recorded.
 */
export function afterFailedWakeCall(
  failed: { readonly message: string },
  found: Probe,
): {
  readonly probe: Probe;
  readonly wakeFailed: boolean;
  readonly problem: { readonly reason: "wake_failed"; readonly message: string } | null;
} {
  if (found.phase === "done") {
    if (found.state.state !== "unreachable") {
      return { probe: found, wakeFailed: false, problem: null };
    }
    const probe: Probe =
      failed.message === ""
        ? found
        : { phase: "done", state: { ...found.state, message: failed.message } };
    return { probe, wakeFailed: !clearsWakeFailure(probe), problem: null };
  }
  return {
    probe: found,
    wakeFailed: true,
    problem: { reason: "wake_failed", message: failed.message },
  };
}

/**
 * Whether a row offers "Wake now": while waking, while sleeping with a usable Wake-on-LAN plan,
 * and after a failed wake attempt as long as the machine is wakeable and still does not answer.
 */
export function wakeOffered(
  chip: Chip,
  probe: Probe,
  fleetSleep?: HostSleep,
  localWakeFailed = false,
): boolean {
  if (chip === "waking") return true;
  if (!isWakeable(probe, fleetSleep)) return false;
  if (chip === "sleeping") return true;
  if (chip !== "offline" && chip !== "error") return false;
  if (fleetSleep?.wake_failed !== true && !localWakeFailed) return false;
  return sleepCompatibleProbe(probe);
}

/** "This machine" on every system: the wording stays the same on macOS, Windows and Linux. */
export function localTitleKey(): MessageKey {
  return "hosts.local";
}

/** Names `host:` labels answer to on this machine besides its own: its aliases and `local`. */
export function localAliasList(aliases: readonly string[]): string {
  return [...aliases, "local"].join(", ");
}

/**
 * The unknown labels still left once `host` names a known machine (after "treat as this
 * machine" or a new satellite); the dispatcher matches names without case, so does this.
 */
export function withoutHost<L extends { readonly host: string }>(
  labels: readonly L[],
  host: string,
): L[] {
  const name = host.trim().toLowerCase();
  return labels.filter((label) => label.host.trim().toLowerCase() !== name);
}

/** Stable test id part for a host name (names are `[a-z0-9-]`, but stay safe). */
export function hostSlug(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9-]+/g, "-");
}

/**
 * The scanned unknown `host:` labels without those removed in this session. A removed label the
 * scan no longer reports leaves `removed` (mutated), so a label added again later shows again.
 */
export function withoutRemoved<T extends { readonly label: string }>(
  scanned: readonly T[],
  removed: Set<string>,
): T[] {
  const present = new Set(scanned.map((l) => l.label));
  for (const label of [...removed]) {
    if (!present.has(label)) removed.delete(label);
  }
  return scanned.filter((l) => !removed.has(l.label));
}

/** Most choices the "workers at once" field offers when the automatic value is unknown (#967). */
const MAX_WORKER_CHOICES = 16;

/**
 * What "automatic" means on a machine with `cores` (#967): one worker per `coresPerWorker`
 * cores, at least one (like `dispatch::host::host_capacity`); `null` while the cores are unknown.
 */
export function autoWorkers(cores: number | null, coresPerWorker: number): number | null {
  if (cores === null) return null;
  return Math.max(1, Math.floor(cores / Math.max(1, coresPerWorker)));
}

/**
 * The numbers the "workers at once" field offers besides "automatic" (#967): those below the
 * automatic value (a higher one changes nothing), or up to 16 while it is unknown; a stored value
 * outside that range stays selectable.
 */
export function maxWorkerChoices(auto: number | null, current: number | null): number[] {
  const top = Math.max(auto === null ? MAX_WORKER_CHOICES : auto - 1, current ?? 0);
  return Array.from({ length: top }, (_, i) => i + 1);
}

/** Minutes without input a machine may require before workers use its desktop (#995). */
const DESKTOP_IDLE_MINUTES = [1, 2, 5, 10, 30] as const;

/** The select value of a desktop use: `off`, `always` or the idle seconds. */
export function desktopUseValue(use: DesktopUse): string {
  return use.mode === "when_idle" ? String(use.idle_seconds) : use.mode;
}

/** The desktop use a select value stands for. */
export function desktopUseOf(value: string): DesktopUse {
  if (value === "off" || value === "always") return { mode: value };
  return { mode: "when_idle", idle_seconds: Number.parseInt(value, 10) };
}

/**
 * The choices of the desktop use select, in order of growing freedom: off, the idle minutes
 * (with a stored value that is none of them) and always.
 */
export function desktopUseChoices(current: DesktopUse): DesktopUse[] {
  const seconds: number[] = DESKTOP_IDLE_MINUTES.map((m) => m * 60);
  if (current.mode === "when_idle" && !seconds.includes(current.idle_seconds)) {
    seconds.push(current.idle_seconds);
    seconds.sort((a, b) => a - b);
  }
  return [
    { mode: "off" },
    ...seconds.map((idle_seconds) => ({ mode: "when_idle" as const, idle_seconds })),
    { mode: "always" },
  ];
}

const AGENT_ID: Readonly<Record<AgentKind, AgentId>> = {
  claude_code: "claude",
  codex: "codex",
  antigravity: "antigravity",
  gemini: "gemini",
  opencode: "opencode",
  pi: "pi",
  acp: "acp",
};

/**
 * The agents the dispatcher found signed out on worker machine `host`: it starts no worker of
 * theirs there until someone signs in on that machine, so the row says so at the agent.
 */
export function signedOutAgents(
  status: DispatcherStatus | null | undefined,
  host: string,
): AgentId[] {
  return (status?.signed_out?.[host] ?? []).map((kind) => AGENT_ID[kind]);
}

/**
 * Where an agent on a worker machine stands with this computer's sign-in (#1259, #1274):
 * - `used`: its workers use it now (its own sign-in does not work, or is another account); it
 *   can be taken back.
 * - `other`: signed in there with another account than this computer's (`tag`); the dispatcher
 *   hands this computer's on before the next start there.
 * With another account there, `off` and `unavailable` carry its `tag` too.
 * - `send`: signed out there, and this computer can hand its sign-in on (the dispatcher does so
 *   before the next start; the button does it now).
 * - `off`: signed out there; the user took the transfer back for this machine.
 * - `unavailable`: signed out there; this computer has nothing to hand on (`why`).
 * `null`: nothing to say (its own sign-in works, or not known yet).
 */
export type LoginRow =
  | { readonly kind: "used" | "send" }
  | { readonly kind: "off"; readonly tag?: string }
  | { readonly kind: "other"; readonly tag: string }
  | { readonly kind: "unavailable"; readonly why: LoginUnavailable; readonly tag?: string };

/** The dispatcher's name of each agent. */
export const KIND_OF: Readonly<Record<AgentId, AgentKind>> = {
  claude: "claude_code",
  codex: "codex",
  antigravity: "antigravity",
  gemini: "gemini",
  opencode: "opencode",
  pi: "pi",
  acp: "acp",
};

/** [`LoginRow`] of `agent` on worker machine `host`, by the dispatcher's status. */
export function loginRow(
  status: DispatcherStatus | null | undefined,
  host: string,
  agent: AgentId,
  transferOff: readonly AgentId[],
): LoginRow | null {
  if (status === null || status === undefined) return null;
  const kind = KIND_OF[agent];
  const tag = status.other_account?.[host]?.find((o) => o.agent === kind)?.tag;
  if ((status.transferred?.[host] ?? []).includes(kind)) return { kind: "used" };
  if (tag === undefined && !(status.signed_out?.[host] ?? []).includes(kind)) return null;
  const tagged = tag === undefined ? {} : { tag };
  if (transferOff.includes(agent)) return { kind: "off", ...tagged };
  const offer = status.login_offer?.find((o) => o.agent === kind);
  if (offer === undefined) return tag === undefined ? null : { kind: "other", tag };
  if (offer.unavailable === undefined) {
    return tag === undefined ? { kind: "send" } : { kind: "other", tag };
  }
  return { kind: "unavailable", why: offer.unavailable, ...tagged };
}

/**
 * Whether this computer can hand on its sign-in of `agent` (`ready`), why not, or `null` while
 * no dispatcher said so.
 */
export function offerOf(
  status: DispatcherStatus | null | undefined,
  agent: AgentKind,
): "ready" | LoginUnavailable | null {
  const offer = status?.login_offer?.find((o) => o.agent === agent);
  if (offer === undefined) return null;
  return offer.unavailable ?? "ready";
}

/**
 * Whether a machine reported its free memory: a system that cannot tell sends the largest number
 * (`u64::MAX`), which the row leaves out instead of printing it.
 */
export function memoryKnown(mb: number): boolean {
  return Number.isFinite(mb) && mb < Number.MAX_SAFE_INTEGER;
}

/**
 * The system and load of a machine that answered: current, or reported by its older service
 * while it waits for its update (the page shows its running workers then too).
 */
export function machineFacts(state: HostState): MachineFacts | null {
  if (state.state === "online") return state;
  if (state.state === "version_mismatch") return state.facts ?? null;
  return null;
}
