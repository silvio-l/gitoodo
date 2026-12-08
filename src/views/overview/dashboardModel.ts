// The overview as a statistics dashboard (#736, #933): throughput and its trend, the utilisation of
// the worker slots and agent limits, and calm achievements. It lists no single issue or repo.
// Pure, so every rule (day and week bucketing in local time, streaks, heat steps, unknown values)
// is tested without the UI. The Rust core counts per day; this side decides where the user's
// days and weeks begin and what a tile says.

import { LOCAL_HOST } from "../../core/lease";
import { t, tp } from "../../i18n";
import type {
  ActivityProgress,
  ActivityReport,
  DailyActivity,
  DayActivity,
  QueueWaitReport,
} from "../../core/api";
import type {
  AgentKind,
  ProviderUsage,
  DispatcherStatusReply,
  DispatcherWorkers,
  SnapshotEvent,
} from "../../core/types";
import type { RepoInfo } from "../../core/repoGroups";
import type { BoardLink, BoardPage } from "../../state/router";
import { agentViews, usageView } from "../../core/agentUsage";
import {
  agentForecast,
  byUrgency,
  longestLasting,
  type AgentForecast,
} from "../../core/usageForecast";
import type { AgentBudget } from "../../core/apiBudget";
import { AGENT_NAME } from "../../core/aiModels";
import { runStateOf } from "../dashboard/control";
import { weekStarts } from "../dashboard/throughputModel";
import type { AttentionEntry } from "./overviewModel";

/** Weeks of the bar chart, the answer time and the achievements, the running one included. */
export const ACTIVITY_WEEKS = 12;

/** Weeks of the heat map (#485): the last year, the running week included. */
export const HEAT_WEEKS = 53;

/**
 * Local midnights from the first day of the week `weeks - 1` weeks back up to today, oldest
 * first. Each date is built from its own calendar fields, so a day that spans a clock change
 * still starts at 00:00 and lasts 23 or 25 hours.
 */
export function activityDays(now: Date, firstDay: number, weeks = ACTIVITY_WEEKS): Date[] {
  const first = weekStarts(now, firstDay, weeks)[0];
  if (first === undefined) return [];
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const days: Date[] = [];
  for (let i = 0; ; i++) {
    const day = new Date(first.getFullYear(), first.getMonth(), first.getDate() + i);
    if (day.getTime() > today) break;
    days.push(day);
  }
  return days;
}

/**
 * Index of the first day of the last `weeks` weeks among `days` that start on a week start and
 * end today (see `activityDays`): where the bar chart's weeks begin within the heat map's year.
 */
export function recentStart(count: number, weeks = ACTIVITY_WEEKS): number {
  return Math.max(0, Math.ceil(count / 7) - weeks) * 7;
}

/**
 * The last `ACTIVITY_WEEKS` weeks of a year's report: the days sliced, the answer count and
 * median as the core computed them from the same first day (`factsFrom`).
 */
export function recentReport<T extends DailyActivity>(report: T): T {
  return { ...report, days: report.days.slice(recentStart(report.days.length)) };
}

export interface MonthMark {
  /** Week column of the heat map, 0-based. */
  readonly column: number;
  /** The first of the month that begins in this week, or the first day shown. */
  readonly month: Date;
}

/**
 * Month labels above the heat map's week columns: one where a month begins, and one for the
 * first column when the first new month is far enough away. Labels closer than `gap` columns to
 * the previous one are left out, so short labels never overlap.
 */
export function monthMarks(days: readonly Date[], gap = 4): MonthMark[] {
  const marks: MonthMark[] = [];
  for (let column = 0; column * 7 < days.length; column++) {
    const week = days.slice(column * 7, column * 7 + 7);
    const first = week.find((d) => d.getDate() === 1);
    if (first !== undefined) marks.push({ column, month: first });
  }
  const start = days[0];
  if (start !== undefined && (marks[0]?.column ?? Infinity) >= gap && start.getDate() !== 1) {
    marks.unshift({ column: 0, month: new Date(start.getFullYear(), start.getMonth(), 1) });
  }
  const kept: MonthMark[] = [];
  for (const mark of marks) {
    const before = kept.at(-1);
    if (before === undefined || mark.column - before.column >= gap) kept.push(mark);
  }
  return kept;
}

/** Everything that counts as activity on a day. */
export function dayTotal(day: DayActivity): number {
  return day.closedIssues + day.mergedPulls + day.answered;
}

export interface WeekTotals {
  readonly start: Date;
  readonly closedIssues: number;
  readonly mergedPulls: number;
  readonly answered: number;
  /**
   * Median answer time of the week's answers (#1388), `null` without one or from kept figures
   * of an older version that carry no answer spans.
   */
  readonly medianAnswerSecs: number | null;
  readonly total: number;
  /** Days of the week that lie in the past or today. */
  readonly days: number;
}

