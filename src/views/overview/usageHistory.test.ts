import { describe, expect, it } from "vitest";
import type { DispatcherStatus, DispatcherStatusReply, ProviderUsage } from "../../core/types";
import { USAGE_WEEKS, usageHistory, usageWeeks } from "./usageHistory";

const DAY = 86_400;
const WEEK = 7 * DAY;
/** The running window resets in two days. */
const RESET = 1_800_000_000 + 2 * DAY;
const NOW = 1_800_000_000 * 1000;
const MONDAY = 1;
const SUNDAY = 7;

const peaks = (weeks: ReturnType<typeof usageWeeks>) => weeks.map((w) => w.peak);
/** Local time as epoch ms, so the tests hold in every time zone. */
const at = (month: number, day: number, hour = 0) => new Date(2026, month, day, hour).getTime();
/** Unix seconds of a local time in November 2026. */
const nov = (day: number, hour = 10) => at(10, day, hour) / 1000;
/** Each row's first day as "month/day". */
const days = (weeks: ReturnType<typeof usageWeeks>) =>
  weeks.map((w) => {
    const d = new Date(w.start);
    return `${d.getMonth() + 1}/${d.getDate()}`;
  });

describe("usageWeeks", () => {
  it("lines a Sunday-reset subscription up with Monday calendar weeks", () => {
    // Wednesday 18 Nov 2026, noon; the window runs Sun 15 Nov 10:00 to Sun 22 Nov 10:00.
    const weeks = usageWeeks(
      [
        { resets_at: nov(8), peak: 70 },
        { resets_at: nov(15), peak: 55 },
        { resets_at: nov(22), peak: 12 },
      ],
      nov(22) * 1000,
      at(10, 18, 12),
      MONDAY,
      3,
    );
    expect(days(weeks)).toEqual(["11/2", "11/9", "11/16"]);
    expect(weeks[2]).toMatchObject({ start: at(10, 16), end: at(10, 23), current: true });
    // Each window's midpoint (Wednesday night) lies in the Monday week most of it covers.
    expect(peaks(weeks)).toEqual([70, 55, 12]);
    expect(weeks.map((w) => w.window)).toEqual([
      { reset: nov(8) * 1000, running: false },
      { reset: nov(15) * 1000, running: false },
      { reset: nov(22) * 1000, running: true },
    ]);
    expect(weeks.map((w) => w.current)).toEqual([false, false, true]);
  });

  it("starts the rows on the chosen first weekday", () => {
    const weeks = usageWeeks(
      [{ resets_at: nov(22), peak: 12 }],
      nov(22) * 1000,
      at(10, 18, 12),
      SUNDAY,
      2,
    );
    expect(days(weeks)).toEqual(["11/8", "11/15"]);
    expect(peaks(weeks)).toEqual([null, 12]);
  });

  it("shows the new window in the running week once it started late in that week", () => {
    // Sunday 22 Nov, 12:00: the window up to 10:00 is finished, the next one ends 29 Nov and has
    // its midpoint in the next Monday week. The running row shows it, not the finished 80 %.
    const records = [
      { resets_at: nov(15), peak: 55 },
      { resets_at: nov(22), peak: 80 },
      { resets_at: nov(29), peak: 3 },
    ];
    const sunday = usageWeeks(records, nov(29) * 1000, at(10, 22, 12), MONDAY, 2);
    expect(peaks(sunday)).toEqual([55, 3]);
    expect(sunday[1]?.window).toEqual({ reset: nov(29) * 1000, running: true });
    // From Monday on the finished window is last week's row, the running one this week's.
    const monday = usageWeeks(records, nov(29) * 1000, at(10, 23, 9), MONDAY, 2);
    expect(days(monday)).toEqual(["11/16", "11/23"]);
    expect(peaks(monday)).toEqual([80, 3]);
    expect(monday.map((w) => w.window?.running)).toEqual([false, true]);
  });

  it("shows the running window in the running row even when it mostly lay in the last week", () => {
    // Reset on Tuesdays 10:00, Monday 23 Nov: the window 17 to 24 Nov runs, though most of it fell
    // into the week of 16 Nov (#1811); the finished window 10 to 17 Nov keeps the week of 9 Nov.
    const weeks = usageWeeks(
      [
        { resets_at: nov(17), peak: 40 },
        { resets_at: nov(24), peak: 25 },
      ],
      nov(24) * 1000,
      at(10, 23, 12),
      MONDAY,
      3,
    );
    expect(peaks(weeks)).toEqual([40, null, 25]);
    expect(weeks[1]?.window).toBeNull();
    expect(weeks[2]).toMatchObject({
      current: true,
      window: { reset: nov(24) * 1000, running: true },
    });
  });

  it("shows a week without a record as no data, not zero", () => {
    const weeks = usageWeeks(
      [
        { resets_at: RESET - 3 * WEEK, peak: 40 },
        { resets_at: RESET, peak: 0 },
      ],
      RESET * 1000,
      NOW,
      MONDAY,
      4,
    );
    expect(peaks(weeks)).toEqual([40, null, null, 0]);
    expect(weeks.map((w) => w.window === null)).toEqual([false, true, true, false]);
  });

  it("matches a reset that moved a little, takes the higher of two records and its reset", () => {
    const weeks = usageWeeks(
      [
        { resets_at: RESET - WEEK - 3 * 3600, peak: 30 },
        { resets_at: RESET - WEEK + 5 * 3600, peak: 45 },
      ],
      RESET * 1000,
      NOW,
      MONDAY,
      2,
    );
    expect(peaks(weeks)).toEqual([45, null]);
    expect(weeks[0]?.window).toEqual({ reset: (RESET - WEEK + 5 * 3600) * 1000, running: false });
    // The running window has no record yet: no data, but its end is known.
    expect(weeks[1]?.window).toEqual({ reset: RESET * 1000, running: true });
  });

  it("drops records older than the shown weeks", () => {
    const weeks = usageWeeks(
      [{ resets_at: RESET - 20 * WEEK, peak: 99 }],
      RESET * 1000,
      NOW,
      MONDAY,
    );
    expect(weeks).toHaveLength(USAGE_WEEKS);
    expect(peaks(weeks).every((p) => p === null)).toBe(true);
  });

  it("moves the last recorded reset on by whole weeks when no window is reported now", () => {
    // Last record two and a half weeks ago: the weeks since then are gaps, the running one too.
    const last = 1_800_000_000 - 2 * WEEK - 3 * DAY;
    const weeks = usageWeeks([{ resets_at: last, peak: 64 }], null, NOW, MONDAY, 4);
    expect(peaks(weeks)).toEqual([64, null, null, null]);
    const running = weeks[3];
    expect(running?.current).toBe(true);
    expect(running !== undefined && running.start <= NOW && NOW < running.end).toBe(true);
  });

  it("ignores a reported reset that has passed", () => {
    const weeks = usageWeeks([{ resets_at: RESET, peak: 20 }], NOW - 1000, NOW, MONDAY, 2);
    expect(peaks(weeks)).toEqual([null, 20]);
  });

  it("has calendar weeks without data when nothing was recorded", () => {
    const none = usageWeeks([], null, NOW, MONDAY);
    expect(none).toHaveLength(USAGE_WEEKS);
    expect(none.every((w) => w.peak === null && w.window === null)).toBe(true);
    expect(usageWeeks([], RESET * 1000, NOW, MONDAY).every((w) => w.peak === null)).toBe(true);
  });
});

