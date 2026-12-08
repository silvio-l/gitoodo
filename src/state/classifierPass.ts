// How far the classifier's look through the issues is (#1421, #1422, docs/startup.md). Everything
// the window shows from the classifier's picture (the queue, the board, "Synced") is only known
// once its pass is through: until then a queue is not empty, it is still being read. The
// classifier publishes repository by repository, each with its `polled_at`, and the whole model
// gets its `polled_at` only at the end of a pass. The count goes against the poll's own plan
// (`PassProgress`): the repositories it reads, fixed once every account listed them, never the
// repositories published so far. Pure; `classifierPassStore.ts` keeps it current.

import type { PassProgress, ReadModel } from "../core/types";

export interface ClassifierPass {
  /** The pass is through: the model's `polled_at` is set. */
  readonly complete: boolean;
  /** Repositories read in this run of the classifier. */
  readonly done: number;
  /** Repositories the pass reads; `0` while that is not known yet. */
  readonly total: number;
  /** Every repository is read and the pass stores what it found: no count tells that part. */
  readonly finishing: boolean;
  /** `account/owner/name` of each repository read in this run. */
  readonly read: ReadonlySet<string>;
  /** Epoch ms the last whole pass ended; `null` before the first. */
  readonly polledAt: number | null;
}

const repoKey = (account: string, fullName: string) => `${account}/${fullName}`;

/** The pass's count: its own plan while it runs, else what the model tells for certain. */
function passCount(
  model: ReadModel,
  read: number,
  progress: PassProgress | null | undefined,
): { readonly done: number; readonly total: number; readonly finishing: boolean } {
  if (progress?.running === true) {
    // The total is known once no account is left to list; until then only that it runs.
    const total = (progress.unlisted ?? 0) === 0 ? (progress.planned ?? 0) : 0;
    const done = Math.min(progress.read ?? 0, total > 0 ? total : Number.MAX_SAFE_INTEGER);
    return {
      done: total > 0 ? done : 0,
      total,
      finishing: progress.finishing === true || (total > 0 && done >= total),
    };
  }
  // Without the plan (an older classifier): a model kept from an earlier run names every
  // repository, so its size is the total; one that grows repo by repo tells no total.
  const kept = model.repos.some((repo) => repo.polled_at === undefined || repo.polled_at === null);
  return kept ? { done: read, total: model.repos.length, finishing: false } : NO_COUNT;
}

const NO_COUNT = { done: 0, total: 0, finishing: false } as const;

export function classifierPass(model: ReadModel, progress?: PassProgress | null): ClassifierPass {
  const complete = model.polled_at !== undefined && model.polled_at !== null;
  const read = new Set(
    model.repos
      .filter((repo) => complete || (repo.polled_at !== undefined && repo.polled_at !== null))
      .map((repo) => repoKey(repo.account_id, repo.full_name)),
  );
  const polledAt = complete ? Date.parse(model.polled_at ?? "") : Number.NaN;
  const count = complete
    ? { done: read.size, total: model.repos.length, finishing: false }
    : passCount(model, read.size, progress);
  return {
    complete,
    ...count,
    read,
    polledAt: Number.isNaN(polledAt) ? null : polledAt,
  };
}

/**
 * Whether the picture of `scope` (one repository, or all with `null`) is known: the pass is
 * through, or that repository was read in this run. `null` (no classifier, e.g. direct mode)
 * waits for nothing; `undefined` (the classifier did not answer yet) is not known.
 */
export function passKnows(
  pass: ClassifierPass | null | undefined,
  scope: { readonly account: string; readonly repo: string } | null,
): boolean {
  if (pass === undefined) return false;
  if (pass === null || pass.complete) return true;
  return scope !== null && pass.read.has(repoKey(scope.account, scope.repo));
}
