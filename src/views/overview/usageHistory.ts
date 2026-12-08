// Every agent's usage per week on the overview (#484, #1679, #1713). The dispatcher keeps, per weekly window of
// the subscription, the highest weekly percent any report gave (`UsageStatus.weeks`); nothing
// here asks the network or an API.
//
// The rows are calendar weeks that start on the chosen first weekday (setting `first_weekday`),
// the last eight including the running one, like every other weekly figure of the app. The
// subscription's windows run on their own clock (they end at the provider's reset, e.g. Sunday
// 10:00), so each window goes to the calendar week that holds its midpoint, i.e. the week most of
// it falls into. Every window lands in exactly one row: the windows are a week apart, and so are
// their midpoints. A calendar week without a recorded window says "no data", never zero.
//
// The running calendar week ("running") always shows the running window (#1811), wherever its
// midpoint lies: started late in the week it would belong to the next one, started early (a
// window resetting on Tuesday) to the previous one. The finished window the midpoint rule gives
// the running week is then left out, so the running row never shows a closed window while a new
// one runs, and the previous week keeps only a finished window of its own. Each row names the
// exact window it shows ("subscription week until Sun 22 Nov, 10:00").

import type {
  AgentKind,
  DayRuns,
  DispatcherStatusReply,
  ProviderUsage,
  WeekUsage,
} from "../../core/types";
import { weekStarts } from "../dashboard/throughputModel";

/** Weeks shown, the running one included. */
export const USAGE_WEEKS = 8;

const SECOND = 1000;
const WEEK_MS = 7 * 24 * 3600 * SECOND;
/** A record whose reset lies this close to a window's end belongs to that window. */
const MATCH_MS = 24 * 3600 * SECOND;

/** The subscription window a row's value comes from. */
interface UsageWindow {
  /** The window's reset (epoch ms): the recorded one, else where the weekly rhythm puts it. */
  readonly reset: number;
  /** The window running at `now`. */
  readonly running: boolean;
}

export interface UsageWeek {
  /** Local midnight of the calendar week's first day, and of the next week's (epoch ms). */
  readonly start: number;
  readonly end: number;
  /** Highest weekly percent of the window shown; `null` when nothing was recorded for it. */
  readonly peak: number | null;
  /** Worker runs in this calendar week for local/unmetered agents; `null` when none. */
  readonly runs?: number | null;
  /** The calendar week running at `now`. */
  readonly current: boolean;
  /** The window shown in this row; `null` when the week has none. */
  readonly window: UsageWindow | null;
}

interface Window {
  readonly end: number;
  readonly reset: number;
  readonly peak: number | null;
  readonly running: boolean;
}

/**
 * The end of the running window: the reported reset (`resetsAt`, epoch ms) while it lies ahead,
 * else the last recorded reset moved on by whole weeks past `now`; `null` without either.
 */
function runningEnd(weeks: readonly WeekUsage[], resetsAt: number | null, now: number) {
  if (resetsAt !== null && resetsAt > now) return resetsAt;
  const last = weeks.reduce<number | null>(
    (latest, w) => (latest === null ? w.resets_at : Math.max(latest, w.resets_at)),
    null,
  );
  if (last === null) return null;
  const end = last * SECOND;
  return end > now ? end : end + Math.ceil((now - end + 1) / WEEK_MS) * WEEK_MS;
}

/**
 * The windows from the running one back to `count`, newest first, on the running window's
 * weekly rhythm; a reset that moved a little still matches its window, two records of one window
 * give the higher percent.
 */
function windowsOf(weeks: readonly WeekUsage[], anchor: number, count: number): Window[] {
  return Array.from({ length: count }, (_, k) => {
    const end = anchor - k * WEEK_MS;
    const matching = weeks.filter((w) => Math.abs(w.resets_at * SECOND - end) < MATCH_MS);
    const peak = matching.length === 0 ? null : Math.max(...matching.map((w) => w.peak));
    const reset =
      k === 0 || matching.length === 0
        ? end
        : Math.max(...matching.map((w) => w.resets_at * SECOND));
    return { end, reset, peak, running: k === 0 };
  });
}

/**
 * The last `count` calendar weeks starting on `firstDay` (1 = Monday … 7 = Sunday), oldest first,
 * each with the subscription window assigned to it (see the file header).
 */
