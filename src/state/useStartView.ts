// The start's two side jobs (#940): store what the window shows for the next start, and measure
// how long the start took to first content, a complete sidebar and everything loaded.

import { useEffect, useRef } from "react";
import { logStartTimings, saveStartView, type StartTimings } from "../core/api";
import type { RepoModel } from "../core/types";
import type { Freshness, LoadProgress } from "./loading";
import { releasesToStore, useFreshReleases } from "./releaseMemory";
import { composeStartView } from "./startView";
import { useSync } from "./sync";

/** Quiet time before the shown view is stored: a burst of events writes once. */
const SAVE_DELAY_MS = 3_000;

/**
 * Stores the shown view a moment after it changed, once a forge answered since the start (the
 * view from earlier alone is not stored again). At most once per {@link SAVE_DELAY_MS}: a steady
 * stream of events (a start with many repos) still gets its view stored, with the latest state.
 */
export function useStartViewSaver(readModel: readonly RepoModel[]): void {
  const { live, load, accounts, snapshots, counts, earlier } = useSync();
  const fresh = useFreshReleases();
  const releases = releasesToStore(fresh, earlier?.releases ?? null);
  const answered = load.answered.size > 0;
  const latest = useRef({ accounts, snapshots, readModel, counts, releases });
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => {
    latest.current = { accounts, snapshots, readModel, counts, releases };
    if (!live || !answered || timer.current !== undefined) return;
    timer.current = window.setTimeout(() => {
      timer.current = undefined;
      const view = composeStartView(latest.current);
      // Best effort: a failed save only costs the next start its first paint (the core logs it).
      saveStartView(view).catch(() => undefined);
    }, SAVE_DELAY_MS);
  }, [live, answered, accounts, snapshots, readModel, counts, releases]);
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );
}

/** The start's stages so far, in ms since the page began loading. */
interface Stages {
  firstContentMs: number | null;
  sidebarMs: number | null;
  allLoadedMs: number | null;
  logged: boolean;
}

declare global {
  // Read by the browser demo's measurements (docs/startup.md).
  var gitoodoStartTimings: StartTimings | undefined;
}

/**
 * Notes when the window first shows content, when the sidebar names every repo with data (fresh
 * or from earlier, no placeholder left) and when every account answered; logs it once as
 * `start_timings` (docs/logging.md).
 */
export function useStartTimings(
  freshness: ReadonlyMap<string, Freshness>,
  progress: LoadProgress,
): void {
  const { loaded, live, load, accounts } = useSync();
  const stages = useRef<Stages>({
    firstContentMs: null,
    sidebarMs: null,
    allLoadedMs: null,
    logged: false,
  });
  const fromEarlier = useRef(false);

  useEffect(() => {
    if (progress.fromEarlier) fromEarlier.current = true;
    const at = stages.current;
    if (at.logged) return;
    const now = Math.round(performance.now());
    if (loaded && at.firstContentMs === null) at.firstContentMs = now;
    const sidebarDone =
      live &&
      load.expected !== null &&
      progress.unknownAccounts === 0 &&
      ![...freshness.values()].includes("pending");
    if (sidebarDone && at.sidebarMs === null) at.sidebarMs = now;
    if (live && progress.complete && at.allLoadedMs === null) {
      at.allLoadedMs = now;
      at.sidebarMs ??= now;
    }
    const timings: StartTimings = {
      firstContentMs: at.firstContentMs,
      sidebarMs: at.sidebarMs,
      allLoadedMs: at.allLoadedMs,
      accounts: accounts.length,
      repos: freshness.size,
      fromEarlier: fromEarlier.current,
    };
    globalThis.gitoodoStartTimings = timings;
    if (at.allLoadedMs === null) return;
    at.logged = true;
    logStartTimings(timings).catch(() => undefined);
  }, [loaded, live, load.expected, progress, freshness, accounts.length]);
}
