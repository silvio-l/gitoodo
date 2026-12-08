import { afterAll, beforeAll, describe, expect, it } from "vitest";

import type { DayActivity, QueueWaitReport, QueueWeek } from "../../core/api";
import type { RepoInfo } from "../../core/repoGroups";
import { setLanguage } from "../../i18n";
import type {
  DispatcherStatus,
  DispatcherStatusReply,
  DispatcherWorkers,
  ProviderUsage,
} from "../../core/types";
import {
  achievementsOf,
  activityDays,
  activityLoad,
  activityStatus,
  answerStreak,
  barPercent,
  countKpi,
  dayKpi,
  leadKpi,
  dayTotal,
  HEAT_WEEKS,
  heatLevel,
  heatMax,
  monthMarks,
  recentReport,
  recentStart,
  questionsOf,
  queueWaitKpi,
  reposHint,
  reposKpi,
  roundAverage,
  shownStreak,
  tileTarget,
  todayIndices,
  usageKpi,
  forecastKpi,
  leadAgent,
  weekTotals,
  medianSecs,
  periodTotals,
  workersKpi,
} from "./dashboardModel";
import type { AttentionEntry, AttentionKind } from "./overviewModel";
import type { AgentBudget } from "../../core/apiBudget";

// Day bucketing is local time; pin a zone with a clock change so the DST cases are real.
let zone: string | undefined;
beforeAll(() => {
  zone = process.env["TZ"];
  process.env["TZ"] = "Europe/Berlin";
});
afterAll(() => {
  if (zone === undefined) delete process.env["TZ"];
  else process.env["TZ"] = zone;
});

const day = (over: Partial<DayActivity> = {}): DayActivity => ({
  closedIssues: 0,
  mergedPulls: 0,
  answered: 0,
  leftWaiting: 0,
  ...over,
});

const left = (...flags: number[]): DayActivity[] => flags.map((n) => day({ leftWaiting: n }));

function entry(kind: AttentionKind, since: number, repo = "o/r", n = 1): AttentionEntry {
  return {
    id: `${kind}-${repo}-${String(n)}`,
    kind,
    account: "a",
    repo,
    number: n,
    title: "t",
    url: "",
    since,
    failing: null,
  };
}

describe("activity days", () => {
  it("runs from the first weekday eleven weeks back through today, at local midnights", () => {
    // Wednesday 11 Nov 2026, 15:00 local; weeks start on Monday.
    const days = activityDays(new Date(2026, 10, 11, 15, 0), 1);
    expect(days).toHaveLength(11 * 7 + 3);
    expect([days[0]?.getMonth(), days[0]?.getDate(), days[0]?.getDay()]).toEqual([7, 24, 1]);
    const last = days[days.length - 1];
    expect([last?.getMonth(), last?.getDate(), last?.getHours()]).toEqual([10, 11, 0]);
    expect(days.every((d) => d.getHours() === 0 && d.getMinutes() === 0)).toBe(true);
  });

  it("follows the region's first weekday", () => {
    const sunday = activityDays(new Date(2026, 10, 11, 15, 0), 7, 1);
    expect(sunday.map((d) => d.getDay())).toEqual([0, 1, 2, 3]);
    // On the first weekday itself the running week holds only today.
    expect(activityDays(new Date(2026, 10, 9, 0, 0), 1, 1)).toHaveLength(1);
  });

  it("keeps whole calendar days across clock changes (23 and 25 hours)", () => {
    // Berlin: summer time ends 25 Oct 2026, begins 29 Mar 2026.
    const autumn = activityDays(new Date(2026, 9, 28, 9, 0), 1, 1);
    const spring = activityDays(new Date(2026, 3, 1, 9, 0), 1, 1);
    const hours = (list: Date[]) =>
      list.slice(1).map((d, i) => (d.getTime() - (list[i]?.getTime() ?? 0)) / 3_600_000);
    expect(hours(activityDays(new Date(2026, 9, 26, 9, 0), 1, 2))).toContain(25);
    expect(hours(activityDays(new Date(2026, 2, 30, 9, 0), 1, 2))).toContain(23);
    expect([...autumn, ...spring].every((d) => d.getHours() === 0)).toBe(true);
    expect(autumn.map((d) => d.getDate())).toEqual([26, 27, 28]);
  });
});

