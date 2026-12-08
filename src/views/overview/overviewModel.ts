// What the overview shows (#492): first what needs the user (overdue questions, then the other
// open questions, then pull requests with failing checks), then every other repo with open work,
// then the quiet ones. The repos and failing checks are narrowed to the repos the sidebar filters
// leave visible; what waits for the user is not, so it matches the header's count (#919).

import { isOverdue } from "../../core/listFilter";
import { repoKey, type RepoInfo } from "../../core/repoGroups";
import type { FailedCheck, PullStatus, QuestionEntry, SnapshotEvent } from "../../core/types";
import { waitKind } from "../questions/tasks";

export type AttentionKind = "overdue" | "question" | "checks";

export interface AttentionEntry {
  /** Stable, unique id for keys and test ids. */
  readonly id: string;
  readonly kind: AttentionKind;
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  /** Epoch ms of the start of the wait; 0 for pulls or unknown times. */
  readonly since: number;
  /** What failed and where to look; `null` for questions. */
  readonly failing: FailingChecks | null;
  /** The approval of a foreign contribution: counted apart, never as a question (#705). */
  readonly approval?: boolean;
  /** A task for the human (no question block): counted apart, never as a question. */
  readonly task?: boolean;
}

/** The failed checks of one pull request as a row shows them. */
export interface FailingChecks {
  /** The first failed check; `null` when the forge named none (older data, hidden checks). */
  readonly first: FailedCheck | null;
  /** Further failed checks ("+N"). */
  readonly more: number;
  /** The run page to open: the first failed check's, else the first one with a link. */
  readonly runUrl: string | null;
  /** The pull closes an issue in a repo the orchestrator works on: likely a worker's pull. */
  readonly orchestrated: boolean;
}

/** Sums up the failed checks of `pull`; `orchestratorActive`: the orchestrator works its repo. */
export function failingChecks(pull: PullStatus, orchestratorActive: boolean): FailingChecks {
  const failed = pull.failed_checks ?? [];
  const first = failed[0] ?? null;
  return {
    first,
    more: Math.max(0, failed.length - 1),
    runUrl: first?.url ?? failed.find((c) => c.url !== null)?.url ?? null,
    orchestrated: orchestratorActive && pull.linked_issues.length > 0,
  };
}

interface RestEntry {
  readonly key: string;
  readonly info: RepoInfo;
  readonly inProgress: number;
  readonly review: number;
  readonly blocked: number;
  readonly open: number;
  readonly pulls: number;
}

export interface Overview {
  readonly attention: readonly AttentionEntry[];
  /** Repos with open issues or pulls, newest activity first. */
  readonly rest: readonly RestEntry[];
  /** Visible repos with nothing open. */
  readonly quiet: readonly RepoInfo[];
}

const parseTime = (iso: string): number => {
  const at = Date.parse(iso);
  return Number.isNaN(at) ? 0 : at;
};

const rank: Record<AttentionKind, number> = { overdue: 0, question: 1, checks: 2 };

/**
 * `visible` are the repos left by the sidebar filters, in any order; a `null` set means "all".
 * Answered questions (`isAnswered`) are gone already, as in the questions list.
 */
export function buildOverview(
  snapshots: readonly SnapshotEvent[],
  isAnswered: (account: string, entry: QuestionEntry) => boolean,
  visible: readonly RepoInfo[] | null,
  now: number,
): Overview {
  const infos = visible === null ? null : new Map(visible.map((r) => [r.key, r]));
  const shown = (key: string): boolean => infos === null || infos.has(key);

  const attention: AttentionEntry[] = [];
  const rest: RestEntry[] = [];
  const busy = new Set<string>();
  for (const snap of snapshots) {
    // What waits follows the core's rule for the header and "Asked of me" (#897, #919): only repos
    // with the autopilot on, and no sidebar filter narrows it (docs/counters.md). One number for
    // "needs you" everywhere.
    const scope = snap.autopilot == null ? null : new Set(snap.autopilot);
    for (const entry of snap.questions) {
      const key = repoKey(snap.account, entry.repo);
      if (scope !== null && !scope.has(entry.repo)) continue;
      if (isAnswered(snap.account, entry)) continue;
      const since = parseTime(entry.waiting_since);
      attention.push({
        id: `q:${key}#${String(entry.number)}`,
        // Overdue means what it means in the questions list and the reminders: the question's
        // deadline has passed, not merely a long wait (#337).
        kind: isOverdue(entry, now) ? "overdue" : "question",
        account: snap.account,
        repo: entry.repo,
        number: entry.number,
        title: entry.title,
        url: entry.url,
        since,
        failing: null,
        ...(waitKind(entry) === "approval" ? { approval: true } : {}),
        ...(waitKind(entry) === "task" ? { task: true } : {}),
      });
    }
    for (const row of snap.dashboard) {
      const key = repoKey(snap.account, row.full_name);
      if (!shown(key)) continue;
      // The orchestrator repairs its own pulls (#709): they do not wait for the user.
      const failing = row.pulls.filter(
        (p: PullStatus) => p.checks === "failure" && p.by_orchestrator !== true,
      );
      const active = infos?.get(key)?.state === "active";
      for (const pull of failing) {
        attention.push({
          id: `p:${key}#${String(pull.number)}`,
          kind: "checks",
          account: snap.account,
          repo: row.full_name,
          number: pull.number,
          title: pull.title,
          url: pull.html_url,
          since: 0,
          failing: failingChecks(pull, active),
        });
      }
      const issues = row.issues ?? [];
      if (issues.length === 0 && row.pulls.length === 0) continue;
      const info = infos?.get(key);
      if (!info) continue;
      const count = (s: string): number => issues.filter((i) => i.status.status === s).length;
      busy.add(key);
      rest.push({
        key,
        info,
        inProgress: count("in_progress"),
        review: count("in_review"),
        blocked: count("blocked"),
        open: count("open") + count("needs_user"),
        pulls: row.pulls.length,
      });
    }
  }

  attention.sort((a, b) => {
    if (a.kind !== b.kind) return rank[a.kind] - rank[b.kind];
    if (a.kind !== "checks" && a.since !== b.since) {
      // Oldest wait first; unknown times (0) last.
      if (a.since === 0) return 1;
      if (b.since === 0) return -1;
      return a.since - b.since;
    }
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
  rest.sort((a, b) => {
    const x = a.info.activity ?? 0;
    const y = b.info.activity ?? 0;
    return x !== y ? y - x : a.info.fullName.localeCompare(b.info.fullName);
  });
  const quiet = (visible ?? []).filter((r) => !busy.has(r.key));
  return { attention, rest, quiet };
}

export interface AttentionGroup {
  readonly kind: AttentionKind;
  readonly entries: readonly AttentionEntry[];
}

/**
 * The entries by kind (#337), overdue first, then open questions, then failing checks; each kind
 * once, in the given order, empty kinds left out. The repo page shows them so instead of the same
 * reason on every row.
 */
export function groupAttention(entries: readonly AttentionEntry[]): AttentionGroup[] {
  const order = (Object.keys(rank) as AttentionKind[]).sort((a, b) => rank[a] - rank[b]);
  return order
    .map((kind) => ({ kind, entries: entries.filter((e) => e.kind === kind) }))
    .filter((group) => group.entries.length > 0);
}
