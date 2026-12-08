// The start page's figures as kept by the page cache (#1659): the daily activity and the queue
// waiting time, each under a key of its scope (the repos and days, the week starts), so a figure
// of other repos or of yesterday never shows. Only the counts go in: the progress of a read (with
// the names of repos that failed) belongs to that moment. Pure: keys and shape checks.

import type { DailyActivity, DayActivity, QueueWaitReport, QueueWeek } from "../../core/api";
import { isCount, isRecord } from "../../state/pageCache";

/** Page names in the cache. */
export const ACTIVITY_PAGE = "overview.activity";
export const QUEUE_WAIT_PAGE = "overview.queueWaits";

/** The cache key of an activity read: the scope's key and the first and last day asked. */
export function activityKey(scopeKey: string, days: readonly Date[]): string {
  const first = days[0]?.toISOString() ?? "";
  const last = days.at(-1)?.toISOString() ?? "";
  return `${first}|${last}|${String(days.length)}|${scopeKey}`;
}

/** The cache key of a queue-wait read: the week starts asked. */
export function queueWaitKey(starts: readonly Date[]): string {
  return starts.map((d) => d.toISOString()).join("|");
}

/** What of an activity read is kept: the counts, without the read's progress. */
export function keptActivity(report: DailyActivity): DailyActivity {
  return {
    days: report.days.map(
      ({ closedIssues, mergedPulls, answered, leftWaiting, medianLeadSecs, answerSecs }) => ({
        closedIssues,
        mergedPulls,
        answered,
        leftWaiting,
        ...(medianLeadSecs === undefined ? {} : { medianLeadSecs }),
        ...(answerSecs === undefined || answerSecs.length === 0 ? {} : { answerSecs }),
      }),
    ),
    answered: report.answered,
    medianAnswerSecs: report.medianAnswerSecs,
    medianLeadWeekSecs: report.medianLeadWeekSecs ?? null,
  };
}

function isDay(value: unknown): value is DayActivity {
  if (!isRecord(value)) return false;
  const { closedIssues, mergedPulls, answered, leftWaiting, medianLeadSecs, answerSecs } = value;
  return (
    isCount(closedIssues) &&
    isCount(mergedPulls) &&
    isCount(answered) &&
    isCount(leftWaiting) &&
    (medianLeadSecs === undefined || isCount(medianLeadSecs)) &&
    (answerSecs === undefined ||
      (Array.isArray(answerSecs) && (answerSecs as unknown[]).every(isCount)))
  );
}

/** Whether a kept value is an activity read with `length` days. */
export function isKeptActivity(length: number) {
  return (value: unknown): value is DailyActivity => {
    if (!isRecord(value)) return false;
    const { days, answered, medianAnswerSecs, medianLeadWeekSecs } = value;
    return (
      Array.isArray(days) &&
      days.length === length &&
      (days as unknown[]).every(isDay) &&
      isCount(answered) &&
      orNullCount(medianAnswerSecs) &&
      (medianLeadWeekSecs === undefined || orNullCount(medianLeadWeekSecs))
    );
  };
}

const orNullCount = (value: unknown) => value === null || isCount(value);

function isWeek(value: unknown): value is QueueWeek {
  if (!isRecord(value)) return false;
  const { start, covered, runs, medianSecs, longestSecs } = value;
  return (
    typeof start === "string" &&
    typeof covered === "boolean" &&
    isCount(runs) &&
    orNullCount(medianSecs) &&
    orNullCount(longestSecs)
  );
}

/** Whether a kept value is a queue-wait answer of a running dispatcher with `length` weeks. */
export function isKeptQueueWaits(length: number) {
  return (value: unknown): value is QueueWaitReport => {
    if (!isRecord(value)) return false;
    const { state, waits } = value;
    if (state !== "running" || !isRecord(waits)) return false;
    const { weeks } = waits;
    return Array.isArray(weeks) && weeks.length === length && (weeks as unknown[]).every(isWeek);
  };
}