describe("the heat map's year", () => {
  it("reaches 52 weeks back to the region's first weekday, today last", () => {
    // Friday 20 Nov 2026; weeks start on Monday, so the year begins Monday 17 Nov 2025.
    const days = activityDays(new Date(2026, 10, 20, 9, 0), 1, HEAT_WEEKS);
    expect(days).toHaveLength(52 * 7 + 5);
    expect([days[0]?.getFullYear(), days[0]?.getMonth(), days[0]?.getDate()]).toEqual([
      2025, 10, 17,
    ]);
    expect(days.at(-1)?.getDate()).toBe(20);
    // Both clock changes of 2026 lie inside: every day still starts at local midnight.
    expect(days.every((d) => d.getHours() === 0)).toBe(true);
    expect(new Set(days.map((d) => d.toDateString())).size).toBe(days.length);
  });

  it("feeds the bars with its last twelve weeks, the running one included", () => {
    const days = activityDays(new Date(2026, 10, 20, 9, 0), 1, HEAT_WEEKS);
    const start = recentStart(days.length);
    expect(start).toBe(41 * 7);
    expect(days[start]?.getDay()).toBe(1);
    expect(days.slice(start)).toEqual(activityDays(new Date(2026, 10, 20, 9, 0), 1));
    // Fewer days than twelve weeks: all of them.
    expect(recentStart(30)).toBe(0);
    const report = {
      days: days.map((_, i) => day({ mergedPulls: i })),
      answered: 4,
      medianAnswerSecs: 60,
      progress: { repos: 1, ready: 1, pending: 0, failed: [] },
    };
    const recent = recentReport(report);
    expect(recent.days).toHaveLength(11 * 7 + 5);
    expect(recent.days[0]?.mergedPulls).toBe(start);
    // The facts come from the core, already for the same weeks.
    expect([recent.answered, recent.medianAnswerSecs]).toEqual([4, 60]);
  });

  it("labels the week columns where a month begins", () => {
    const days = activityDays(new Date(2026, 10, 20, 9, 0), 1, HEAT_WEEKS);
    const marks = monthMarks(days);
    const named = marks.map(
      (m) => `${String(m.month.getFullYear())}-${String(m.month.getMonth() + 1)}`,
    );
    // 1 Dec 2025 is a Monday in column 2: too close for a label of November in column 0.
    expect(named[0]).toBe("2025-12");
    expect(marks[0]?.column).toBe(2);
    expect(named.at(-1)).toBe("2026-11");
    expect(marks).toHaveLength(12);
    for (const mark of marks) {
      const week = days.slice(mark.column * 7, mark.column * 7 + 7);
      expect(week.some((d) => d.getTime() === mark.month.getTime())).toBe(true);
    }
    expect(marks.slice(1).every((m, i) => m.column - (marks[i]?.column ?? 0) >= 4)).toBe(true);
  });

  it("names the first column's month only when the next one is far enough away", () => {
    // Thursday 31 Dec 2026, nine weeks from Monday 2 Nov: December begins in column 4.
    const far = monthMarks(activityDays(new Date(2026, 11, 31, 9, 0), 1, 9));
    expect(far.map((m) => [m.column, m.month.getMonth(), m.month.getDate()])).toEqual([
      [0, 10, 1],
      [4, 11, 1],
    ]);
    // Monday 30 Nov 2026, nine weeks from Monday 5 Oct: November begins in column 3, so October
    // in column 0 would collide with it.
    const near = monthMarks(activityDays(new Date(2026, 10, 30, 9, 0), 1, 9));
    expect(near.map((m) => [m.column, m.month.getMonth()])).toEqual([[3, 10]]);
  });
});

describe("weeks and steps", () => {
  it("sums days in weeks of seven, the running week partial", () => {
    const days = activityDays(new Date(2026, 10, 11, 15, 0), 1, 2);
    const activity = days.map((_, i) =>
      day({ closedIssues: 1, mergedPulls: i % 2, answered: i === 8 ? 3 : 0 }),
    );
    const weeks = weekTotals(days, activity);
    expect(weeks).toHaveLength(2);
    expect(weeks[0]).toMatchObject({ closedIssues: 7, mergedPulls: 3, answered: 0, days: 7 });
    expect(weeks[1]).toMatchObject({ closedIssues: 3, mergedPulls: 2, answered: 3, days: 3 });
    expect(weeks[1]?.total).toBe(8);
    expect(weeks[1]?.start.getDate()).toBe(9);
    expect(dayTotal(day({ closedIssues: 1, mergedPulls: 2, answered: 3, leftWaiting: 9 }))).toBe(6);
  });

  it("takes each week's answer time from its days' answer spans (#1388)", () => {
    const days = activityDays(new Date(2026, 10, 11, 15, 0), 1, 2);
    const activity = days.map((_, i) =>
      i === 1
        ? day({ answered: 2, answerSecs: [600, 3_000] })
        : i === 3
          ? day({ answered: 1, answerSecs: [100] })
          : day({}),
    );
    const weeks = weekTotals(days, activity);
    // Three answers: 100, 600, 3000 s, the middle one.
    expect(weeks[0]?.medianAnswerSecs).toBe(600);
    expect(weeks[1]?.medianAnswerSecs).toBeNull();
    // Figures kept without spans give no answer time rather than a wrong one.
    expect(periodTotals([day({ answered: 2 })]).medianAnswerSecs).toBeNull();
  });

  it("takes the median as the core does", () => {
    expect(medianSecs([])).toBeNull();
    expect(medianSecs([5, 1, 3])).toBe(3);
    // The two middle values' mean, rounded down: (3 + 6) / 2.
    expect(medianSecs([10, 1, 3, 6])).toBe(4);
  });

  it("finds today and the running week's start", () => {
    expect(todayIndices(80)).toEqual({ today: 79, weekStart: 77 });
    expect(todayIndices(77)).toEqual({ today: 76, weekStart: 70 });
    expect(todayIndices(1)).toEqual({ today: 0, weekStart: 0 });
  });

  it("scales bars to the busiest week and keeps small ones visible", () => {
    expect(barPercent(0, 10)).toBe(0);
    expect(barPercent(1, 100)).toBe(6);
    expect(barPercent(50, 100)).toBe(50);
    expect(barPercent(3, 0)).toBe(0);
  });

  it("steps heat by quarters of the busiest day", () => {
    expect([0, 1, 2, 3, 4, 5, 6, 7, 8].map((n) => heatLevel(n, 8))).toEqual([
      0, 1, 1, 2, 2, 3, 3, 4, 4,
    ]);
    expect(heatLevel(1, 100)).toBe(1);
    expect(heatLevel(5, 0)).toBe(0);
    expect(heatLevel(9, 8)).toBe(4);
  });

  it("keeps one outlier day from washing out the year", () => {
    // 99 ordinary days of 1 to 4 and one day of 100.
    const totals = [...Array.from({ length: 99 }, (_, i) => (i % 4) + 1), 100, 0, 0];
    const max = heatMax(totals);
    expect(max).toBe(4);
    expect([1, 2, 3, 4, 100].map((n) => heatLevel(n, max))).toEqual([1, 2, 3, 4, 4]);
    // Few busy days: the busiest one sets the top.
    expect(heatMax([0, 2, 0, 8])).toBe(8);
    expect(heatMax([0, 0])).toBe(0);
    expect(heatMax([])).toBe(0);
  });
});