export function usageWeeks(
  weeks: readonly WeekUsage[],
  resetsAt: number | null,
  now: number,
  firstDay: number,
  count = USAGE_WEEKS,
): UsageWeek[] {
  const starts = weekStarts(new Date(now), firstDay, count);
  const current = starts[count - 1] ?? new Date(now);
  const y = current.getFullYear();
  const m = current.getMonth();
  const d = current.getDate();
  // The shown weeks, then the next one: it takes a running window that started late this week.
  const bounds = [...starts, new Date(y, m, d + 7), new Date(y, m, d + 14)].map((day) =>
    day.getTime(),
  );
  const slots: (Window | null)[] = Array.from({ length: count + 1 }, () => null);
  const anchor = runningEnd(weeks, resetsAt, now);
  const windows = anchor === null ? [] : windowsOf(weeks, anchor, count + 2);
  for (const window of windows) {
    const middle = window.end - WEEK_MS / 2;
    const index = bounds.findIndex((start, i) => {
      const end = bounds[i + 1];
      return end !== undefined && start <= middle && middle < end;
    });
    if (index < 0) continue;
    // Newest first: an earlier window never replaces one already placed; the running window
    // takes the running row below, whatever row its midpoint gives.
    if (slots[index] === null && !window.running) slots[index] = window;
  }
  const currentIndex = count - 1;
  const running = windows[0];
  if (running !== undefined) slots[currentIndex] = running;
  return Array.from({ length: count }, (_, i) => {
    const window = slots[i] ?? null;
    return {
      start: bounds[i] ?? 0,
      end: bounds[i + 1] ?? 0,
      peak: window?.peak ?? null,
      current: i === currentIndex,
      window:
        window === null || (window.peak === null && !window.running)
          ? null
          : { reset: window.reset, running: window.running },
    };
  });
}

/** One agent's weekly rows. */
export interface AgentUsageWeeks {
  readonly agent: AgentKind;
  readonly weeks: readonly UsageWeek[];
  /** `"runs"` for local/unmetered agents without a cloud weekly quota; `"percent"` otherwise. */
  readonly unit?: "percent" | "runs";
}

/**
 * The last `count` calendar weeks starting on `firstDay` (1 = Monday … 7 = Sunday), oldest first,
 * summing daily worker runs for local/unmetered agents without a cloud weekly quota.
 */
function runWeeks(
  days: readonly DayRuns[],
  now: number,
  firstDay: number,
  count = USAGE_WEEKS,
): UsageWeek[] {
  const starts = weekStarts(new Date(now), firstDay, count);
  const current = starts[count - 1] ?? new Date(now);
  const y = current.getFullYear();
  const m = current.getMonth();
  const d = current.getDate();
  const bounds = [...starts, new Date(y, m, d + 7)].map((day) => day.getTime());
  const currentIndex = count - 1;
  return Array.from({ length: count }, (_, i) => {
    const start = bounds[i] ?? 0;
    const end = bounds[i + 1] ?? 0;
    let total = 0;
    for (const entry of days) {
      const ts = entry.day * SECOND;
      if (ts >= start && ts < end) total += entry.runs;
    }
    return {
      start,
      end,
      peak: null,
      runs: total > 0 ? total : null,
      current: i === currentIndex,
      window: null,
    };
  });
}

export type UsageHistory =
  | { readonly state: "hidden" }
  | { readonly state: "ready"; readonly agents: readonly AgentUsageWeeks[] };

/**
 * Participating agents stay visible when the provider only reports daily limits or no quota.
 * Each row uses that agent's weekly measurements. Older dispatchers have one usage record.
 */
export function usageHistory(
  orchestrator: boolean,
  reply: DispatcherStatusReply | null,
  now: number,
  firstDay: number,
  running: ReadonlySet<AgentKind> = new Set(),
): UsageHistory {
  const status = reply?.state === "running" ? reply.status : null;
  if (!orchestrator || status === null) return { state: "hidden" };
  const providers = status.providers ?? [];
  const hasWeek = (usage: ProviderUsage["usage"]) =>
    usage.seven_day != null || (usage.weeks ?? []).length > 0;
  const entries =
    providers.length > 0
      ? providers.filter(
          (p) =>
            running.has(p.agent) ||
            p.ready ||
            (p.share ?? 0) > 0 ||
            (p.share === undefined && (hasWeek(p.usage) || (p.usage.daily_runs ?? []).length > 0)),
        )
      : hasWeek(status.usage) || (status.usage.daily_runs ?? []).length > 0
        ? [{ agent: status.usage_agent ?? "claude_code", usage: status.usage }]
        : [];
  const agents: AgentUsageWeeks[] = entries.map(({ agent, usage }) => {
    if (!hasWeek(usage)) {
      return {
        agent,
        unit: "runs",
        weeks: runWeeks(usage.daily_runs ?? [], now, firstDay),
      };
    }
    const reset = usage.seven_day?.resets_at ?? null;
    return {
      agent,
      unit: "percent",
      weeks: usageWeeks(usage.weeks ?? [], reset === null ? null : reset * SECOND, now, firstDay),
    };
  });
  for (const agent of running) {
    if (!agents.some((row) => row.agent === agent)) {
      agents.push({ agent, unit: "runs", weeks: runWeeks([], now, firstDay) });
    }
  }
  return agents.length === 0 ? { state: "hidden" } : { state: "ready", agents };
}
