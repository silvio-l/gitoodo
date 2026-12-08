// Reads the queue waiting time of the running week and the one before (#483) from the running
// dispatcher's own record, once per week start and again every five minutes. Without a
// dispatcher the answer says so; the tile then shows no data instead of zero. The last answer of
// a running dispatcher for the same weeks shows at once from the page cache until the fresh one
// arrives (#1659).

import { useEffect, useMemo, useState } from "react";
import { queueWaitMetrics, type QueueWaitReport } from "../../core/api";
import { useWeekStartDay } from "../../ui/useWeekStart";
import { weekStarts } from "../dashboard/throughputModel";
import { pageCache } from "../../state/pageCache";
import { QUEUE_WAIT_PAGE, isKeptQueueWaits, queueWaitKey } from "./cachedFigures";

const REFRESH_MS = 5 * 60_000;
/** The running week and the week before it. */
const WEEKS = 2;

/** `null` until the first answer; `enabled` is off in direct mode (no dispatcher there). */
export function useQueueWaits(now: number, enabled: boolean): QueueWaitReport | null {
  const today = new Date(now);
  const dayKey = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
  // The setting, else the system region (en-US: Sunday), not the app language (#1679).
  const firstDay = useWeekStartDay();
  const starts = useMemo(() => weekStarts(new Date(dayKey), firstDay, WEEKS), [dayKey, firstDay]);
  const round = Math.floor(now / REFRESH_MS);
  const key = queueWaitKey(starts);
  const kept = (): QueueWaitReport | null =>
    pageCache.read(QUEUE_WAIT_PAGE, key, isKeptQueueWaits(WEEKS));
  const [report, setReport] = useState<QueueWaitReport | null>(null);
  // A new week drops the answer of the last one; its kept answer shows until the read answers.
  const [reportKey, setReportKey] = useState(key);
  if (reportKey !== key) {
    setReportKey(key);
    setReport(null);
  }

  useEffect(() => {
    if (!enabled) return;
    let current = true;
    queueWaitMetrics(
      starts.map((d) => d.toISOString()),
      new Date().toISOString(),
    ).then(
      (answer) => {
        if (!current) return;
        setReport(answer);
        if (answer.state === "running") pageCache.write(QUEUE_WAIT_PAGE, key, answer);
      },
      () => {
        if (current) setReport({ state: "offline", waits: null });
      },
    );
    return () => {
      current = false;
    };
  }, [enabled, starts, round, key]);

  return report ?? (enabled ? kept() : null);
}