/** Median as the core takes it (`metrics::median`): the two middle values' mean, rounded down. */
export function medianSecs(values: readonly number[]): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  const high = sorted[mid] ?? 0;
  if (sorted.length % 2 === 1) return high;
  const low = sorted[mid - 1] ?? 0;
  return low + Math.trunc((high - low) / 2);
}

/** The counts and the answer time of a run of days, as one week shows them (#1388). */
export function periodTotals(
  slice: readonly DayActivity[],
): Pick<WeekTotals, "closedIssues" | "mergedPulls" | "answered" | "medianAnswerSecs" | "total"> {
  const sum = (pick: (d: DayActivity) => number) => slice.reduce((n, d) => n + pick(d), 0);
  const closedIssues = sum((d) => d.closedIssues);
  const mergedPulls = sum((d) => d.mergedPulls);
  const answered = sum((d) => d.answered);
  const spans = slice.flatMap((d) => d.answerSecs ?? []);
  return {
    closedIssues,
    mergedPulls,
    answered,
    // Only where every answer brought its span: a part would give a wrong median.
    medianAnswerSecs: spans.length === answered ? medianSecs(spans) : null,
    total: closedIssues + mergedPulls + answered,
  };
}

/** Sums the days in weeks of seven; `days` start on a week start (see `activityDays`). */
export function weekTotals(days: readonly Date[], activity: readonly DayActivity[]): WeekTotals[] {
  const weeks: WeekTotals[] = [];
  for (let i = 0; i < days.length; i += 7) {
    const start = days[i];
    if (start === undefined) break;
    weeks.push({
      start,
      ...periodTotals(activity.slice(i, Math.min(i + 7, days.length))),
      days: Math.min(7, days.length - i),
    });
  }
  return weeks;
}

/** Bar heights in percent of the busiest week; a week with activity stays visible at 6 %. */
export function barPercent(value: number, max: number): number {
  if (max <= 0 || value <= 0) return 0;
  return Math.max(6, Math.round((value / max) * 100));
}

/**
 * The count the heat map's top step stands for: the busiest day, but over a year one outlier
 * would wash every other day into the lowest step, so it is the 95th percentile of the days with
 * activity (nearest rank). Busier days than that are all in the top step.
 */
export function heatMax(totals: readonly number[]): number {
  const active = totals.filter((n) => n > 0).sort((a, b) => a - b);
  if (active.length === 0) return 0;
  return active[Math.ceil(active.length * 0.95) - 1] ?? 0;
}

/**
 * Intensity step 0–4 of a day for the heat map: 0 without activity, else the quarter of `max`
 * (see `heatMax`) it reaches; any activity is at least step 1.
 */
export function heatLevel(count: number, max: number): 0 | 1 | 2 | 3 | 4 {
  if (count <= 0 || max <= 0) return 0;
  const step = Math.ceil((count / max) * 4);
  return Math.min(4, Math.max(1, step)) as 1 | 2 | 3 | 4;
}

export interface Streak {
  /** Kept days in the streak, today included once it is kept. */
  readonly days: number;
  /** The streak reaches back to the first day read: it may be longer. */
  readonly capped: boolean;
}

/**
 * Days in a row that ended with no question of the user's waiting longer than a day
 * (`leftWaiting === 0`), counted back from today. Today is still running: kept so far, it counts;
 * not kept yet, it neither counts nor breaks. A single missed day is forgiven (it does not count
 * either); two missed days in a row end the streak. Like a calm habit tracker, the app only shows a streak
 * while there is one: a pause is not a failure.
 */
export function answerStreak(activity: readonly DayActivity[]): Streak {
  const last = activity.length - 1;
  if (last < 0) return { days: 0, capped: false };
  let days = 0;
  let missed = 0;
  for (let i = last; i >= 0; i--) {
    const kept = (activity[i]?.leftWaiting ?? 1) === 0;
    if (kept) {
      days++;
      missed = 0;
    } else if (i !== last) {
      missed++;
      if (missed >= 2) return { days, capped: false };
    }
  }
  return { days, capped: days > 0 };
}

/**
 * The streak the overview shows: today also counts the live questions waiting over a day or
 * overdue (`liveLeft`), and without a single answer in the days read there is no streak to keep,
 * only an empty stretch, so none is shown.
 */
export function shownStreak(data: DailyActivity, liveLeft: number): Streak {
  if (data.answered === 0) return { days: 0, capped: false };
  const days = [...data.days];
  const last = days.length - 1;
  const today = days[last];
  if (today !== undefined) {
    days[last] = { ...today, leftWaiting: Math.max(today.leftWaiting, liveLeft) };
  }
  return answerStreak(days);
}

