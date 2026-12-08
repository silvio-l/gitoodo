// Weekly review (#707): when the local review card is offered and what it shows. Pure: time
// comes in as a `Date`, the stored week as a value; see docs/support.md ("Weekly review").

import { rowsLoadingFor } from "../../state/loading";
import type { DayActivity } from "../../core/api";
import type { SnapshotEvent } from "../../core/types";
import { scopeOf, weekStarts, type ScopeRepo } from "../dashboard/throughputModel";
import { periodTotals } from "../overview/dashboardModel";

/** Where the start of the last week the review was offered in is remembered (local only). */
export const REVIEW_STORAGE_KEY = "gitoodo.weeklyReview.week";

/** Start of the local week containing `now` (epoch ms), with the region's first weekday. */
export function reviewWeek(now: Date, firstDay: number): number {
  return weekStarts(now, firstDay, 1)[0]?.getTime() ?? 0;
}

/**
 * The week the review looks back on (#1388): the last full calendar week before the one `now`
 * lies in, the same week the overview's weekly bars show, so its figures can be found there
 * again. `days` are its seven local midnights (a clock change keeps 00:00), `end` the start of
 * the running week.
 */
export function reviewPeriod(
  now: Date,
  firstDay: number,
): { readonly start: Date; readonly days: readonly Date[]; readonly end: Date } {
  const [start = now, end = now] = weekStarts(now, firstDay, 2);
  const days = Array.from(
    { length: 7 },
    (_, i) => new Date(start.getFullYear(), start.getMonth(), start.getDate() + i),
  );
  return { start, days, end };
}

/** What to do about the review right now. */
export type ReviewDue =
  /** Switched off in the settings. */
  | "off"
  /** First run: remember this week and offer the first review next week. */
  | "start"
  /** Already offered this week. */
  | "done"
  /** Offer it (if there is something to show and the session has not prompted yet). */
  | "due";

export function reviewDue({
  enabled,
  lastWeek,
  week,
}: {
  readonly enabled: boolean;
  readonly lastWeek: number | null;
  readonly week: number;
}): ReviewDue {
  if (!enabled) return "off";
  if (lastWeek === null) return "start";
  // A week start later than now (clock set back) also counts as done; it heals next week.
  return lastWeek >= week ? "done" : "due";
}

/** Reads the stored week leniently; anything unusable counts as never offered. */
export function readLastWeek(raw: string | null): number | null {
  if (raw === null) return null;
  const value = Number(raw);
  return Number.isFinite(value) && value > 0 ? Math.floor(value) : null;
}

export interface ReviewSummary {
  readonly answered: number;
  readonly medianAnswerSecs: number | null;
  readonly mergedPulls: number;
  readonly closedIssues: number;
}

/**
 * The card's numbers from the week's days of the overview's activity, summed as its weekly bars
 * sum them, or `null` for a week without anything to look back on.
 */
export function reviewSummary(days: readonly DayActivity[] | undefined): ReviewSummary | null {
  if (days === undefined || days.length === 0) return null;
  const { answered, medianAnswerSecs, mergedPulls, closedIssues } = periodTotals(days);
  if (answered === 0 && mergedPulls === 0 && closedIssues === 0) return null;
  return { answered, medianAnswerSecs, mergedPulls, closedIssues };
}

/**
 * Repositories the metrics cover: those of every account's dashboard (the repos Gitoodo works
 * in), `null` while an account has not finished its first poll, so the scope is complete.
 */
export function metricScope(
  snapshots: readonly SnapshotEvent[],
  accounts: number,
): ScopeRepo[] | null {
  if (snapshots.length < accounts || snapshots.some((s) => !s.synced || rowsLoadingFor(s))) {
    return null;
  }
  return scopeOf(
    snapshots.flatMap((s) =>
      s.dashboard.map((row) => ({ account: s.account, repo: row.full_name })),
    ),
  );
}
