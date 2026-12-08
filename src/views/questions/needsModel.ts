// What "Asked of me" offers for an issue only the user can move on (#919), pure: why the
// autopilot gave up on a stalled issue and which way out fits, and for a ready issue that waits
// for a machine Gitoodo does not have, the one sentence why it cannot solve that alone and the
// ways out, the recommended one first. Each way out is a label change the core makes
// (`resolve_need`), a setup the hosts page does, or a sign-in on the machine.

import { AGENT_NAME } from "../../core/aiModels";
import type { NeedAction } from "../../core/api";
import { systemName } from "../../core/hostName";
import type {
  AgentKind,
  HostWait,
  IssueModel,
  NoResultReason,
  RepoModel,
  ResolverDone,
  ResolverView,
  Stall,
} from "../../core/types";
import { formatList, formatSoon, type MessageKey, type PluralKey } from "../../i18n";
import { fetchOnly } from "../settings/checkoutFiles";
import type { NeedRef } from "../sidebar/repoActivity";

/** A text key with its values; plural keys carry their count. */
export type Text =
  | { readonly key: MessageKey; readonly values?: Readonly<Record<string, string | number>> }
  | {
      readonly plural: PluralKey;
      readonly count: number;
      readonly values?: Readonly<Record<string, string | number>>;
    };

/** The issue of a ref in the read model, or `undefined`. */
export function issueOf(readModel: readonly RepoModel[], ref: NeedRef): IssueModel | undefined {
  const repo = readModel.find((r) => r.account_id === ref.account && r.full_name === ref.repo);
  return repo?.issues.find((i) => i.number === ref.number);
}

/** `account/owner/name#n`, the key the workspace marks a resolved issue with. */
export const needKey = (ref: NeedRef): string => `${ref.account}/${ref.repo}#${String(ref.number)}`;

/** The words for each reason a run ended without a result (`NoResultReason`). */
const NO_RESULT_KEYS: Readonly<Record<NoResultReason, MessageKey>> = {
  delivery_refused: "needs.stallDeliveryRefused",
  start_failed: "needs.stallStartFailed",
  wait_killed: "needs.stallWaitKilled",
  asked_in_text: "needs.stallAskedInText",
  no_change: "needs.stallNoChange",
  undelivered: "needs.stallUndelivered",
  wait_limit: "needs.stallWaitLimit",
};

/**
 * Why the autopilot gave up, in a few words; a stall without a record says it generally. A
 * required check that never reported is named where the record has it, and a run without a
 * result says why where the record knows it.
 */
export function stallReason(
  stall: Pick<Stall, "cause" | "runs" | "checks" | "reason"> | undefined,
): Text {
  switch (stall?.cause) {
    case "hung":
      return { key: "needs.stallHung" };
    case "no_result":
      if (stall.reason !== undefined) return { key: NO_RESULT_KEYS[stall.reason] };
      return stall.runs === undefined
        ? { key: "needs.stallNoResult" }
        : { plural: "needs.stallNoResultRuns", count: stall.runs };
    case "checks_failing":
      return { key: "needs.stallChecks" };
    case "merge_failed":
      return { key: "needs.stallMerge" };
    case "lease_refused":
      return { key: "needs.stallLease" };
    case "trust_prompt":
      return { key: "needs.stallTrust" };
    case "login_prompt":
      return { key: "needs.stallLogin" };
    case "conflict":
      return { key: "needs.stallConflict" };
    case "update_failed":
      return { key: "needs.stallUpdate" };
    case "base_moving":
      return { key: "needs.stallBaseMoving" };
    case "checks_missing":
      return stall.checks?.length
        ? { key: "needs.stallChecksMissingNamed", values: { checks: formatList(stall.checks) } }
        : { key: "needs.stallChecksMissing" };
    case "unknown":
    case undefined:
      return { key: "needs.stallUnknown" };
  }
}

/**
 * One way out of a stalled issue: solve it with an agent in a session of the person's own, try
 * again (only when that is likely to go differently), hand it back to the autopilot after the
 * person worked on it, pause the autopilot for it, or look at it on the forge.
 */