/**
 * Index of today and of the running week's first day among `count` days that start on a week
 * start and end today (see `activityDays`).
 */
export function todayIndices(count: number): { today: number; weekStart: number } {
  const today = count - 1;
  return { today, weekStart: Math.max(0, today - (today % 7)) };
}

// --- Key numbers -------------------------------------------------------------------------------

export type Tone = "waiting" | "ok" | "neutral";

/** Workers running now, read from the same worker list as the status window. */
export type WorkersKpi =
  | { readonly state: "loading" }
  /** Direct mode: there is no pool. */
  | { readonly state: "direct" }
  /** No dispatcher answers. */
  | { readonly state: "off" }
  | { readonly state: "unsupported" }
  | {
      readonly state: "ready";
      /** As the board and the status bar say it (`runStateOf`): paused still lists running work. */
      readonly run: "running" | "paused";
      readonly running: number;
      /** Pool size; `null` while the dispatcher status is unknown. */
      readonly max: number | null;
      /**
       * More run than `max` allows (#1531): the limit was lowered while they ran. They finish,
       * no new one starts until the count is below it; the tile never reads "9 of 8".
       */
      readonly over: boolean;
      /** Of `running`: how many run on each coding agent, most first (`null`: not reported). */
      readonly agents: readonly { readonly agent: AgentKind | null; readonly count: number }[];
      readonly queued: number | null;
      /** Of `running`: on this machine, and per other worker machine of this dispatcher. */
      readonly here: number;
      readonly machines: readonly { readonly host: string; readonly count: number }[];
      /**
       * Issues other orchestrators hold with a lease in force: in progress, but not in this pool,
       * so the board's "in progress" list is `running + elsewhere` long.
       */
      readonly elsewhere: number;
    };

export function workersKpi(
  orchestrator: boolean | null,
  workers: DispatcherWorkers | null,
  status: DispatcherStatusReply | null,
  /** The pause switch (`ControlState.paused`); `null` before it was read. */
  paused: boolean | null,
  /** Issues held elsewhere with a lease in force (`boardWorkers`, not live). */
  elsewhere = 0,
  /**
   * Repo keys (`account/owner/name`) with the autopilot on (#933): only their workers count;
   * `null` counts every worker.
   */
  autopilot: ReadonlySet<string> | null = null,
): WorkersKpi {
  if (orchestrator === false) return { state: "direct" };
  if (workers === null) return { state: "loading" };
  if (workers.state === "unsupported") return { state: "unsupported" };
  const run = runStateOf({ paused: paused === true, dispatcher: workers.state, modelError: false });
  if (run === "offline") return { state: "off" };
  const s = status?.state === "running" ? status.status : null;
  const counted = workers.workers.filter((w) => {
    if (typeof w.issue === "string" && w.issue.startsWith("automation:")) return false;
    return autopilot === null || autopilot.has(w.issue.slice(0, w.issue.lastIndexOf("#")));
  });
  const perHost = new Map<string, number>();
  const perAgent = new Map<AgentKind | null, number>();
  for (const w of counted) {
    perHost.set(w.host, (perHost.get(w.host) ?? 0) + 1);
    perAgent.set(w.agent ?? null, (perAgent.get(w.agent ?? null) ?? 0) + 1);
  }
  const machines = [...perHost]
    .filter(([host]) => host !== LOCAL_HOST)
    .map(([host, count]) => ({ host, count }))
    .sort((a, b) => a.host.localeCompare(b.host));
  const max = s?.max_workers ?? null;
  return {
    state: "ready",
    run,
    running: counted.length,
    max,
    over: max !== null && counted.length > max,
    agents: [...perAgent]
      .map(([agent, count]) => ({ agent, count }))
      .sort((a, b) => b.count - a.count || String(a.agent).localeCompare(String(b.agent))),
    queued: s?.queued ?? null,
    here: perHost.get(LOCAL_HOST) ?? 0,
    machines,
    elsewhere,
  };
}

/** The questions of the attention list; the answer streak holds today open while one waits long. */
export function questionsOf(attention: readonly AttentionEntry[]): AttentionEntry[] {
  return attention.filter((e) => e.kind !== "checks" && e.approval !== true && e.task !== true);
}

export interface ReposKpi {
  /** Repos the orchestrator dispatches in. */
  readonly active: number;
  readonly paused: number;
  /** Repos in the list (switched on in the app). */
  readonly enabled: number;
  /**
   * Repos of the forge accounts hidden in Settings → Repos: not in the list, so not in
   * `enabled`; named so the tile adds up to what the forge account has.
   */
  readonly hidden: number;
}

