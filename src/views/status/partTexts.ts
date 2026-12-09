// Texts for the parts of the status (#519, #885): names, problems and who a message concerns,
// shared by the status page and the hint at the affected repository.

import { formatAge, formatElapsed, formatSoon, t, tp, type MessageKey } from "../../i18n";
import { diskTitle, unlinkedFileText } from "../shell/disk";
import { hostWaitStatusText } from "./hostWaitText";
import { readableIssue } from "./hygiene";
import type { ComponentId, LastError, MachineParams, Problem } from "./model";

export const COMPONENT_NAMES: Record<ComponentId, MessageKey> = {
  app_sync: "health.componentAppSync",
  classifier: "health.componentClassifier",
  dispatcher: "health.componentDispatcher",
  workers: "health.componentWorkers",
  keychain: "health.componentKeychain",
  triage: "health.componentTriage",
  resolver: "health.componentResolver",
};

const PROBLEM_TEXT: Record<Problem, MessageKey> = {
  keychain_approval: "health.problemKeychainApproval",
  keychain_denied: "health.problemKeychainDenied",
  token_missing: "health.problemTokenMissing",
  token_rejected: "health.problemTokenRejected",
  missing_scope: "health.problemMissingScope",
  agent_login: "health.problemAgentLogin",
  agent_missing: "health.problemAgentMissing",
  network: "health.problemNetwork",
  forge_server: "health.problemForgeServer",
  delivery: "health.problemDelivery",
  rate_limited: "health.problemRateLimited",
  other: "health.problemOther",
  service_stopped: "health.problemServiceStopped",
  classifier_down: "health.problemClassifierDown",
  host_wait: "health.problemHostWait",
  disk_low: "hygiene.diskLowWorkers",
  disk_critical: "storage.diskCriticalWorkers",
  start_failed: "health.problemStartFailed",
  // Without the repository its own text cannot name it; the general one says the same.
  no_checkout: "health.problemStartFailed",
  outdated_build: "health.problemOutdatedBuild",
  host_signed_out: "health.problemHostSignedOut",
  login_items_approval: "health.problemLoginItems",
  desktop_permission: "health.problemDesktopPermission",
  desktop_session: "health.problemDesktopSession",
  step_no_model: "health.problemStepNoModel",
  step_failing: "health.problemStepFailing",
  step_budget: "health.problemStepBudget",
  step_stuck: "health.problemStepStuck",
};

/** A step's repeated failure by its cause code; others read the general text. */
const STEP_CAUSE: Readonly<Record<string, MessageKey>> = {
  timeout: "health.problemStepTimeout",
  invalid: "health.problemStepInvalid",
  attempts: "health.problemStepAttempts",
  runaway: "health.problemStepRunaway",
  login: "health.problemStepLogin",
  model: "health.problemStepModel",
  unsupported: "health.problemStepUnsupported",
};

/** A machine's problem with the machine, agent and repository it names (#965). */
const ON_HOST: Partial<Record<Problem, MessageKey>> = {
  agent_missing: "health.problemAgentMissingOn",
  agent_login: "health.problemAgentLoginOn",
  start_failed: "health.problemStartFailedOn",
  delivery: "health.problemDeliveryOn",
  no_checkout: "health.problemNoCheckoutOn",
  outdated_build: "health.problemOutdatedBuildOn",
  host_signed_out: "health.problemHostSignedOutOn",
};

/** The permissions as macOS (and the skill page) name them. */
const PERMISSION_NAMES: Readonly<Record<string, MessageKey>> = {
  accessibility: "skills.permAccessibility",
  screen_recording: "skills.permScreen",
  interactive_session: "skills.permSession",
  session_stuck: "skills.permStuck",
};

/** A missing desktop permission of the workers, here or on a worker machine (#1451). */
function desktopPermissionText(params: MachineParams | undefined): string {
  const name = params?.permission ?? "";
  const key = PERMISSION_NAMES[name];
  const permission = key === undefined ? name : t(key);
  if (params?.host !== undefined) {
    return t("health.problemDesktopPermissionOn", { host: params.host, permission });
  }
  return t(
    params?.stale === true
      ? "health.problemDesktopPermissionStale"
      : "health.problemDesktopPermission",
    { permission },
  );
}

/**
 * The text of a part's problem; a host wait says what waits and why, with the machine
 * (#1643), when the part carries its summary.
 */
export function lastErrorText(
  error: Pick<LastError, "problem" | "count" | "params" | "hostWaits" | "diskAlert">,
): string {
  if (error.problem === "host_wait" && error.hostWaits !== undefined) {
    return hostWaitStatusText(error.hostWaits);
  }
  const disk = error.diskAlert;
  if (disk?.unlinkedFile !== undefined) {
    return `${diskTitle(disk)}. ${unlinkedFileText(disk.unlinkedFile)}`;
  }
  return problemText(error.problem, error.count, error.params);
}

