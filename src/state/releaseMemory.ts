// The release planning's last fresh report (#1694), kept for the view from earlier: the release
// view writes it on every answer, the start view's saver stores it with the rest.

import { useSyncExternalStore } from "react";
import type { ReleaseReport } from "../core/types";
import type { EarlierReleases } from "./startView";

let latest: EarlierReleases | null = null;
const listeners = new Set<() => void>();

/** Notes a fresh release report, read at `at` (epoch ms). */
export function rememberReleases(report: ReleaseReport, at: number = Date.now()): void {
  latest = { at, report };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function snapshot(): EarlierReleases | null {
  return latest;
}

/** The last fresh release report this session; `null` before the release view answered. */
export function useFreshReleases(): EarlierReleases | null {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

/**
 * The releases the next start shows: this session's fresh report, else the one from earlier with
 * its own time (a session that never opened the release view keeps it).
 */
export function releasesToStore(
  fresh: EarlierReleases | null,
  earlier: EarlierReleases | null,
): EarlierReleases | null {
  return fresh ?? earlier;
}