export function reposKpi(repos: readonly RepoInfo[], hidden = 0): ReposKpi {
  return {
    active: repos.filter((r) => r.state === "active").length,
    paused: repos.filter((r) => r.state === "paused").length,
    enabled: repos.length,
    hidden,
  };
}

/** The second line of the repos tile: paused, then hidden ones ("28 paused · 3 hidden"). */
export function reposHint(kpi: ReposKpi): string | null {
  if (kpi.enabled === 0 && kpi.hidden === 0) return t("kpi.reposNone");
  const parts: string[] = [];
  if (kpi.paused > 0) parts.push(tp("kpi.reposPaused", kpi.paused));
  if (kpi.hidden > 0) parts.push(tp("kpi.reposHidden", kpi.hidden));
  if (kpi.enabled === 0) parts.unshift(t("kpi.reposNone"));
  return parts.length === 0 ? null : parts.join(" · ");
}

/** The tiles that open a board subpage. */
export type BoardTile = "workers" | "queue" | "repos" | "checks";

/** Where a tile leads on the board: a subpage and, for Work, the filter to start with. */
export interface BoardTarget {
  readonly page: BoardPage;
  readonly link?: BoardLink;
}

/**
 * The board target of each tile (#729, #933): a list, never a single item. The checks tile opens
 * Work on the issues with failing checks in both modes, the queue tile on the ready ones; a page a
 * mode does not have falls back in the view.
 */
export function tileTarget(tile: BoardTile): BoardTarget {
  switch (tile) {
    case "workers":
      return { page: "sessions" };
    case "queue":
      return { page: "work", link: { filter: { states: ["ready"] } } };
    case "repos":
      return { page: "work" };
    case "checks":
      return { page: "work", link: { filter: "failing" } };
  }
}

export interface ChecksRate {
  /** Open pull requests whose checks ended (passed or failed). */
  readonly judged: number;
  readonly failing: number;
  /** `failing` in percent of `judged`, rounded; `null` without a finished check. */
  readonly percent: number | null;
  readonly tone: Tone;
}

/**
 * The share of open pull requests whose checks fail (#933), over the repos in `scope`
 * (`account/owner/name`; `null` for every synced repo). Running or missing checks do not count.
 */
export function checksRate(
  snapshots: readonly SnapshotEvent[],
  scope: ReadonlySet<string> | null,
): ChecksRate {
  let judged = 0;
  let failing = 0;
  for (const snapshot of snapshots) {
    for (const row of snapshot.dashboard) {
      if (scope !== null && !scope.has(`${snapshot.account}/${row.full_name}`)) continue;
      for (const pull of row.pulls) {
        if (pull.checks === "failure") failing++;
        if (pull.checks === "failure" || pull.checks === "success") judged++;
      }
    }
  }
  return {
    judged,
    failing,
    percent: judged === 0 ? null : Math.round((failing / judged) * 100),
    tone: failing === 0 ? "ok" : "neutral",
  };
}

export type ActivityLoad =
  /** Nothing to show yet; `progress` once the core reports how far it is. */
  | { readonly state: "loading"; readonly progress?: ActivityProgress }
  | { readonly state: "error" }
  /** No repo in scope: nothing to count. */
  | { readonly state: "none" }
  /** `progress` says whether repos are still being read or were left out (#337). */
  | { readonly state: "ready"; readonly data: DailyActivity; readonly progress?: ActivityProgress };

/**
 * What one answer of the core shows (#337): the chart as soon as one repo is read, the reading
 * note while none is, and an error only when every repo failed.
 */
export function activityLoad(report: ActivityReport): ActivityLoad {
  const { progress } = report;
  if (progress.ready > 0) return { state: "ready", data: report, progress };
  if (progress.pending > 0) return { state: "loading", progress };
  if (progress.failed.length > 0) return { state: "error" };
  return { state: "ready", data: report, progress };
}

/** The note beside the chart while repos are read or were left out; `null` when all are in. */
export function activityStatus(progress: ActivityProgress | undefined): {
  readonly updating: { readonly done: number; readonly total: number } | null;
  readonly failed: readonly string[];
} | null {
  if (progress === undefined) return null;
  const updating =
    progress.pending > 0
      ? { done: progress.repos - progress.pending, total: progress.repos }
      : null;
  if (updating === null && progress.failed.length === 0) return null;
  return { updating, failed: progress.failed };
}

export type CountKpi =
  | { readonly state: "loading" | "error" | "none" }
  | {
      readonly state: "ready";
      readonly week: number;
      readonly today: number;
      /**
       * The whole previous week, set only on the first day of a week: then the running week is
       * just today and both numbers would read the same (#757).
       */
      readonly lastWeek: number | null;
      /**
       * The trend (#933): the running week minus the previous week up to the same weekday, so a
       * Tuesday compares with last Monday and Tuesday; `null` without a full previous week read.
       */
      readonly delta: number | null;
    };