describe("answer streak", () => {
  it("counts kept days back from today", () => {
    expect(answerStreak(left(1, 1, 0, 0, 0))).toEqual({ days: 3, capped: false });
  });

  it("lets a running today neither count nor break", () => {
    expect(answerStreak(left(1, 1, 0, 0, 1))).toEqual({ days: 2, capped: false });
  });

  it("forgives a single missed day, not two in a row", () => {
    expect(answerStreak(left(1, 1, 0, 1, 0, 0))).toEqual({ days: 3, capped: false });
    expect(answerStreak(left(1, 0, 1, 1, 0, 0))).toEqual({ days: 2, capped: false });
    // A missed yesterday plus a not-yet-kept today is still only one miss.
    expect(answerStreak(left(1, 1, 0, 0, 1, 1))).toEqual({ days: 2, capped: false });
  });

  it("marks a streak that reaches the first day read as possibly longer", () => {
    expect(answerStreak(left(0, 0, 0))).toEqual({ days: 3, capped: true });
    expect(answerStreak(left(1, 0, 0))).toEqual({ days: 2, capped: true });
  });

  it("has no streak without kept days", () => {
    expect(answerStreak([])).toEqual({ days: 0, capped: false });
    expect(answerStreak(left(1, 1))).toEqual({ days: 0, capped: false });
    expect(answerStreak(left(1))).toEqual({ days: 0, capped: false });
  });

  it("shows none without a single answer and lets live waiting questions hold today open", () => {
    const quiet = { days: left(0, 0, 0), answered: 0, medianAnswerSecs: null };
    expect(shownStreak(quiet, 0)).toEqual({ days: 0, capped: false });
    const active = { days: left(1, 0, 0), answered: 4, medianAnswerSecs: 60 };
    expect(shownStreak(active, 0)).toEqual({ days: 2, capped: true });
    // An overdue question right now: today does not count, but does not break either.
    expect(shownStreak(active, 1)).toEqual({ days: 1, capped: true });
  });
});

