// The one line every list shows in place while it still loads (#1421, docs/startup.md): what
// loads, how far ("12/33 Repos (36 %)") and a slim bar, until the list has its data. It counts the
// same repositories as the start dialog. Pure: the load progress goes in, the line comes out;
// `LoadLine.tsx` renders it.

import type { ClassifierPass } from "./classifierPass";
import type { LoadProgress } from "./loading";

export interface LoadLineModel {
  /** Repositories through; meaningful only with a `total`. */
  readonly done: number;
  /** Repositories to load; `null` while that is not known or the list waits for something else. */
  readonly total: number | null;
  /** Whole percent of `done` of `total`, rounded down (never 100 before the last one). */
  readonly percent: number | null;
}

/**
 * The line of a list: `null` once nothing loads. `pending`: the list waits for its own source
 * as well (the dispatcher, the release plan), so it says "loads" after the repositories are in.
 */
export function loadLine(progress: LoadProgress, pending = false): LoadLineModel | null {
  if (progress.complete) return pending ? { done: 0, total: null, percent: null } : null;
  const total = progress.total !== null && progress.total > 0 ? progress.total : null;
  if (total === null) return { done: progress.loaded, total: null, percent: null };
  const done = Math.min(progress.loaded, total);
  return { done, total, percent: Math.floor((done / total) * 100) };
}

/**
 * The line of the classifier's picture (queue, board, release plan): `null` once its pass is
 * through or without a classifier; otherwise "12/33 repos" of that pass, without a count while
 * it knows no repository yet. `pending` keeps it while the list waits for its own source.
 */
export function passLine(
  pass: ClassifierPass | null | undefined,
  pending = false,
): LoadLineModel | null {
  if (pass === null || pass?.complete === true) {
    return pending ? { done: 0, total: null, percent: null } : null;
  }
  // Not asked yet, no total known yet, or past the last repository (the pass stores what it
  // found): loading, without a count that would sit at 100 %.
  if (pass === undefined || pass.total === 0 || pass.finishing) {
    return { done: 0, total: null, percent: null };
  }
  const done = Math.min(pass.done, pass.total);
  return { done, total: pass.total, percent: Math.floor((done / pass.total) * 100) };
}

/**
 * The status bar (#1421): "Synced" only once the window has every account's answer and the
 * classifier's pass is through; until then how far, first of the window's own load, then of
 * the classifier's look through the issues.
 */
export function syncLine(
  progress: LoadProgress,
  pass: ClassifierPass | null | undefined,
): LoadLineModel | null {
  if (!progress.complete) return loadLine(progress);
  return passLine(pass);
}