export type StallWay = "solve" | "retry" | "hand_back" | "pause" | "open";

/**
 * Why trying again is worth it, the one thing that makes another run go differently: the cause
 * was fixed by an update after the stall, it was passing, or it is gone once the agent is signed
 * in again.
 */
export type RetryWhy = "fixed" | "passing" | "signed_in";

/** Where the person stands with a stalled issue on this machine. */
export type SolveState =
  /** Nobody worked on it since it stalled. */
  | "none"
  /** A "Solve with an agent" session for it runs. */
  | "running"
  /** The person worked on it in a session since it stalled; it waits to be handed back. */
  | "worked"
  /** The resolver's one attempt waits for a slot or runs: nothing to do until it ends. */
  | "resolver";

/** The ways out of one stalled issue, the recommended one first. */
export interface StallWays {
  readonly ways: readonly StallWay[];
  /** Why trying again is offered; `null` when it is not (the same run would fail the same way). */
  readonly retry: RetryWhy | null;
}

/**
 * When the start of an agent stopped stalling at its start dialogs (folder confirmation, the
 * one-time confirmation of its permission mode; from then on the machine pauses and the issue
 * goes back into the queue): a `trust_prompt` stall before it ends differently once the app is
 * newer. The same time as `START_DIALOGS_FIXED` in the Rust core, which puts such stalls back
 * into the queue by itself.
 */
export const TRUST_PROMPT_FIXED = Date.parse("2026-11-19T16:50:31Z");

/**
 * Whether trying again can go differently, and why. Only for causes that pass by themselves (a
 * held working copy, a base branch that moved on), a cause an update fixed since the stall (the
 * agent waiting for a confirmation at its start), or a sign-in the person makes first. Every
 * other cause repeats: a hang, runs without a result, failing checks or merges, a conflict, a
 * branch that could not be updated, a required check that never reported (the same head gets no
 * new CI run; solving it pushes the branch anew); another run only spends tokens.
 */
export function retryWhy(stall: Stall | undefined, built: Date | null): RetryWhy | null {
  switch (stall?.cause) {
    case "lease_refused":
    case "base_moving":
      return "passing";
    case "login_prompt":
      return "signed_in";
    case "trust_prompt":
      return built !== null &&
        stall.at * 1000 < TRUST_PROMPT_FIXED &&
        TRUST_PROMPT_FIXED <= built.getTime()
        ? "fixed"
        : null;
    default:
      return null;
  }
}

/**
 * The ways out of a stalled issue, the recommended one first. A session running for it leaves
 * nothing to choose (the row opens the session). After the person worked on it, handing it back
 * comes first. Else trying again comes first when it is likely to go differently, solving it with
 * an agent otherwise; looking at the issue and pausing the autopilot for it follow.
 */
export function stallWays(
  stall: Stall | undefined,
  built: Date | null,
  state: SolveState = "none",
): StallWays {
  if (state === "running" || state === "resolver") return { ways: [], retry: null };
  if (state === "worked") return { ways: ["hand_back", "solve", "open", "pause"], retry: null };
  const retry = retryWhy(stall, built);
  return retry === null
    ? { ways: ["solve", "open", "pause"], retry }
    : { ways: ["retry", "solve", "open", "pause"], retry };
}

/** The stalls worth trying again all at once: those with a reason why it can go differently. */
export function retryAllOf<T>(
  stalls: readonly { readonly ref: T; readonly stall: Stall | undefined }[],
  built: Date | null,
): readonly T[] {
  return stalls.filter((s) => retryWhy(s.stall, built) !== null).map((s) => s.ref);
}

/**
 * Whether the person worked on the issue in a session since it stalled: a session of it ended
 * that is still listed, or one started after the stall (`startedAt`, ms; the record of a closed
 * session is gone).
 */
export function solveState(
  stall: Stall | undefined,
  sessions: readonly { readonly ended: boolean; readonly started_at: number }[],
  startedAt: number | null,
  resolver?: ResolverView,
): SolveState {
  if (sessions.some((s) => !s.ended)) return "running";
  if (resolver !== undefined) return "resolver";
  if (sessions.length > 0) return "worked";
  if (startedAt === null) return "none";
  return stall === undefined || startedAt >= stall.at * 1000 ? "worked" : "none";
}