function usage(weeks: { resets_at: number; peak: number }[]): ProviderUsage["usage"] {
  return {
    five_hour: null,
    seven_day: { percent: 10, resets_at: RESET },
    models: {},
    updated_at: 1_800_000_000,
    stale: false,
    source: "oauth",
    weeks,
  };
}

function reply(over: Partial<DispatcherStatus>): DispatcherStatusReply {
  return {
    state: "running",
    status: {
      usage: usage([]),
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers: 2,
      queued: 0,
      ...over,
    },
  };
}

describe("usageHistory", () => {
  it("gives every agent with a weekly window its own rows, never another agent's (#1713)", () => {
    const gemini = {
      ...usage([]),
      seven_day: null,
      models: { "gemini-2.5-pro": { percent: 40, resets_at: RESET } },
    };
    const status = reply({
      providers: [
        {
          agent: "codex",
          ready: true,
          usage: usage([{ resets_at: RESET, peak: 90 }]),
          blocked: false,
          locked_until: null,
        },
        {
          agent: "claude_code",
          ready: true,
          usage: usage([{ resets_at: RESET, peak: 15 }]),
          blocked: false,
          locked_until: null,
        },
        // A daily quota and a local model both participate without a weekly reading.
        { agent: "gemini", ready: true, usage: gemini, blocked: false, locked_until: null },
        {
          agent: "pi",
          ready: false,
          share: 20,
          usage: { ...usage([]), seven_day: null },
          blocked: false,
          locked_until: null,
        },
        // Taking no part: left out.
        {
          agent: "claude_code",
          ready: false,
          share: 0,
          usage: usage([{ resets_at: RESET, peak: 50 }]),
          blocked: false,
          locked_until: null,
        },
      ],
    });
    const history = usageHistory(true, status, NOW, MONDAY);
    if (history.state !== "ready") throw new Error("expected rows");
    expect(history.agents.map((a) => [a.agent, a.weeks.at(-1)?.peak])).toEqual([
      ["codex", 90],
      ["claude_code", 15],
      ["gemini", null],
      ["pi", null],
    ]);
  });

  it("includes agents working on another machine even without a local provider entry", () => {
    const history = usageHistory(true, reply({}), NOW, MONDAY, new Set(["opencode", "pi"]));
    expect(history.state === "ready" && history.agents.map((a) => a.agent)).toEqual([
      "claude_code",
      "opencode",
      "pi",
    ]);
  });

  it("falls back to the single view of older dispatchers", () => {
    const history = usageHistory(
      true,
      reply({ usage: usage([{ resets_at: RESET, peak: 8 }]) }),
      NOW,
      MONDAY,
    );
    expect(history.state === "ready" && history.agents.map((a) => a.agent)).toEqual([
      "claude_code",
    ]);
    expect(history.state === "ready" && history.agents[0]?.weeks.at(-1)?.peak).toBe(8);
  });

  it("is hidden in direct mode and offline, and includes a daily-only agent", () => {
    expect(usageHistory(false, reply({}), NOW, MONDAY).state).toBe("hidden");
    expect(usageHistory(true, { state: "offline", status: null }, NOW, MONDAY).state).toBe(
      "hidden",
    );
    const daily = { ...usage([]), seven_day: null };
    const none = reply({
      providers: [
        { agent: "gemini", ready: true, usage: daily, blocked: false, locked_until: null },
      ],
    });
    expect(usageHistory(true, none, NOW, MONDAY).state).toBe("ready");
  });

  it("shows local/unmetered agents (Pi) by weekly run count when daily_runs exist", () => {
    const todayUtc = Math.floor(NOW / 1000 / DAY) * DAY;
    const pi = {
      ...usage([]),
      seven_day: null,
      daily_runs: [
        { day: todayUtc - 7 * DAY, runs: 4 },
        { day: todayUtc, runs: 9 },
      ],
    };
    const status = reply({
      providers: [
        { agent: "pi", ready: true, share: 60, usage: pi, blocked: false, locked_until: null },
      ],
    });
    const history = usageHistory(true, status, NOW, MONDAY);
    expect(history.state).toBe("ready");
    if (history.state !== "ready") return;
    expect(history.agents).toHaveLength(1);
    expect(history.agents[0]?.unit).toBe("runs");
    expect(history.agents[0]?.weeks.at(-1)?.runs).toBe(9);
    expect(history.agents[0]?.weeks.at(-2)?.runs).toBe(4);
  });
});