export function problemText(
  problem: Problem,
  count: number | undefined,
  params?: MachineParams,
): string {
  if (problem === "host_wait") return tp("health.hostWaitCount", count ?? 1);
  if (problem === "desktop_permission") return desktopPermissionText(params);
  if (problem === "desktop_session") {
    return t(
      params?.permission === "session_stuck"
        ? "health.problemDesktopStuck"
        : "health.problemDesktopSession",
      { host: params?.host ?? "" },
    );
  }
  if (problem === "step_failing") {
    return t(STEP_CAUSE[params?.reason ?? ""] ?? "health.problemStepFailing", {
      agent: params?.agent ?? t("health.theAgent"),
    });
  }
  if (problem === "step_stuck") return stuckText(params?.since ?? null, Date.now());
  if (problem === "step_budget") {
    const now = Date.now();
    return t("health.problemStepBudget", { time: formatSoon(params?.until ?? now, now) });
  }
  if (params === undefined) return t(PROBLEM_TEXT[problem]);
  // The reason itself is English and technical: the texts name what to do, never it (#1466).
  const values = {
    host: params.host ?? "",
    agent: params.agent ?? t("health.theAgent"),
    repo: params.repo ?? "",
  };
  if (params.cause === "start_confirmation") {
    return t(
      params.host === undefined
        ? "health.problemStartConfirmation"
        : "health.problemStartConfirmationOn",
      values,
    );
  }
  // The copy for a worker machine failed here, as git on this computer cannot reach the forge
  // (#2068): the fix is on this computer, not on the worker machine.
  if (params.cause === "local_git_network" && params.host !== undefined) {
    return t("health.problemLocalGitNetworkOn", values);
  }
  // The log line is the agent's own: isolated, so it keeps its direction inside the sentence.
  if (problem === "start_failed" && params.exit !== undefined) {
    return t("health.problemStartExits", {
      ...values,
      host: params.exit.machine,
      line: `\u2068${params.exit.line}\u2069`,
    });
  }
  // Without the agent's name a worker machine's fault names "the coding agent".
  const remote = params.host === undefined ? undefined : ON_HOST[problem];
  if (remote !== undefined) return t(remote, values);
  if (problem === "agent_missing" && params.agent !== undefined) {
    return t("health.problemAgentMissingNamed", values);
  }
  if (problem === "no_checkout") return t("health.problemNoCheckout", values);
  return t(PROBLEM_TEXT[problem]);
}

/**
 * What a running step did last, short (#837): "last #45 3 min ago · 2 waiting"; the issue by
 * its repository name and number, the owner left out.
 */
export function stepActivityText(
  note: {
    readonly issue: string | null;
    readonly at: number | null;
    readonly waiting: number;
    readonly current?: string | null;
    readonly host?: string | null;
    readonly since?: number | null;
    readonly held?: boolean;
    readonly slot?: boolean;
  },
  now: number,
): string {
  const parts: string[] = [];
  const current = shortIssue(note.current ?? null);
  const last = shortIssue(note.issue);
  if (current !== null) {
    const host = note.host ?? null;
    parts.push(
      host === null
        ? t("health.stepWorking", { issue: current })
        : t("health.stepWorkingOn", { issue: current, host }),
    );
    const since = note.since ?? null;
    if (since !== null) {
      parts.push(t("health.stepSince", { age: formatElapsed(Math.max(0, now - since)) }));
    }
  } else if (last !== null && note.at !== null) {
    parts.push(t("health.stepLast", { issue: last, age: formatAge(Math.max(0, now - note.at)) }));
  }
  if (note.held === true) parts.push(t("health.stepHeld"));
  if (note.waiting > 0) parts.push(tp("health.stepWaiting", note.waiting));
  if (note.waiting > 0 && note.slot === true) parts.push(t("health.stepWaitsSlot"));
  return parts.join(" · ");
}

/** The details of a step's line on hover: how many system slots are in use. */
export function stepSystemText(
  system: { readonly total: number; readonly used: number } | null | undefined,
): string | undefined {
  if (system === null || system === undefined || system.total === 0) return undefined;
  return t("health.stepSystemSlots", { used: system.used, total: system.total });
}

/** An issue key as its repository name and number ("web #45"), the owner left out. */
function shortIssue(key: string | null): string | null {
  const match = key === null ? null : /^[^/]+\/[^/]+\/([^#]+)#(\d+)$/.exec(key);
  return match === null ? null : `${match[1] ?? ""} #${match[2] ?? ""}`;
}

/**
 * Who a message concerns, never as a raw id (#735): an account by its name and forge host, an
 * issue key (`<account>/<owner/repo>#<n>`) as `owner/repo #n`.
 */
export function subjectText(
  subject: string,
  accounts: readonly { readonly id: string; readonly label: string; readonly base_url: string }[],
): string {
  const account = accounts.find((a) => a.id === subject);
  if (account !== undefined) {
    let host = account.base_url;
    try {
      host = new URL(account.base_url).host || account.base_url;
    } catch {
      // Not a URL: shown as it is.
    }
    return account.label === "" ? host : t("health.subjectAccount", { name: account.label, host });
  }
  return readableIssue(subject);
}

/** How long the stuck line of a step waits (#1471), for `step_stuck`'s text. */
function stuckText(since: number | null, now: number): string {
  return t("health.problemStepStuck", { age: formatElapsed(Math.max(0, now - (since ?? now))) });
}