describe("key numbers", () => {
  const status = (over: Partial<DispatcherStatus> = {}): DispatcherStatusReply => ({
    state: "running",
    status: {
      usage: {
        five_hour: { percent: 34, resets_at: null },
        seven_day: { percent: 12, resets_at: null },
        models: {},
        updated_at: Math.floor(Date.UTC(2026, 10, 11, 12) / 1000),
        stale: false,
        source: "status_line",
      },
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 2,
      max_workers: 4,
      queued: 1,
      ...over,
    },
  });
  const workers = (
    n: number,
    state: DispatcherWorkers["state"] = "running",
  ): DispatcherWorkers => ({
    state,
    workers: Array.from({ length: n }, () => ({}) as DispatcherWorkers["workers"][number]),
  });

  it("splits the pool by machine and adds what other orchestrators hold", () => {
    const on = (...hosts: string[]): DispatcherWorkers => ({
      state: "running",
      workers: hosts.map((host, i) => ({
        issue: `a/o/r#${String(i)}`,
        worker: `w${String(i)}`,
        host,
        restarts: 0,
      })),
    });
    expect(workersKpi(true, on("pc840", "local", "pc840"), status(), false, 2)).toMatchObject({
      running: 3,
      here: 1,
      machines: [{ host: "pc840", count: 2 }],
      elsewhere: 2,
    });
    // Nothing runs anywhere: the stale leases of a reset install count nowhere.
    expect(workersKpi(true, on(), status(), false)).toMatchObject({
      running: 0,
      here: 0,
      machines: [],
      elsewhere: 0,
    });
    // Background automation sessions have no tile on the board and are not counted as issue workers.
    expect(
      workersKpi(
        true,
        {
          state: "running",
          workers: [
            { issue: "automation:context-optimization", worker: "w0", host: "local", restarts: 0 },
          ],
        },
        status(),
        false,
      ),
    ).toMatchObject({ running: 0, here: 0 });
  });

  it("reads workers from the status window's list and the pool size from the dispatcher", () => {
    expect(workersKpi(true, workers(2), status(), false)).toMatchObject({
      state: "ready",
      run: "running",
      running: 2,
      max: 4,
      queued: 1,
      elsewhere: 0,
    });
    // The pool size stays unknown rather than 0 while the dispatcher status is missing.
    expect(workersKpi(null, workers(3), null, null)).toMatchObject({
      state: "ready",
      run: "running",
      running: 3,
      max: null,
      queued: null,
    });
    expect(workersKpi(false, workers(2), status(), false)).toEqual({ state: "direct" });
    expect(workersKpi(true, null, null, false)).toEqual({ state: "loading" });
    expect(workersKpi(true, workers(0, "unsupported"), null, false)).toEqual({
      state: "unsupported",
    });
  });

  it("never reads more than the pool: a lowered limit shows as over it (#1531)", () => {
    expect(workersKpi(true, workers(4), status(), false)).toMatchObject({
      running: 4,
      max: 4,
      over: false,
    });
    expect(workersKpi(true, workers(5), status(), false)).toMatchObject({
      running: 5,
      max: 4,
      over: true,
    });
    expect(workersKpi(null, workers(5), null, null)).toMatchObject({ max: null, over: false });
  });

  it("reads paused and offline as the board does (runStateOf)", () => {
    // Paused wins over offline, as on the board's run line; running work stays counted.
    expect(workersKpi(true, workers(1), status(), true)).toMatchObject({
      state: "ready",
      run: "paused",
      running: 1,
    });
    expect(workersKpi(true, workers(0, "offline"), null, true)).toMatchObject({ run: "paused" });
    expect(workersKpi(true, workers(0, "offline"), null, false)).toEqual({ state: "off" });
    expect(workersKpi(true, workers(0, "offline"), null, null)).toEqual({ state: "off" });
  });

  it("keeps only the questions of the attention list for the answer streak", () => {
    const approval = { ...entry("question", 100, "o/r", 2), approval: true };
    const task = { ...entry("question", 100, "o/r", 4), task: true };
    const attention = [entry("overdue", 1_000), approval, task, entry("checks", 0, "o/r", 5)];
    expect(questionsOf(attention).map((q) => q.number)).toEqual([1]);
  });

  it("counts only the workers of repos with the autopilot on, per agent (#933)", () => {
    const run = (...issues: [string, DispatcherWorkers["workers"][number]["agent"]][]) =>
      ({
        state: "running",
        workers: issues.map(([issue, agent], i) => ({
          issue,
          worker: `w${String(i)}`,
          host: "local",
          restarts: 0,
          ...(agent === undefined ? {} : { agent }),
        })),
      }) satisfies DispatcherWorkers;
    const reply = run(
      ["a/o/on#1", "codex"],
      ["a/o/on#2", "claude_code"],
      ["a/o/on#3", "codex"],
      ["a/o/paused#4", "codex"],
      ["a/o/on#5", undefined],
    );
    const kpi = workersKpi(true, reply, status(), false, 0, new Set(["a/o/on"]));
    expect(kpi).toMatchObject({
      state: "ready",
      running: 4,
      agents: [
        { agent: "codex", count: 2 },
        { agent: "claude_code", count: 1 },
        { agent: null, count: 1 },
      ],
    });
    // Without a scope every worker counts.
    expect(workersKpi(true, reply, status(), false)).toMatchObject({ running: 5 });
  });

  it("counts active repos out of the enabled ones", () => {
    const repo = (state: RepoInfo["state"]) => ({ state }) as RepoInfo;
    expect(reposKpi([repo("active"), repo("paused"), repo("active"), repo("off")])).toEqual({
      active: 2,
      paused: 1,
      enabled: 4,
      hidden: 0,
    });
    expect(reposKpi([])).toEqual({ active: 0, paused: 0, enabled: 0, hidden: 0 });
  });

  it("names the hidden repos, so the tile adds up to the forge account", () => {
    setLanguage("de");
    const repo = (state: RepoInfo["state"]) => ({ state }) as RepoInfo;
    const list = [repo("active"), repo("paused"), repo("paused")];
    expect(reposHint(reposKpi(list, 3))).toBe("2 pausiert · 3 ausgeblendet");
    expect(reposHint(reposKpi(list))).toBe("2 pausiert");
    expect(reposHint(reposKpi([repo("active")]))).toBeNull();
    expect(reposHint(reposKpi([], 2))).toBe("keins eingeschaltet · 2 ausgeblendet");
    expect(reposHint(reposKpi([]))).toBe("keins eingeschaltet");
    setLanguage("en");
    expect(reposHint(reposKpi(list, 1))).toBe("2 paused · 1 hidden");
  });

  it("sums merges of the running week and today, unknown until read", () => {
    const ready = (days: DayActivity[]) =>
      ({ state: "ready", data: { days, answered: 0, medianAnswerSecs: null } }) as const;
    const days = Array.from({ length: 10 }, (_, i) => day({ mergedPulls: i }));
    // Day 10 is the third of its week; last week by the same weekday: days 0 to 2.
    expect(countKpi(ready(days), "mergedPulls")).toEqual({
      state: "ready",
      week: 7 + 8 + 9,
      today: 9,
      lastWeek: null,
      delta: 7 + 8 + 9 - (0 + 1 + 2),
    });
    // First day of a week (#757): the week is just today, so the previous week comes along.
    const monday = Array.from({ length: 15 }, (_, i) => day({ mergedPulls: i }));
    expect(countKpi(ready(monday), "mergedPulls")).toMatchObject({
      week: 14,
      today: 14,
      lastWeek: 7 + 8 + 9 + 10 + 11 + 12 + 13,
      delta: 14 - 7,
    });
    // The first week read has nothing to compare with.
    expect(countKpi(ready(days.slice(0, 5)), "mergedPulls")).toMatchObject({ delta: null });
    expect(countKpi({ state: "loading" }, "mergedPulls")).toEqual({ state: "loading" });
    expect(countKpi({ state: "error" }, "closedIssues")).toEqual({ state: "error" });
    expect(countKpi({ state: "none" }, "answered")).toEqual({ state: "none" });
    expect(countKpi(ready([]), "mergedPulls")).toEqual({ state: "none" });
  });

  it("counts closed issues and answers by the same rule (#933)", () => {
    const days = Array.from({ length: 9 }, (_, i) =>
      day({ closedIssues: 1, answered: i === 8 ? 4 : 0, mergedPulls: 9 }),
    );
    const load = { state: "ready", data: { days, answered: 4, medianAnswerSecs: 60 } } as const;
    expect(countKpi(load, "closedIssues")).toMatchObject({ week: 2, today: 1, delta: 0 });
    expect(countKpi(load, "answered")).toMatchObject({ week: 4, today: 4, delta: 4 });
  });

  it("shows the activity as soon as one repo is read, with the rest as a note (#337)", () => {
    const days = Array.from({ length: 10 }, (_, i) => day({ mergedPulls: i }));
    const report = (ready: number, pending: number, failed: string[] = []) => ({
      days,
      answered: 0,
      medianAnswerSecs: null,
      progress: { repos: 25, ready, pending, failed },
    });
    // Nothing read yet: the reading note with the count, no zero chart.
    expect(activityLoad(report(0, 25))).toEqual({
      state: "loading",
      progress: report(0, 25).progress,
    });
    // Partly read: the chart and "Merged this week" already count what is there.
    const partial = activityLoad(report(12, 13));
    expect(partial.state).toBe("ready");
    expect(countKpi(partial, "mergedPulls")).toMatchObject({ state: "ready", week: 7 + 8 + 9 });
    expect(activityStatus(partial.state === "ready" ? partial.progress : undefined)).toEqual({
      updating: { done: 12, total: 25 },
      failed: [],
    });
    // One repo failed: left out and named, the others count.
    const oneFailed = report(24, 0, ["o/broken"]);
    expect(activityLoad(oneFailed).state).toBe("ready");
    expect(activityStatus(oneFailed.progress)).toEqual({ updating: null, failed: ["o/broken"] });
    // All in: no note.
    expect(activityStatus(report(25, 0).progress)).toBeNull();
    expect(activityStatus(undefined)).toBeNull();
    // Every repo failed: the error with "Try again".
    expect(activityLoad(report(0, 0, ["o/a", "o/b"]))).toEqual({ state: "error" });
  });

  it("shows the agent's weekly usage, hidden in direct mode, off without a dispatcher", () => {
    const now = Date.UTC(2026, 10, 11, 12, 0, 30);
    const ready = usageKpi(true, status(), now);
    expect(ready).toMatchObject({ state: "ready", name: "Claude Code", week: 12, fiveHour: 34 });
    expect(usageKpi(false, status(), now)).toEqual({ state: "hidden" });
    expect(usageKpi(true, { state: "offline", status: null }, now)).toEqual({ state: "off" });
  });

  it("names Gemini CLI as reporting no limits instead of leaving it out (#963)", () => {
    const now = Date.UTC(2026, 10, 11, 12, 0, 30);
    const usage = status().status?.usage;
    if (usage === undefined) throw new Error("fixture");
    const gemini = {
      agent: "gemini",
      ready: true,
      blocked: false,
      locked_until: null,
      share: 20,
      usage: {
        five_hour: null,
        seven_day: null,
        models: {},
        updated_at: null,
        stale: false,
        source: null,
        problem: { kind: "unsupported" },
      },
    } as const;
    const claude = {
      agent: "claude_code",
      ready: true,
      blocked: false,
      locked_until: null,
      usage,
    } as const;
    const pooled = usageKpi(
      true,
      status({ usage_agent: "claude_code", providers: [{ ...claude, share: 80 }, gemini] }),
      now,
    );
    expect(pooled).toMatchObject({
      name: "Claude Code",
      week: 12,
      unsupported: false,
      noLimits: ["Gemini CLI"],
    });
    // Gemini CLI as the metered agent: no value and no "unknown", but its honest state.
    const alone = usageKpi(true, status({ usage_agent: "gemini", providers: [gemini] }), now);
    expect(alone).toMatchObject({
      name: "Gemini CLI",
      week: null,
      fiveHour: null,
      stale: false,
      tone: "ok",
      unsupported: true,
      noLimits: [],
    });
  });
  it("names every agent with limits and shows the one closest to its weekly limit (#1713)", () => {
    const now = Date.UTC(2026, 10, 11, 12, 0, 30);
    const usage = status().status?.usage;
    if (usage === undefined) throw new Error("fixture");
    const entry = (agent: "claude_code" | "codex", week: number) => ({
      agent,
      ready: true,
      blocked: false,
      locked_until: null,
      usage: { ...usage, seven_day: { percent: week, resets_at: null } },
    });
    const both = usageKpi(
      true,
      status({
        usage_agent: "claude_code",
        providers: [entry("claude_code", 12), entry("codex", 55)],
      }),
      now,
    );
    expect(both).toMatchObject({ name: "Codex", week: 55 });
    expect(both.state === "ready" && both.agents.map((a) => [a.id, a.week])).toEqual([
      ["claude_code", 12],
      ["codex", 55],
    ]);
    // A tie keeps the agent the dispatcher meters by.
    const tie = usageKpi(
      true,
      status({ usage_agent: "codex", providers: [entry("claude_code", 30), entry("codex", 30)] }),
      now,
    );
    expect(tie).toMatchObject({ name: "Codex", week: 30 });
  });

  it("forecasts every agent with limits, the first to run out first (#1713)", () => {
    const now = Date.UTC(2026, 10, 11, 12);
    const secs = (ms: number) => (now + ms) / 1000;
    const hour = 3600 * 1000;
    const usage = status().status?.usage;
    if (usage === undefined) throw new Error("fixture");
    const entry = (agent: "claude_code" | "codex" | "gemini", fiveHour: number | null) => ({
      agent,
      ready: true,
      blocked: false,
      locked_until: null,
      usage: {
        ...usage,
        five_hour: fiveHour === null ? null : { percent: fiveHour, resets_at: secs(2.5 * hour) },
        seven_day: fiveHour === null ? null : { percent: 10, resets_at: secs(84 * hour) },
      },
    });
    const gemini = {
      ...entry("gemini", null),
      usage: { ...entry("gemini", null).usage, problem: { kind: "unsupported" as const } },
    };
    const f = forecastKpi(
      true,
      status({ providers: [entry("claude_code", 10), entry("codex", 90), gemini] }),
      now,
    );
    expect(f.state === "ready" && f.agents.map((a) => [a.name, a.forecast.kind, a.window])).toEqual(
      [
        ["Codex", "out", "five_hour"],
        ["Claude Code", "enough", "seven_day"],
      ],
    );
    expect(forecastKpi(true, status({ providers: [gemini] }), now)).toEqual({ state: "none" });
    expect(forecastKpi(false, status(), now)).toEqual({ state: "hidden" });
    expect(forecastKpi(true, { state: "offline", status: null }, now)).toEqual({ state: "off" });

    // Gemini CLI on an API key with a budget: projected against the budget (#1713).
    const budget: AgentBudget = {
      agent: "gemini",
      here: true,
      machines: [],
      unreported: [],
      spent: { usd: 40, estimated: true, unpriced: [], runs: 9 },
      budgetUsd: 50,
      forecast: { kind: "out", at: now + 3 * 24 * hour, resetsAt: now + 19 * 24 * hour },
    };
    const withBudget = forecastKpi(
      true,
      status({ providers: [entry("claude_code", 10), gemini] }),
      now,
      [budget],
    );
    expect(
      withBudget.state === "ready" && withBudget.agents.map((a) => [a.agent, a.window, a.budget]),
    ).toEqual([
      ["gemini", "budget", budget],
      ["claude_code", "seven_day", undefined],
    ]);
    // Without a budget there is nothing to project it against.
    expect(
      forecastKpi(true, status({ providers: [gemini] }), now, [{ ...budget, budgetUsd: null }]),
    ).toEqual({ state: "none" });
    // Its month's cost takes the place of "no limits" on the usage tile.
    const u = usageKpi(true, status({ providers: [entry("claude_code", 10), gemini] }), now, [
      budget,
    ]);
    expect(u.state === "ready" && [u.name, u.noLimits, u.spends.map((b) => b.name)]).toEqual([
      "Claude Code",
      [],
      ["Gemini CLI"],
    ]);
    const only = usageKpi(true, status({ providers: [gemini] }), now, [budget]);
    expect(only).toMatchObject({ name: "Gemini CLI", week: null, unsupported: false });
  });
});