/** The label change of a stall's way out; `null` for the ways that change no label. */
export function stallAction(way: StallWay): NeedAction | null {
  if (way === "retry" || way === "hand_back") return { kind: "retry" };
  return way === "pause" ? { kind: "put_back" } : null;
}

/** The command that signs the agent in again, typed on the machine. */
const LOGIN_COMMAND: Readonly<Record<AgentKind, string>> = {
  claude_code: "claude /login",
  codex: "codex login",
  antigravity: "agy",
  gemini: "gemini",
  opencode: "opencode auth login",
  pi: "pi",
  // The ACP agent signs in as its own program says (#1821); Gitoodo knows no command for it.
  acp: "",
};

/** What a way out of a machine wait does when chosen. */
export type HostDoes =
  | { readonly kind: "labels"; readonly action: NeedAction }
  /** Opens the worker-machine assistant with the name or the system the issue wants. */
  | { readonly kind: "setup"; readonly name?: string; readonly os?: string }
  /**
   * Opens a "Solve with an agent" session in the issue's folder and branch, with why it waits;
   * the autopilot leaves the issue alone while it runs.
   */
  | { readonly kind: "solve" }
  /** Shows the issue in the app. */
  | { readonly kind: "open" }
  /** Opens the Storage settings: the disk, the build budget and the clean-up (#1804). */
  | { readonly kind: "storage" }
  /** Opens the repository's settings at its checkout files. */
  | { readonly kind: "checkout_files" }
  /** The dispatcher forgets the workers' hand-backs of missing commands and probes anew. */
  | { readonly kind: "recheck_tools" }
  /** The dispatcher checks the agent's sign-in on every machine again at once. */
  | { readonly kind: "recheck_login"; readonly agent: AgentKind }
  /** Signs the agent in again: here the app starts it, elsewhere it shows the command. */
  | {
      readonly kind: "login";
      readonly host: string;
      readonly local: boolean;
      readonly agent: AgentKind;
      readonly command: string;
    };

/** One way out of a machine wait, as the "Solve" panel lists it. */
export interface HostWay {
  /** Stable id for tests and keys. */
  readonly id: string;
  readonly label: Text;
  /** What it does or risks, said under its button; `null` when the label says it all. */
  readonly why: Text | null;
  readonly does: HostDoes;
}

/** A host wait only the user can end, as a question with its ways out. */
export interface HostQuestion {
  readonly kind:
    | "unknown_host"
    | "os_mismatch"
    | "login_expired"
    | "tool_missing"
    /**
     * A `tool:` wait whose commands only fetch access files (`checkout-secrets`): the
     * repository's checkout files end it, nothing needs installing.
     */
    | "checkout_files"
    /** A wait that ends by itself as a rule but became a lasting blockade (#2532). */
    | "escalated";
  /** The one sentence why Gitoodo cannot solve it alone. */
  readonly why: Text;
  /** A second sentence when part of it has another cause (a command there that fails), or `null`. */
  readonly detail: Text | null;
  /** The ways out behind "Solve", the recommended one first. */
  readonly ways: readonly HostWay[];
}

/** At most this many "use machine X" ways; more would bury the recommendation. */
const MAX_MACHINES = 3;

const HOST_PREFIX = "host:";
const OS_PREFIX = "os:";
const TOOL_PREFIX = "tool:";

/** The issue's labels with `prefix`, as they are written on the forge. */
function labelsWith(issue: IssueModel, prefix: string): readonly string[] {
  return issue.labels.filter((l) => l.toLowerCase().startsWith(prefix));
}

function removeLabel(label: string, why: Text | null): HostWay {
  return {
    id: `remove:${label}`,
    label: { key: "needs.removeLabel", values: { label } },
    why,
    does: { kind: "labels", action: { kind: "remove_label", label } },
  };
}