/** What counts on a day for one throughput tile. */
export type CountField = "mergedPulls" | "closedIssues" | "answered";

/** One throughput figure (merged, closed, answered) of the running week and today. */
export function countKpi(load: ActivityLoad, field: CountField): CountKpi {
  if (load.state !== "ready") return { state: load.state };
  const { days } = load.data;
  if (days.length === 0) return { state: "none" };
  const { today, weekStart } = todayIndices(days.length);
  const sum = (from: number, to: number) =>
    days.slice(from, to + 1).reduce((n, d) => n + d[field], 0);
  const week = sum(weekStart, today);
  const lastWeek = weekStart === today && today >= 7 ? sum(today - 7, today - 1) : null;
  const delta = weekStart >= 7 ? week - sum(weekStart - 7, today - 7) : null;
  return { state: "ready", week, today: sum(today, today), lastWeek, delta };
}

/** Full days before today that make up the daily average of the today strip. */
export const AVERAGE_DAYS = 7;

export type DayKpi =
  | { readonly state: "loading" | "error" | "none" }
  | {
      readonly state: "ready";
      /** Since local midnight (the last day read ends now). */
      readonly today: number;
      /**
       * Per day over the `AVERAGE_DAYS` full days before today, today left out so a running day
       * does not pull its own yardstick down; to one decimal (`roundAverage`); `null` while fewer
       * full days were read.
       */
      readonly average: number | null;
      /** Today against the average; `null` without one. */
      readonly trend: "up" | "down" | "same" | null;
    };

/**
 * One figure of the today strip (merged, closed, answered): today so far and the daily average of
 * the seven full days before it. Uses the same days as the week strip (`activityDays`: local
 * midnights, today last), so no further read is needed.
 */
export function dayKpi(load: ActivityLoad, field: CountField): DayKpi {
  if (load.state !== "ready") return { state: load.state };
  const { days } = load.data;
  if (days.length === 0) return { state: "none" };
  const last = days.length - 1;
  const today = days[last]?.[field] ?? 0;
  if (last < AVERAGE_DAYS) return { state: "ready", today, average: null, trend: null };
  const total = days.slice(last - AVERAGE_DAYS, last).reduce((n, d) => n + d[field], 0);
  // Rounded as shown, so the arrow always agrees with the two figures beside it.
  const average = roundAverage(total / AVERAGE_DAYS);
  const trend = today > average ? "up" : today < average ? "down" : "same";
  return { state: "ready", today, average, trend };
}

export type LeadKpi =
  | { readonly state: "loading" | "error" | "none" }
  | {
      readonly state: "ready";
      /** Median lead time of today's merges in seconds; `null` without a merge today. */
      readonly today: number | null;
      /** The pooled median of the seven full days before today; `null` without one. */
      readonly week: number | null;
      /**
       * Today against the week, as time: "up" is longer (slower). `null` when either is missing;
       * spans within a tenth of each other count as the same.
       */
      readonly trend: "up" | "down" | "same" | null;
    };

/** Spans within this share of the yardstick read as "the same" on the lead time tile. */
const LEAD_SAME_SHARE = 0.1;

/**
 * The lead time tile of the today strip (#1811): the median time from an issue's creation (else
 * its pull request's) to the merge, for today's merges, against the seven full days before.
 */
export function leadKpi(load: ActivityLoad): LeadKpi {
  if (load.state !== "ready") return { state: load.state };
  const { days, medianLeadWeekSecs } = load.data;
  if (days.length === 0) return { state: "none" };
  const today = days[days.length - 1]?.medianLeadSecs ?? null;
  const week = medianLeadWeekSecs ?? null;
  let trend: "up" | "down" | "same" | null = null;
  if (today !== null && week !== null) {
    const gap = today - week;
    trend = Math.abs(gap) <= Math.max(week, 1) * LEAD_SAME_SHARE ? "same" : gap > 0 ? "up" : "down";
  }
  return { state: "ready", today, week, trend };
}

/** An average as the strip shows it: one decimal at most ("1.4", "2"). */
export function roundAverage(average: number): number {
  return Math.round(average * 10) / 10;
}

export interface Achievements {
  /** Days in a row with at least one merge, back from today (a running today without one waits). */
  readonly mergeStreak: Streak;
  /** Most merges in one week of the weeks read, and whether the running week holds it. */
  readonly bestWeek: { readonly count: number; readonly current: boolean };
  /** Most merges on one day of the days read, and whether that is today. */
  readonly bestDay: { readonly count: number; readonly today: boolean };
  /** Merges in the weeks read. */
  readonly merged: number;
  /** The largest milestone `merged` reached (`MILESTONES`), or `null` below the first. */
  readonly milestone: number | null;
}