describe("tile targets on the board (#729, #933)", () => {
  it("leads to filtered lists, never to one item", () => {
    expect(tileTarget("checks")).toEqual({ page: "work", link: { filter: "failing" } });
    expect(tileTarget("queue")).toEqual({ page: "work", link: { filter: { states: ["ready"] } } });
    expect(tileTarget("workers")).toEqual({ page: "sessions" });
    expect(tileTarget("repos")).toEqual({ page: "work" });
  });
});

describe("achievements (#933)", () => {
  const start = new Date(2026, 10, 2);
  const daysOf = (n: number) => Array.from({ length: n }, (_, i) => new Date(2026, 10, 2 + i));

  it("counts the merge streak back from today; a running today without a merge waits", () => {
    const merged = (...counts: number[]) => counts.map((mergedPulls) => day({ mergedPulls }));
    const streak = (...counts: number[]) =>
      achievementsOf(daysOf(counts.length), merged(...counts)).mergeStreak;
    expect(streak(0, 1, 2, 3)).toEqual({ days: 3, capped: false });
    expect(streak(0, 1, 2, 0)).toEqual({ days: 2, capped: false });
    expect(streak(1, 1, 0, 0)).toEqual({ days: 0, capped: false });
    // Reaching the first day read: it may be longer.
    expect(streak(1, 1, 1)).toEqual({ days: 3, capped: true });
    expect(streak()).toEqual({ days: 0, capped: false });
  });

  it("names the best week and day once there is a second week, and the milestone reached", () => {
    const activity = Array.from({ length: 10 }, (_, i) => day({ mergedPulls: i === 9 ? 6 : 1 }));
    const a = achievementsOf(daysOf(10), activity);
    // Week 1: seven merges; week 2 so far: 1 + 1 + 6.
    expect(a.bestWeek).toEqual({ count: 8, current: true });
    expect(a.bestDay).toEqual({ count: 6, today: true });
    expect(a.merged).toBe(15);
    expect(a.milestone).toBe(10);
    // One week only: no record to speak of.
    const first = achievementsOf(daysOf(3), activity.slice(0, 3));
    expect(first.bestWeek.count).toBe(0);
    expect(first.bestDay.count).toBe(0);
    expect(first.milestone).toBeNull();
    expect(start.getDate()).toBe(2);
  });

  it("reaches 100 merges as a milestone, not before", () => {
    const many = (n: number) => [day({ mergedPulls: n })];
    expect(achievementsOf(daysOf(1), many(99)).milestone).toBe(50);
    expect(achievementsOf(daysOf(1), many(100)).milestone).toBe(100);
  });
});

