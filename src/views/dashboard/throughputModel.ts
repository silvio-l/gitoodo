/**
 * Week boundaries and scope for the overview metrics (#482). The Rust core counts; this side only
 * decides where the user's weeks begin, in local time, so time zone, daylight saving and the
 * first weekday (setting `first_weekday`, #1679) are settled before the instants cross the bridge.
 */

/** Weeks the overview shows, the running one included. */
export const METRIC_WEEKS = 8;

// The first weekday itself (setting or system region, #1679) is decided in `src/ui/weekStart.ts`.
export { firstWeekday } from "../../ui/weekStart";

/**
 * Local midnight starts of the last `count` weeks up to `now`, oldest first. The `Date`
 * constructor resolves each local midnight on its own, so a week that spans a clock change still
 * starts at 00:00 on its first day.
 */
export function weekStarts(now: Date, firstDay: number, count = METRIC_WEEKS): Date[] {
  const back = (now.getDay() - (firstDay % 7) + 7) % 7;
  const y = now.getFullYear();
  const m = now.getMonth();
  const d = now.getDate() - back;
  return Array.from({ length: count }, (_, i) => new Date(y, m, d - 7 * (count - 1 - i)));
}

export interface ScopeRepo {
  readonly account: string;
  readonly repo: string;
}

/** Distinct repositories of the overview rows, in a stable order for a cache key. */
export function scopeOf(rows: readonly ScopeRepo[]): ScopeRepo[] {
  const seen = new Map<string, ScopeRepo>();
  for (const { account, repo } of rows) seen.set(`${account}\u0000${repo}`, { account, repo });
  return [...seen.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([, r]) => r);
}

/** Bar heights in percent of the busiest week; a week with closes stays visible at 8 %. */
export function barHeights(counts: readonly number[]): number[] {
  const max = Math.max(0, ...counts);
  return counts.map((c) => (max === 0 || c === 0 ? 0 : Math.max(8, Math.round((c / max) * 100))));
}
