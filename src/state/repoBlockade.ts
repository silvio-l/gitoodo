// A repository whose autopilot is on but where no ready issue can start (#2531). The calm line
// ("they start once a machine is connected") hid that nothing at all happened there; this says it,
// with the most frequent reason and the one fix at hand. Pure: derived from what the read model
// already holds per issue (`host_wait`, readiness), no new data source.

import type { AgentKind, HostWaitReasonKind, IssueModel } from "../core/types";

/**
 * The waits that do not end by themselves: the user (or Gitoodo, on the user's word) has to
 * change something. Waits for a busy machine, a limit, the repository's share, a clean-up or an
 * update are places in the queue and never count. Order breaks ties between equally frequent
 * reasons: the ones with a one-click fix first.
 */
const BLOCKING: readonly HostWaitReasonKind[] = [
  "no_platform",
  "unknown_host",
  "os_mismatch",
  "test_machine",
  "login_expired",
  "tool_missing",
  "offline",
  "agent_missing",
];

/** What the one button does. */
type BlockadeFix =
  /** Removes the `host:`/`os:` labels of the waiting issues now (the dispatcher does it after an hour). */
  | { readonly kind: "labels"; readonly numbers: readonly number[] }
  /** Signs in again (here for Claude Code, else on the worker machines page). */
  | {
      readonly kind: "login";
      readonly local: boolean;
      readonly agent: AgentKind;
      readonly host: string;
    }
  /** "Solve with an agent" on one of the issues. */
  | { readonly kind: "solve"; readonly number: number }
  /** Settings › Worker machines. */
  | { readonly kind: "hosts" };

export interface Blockade {
  readonly reason: HostWaitReasonKind;
  /** Ready issues that wait for `reason`. */
  readonly count: number;
  /** All ready issues, every one of them waiting. */
  readonly total: number;
  readonly fix: BlockadeFix;
  /** The machine settings are worth a second, quieter way (labels that name no machine). */
  readonly alsoHosts: boolean;
}

type Candidate = Pick<IssueModel, "readiness"> &
  Partial<Pick<IssueModel, "host_wait" | "labels" | "number">>;

const isPlacing = (label: string): boolean => {
  const lower = label.toLowerCase();
  return lower.startsWith("host:") || lower.startsWith("os:");
};

const LABEL_REASONS: ReadonlySet<HostWaitReasonKind> = new Set([
  "no_platform",
  "unknown_host",
  "os_mismatch",
  // Pinned to a test machine: without the label it runs on a worker machine.
  "test_machine",
]);

/**
 * The blockade of an active repository, or `null` while an issue runs or can start (the calm
 * display stays). Blocked means: at least one ready issue, none in progress, and every ready
 * issue waits for something that does not end by itself.
 */
export function repoBlockade(issues: readonly Candidate[]): Blockade | null {
  if (issues.some((i) => i.readiness === "in-progress")) return null;
  const ready = issues.filter((i) => i.readiness === "ready");
  if (ready.length === 0) return null;
  const reasons = new Map<HostWaitReasonKind, Candidate[]>();
  for (const issue of ready) {
    const reason = issue.host_wait?.reason;
    if (reason === undefined || !BLOCKING.includes(reason)) return null;
    reasons.set(reason, [...(reasons.get(reason) ?? []), issue]);
  }
  const top = [...reasons.entries()].sort(
    ([a, x], [b, y]) => y.length - x.length || BLOCKING.indexOf(a) - BLOCKING.indexOf(b),
  )[0];
  if (top === undefined) return null;
  const [reason, waiting] = top;
  return {
    reason,
    count: waiting.length,
    total: ready.length,
    fix: fixOf(reason, waiting),
    alsoHosts: LABEL_REASONS.has(reason),
  };
}

function fixOf(reason: HostWaitReasonKind, waiting: readonly Candidate[]): BlockadeFix {
  if (LABEL_REASONS.has(reason)) {
    const numbers = waiting
      .filter((i) => (i.labels ?? []).some(isPlacing))
      .flatMap((i) => (i.number === undefined ? [] : [i.number]));
    if (numbers.length > 0) return { kind: "labels", numbers };
  }
  if (reason === "login_expired") {
    const login = waiting.find((i) => i.host_wait?.login !== undefined)?.host_wait?.login;
    if (login !== undefined) {
      return { kind: "login", local: login.local, agent: login.agent, host: login.host };
    }
  }
  if (reason === "tool_missing") {
    const number = waiting.find((i) => i.number !== undefined)?.number;
    if (number !== undefined) return { kind: "solve", number };
  }
  return { kind: "hosts" };
}