describe("queueWaitKpi (#483)", () => {
  const week = (over: Partial<QueueWeek> = {}): QueueWeek => ({
    start: "2026-11-16T00:00:00.000Z",
    covered: true,
    runs: 3,
    medianSecs: 300,
    longestSecs: 900,
    ...over,
  });
  const running = (...weeks: QueueWeek[]): QueueWaitReport => ({
    state: "running",
    waits: { weeks },
  });

  it("is loading before the first answer", () => {
    expect(queueWaitKpi(null)).toEqual({ state: "loading" });
  });

  it("has no data without a running dispatcher, never zero", () => {
    expect(queueWaitKpi({ state: "offline", waits: null })).toEqual({ state: "noData" });
  });

  it("has no data when the dispatcher did not run this week", () => {
    expect(queueWaitKpi(running(week(), week({ covered: false, runs: 0 })))).toEqual({
      state: "noData",
    });
    expect(queueWaitKpi(running())).toEqual({ state: "noData" });
  });

  it("says when the dispatcher keeps no waits", () => {
    expect(queueWaitKpi({ state: "unsupported", waits: null })).toEqual({ state: "unsupported" });
  });

  it("takes this week's median and the one of the week before", () => {
    expect(queueWaitKpi(running(week({ medianSecs: 1_200 }), week({ runs: 2 })))).toEqual({
      state: "ready",
      runs: 2,
      medianSecs: 300,
      lastWeekSecs: 1_200,
    });
  });

  it("a week the dispatcher ran without a start has no median, an uncovered one no comparison", () => {
    expect(
      queueWaitKpi(
        running(
          week({ covered: false, runs: 0, medianSecs: null }),
          week({ runs: 0, medianSecs: null }),
        ),
      ),
    ).toEqual({ state: "ready", runs: 0, medianSecs: null, lastWeekSecs: null });
  });
});