/** Round numbers of merged pull requests worth a quiet mention. */
const MILESTONES: readonly number[] = [10, 25, 50, 100, 250, 500, 1000, 2500, 5000];

/**
 * The calm achievements of the overview (#933), from the daily activity: the merge streak, the
 * best week and day, and the milestone of merges in the weeks read. Records need a second week to
 * mean anything, so with less the best week and day stay 0. `days` are the local days of the
 * activity (see `activityDays`).
 */
export function achievementsOf(
  days: readonly Date[],
  activity: readonly DayActivity[],
): Achievements {
  const last = activity.length - 1;
  let streak = 0;
  let broken = false;
  for (let i = last; i >= 0; i--) {
    const merged = activity[i]?.mergedPulls ?? 0;
    if (merged > 0) streak++;
    else if (i !== last) {
      broken = true;
      break;
    }
  }
  const weeks = weekTotals(days, activity);
  const weekMax = Math.max(0, ...weeks.map((w) => w.mergedPulls));
  const dayMax = Math.max(0, ...activity.map((d) => d.mergedPulls));
  const record = weeks.length >= 2;
  const merged = activity.reduce((n, d) => n + d.mergedPulls, 0);
  const milestone = MILESTONES.filter((m) => merged >= m).at(-1) ?? null;
  return {
    mergeStreak: { days: streak, capped: streak > 0 && !broken },
    bestWeek: {
      count: record ? weekMax : 0,
      current: record && weekMax > 0 && weeks.at(-1)?.mergedPulls === weekMax,
    },
    bestDay: {
      count: record ? dayMax : 0,
      today: record && dayMax > 0 && activity[last]?.mergedPulls === dayMax,
    },
    merged,
    milestone,
  };
}

/**
 * The agent's name as its budget counts it (#1859): "Claude Code on hpbox" when only worker
 * machines' runs count (its login here is not on an API key), the plain name otherwise.
 */
function budgetName(b: AgentBudget, name: string): string {
  return b.here || b.machines.length === 0
    ? name
    : t("kpi.agentOn", { agent: name, machines: b.machines.join(", ") });
}

/** One agent's weekly limit on the usage tile (#1713). */
interface AgentUsageKpi {
  readonly id: AgentKind;
  readonly name: string;
  /** Weekly percent in effect now; `null` when the agent has not reported one. */
  readonly week: number | null;
  readonly fiveHour: number | null;
  readonly tone: "ok" | "throttled" | "locked";
  /** While the agent is at its limit: when it is free again, epoch ms (#1874). */
  readonly freeAt: number | null;
}

/** An agent billed by API key on the usage tile: its month's cost (#1713). */
type SpendKpi = AgentBudget & {
  readonly name: string;
  /** While its budget is used up: when the month resets, epoch ms (#1874). */
  readonly freeAt: number | null;
};

export type UsageKpi =
  | { readonly state: "hidden" }
  | { readonly state: "off" }
  | {
      readonly state: "ready";
      /**
       * The agent the figure is of (#1874): the one work goes on with, as on the forecast tile
       * (`lead`); without a forecast the one closest to its weekly limit.
       */
      readonly name: string;
      /** Its kind, for the icon beside the figure; `null` for an older dispatcher's one view. */
      readonly lead: AgentKind | null;
      /** Set when the lead is billed by API key: its month's cost is the figure. */
      readonly leadSpend: SpendKpi | null;
      /** While the lead is at its limit: when it is free again, epoch ms. */
      readonly freeAt: number | null;
      /** Weekly percent in effect now; `null` when the agent has not reported one. */
      readonly week: number | null;
      readonly fiveHour: number | null;
      readonly stale: boolean;
      readonly tone: "ok" | "throttled" | "locked";
      /** The shown agent reports no limits at all (Gemini CLI): no value, and no "unknown". */
      readonly unsupported: boolean;
      /** Other agents taking part that report no limits, by name, so none is left out (#963). */
      readonly noLimits: readonly string[];
      /** Every agent taking part that reports limits, in the dispatcher's order (#1713). */
      readonly agents: readonly AgentUsageKpi[];
      /**
       * Agents billed by API key: their month's cost instead of limits (#1713); an agent whose
       * login is on an API key only on worker machines also keeps its limits (#1859).
       */
      readonly spends: readonly SpendKpi[];
      /** Worker machines that report no spend (an older build), by name (#1859). */
      readonly unreported: readonly string[];
    };

const TONE_RANK = { ok: 0, throttled: 1, locked: 2 } as const;

/**
 * The agent both usage tiles lead with (#1874): the one work goes on with (`longestLasting`).
 * Undefined without a forecast.
 */