/**
 * The question of a wait that ends by itself as a rule but has held so long that it became a
 * lasting blockade (#2532): a machine that stays away, paused or full, a build that never fits,
 * a missing coding agent, a system no machine runs whose labels came back. `null` for the
 * reasons the other questions cover.
 */
function escalatedQuestion(
  wait: HostWait,
  hostLabels: readonly string[],
  osLabels: readonly string[],
  common: readonly HostWay[],
): HostQuestion | null {
  const named = (wait.held_by ?? []).length > 0 ? formatList(wait.held_by ?? []) : null;
  const machine = named ?? wait.host ?? (wait.os === undefined ? "" : systemName(wait.os));
  const hosts: HostWay = {
    id: "setup",
    label: { key: "needs.openHosts" },
    why: null,
    does: { kind: "setup" },
  };
  const storage: HostWay = {
    id: "storage",
    label: { key: "needs.openStorage" },
    why: null,
    does: { kind: "storage" },
  };
  // A `host:` label ties the issue to that machine; without it any other one may take it.
  const other: HostWay[] =
    hostLabels.length > 0
      ? [
          {
            id: "any_host",
            label: { key: "needs.otherHost" },
            why: null,
            does: { kind: "labels", action: { kind: "any_host" } },
          },
        ]
      : [];
  const question = (why: Text, ways: readonly HostWay[]): HostQuestion => ({
    kind: "escalated",
    why,
    detail: null,
    ways: [...ways, ...common],
  });
  switch (wait.reason) {
    case "offline":
      return question({ key: "needs.whyOffline", values: { machine } }, [hosts, ...other]);
    case "machine_paused":
      return question({ key: "needs.whyPaused", values: { machine } }, [hosts, ...other]);
    case "disk_low":
      return question({ key: "needs.whyDisk", values: { machine } }, [storage, ...other]);
    case "build_budget":
      return question({ key: "needs.whyBuild", values: { machine } }, [storage]);
    case "agent_missing":
      return question({ key: "needs.whyAgent" }, [hosts, ...other]);
    case "test_machine":
      return question({ key: "needs.whyTestMachine", values: { machine } }, [...other, hosts]);
    case "no_platform": {
      const os = wait.os ?? wait.host ?? "";
      const system = systemName(os);
      return question({ key: "needs.whyNoPlatform", values: { system } }, [
        {
          id: "setup",
          label: { key: "needs.setupSystem", values: { system } },
          why: null,
          does: { kind: "setup", os },
        },
        ...[...hostLabels, ...osLabels].map((label) =>
          removeLabel(label, { key: "needs.anyMachineWarning", values: { system } }),
        ),
      ]);
    }
    default:
      return null;
  }
}

/**
 * The question of a ready issue that waits for a machine only the user can provide, or `null`
 * when its wait ends by itself (or it has none). Its ways are deterministic: the label changes
 * that end the wait (each machine label it carries by name), checking again, setting up, and
 * after those looking at the issue, solving it with an agent and pausing the autopilot for it.
 */