describe("today against the week (today strip)", () => {
  const ready = (days: DayActivity[]) =>
    ({ state: "ready", data: { days, answered: 0, medianAnswerSecs: null } }) as const;

  it("averages the seven full days before today, today left out", () => {
    // Twelve days: the four oldest do not count, then 7 full days with 2 merges each, today 5.
    const days = [
      ...Array.from({ length: 4 }, () => day({ mergedPulls: 40 })),
      ...Array.from({ length: 7 }, () => day({ mergedPulls: 2 })),
      day({ mergedPulls: 5 }),
    ];
    expect(dayKpi(ready(days), "mergedPulls")).toEqual({
      state: "ready",
      today: 5,
      average: 2,
      trend: "up",
    });
    // A busy today does not raise its own yardstick.
    days[days.length - 1] = day({ mergedPulls: 500 });
    expect(dayKpi(ready(days), "mergedPulls")).toMatchObject({ average: 2, trend: "up" });
  });

  it("rounds the average to one decimal and compares with what is shown", () => {
    expect(roundAverage(10 / 7)).toBe(1.4);
    expect(roundAverage(7 / 7)).toBe(1);
    expect(roundAverage(0.35)).toBe(0.4);
    // 8 closed over seven days is 1.14, shown as "1.1": today's 1 is below it.
    const days = [
      day({ closedIssues: 2 }),
      ...Array.from({ length: 6 }, () => day({ closedIssues: 1 })),
      day({ closedIssues: 1 }),
    ];
    expect(dayKpi(ready(days), "closedIssues")).toMatchObject({ average: 1.1, trend: "down" });
    // 51 over seven days is 7.29, shown as "7.3": today's 7 is just below.
    const near = [
      day({ answered: 9 }),
      ...Array.from({ length: 6 }, () => day({ answered: 7 })),
      day({ answered: 7 }),
    ];
    expect(dayKpi(ready(near), "answered")).toMatchObject({ average: 7.3, trend: "down" });
    const flat = [
      day({ answered: 7 }),
      ...Array.from({ length: 6 }, () => day({ answered: 7 })),
      day({ answered: 7 }),
    ];
    expect(dayKpi(ready(flat), "answered")).toMatchObject({ average: 7, trend: "same" });
  });

  it("an empty week averages zero, and a quiet today is on it", () => {
    const days = Array.from({ length: 8 }, () => day());
    expect(dayKpi(ready(days), "mergedPulls")).toEqual({
      state: "ready",
      today: 0,
      average: 0,
      trend: "same",
    });
    days[7] = day({ mergedPulls: 1 });
    expect(dayKpi(ready(days), "mergedPulls")).toMatchObject({ average: 0, trend: "up" });
  });

  it("has no average before seven full days were read, and nothing while loading", () => {
    const days = Array.from({ length: 7 }, () => day({ mergedPulls: 1 }));
    expect(dayKpi(ready(days), "mergedPulls")).toEqual({
      state: "ready",
      today: 1,
      average: null,
      trend: null,
    });
    expect(dayKpi(ready([]), "mergedPulls")).toEqual({ state: "none" });
    expect(dayKpi({ state: "loading" }, "mergedPulls")).toEqual({ state: "loading" });
    expect(dayKpi({ state: "error" }, "closedIssues")).toEqual({ state: "error" });
    expect(dayKpi({ state: "none" }, "answered")).toEqual({ state: "none" });
  });

  it("today begins at local midnight: a second before it is still yesterday", () => {
    const before = activityDays(new Date(2026, 10, 19, 23, 59, 59), 1);
    const after = activityDays(new Date(2026, 10, 20, 0, 0, 0), 1);
    expect(after).toHaveLength(before.length + 1);
    expect(before.at(-1)?.getTime()).toBe(new Date(2026, 10, 19).getTime());
    expect(after.at(-1)?.getTime()).toBe(new Date(2026, 10, 20).getTime());
    // The seven full days before today are the seven entries before the last.
    expect(after.slice(-8, -1).map((d) => d.getDate())).toEqual([13, 14, 15, 16, 17, 18, 19]);
  });

  it("today follows the user's time zone, not UTC", () => {
    // 23:30 UTC on 20 Nov is already 21 Nov in Berlin and Kolkata, still 20 Nov in New York.
    const instant = Date.UTC(2026, 10, 20, 23, 30);
    const todayIn = (tz: string) => {
      process.env["TZ"] = tz;
      const last = activityDays(new Date(instant), 1).at(-1);
      return [last?.getDate(), last?.toISOString()];
    };
    try {
      expect(todayIn("Europe/Berlin")).toEqual([21, "2026-11-20T23:00:00.000Z"]);
      expect(todayIn("America/New_York")).toEqual([20, "2026-11-20T05:00:00.000Z"]);
      expect(todayIn("Asia/Kolkata")).toEqual([21, "2026-11-20T18:30:00.000Z"]);
    } finally {
      process.env["TZ"] = "Europe/Berlin";
    }
  });
});

describe("leadKpi (#1811)", () => {
  const blank: DayActivity = { closedIssues: 0, mergedPulls: 0, answered: 0, leftWaiting: 0 };
  const load = (today: number | undefined, week: number | null | undefined) =>
    ({
      state: "ready",
      data: {
        days: [blank, today === undefined ? blank : { ...blank, medianLeadSecs: today }],
        answered: 0,
        medianAnswerSecs: null,
        ...(week === undefined ? {} : { medianLeadWeekSecs: week }),
      },
    }) as const;

  it("compares today's median with the week's, longer as up", () => {
    expect(leadKpi(load(7_200, 3_600))).toEqual({
      state: "ready",
      today: 7_200,
      week: 3_600,
      trend: "up",
    });
    expect(leadKpi(load(1_800, 3_600))).toMatchObject({ trend: "down" });
  });

  it("reads spans within a tenth of the week as the same", () => {
    expect(leadKpi(load(3_900, 3_600))).toMatchObject({ trend: "same" });
  });

  it("has no trend without a merge today or without a week figure", () => {
    expect(leadKpi(load(undefined, 3_600))).toEqual({
      state: "ready",
      today: null,
      week: 3_600,
      trend: null,
    });
    expect(leadKpi(load(3_600, undefined))).toMatchObject({ week: null, trend: null });
    expect(leadKpi({ state: "loading" })).toEqual({ state: "loading" });
  });
});

