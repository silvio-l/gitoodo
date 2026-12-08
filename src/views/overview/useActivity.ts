// Reads the overview's daily activity (#736) for the repos it shows: a year of days for the heat
// map (#485), of which the last twelve weeks feed the bars, the tiles and the answer time. Once
// per scope and day, again
// every ten minutes and on "Try again". The core answers within about two seconds with what it
// has (its disk copy from the last run, the repos read so far); while repos are still being read
// the hook asks again every second, so the chart fills in instead of waiting for the slowest
// repo (#337). Coming back to the page shows the figures of its last visit (or of the last start)
// at once from the page cache, and the fresh read replaces them (#1659).

import { useEffect, useMemo, useState } from "react";
import { activityMetrics } from "../../core/api";
import type { DayActivity } from "../../core/api";
import type { RepoInfo } from "../../core/repoGroups";
import { pageCache } from "../../state/pageCache";
import { useWeekStartDay } from "../../ui/useWeekStart";
import { scopeOf, type ScopeRepo } from "../dashboard/throughputModel";
import {
  HEAT_WEEKS,
  activityDays,
  activityLoad,
  recentReport,
  recentStart,
  type ActivityLoad,
} from "./dashboardModel";
import { ACTIVITY_PAGE, activityKey, isKeptActivity, keptActivity } from "./cachedFigures";

const REFRESH_MS = 10 * 60_000;
/** Pause between two asks while repos are still being read. */
const POLL_MS = 1_000;
/** The core gives up on a repo after two minutes; asking stops a little later in any case. */
const POLL_FOR_MS = 3 * 60_000;
const SEP = "\u0000";
const JOIN = "\u0001";

/** The figures kept for `key`, as a load to show until the fresh read answers. */
function keptLoad(key: string, length: number): ActivityLoad | null {
  const data = pageCache.read(ACTIVITY_PAGE, key, isKeptActivity(length));
  return data === null ? null : { state: "ready", data };
}

function parseScope(key: string): ScopeRepo[] {
  if (key === "") return [];
  return key.split(JOIN).map((entry) => {
    const [account = "", repo = ""] = entry.split(SEP);
    return { account, repo };
  });
}

export interface Activity {
  /** Local midnights of the last twelve weeks, oldest first, today last. */
  readonly days: readonly Date[];
  /** The activity of `days`; the answer count and median cover the same weeks. */
  readonly load: ActivityLoad;
  /** Local midnights of the heat map's year, oldest first, today last. */
  readonly yearDays: readonly Date[];
  /** One entry per day of `yearDays` once `load` is ready, else `null`. */
  readonly year: readonly DayActivity[] | null;
  readonly retry: () => void;
}

export function useActivity(
  repos: readonly Pick<RepoInfo, "account" | "fullName">[],
  ready: boolean,
  now: number,
): Activity {
  const scopeKey = scopeOf(repos.map((r) => ({ account: r.account, repo: r.fullName })))
    .map((r) => `${r.account}${SEP}${r.repo}`)
    .join(JOIN);
  // Rebuilt only when the key changes, so a new array with the same repos does not refetch.
  const scope = useMemo(() => parseScope(scopeKey), [scopeKey]);
  const today = new Date(now);
  const dayKey = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
  // The setting, else the system region (en-US: Sunday), not the app language (#1679).
  const firstDay = useWeekStartDay();
  const yearDays = useMemo(
    () => activityDays(new Date(dayKey), firstDay, HEAT_WEEKS),
    [dayKey, firstDay],
  );
  const days = useMemo(() => yearDays.slice(recentStart(yearDays.length)), [yearDays]);
  const round = Math.floor(now / REFRESH_MS);
  const key = activityKey(scopeKey, yearDays);
  const [load, setLoad] = useState<ActivityLoad>(
    () => keptLoad(key, yearDays.length) ?? { state: "loading" },
  );
  // Another scope or day shows its kept figures at once, if there are any.
  const [loadKey, setLoadKey] = useState(key);
  if (loadKey !== key) {
    setLoadKey(key);
    const kept = keptLoad(key, yearDays.length);
    if (kept !== null) setLoad(kept);
  }
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!ready || scope.length === 0) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const started = Date.now();
    // The last numbers stay while a new round loads, so the page does not flicker.
    const ask = () => {
      activityMetrics(
        scope,
        yearDays.map((d) => d.toISOString()),
        new Date().toISOString(),
        days[0]?.toISOString(),
      ).then(
        (report) => {
          if (!current) return;
          const next = activityLoad(report);
          setLoad(next);
          // Only a read that is through: part of the repos would show too low figures next time.
          const through = report.progress.pending === 0;
          if (next.state === "ready" && through && report.days.length === yearDays.length) {
            pageCache.write(ACTIVITY_PAGE, key, keptActivity(report));
          }
          if (report.progress.pending > 0 && Date.now() - started < POLL_FOR_MS) {
            timer = setTimeout(ask, POLL_MS);
          }
        },
        () => {
          if (current) setLoad({ state: "error" });
        },
      );
    };
    ask();
    return () => {
      current = false;
      if (timer !== undefined) clearTimeout(timer);
    };
  }, [ready, scope, yearDays, days, round, attempt, key]);

  const retry = useMemo(
    () => () => {
      setLoad({ state: "loading" });
      setAttempt((n) => n + 1);
    },
    [],
  );

  let shown: ActivityLoad = load;
  let year: readonly DayActivity[] | null = null;
  if (ready && scope.length === 0) shown = { state: "none" };
  // Days and data belong together: a new day waits for its own read.
  else if (load.state === "ready" && load.data.days.length !== yearDays.length) {
    shown = { state: "loading" };
  } else if (load.state === "ready") {
    year = load.data.days;
    shown = { ...load, data: recentReport(load.data) };
  }
  return { days, load: shown, yearDays, year, retry };
}