export function leadAgent(f: ForecastKpi | null): ForecastAgent | undefined {
  if (f?.state !== "ready") return undefined;
  return longestLasting(f.agents.filter((a) => a.elsewhere !== true)) ?? longestLasting(f.agents);
}

/**
 * The coding agents' weekly usage on the overview, for every agent taking part, never one
 * vendor's only (#1713): the figure is the agent work goes on with, the same as on the forecast
 * tile (`forecast`, #1874), else the agent closest to its weekly limit (at equal values, the one
 * the dispatcher meters by); the others follow on the tile's second line, those at their limit
 * with when they are free again. An agent without limits is named as such (#963); one billed by
 * API key (`budgets`) shows its month's cost instead. Older dispatchers report one single view
 * (Claude Code).
 */
export function usageKpi(
  orchestrator: boolean,
  reply: DispatcherStatusReply | null,
  now: number,
  budgets: readonly AgentBudget[] = [],
  forecast: ForecastKpi | null = null,
): UsageKpi {
  const view = usageView(orchestrator, reply, now);
  if (view.kind === "hidden") return { state: "hidden" };
  if (view.kind === "offline" || reply === null) return { state: "off" };
  const providers = agentViews(reply, now);
  const metered: ProviderUsage["agent"] | null | undefined = reply.status?.usage_agent;
  // Only an agent on an API key here has no limits; one on an API key only on worker machines
  // keeps its subscription's limits beside the cost there (#1859).
  const billed = new Map(budgets.filter((b) => b.here).map((b) => [b.agent, b]));
  const forecasts = forecast?.state === "ready" ? forecast.agents : [];
  const freeOf = (agent: AgentKind, here = true) =>
    forecasts.find((f) => f.agent === agent && (f.elsewhere === true) !== here)?.freeAt ?? null;
  const spends: SpendKpi[] = providers.flatMap((p) =>
    budgets
      .filter((b) => b.agent === p.id)
      .map((b) => ({ ...b, name: budgetName(b, p.name), freeAt: freeOf(p.id, b.here) })),
  );
  const limited = providers.filter((p) => !billed.has(p.id) && p.reason?.kind !== "unsupported");
  const agents: AgentUsageKpi[] = limited.map((p) => ({
    id: p.id,
    name: p.name,
    week: p.view.sevenDay?.percent ?? null,
    fiveHour: p.view.fiveHour?.percent ?? null,
    tone: p.view.tone,
    freeAt: freeOf(p.id),
  }));
  // The agent work goes on with (#1874); without a forecast the closest to its limit, where a
  // tie (or no week anywhere) keeps the metered agent, else the first.
  const leader = leadAgent(forecast)?.agent;
  const leadSpend = spends.find((b) => b.agent === leader && b.here) ?? null;
  const order = [...limited].sort(
    (a, b) =>
      Number(b.id === leader) - Number(a.id === leader) ||
      (b.view.sevenDay?.percent ?? -1) - (a.view.sevenDay?.percent ?? -1) ||
      Number(b.id === metered) - Number(a.id === metered),
  );
  const fallback = providers.filter((p) => !billed.has(p.id));
  const provider =
    leadSpend !== null
      ? undefined
      : (order[0] ??
        fallback.find((p) => p.id === metered) ??
        (spends.length > 0 ? undefined : fallback[0]));
  const shown = provider?.view ?? view;
  const unsupported = provider?.reason?.kind === "unsupported";
  // Only agents billed by API key, or one leads: no limit to show, its cost is the figure.
  const onlySpends = provider === undefined && spends.length > 0;
  const noFigure = unsupported || onlySpends;
  const worst = limited.reduce<"ok" | "throttled" | "locked">(
    (tone, p) => (TONE_RANK[p.view.tone] > TONE_RANK[tone] ? p.view.tone : tone),
    noFigure ? "ok" : shown.tone,
  );
  const spend = leadSpend ?? (onlySpends && spends.length === 1 ? (spends[0] ?? null) : null);
  return {
    state: "ready",
    name: provider?.name ?? spend?.name ?? spends[0]?.name ?? AGENT_NAME.claude_code,
    lead: provider?.id ?? spend?.agent ?? null,
    leadSpend: spend,
    freeAt: provider === undefined ? (spend?.freeAt ?? null) : freeOf(provider.id),
    week: noFigure ? null : (shown.sevenDay?.percent ?? null),
    fiveHour: noFigure ? null : (shown.fiveHour?.percent ?? null),
    stale: !noFigure && shown.stale,
    tone: worst,
    unsupported,
    noLimits: providers
      .filter((p) => p !== provider && !billed.has(p.id) && p.reason?.kind === "unsupported")
      .map((p) => p.name),
    agents,
    spends,
    unreported: budgets[0]?.unreported ?? [],
  };
}