describe("both usage tiles lead with the same agent (#1874)", () => {
  const now = Date.UTC(2026, 10, 23, 14);
  const hour = 3600 * 1000;
  const secs = (ms: number) => (now + ms) / 1000;
  const usage = (
    week: number | null,
    resetIn: number,
    models: ProviderUsage["usage"]["models"] = {},
  ): ProviderUsage["usage"] => ({
    five_hour: null,
    seven_day: week === null ? null : { percent: week, resets_at: secs(resetIn) },
    models,
    updated_at: now / 1000,
    stale: false,
    source: "status_line",
  });
  const provider = (
    agent: "claude_code" | "codex" | "gemini",
    u: ProviderUsage["usage"],
    lockedFor: number | null = null,
  ): ProviderUsage => ({
    agent,
    ready: true,
    blocked: lockedFor !== null,
    locked_until: lockedFor === null ? null : secs(lockedFor),
    usage: u,
  });
  const reply = (providers: ProviderUsage[]): DispatcherStatusReply => ({
    state: "running",
    status: {
      usage_agent: "claude_code",
      providers,
      usage: usage(null, 0),
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers: 4,
      queued: 0,
    },
  });
  const tiles = (r: DispatcherStatusReply, budgets: AgentBudget[] = []) => {
    const f = forecastKpi(true, r, now, budgets);
    return { f, u: usageKpi(true, r, now, budgets, f), lead: leadAgent(f) };
  };
  // Claude Code: 41 % in the 29 hours since its week started, used up in about 41.7 hours.
  const claude = provider("claude_code", usage(41, 139 * hour));
  // Codex: its week used up, paused for 23.6 hours.
  const codex = provider("codex", usage(100, 20 * hour), 23.6 * hour);

  it("one agent at its limit: both follow the other, the one at the limit says when it is free", () => {
    const { f, u, lead } = tiles(reply([codex, claude]));
    expect(lead?.agent).toBe("claude_code");
    expect(lead?.forecast.kind).toBe("out");
    expect(u).toMatchObject({ lead: "claude_code", name: "Claude Code", week: 41, freeAt: null });
    expect(u.state === "ready" && u.agents.map((a) => [a.id, a.week, a.freeAt])).toEqual([
      ["codex", 100, now + 23.6 * hour],
      ["claude_code", 41, null],
    ]);
    // The forecast's line lists the one at its limit first.
    expect(f.state === "ready" && f.agents.map((a) => [a.agent, a.freeAt ?? null])).toEqual([
      ["codex", now + 23.6 * hour],
      ["claude_code", null],
    ]);
  });

  it("two at their limit: the third agent leads, the two name when they are free", () => {
    // Gemini CLI's daily quota: 30 % in 12 hours lasts to its reset.
    const gemini = provider(
      "gemini",
      usage(null, 0, { "gemini-pro": { percent: 30, resets_at: secs(12 * hour) } }),
    );
    const full = provider("claude_code", usage(100, 90 * hour));
    const { u, lead } = tiles(reply([full, codex, gemini]));
    expect(lead).toMatchObject({ agent: "gemini", forecast: { kind: "enough" } });
    expect(u).toMatchObject({ lead: "gemini", freeAt: null });
    expect(u.state === "ready" && u.agents.map((a) => [a.id, a.freeAt])).toEqual([
      ["claude_code", now + 90 * hour],
      ["codex", now + 23.6 * hour],
      ["gemini", null],
    ]);
  });

  it("all at their limit: 100 % and used up, for the agent free first", () => {
    const full = provider("claude_code", usage(100, 90 * hour));
    const { u, lead } = tiles(reply([full, codex]));
    expect(lead).toMatchObject({ agent: "codex", freeAt: now + 23.6 * hour });
    expect(u).toMatchObject({ lead: "codex", week: 100, freeAt: now + 23.6 * hour });
  });

  it("an agent on an API key with a budget can lead, with its month's cost as the figure", () => {
    const gemini = provider("gemini", { ...usage(null, 0), problem: { kind: "unsupported" } });
    const budget: AgentBudget = {
      agent: "gemini",
      here: true,
      machines: [],
      unreported: [],
      spent: { usd: 10, estimated: true, unpriced: [], runs: 3 },
      budgetUsd: 50,
      forecast: { kind: "enough", resetsAt: now + 7 * 24 * hour },
    };
    const { u, lead } = tiles(reply([codex, gemini]), [budget]);
    expect(lead).toMatchObject({ agent: "gemini", window: "budget" });
    expect(u).toMatchObject({ lead: "gemini", name: "Gemini CLI", week: null });
    expect(u.state === "ready" && u.leadSpend?.agent).toBe("gemini");
    // A used-up budget is free again when the month resets.
    const used = { ...budget, forecast: { kind: "out" as const, at: now, resetsAt: now + hour } };
    const spent = tiles(reply([claude, gemini]), [used]);
    expect(spent.lead?.agent).toBe("claude_code");
    expect(spent.u.state === "ready" && spent.u.spends.map((b) => b.freeAt)).toEqual([now + hour]);
  });

  it("a satellite on an API key beside the subscription here: limits and its cost both show", () => {
    setLanguage("en");
    // Claude Code here on its subscription (41 %), on hpbox on an API key with a budget (#1859).
    const budget: AgentBudget = {
      agent: "claude_code",
      here: false,
      machines: ["hpbox"],
      unreported: ["old-box"],
      spent: { usd: 10, estimated: true, unpriced: [], runs: 3 },
      budgetUsd: 50,
      // Lasts longer than the subscription's week: it still does not lead.
      forecast: { kind: "enough", resetsAt: now + 7 * 24 * hour },
    };
    const { f, u, lead } = tiles(reply([claude]), [budget]);
    expect(lead).toMatchObject({ agent: "claude_code", window: "seven_day" });
    expect(lead?.elsewhere).toBeUndefined();
    expect(f.state === "ready" && f.agents.map((a) => [a.name, a.window])).toEqual([
      ["Claude Code", "seven_day"],
      ["Claude Code on hpbox", "budget"],
    ]);
    expect(u).toMatchObject({ lead: "claude_code", week: 41, leadSpend: null });
    expect(u.state === "ready" && u.agents.map((a) => a.id)).toEqual(["claude_code"]);
    expect(u.state === "ready" && u.spends.map((b) => b.name)).toEqual(["Claude Code on hpbox"]);
    expect(u.state === "ready" && u.unreported).toEqual(["old-box"]);
  });

  it("without a forecast the usage tile keeps the agent closest to its limit", () => {
    const u = usageKpi(true, reply([claude, provider("codex", usage(60, 20 * hour))]), now);
    expect(u).toMatchObject({ lead: "codex", week: 60 });
  });
});
