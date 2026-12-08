// The local-copy plan of the setup assistant for every repo adopted in this run (#590): what each
// repo's copy is (found, will be cloned, skipped, cloning, failed), which repos the user ticked,
// and how far the clones are. Pure, table-tested; nothing here clones or writes.

import type { ActiveRepo, CloneJob, CopyRepo } from "../../core/api";

export const copyKey = (r: CopyRepo): string => `${r.account}\n${r.repo}`;

type CopyState =
  /** The repo is not among the active repos of the last check yet. */
  | { readonly kind: "checking" }
  /** A copy of this repo is there (found, own path or clone folder). */
  | { readonly kind: "ready" }
  /** The folder holds something else; Gitoodo leaves it as it is. */
  | { readonly kind: "blocked" }
  /** No copy yet; cloned once the user confirms. */
  | { readonly kind: "planned" }
  /** No copy yet; the user unticked it. */
  | { readonly kind: "skipped" }
  | { readonly kind: "queued" }
  | { readonly kind: "running"; readonly percent: number }
  | { readonly kind: "failed"; readonly error: string }
  /** The clone finished; the next check shows the copy. */
  | { readonly kind: "cloned" };

export interface CopyRow extends CopyRepo {
  readonly key: string;
  /** The assistant's target: the first worker needs its copy, so it cannot be skipped. */
  readonly required: boolean;
  readonly copy: ActiveRepo | null;
  readonly state: CopyState;
}

/** The newest clone job per repo; a retry appends a job, so the last one counts. */
function latestJobs(jobs: readonly CloneJob[]): ReadonlyMap<string, CloneJob> {
  const latest = new Map<string, CloneJob>();
  for (const job of jobs) latest.set(copyKey(job), job);
  return latest;
}

function stateOf(copy: ActiveRepo | null, job: CloneJob | undefined, skipped: boolean): CopyState {
  if (job?.state === "queued") return { kind: "queued" };
  if (job?.state === "running") return { kind: "running", percent: job.percent };
  if (copy === null) return { kind: "checking" };
  if (copy.clone.state === "ready") return { kind: "ready" };
  if (copy.clone.state !== "missing") return { kind: "blocked" };
  if (skipped) return { kind: "skipped" };
  if (job?.state === "failed") return { kind: "failed", error: job.error ?? "" };
  if (job?.state === "done") return { kind: "cloned" };
  return { kind: "planned" };
}

/** One row per repo, in the given order (the target first), each with its copy and clone. */
export function copyRows(
  repos: readonly CopyRepo[],
  copies: readonly ActiveRepo[],
  skipped: ReadonlySet<string>,
  jobs: readonly CloneJob[],
  required: string | null,
): CopyRow[] {
  const latest = latestJobs(jobs);
  const seen = new Set<string>();
  return repos.flatMap((r) => {
    const key = copyKey(r);
    if (seen.has(key)) return [];
    seen.add(key);
    const copy = copies.find((c) => c.account_id === r.account && c.full_name === r.repo) ?? null;
    const isRequired = key === required;
    return [
      {
        account: r.account,
        repo: r.repo,
        key,
        required: isRequired,
        copy,
        state: stateOf(copy, latest.get(key), !isRequired && skipped.has(key)),
      },
    ];
  });
}

/** Rows the user may tick or untick: no copy yet, no clone running, not the target. */
export function selectable(row: CopyRow): boolean {
  return (
    !row.required &&
    (row.state.kind === "planned" || row.state.kind === "skipped" || row.state.kind === "failed")
  );
}

export function toggleSkip(skipped: ReadonlySet<string>, key: string): Set<string> {
  const next = new Set(skipped);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return next;
}

/** "Select all": every selectable row will be cloned. */
export function selectAll(skipped: ReadonlySet<string>, rows: readonly CopyRow[]): Set<string> {
  const next = new Set(skipped);
  for (const row of rows) if (selectable(row)) next.delete(row.key);
  return next;
}

/** "Select none": every selectable row is skipped. */
export function selectNone(skipped: ReadonlySet<string>, rows: readonly CopyRow[]): Set<string> {
  const next = new Set(skipped);
  for (const row of rows) if (selectable(row)) next.add(row.key);
  return next;
}

/** What "Clone" queues: the ticked repos without a copy, never a skipped or failed one. */
export function toClone(rows: readonly CopyRow[]): CopyRow[] {
  return rows.filter((r) => r.state.kind === "planned");
}

/**
 * Rows that keep the step open: a copy still to clone, cloning or failed, and before the user
 * confirmed also the skipped ones, so unticking alone never moves the assistant on.
 */
export function pendingCopies(rows: readonly CopyRow[], confirmed: boolean): number {
  return rows.filter((r) => {
    switch (r.state.kind) {
      case "planned":
      case "queued":
      case "running":
      case "failed":
      case "cloned":
        return true;
      case "skipped":
        return !confirmed;
      case "checking":
      case "ready":
      case "blocked":
        return false;
    }
  }).length;
}

export interface CloneProgress {
  readonly total: number;
  readonly done: number;
  readonly failed: number;
  /** 0 to 100, each started clone weighing the same. */
  readonly percent: number;
  readonly active: boolean;
}

/** Progress of the clones started in this step; `null` before the first one. */
export function cloneProgress(
  rows: readonly CopyRow[],
  started: ReadonlySet<string>,
): CloneProgress | null {
  const mine = rows.filter((r) => started.has(r.key) && r.state.kind !== "skipped");
  if (mine.length === 0) return null;
  let done = 0;
  let failed = 0;
  let sum = 0;
  let active = false;
  for (const r of mine) {
    switch (r.state.kind) {
      case "ready":
      case "cloned":
        done += 1;
        sum += 100;
        break;
      case "failed":
        failed += 1;
        sum += 100;
        break;
      case "running":
        active = true;
        sum += r.state.percent;
        break;
      case "queued":
        active = true;
        break;
      default:
        break;
    }
  }
  return {
    total: mine.length,
    done,
    failed,
    percent: Math.round(sum / mine.length),
    active,
  };
}