export function hostQuestion(issue: IssueModel): HostQuestion | null {
  const wait = issue.host_wait;
  if (wait === undefined) return null;
  const machines = (wait.machines ?? []).slice(0, MAX_MACHINES);
  const open: HostWay = {
    id: "open",
    label: { key: "needs.open" },
    why: null,
    does: { kind: "open" },
  };
  const solve: HostWay = {
    id: "solve",
    label: { key: "needs.waySolve" },
    why: { key: "needs.waySolveWhy" },
    does: { kind: "solve" },
  };
  const pause: HostWay = {
    id: "put_back",
    label: { key: "needs.pause" },
    why: { key: "needs.pauseWhy" },
    does: { kind: "labels", action: { kind: "put_back" } },
  };
  const hostLabels = labelsWith(issue, HOST_PREFIX);
  const osLabels = labelsWith(issue, OS_PREFIX);
  const toolLabels = labelsWith(issue, TOOL_PREFIX);
  switch (wait.reason) {
    case "unknown_host": {
      const host = wait.host ?? "";
      const named = hostLabels.length > 0 ? hostLabels : [`${HOST_PREFIX}${host}`];
      return {
        kind: "unknown_host",
        why: { key: "needs.whyUnknownHost", values: { host } },
        detail: null,
        ways: [
          ...named.map((label) => removeLabel(label, { key: "needs.removeHostWhy" })),
          ...machines.map((name): HostWay => ({
            id: `use_host:${name}`,
            label: { key: "needs.runOn", values: { name } },
            why: { key: "needs.useHostWhy", values: { label: `${HOST_PREFIX}${name}` } },
            does: { kind: "labels", action: { kind: "use_host", name } },
          })),
          {
            id: "setup",
            label: { key: "needs.setupHost", values: { name: host } },
            why: null,
            does: { kind: "setup", name: host },
          },
          ...osLabels.map((label) => removeLabel(label, null)),
          open,
          solve,
          pause,
        ],
      };
    }
    case "os_mismatch": {
      const os = wait.os ?? "";
      const system = systemName(os);
      const risky: Text = { key: "needs.anyMachineWarning", values: { system } };
      return {
        kind: "os_mismatch",
        why: { key: "needs.whyOs", values: { host: wait.host ?? "", system } },
        detail: null,
        ways: [
          {
            id: "setup",
            label: { key: "needs.setupSystem", values: { system } },
            why: null,
            does: { kind: "setup", os },
          },
          ...osLabels.map((label) => removeLabel(label, risky)),
          ...hostLabels.map((label) =>
            removeLabel(label, { key: "needs.removeHostOsWhy", values: { system } }),
          ),
          ...(osLabels.length > 0 && hostLabels.length > 0
            ? [
                {
                  id: "any_machine",
                  label: { key: "needs.anyMachine" },
                  why: risky,
                  does: { kind: "labels", action: { kind: "any_machine" } },
                } satisfies HostWay,
              ]
            : []),
          open,
          solve,
          pause,
        ],
      };
    }
    case "tool_missing": {
      // A command that is installed but failed for a worker is said as such: installing it
      // would not help, so the agent session comes first; otherwise checking again after the
      // person installed it.
      const all = wait.tools ?? [];
      const unusable = all.filter((tool) => wait.unusable?.includes(tool) === true);
      const missing = all.filter((tool) => !unusable.includes(tool));
      const broken: Text = { key: "needs.whyToolBroken", values: { tools: unusable.join(", ") } };
      const recheck: HostWay = {
        id: "recheck_tools",
        label: { key: "needs.recheckTools" },
        why: { key: "needs.recheckToolsWhy" },
        does: { kind: "recheck_tools" },
      };
      // Commands that only fetch access files (`.env` and the like) are no install: the
      // repository's checkout files put those files into every worker's folder.
      if (all.length > 0 && all.every(fetchOnly)) {
        return {
          kind: "checkout_files",
          why: { key: "needs.whyCheckout", values: { tools: all.join(", ") } },
          detail: null,
          ways: [
            {
              id: "checkout_files",
              label: { key: "needs.setupCheckout" },
              why: null,
              does: { kind: "checkout_files" },
            },
            ...toolLabels.map((label) => removeLabel(label, null)),
            recheck,
          ],
        };
      }
      const names = toolLabels.map((l) => l.slice(TOOL_PREFIX.length));
      const without: HostWay[] =
        toolLabels.length > 1
          ? [
              {
                id: "any_tool",
                label: { key: "needs.anyTool", values: { tools: names.join(", ") } },
                why: { key: "needs.anyToolWarning", values: { tools: names.join(", ") } },
                does: { kind: "labels", action: { kind: "any_tool" } },
              },
            ]
          : [];
      return {
        kind: "tool_missing",
        why:
          missing.length > 0
            ? { key: "needs.whyTool", values: { tools: missing.join(", ") } }
            : broken,
        detail: missing.length > 0 && unusable.length > 0 ? broken : null,
        ways: [
          ...(unusable.length > 0 ? [solve, recheck] : [recheck]),
          ...machines.map((name): HostWay => ({
            id: `run_on:${name}`,
            label: { key: "needs.runOn", values: { name } },
            why: { key: "needs.runOnWhy", values: { label: `${HOST_PREFIX}${name}` } },
            does: { kind: "labels", action: { kind: "run_on", name } },
          })),
          ...toolLabels.map((label) =>
            removeLabel(label, {
              key: "needs.anyToolWarning",
              values: { tools: label.slice(TOOL_PREFIX.length) },
            }),
          ),
          ...without,
          open,
          ...(unusable.length > 0 ? [] : [solve]),
          pause,
        ],
      };
    }
    case "login_expired": {
      const login = wait.login;
      // A wait from an older dispatcher does not name the machine: the hosts page shows it.
      if (login === undefined) {
        return {
          kind: "login_expired",
          why: { key: "needs.whyLoginSomewhere" },
          detail: null,
          ways: [
            { id: "setup", label: { key: "needs.openHosts" }, why: null, does: { kind: "setup" } },
            open,
            pause,
          ],
        };
      }
      const other: HostWay[] =
        machines.length > 0
          ? [
              {
                id: "any_host",
                label: { key: "needs.otherHost" },
                why: null,
                does: { kind: "labels", action: { kind: "any_host" } },
              },
            ]
          : [];
      return {
        kind: "login_expired",
        why: {
          key: "needs.whyLogin",
          values: { host: login.host, agent: AGENT_NAME[login.agent] },
        },
        detail: null,
        ways: [
          ...other,
          {
            id: "login",
            label: { key: "needs.login" },
            why: { key: "needs.loginSelf" },
            does: {
              kind: "login",
              host: login.host,
              local: login.local,
              agent: login.agent,
              command: LOGIN_COMMAND[login.agent],
            },
          },
          {
            id: "recheck_login",
            label: { key: "needs.recheckLogin" },
            why: { key: "needs.recheckLoginWhy" },
            does: { kind: "recheck_login", agent: login.agent },
          },
          open,
          // Expired here: an agent session on this machine would hit the same sign-in.
          ...(login.local ? [] : [solve]),
          pause,
        ],
      };
    }
    default:
      return wait.escalated === true
        ? escalatedQuestion(wait, hostLabels, osLabels, [open, solve, pause])
        : null;
  }
}