/** One agent on the forecast tile; `budget` for an agent billed by API key with a budget. */
export type ForecastAgent = AgentForecast & {
  readonly name: string;
  readonly budget?: AgentBudget;
  /**
   * The budget of the agent's runs on worker machines only (#1859), beside its own limits here:
   * shown, but never the agent the tiles lead with while another is there.
   */
  readonly elsewhere?: boolean;
};

/** How long the agents' quota lasts at the current pace (#1713), most urgent agent first. */
export type ForecastKpi =
  | { readonly state: "hidden" }
  | { readonly state: "off" }
  /** No agent taking part reports limits (only Gemini CLI without quota, say). */
  | { readonly state: "none" }
  | {
      readonly state: "ready";
      readonly agents: readonly ForecastAgent[];
    };

/**
 * An agent's monthly budget as a forecast: a model without a price gives none; a used-up budget
 * is free again when the month resets.
 */
function budgetForecast(budget: AgentBudget, now: number): ForecastAgent {
  const forecast = budget.forecast ?? { kind: "unknown" };
  const used = forecast.kind === "out" && forecast.at <= now;
  return {
    agent: budget.agent,
    name: budgetName(budget, AGENT_NAME[budget.agent]),
    forecast,
    window: "budget",
    budget,
    ...(budget.here ? {} : { elsewhere: true }),
    ...(used ? { freeAt: forecast.resetsAt } : {}),
  };
}

/**
 * The quota forecast tile from the dispatcher's status: every agent taking part that reports
 * limits, each projected from its own windows and weeks (`usageForecast.ts`), ordered by urgency.
 * An agent billed by API key with a monthly budget (`budgets`) is projected against that budget
 * instead, also when it reports no limits. Older dispatchers report one single view (Claude Code).
 */
export function forecastKpi(
  orchestrator: boolean,
  reply: DispatcherStatusReply | null,
  now: number,
  budgets: readonly AgentBudget[] = [],
): ForecastKpi {
  const view = usageView(orchestrator, reply, now);
  if (view.kind === "hidden") return { state: "hidden" };
  const status = reply?.status;
  if (view.kind === "offline" || status === undefined || status === null) return { state: "off" };
  const providers: readonly ProviderUsage[] = status.providers ?? [
    { agent: "claude_code", ready: true, blocked: false, locked_until: null, usage: status.usage },
  ];
  const withBudget = budgets.filter((b) => b.budgetUsd !== null);
  const budgeted = new Map(
    withBudget.filter((b) => b.here).map((b) => [b.agent, budgetForecast(b, now)]),
  );
  const taking = providers.filter((p) => p.share === undefined || p.share > 0 || p.ready);
  const agents: ForecastAgent[] = taking
    .filter((p) => budgeted.has(p.agent) || p.usage.problem?.kind !== "unsupported")
    .map((p) => budgeted.get(p.agent) ?? { ...agentForecast(p, now), name: AGENT_NAME[p.agent] });
  // The budget of an agent's runs on worker machines, beside its limits here (#1859).
  for (const b of withBudget) {
    if (!b.here && taking.some((p) => p.agent === b.agent)) agents.push(budgetForecast(b, now));
  }
  if (agents.length === 0) return { state: "none" };
  return { state: "ready", agents: byUrgency(agents) };
}

/** The queue tile's waiting time (#483): the running week and the one before. */
export type QueueWaitKpi =
  | { readonly state: "loading" }
  /** No dispatcher answers, or it did not run this week: no data, never a zero. */
  | { readonly state: "noData" }
  /** The dispatcher is older and keeps no queue waits. */
  | { readonly state: "unsupported" }
  | {
      readonly state: "ready";
      /** Starts this week after a queue wait; 0 when the dispatcher ran but nothing waited. */
      readonly runs: number;
      readonly medianSecs: number | null;
      /** Median of the week before; `null` when it has no data or nothing started then. */
      readonly lastWeekSecs: number | null;
    };

/** What the queue tile says about waiting, from the report of `queue_wait_metrics`. */
export function queueWaitKpi(report: QueueWaitReport | null): QueueWaitKpi {
  if (report === null) return { state: "loading" };
  if (report.state === "unsupported") return { state: "unsupported" };
  const weeks = report.waits?.weeks ?? [];
  const current = weeks.at(-1);
  if (report.state === "offline" || current?.covered !== true) return { state: "noData" };
  const before = weeks.at(-2);
  return {
    state: "ready",
    runs: current.runs,
    medianSecs: current.runs > 0 ? current.medianSecs : null,
    lastWeekSecs:
      before !== undefined && before.covered && before.runs > 0 ? before.medianSecs : null,
  };
}
