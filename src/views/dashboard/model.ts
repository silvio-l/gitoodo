// Table logic of "Leitstand": one row per account and repo, totals per label, the headline
// sentence and how each count is drawn (tone and bar stack height).

import type {
  AccountConfig,
  IssueRow,
  LabelCount,
  PullStatus,
  SnapshotEvent,
} from "../../core/types";

/** Catalog label of issues waiting for the human; the only magenta column. Legacy names are not
 * recognised (#467); the activation preview migrates them. */
const MINE_LABEL = "needs-human";

/** grey = neutral state, ink = blocked, magenta = waiting for me. */
export type Tone = "neutral" | "blocked" | "mine";

export function labelTone(label: string): Tone {
  if (label === MINE_LABEL) return "mine";
  if (isBlocked(label)) return "blocked";
  return "neutral";
}

function isBlocked(label: string): boolean {
  return label === "blocked";
}

function isInProgress(label: string): boolean {
  return label === "in-progress";
}

/** Bars in a cell: one per open issue, capped at three. The number stays the truth. */
export function stackHeight(count: number): 0 | 1 | 2 | 3 {
  if (count <= 0) return 0;
  if (count >= 3) return 3;
  return count === 1 ? 1 : 2;
}

export interface DashboardRow {
  /** Stable across syncs: account and repo. */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  /** Count per label, in the column order of the table; missing labels as `null`. */
  readonly cells: readonly (LabelCount | null)[];
  /** Open issues waiting for the human; shows the magenta marker when > 0. */
  readonly mine: number;
  /** Last sync of the account failed; the row shows older numbers. */
  readonly stale: boolean;
  /** Open pull requests of the repo, ascending by number. */
  readonly pulls: readonly PullStatus[];
  /** Open issues with their status, ascending by number; empty without status data. */
  readonly issues: readonly IssueRow[];
}

export interface Dashboard {
  /** Column labels in the order the core sends them. */
  readonly labels: readonly string[];
  readonly rows: readonly DashboardRow[];
  /** Sum per column, same order as `labels`. */
  readonly totals: readonly number[];
}

export function buildDashboard(
  snapshots: readonly SnapshotEvent[],
  accounts: readonly AccountConfig[],
): Dashboard {
  const labels: string[] = [];
  for (const snapshot of snapshots) {
    for (const repo of snapshot.dashboard) {
      for (const count of repo.counts) {
        if (!labels.includes(count.label)) labels.push(count.label);
      }
    }
  }
  const order = (account: string) => {
    const i = accounts.findIndex((a) => a.id === account);
    return i === -1 ? accounts.length : i;
  };
  const rows: DashboardRow[] = [];
  for (const snapshot of [...snapshots].sort((a, b) => order(a.account) - order(b.account))) {
    for (const repo of snapshot.dashboard) {
      const cells = labels.map((label) => repo.counts.find((c) => c.label === label) ?? null);
      rows.push({
        key: `${snapshot.account}\u0000${repo.full_name}`,
        account: snapshot.account,
        repo: repo.full_name,
        cells,
        mine: repo.counts.find((c) => c.label === MINE_LABEL)?.open ?? 0,
        stale: snapshot.error !== null,
        pulls: repo.pulls,
        issues: repo.issues ?? [],
      });
    }
  }
  return withRows({ labels, rows, totals: [] }, rows);
}

/** The dashboard limited to (filtered, sorted) rows; totals and so the headline follow them. */
export function withRows(dashboard: Dashboard, rows: readonly DashboardRow[]): Dashboard {
  const totals = dashboard.labels.map((_, i) =>
    rows.reduce((sum, row) => sum + (row.cells[i]?.open ?? 0), 0),
  );
  return { labels: dashboard.labels, rows, totals };
}

export type HeadlinePart =
  | { readonly kind: "blocked"; readonly count: number }
  | { readonly kind: "inProgress"; readonly count: number }
  | { readonly kind: "open"; readonly count: number }
  | { readonly kind: "quiet" };

/**
 * The sentence above the table: blocked and in-progress totals where non-zero ("5 blockiert,
 * 6 in Arbeit"); otherwise the open issue total, or "quiet" when nothing is open.
 */
export function headline(dashboard: Dashboard): HeadlinePart[] {
  const sum = (match: (label: string) => boolean) =>
    dashboard.labels.reduce(
      (s, label, i) => s + (match(label) ? (dashboard.totals[i] ?? 0) : 0),
      0,
    );
  const parts: HeadlinePart[] = [];
  const blocked = sum(isBlocked);
  const inProgress = sum(isInProgress);
  if (blocked > 0) parts.push({ kind: "blocked", count: blocked });
  if (inProgress > 0) parts.push({ kind: "inProgress", count: inProgress });
  if (parts.length > 0) return parts;
  // The core provides one entry per open issue, regardless of its label count.
  const open = dashboard.rows.reduce((sum, row) => sum + row.issues.length, 0);
  return [open > 0 ? { kind: "open", count: open } : { kind: "quiet" }];
}

/** Open issues of a row over all its status columns. */
export function rowOpen(row: DashboardRow): number {
  return row.cells.reduce((sum, cell) => sum + (cell?.open ?? 0), 0);
}

/**
 * Splits the shown rows into those with at least one open issue and the quiet rest, which the
 * table folds away by default. Both keep the incoming order.
 */
export function splitQuiet(rows: readonly DashboardRow[]): {
  readonly active: readonly DashboardRow[];
  readonly quiet: readonly DashboardRow[];
} {
  const active: DashboardRow[] = [];
  const quiet: DashboardRow[] = [];
  for (const row of rows) (rowOpen(row) > 0 ? active : quiet).push(row);
  return { active, quiet };
}

/**
 * One word for a pull request's state, worst first: red gate, merge conflict, gate running,
 * merge blocked by rules, ready to merge; "open" when the forge has not decided yet.
 */
export type PullVerdict = "failing" | "conflict" | "running" | "blocked" | "ready" | "open";

export function pullVerdict(pull: PullStatus): PullVerdict {
  if (pull.checks === "failure") return "failing";
  if (pull.mergeable === "conflict") return "conflict";
  if (pull.checks === "pending") return "running";
  if (pull.mergeable === "blocked") return "blocked";
  if (pull.mergeable === "yes") return "ready";
  return "open";
}

export interface PullItem {
  /** Stable across syncs: account, repo and number. */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly pull: PullStatus;
  readonly verdict: PullVerdict;
}

const VERDICT_ORDER: readonly PullVerdict[] = [
  "failing",
  "conflict",
  "running",
  "blocked",
  "open",
  "ready",
];

/**
 * The open pull requests of the shown rows, the ones needing attention first (red gate,
 * conflict, running, blocked, undecided, ready); rows keep their order within a verdict.
 */
export function pullItems(rows: readonly DashboardRow[]): PullItem[] {
  const items = rows.flatMap((row) =>
    row.pulls.map((pull) => ({
      key: `${row.key}\u0000${String(pull.number)}`,
      account: row.account,
      repo: row.repo,
      pull,
      verdict: pullVerdict(pull),
    })),
  );
  return items
    .map((item, index) => ({ item, index }))
    .sort(
      (a, b) =>
        VERDICT_ORDER.indexOf(a.item.verdict) - VERDICT_ORDER.indexOf(b.item.verdict) ||
        a.index - b.index,
    )
    .map(({ item }) => item);
}