/** Whether the app can start the sign-in itself: on this machine, for Claude Code. */
export const loginHere = (does: { readonly local: boolean; readonly agent: AgentKind }): boolean =>
  does.local && does.agent === "claude_code";

/**
 * What the stuck row says while the resolver's attempt waits or runs: that it is on it (with its
 * agent once it runs), or when it comes (next, or for the backlog once a slot is free), and why
 * the autopilot gave up (`cause`, already worded).
 */
export function resolverReason(
  resolver: ResolverView,
  cause: string,
  now: number = Date.now(),
): Text {
  // A run says so, also when its agent is not recorded (never "takes it as soon as a slot is
  // free" while it works on it).
  if (resolver.state === "running") {
    return resolver.agent === undefined
      ? { key: "needs.resolverWorking", values: { cause } }
      : { key: "needs.resolverRunning", values: { agent: AGENT_NAME[resolver.agent], cause } };
  }
  // Its last run stopped at its agent's usage limit: it waits calmly for usage, not for a slot.
  if (resolver.usage !== undefined) {
    const until = resolver.usage.until;
    return until === undefined
      ? { key: "needs.resolverUsage", values: { cause } }
      : {
          key:
            resolver.usage.host_time === true
              ? "needs.resolverUsageUntilHostTime"
              : "needs.resolverUsageUntil",
          values: { time: formatSoon(until * 1000, now), cause },
        };
  }
  return resolver.backlog === true
    ? { key: "needs.resolverBacklog", values: { cause } }
    : { key: "needs.resolverQueued", values: { cause } };
}

/**
 * The issue's resolver line (#1493): what was stuck and that the resolver solved it (or found it
 * passed), with when (`time`, already worded); `cause` is the stall's words ([`stallReason`]).
 */
export function resolverDone(done: ResolverDone, cause: string, time: string): Text {
  return {
    key: done.requeued === true ? "needs.resolverPassed" : "needs.resolverSolved",
    values: { cause, time },
  };
}
