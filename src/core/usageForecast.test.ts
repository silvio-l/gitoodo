import { describe, expect, it } from "vitest";
import type { ProviderUsage } from "./types";
import {
  agentForecast,
  byUrgency,
  CREDIBILITY,
  forecastWindow,
  historyPace,
  longestLasting,
  ownWeight,
  watched,
  WEEK_MS,
  windowBasis,
  type AgentForecast,
} from "./usageForecast";

const HOUR = 3600 * 1000;
const DAY = 24 * HOUR;
const NOW = Date.UTC(2026, 10, 20, 12);
/** A reset `ms` after NOW, in unix seconds. */
const resetIn = (ms: number) => (NOW + ms) / 1000;

function provider(
  agent: ProviderUsage["agent"],
  usage: Partial<ProviderUsage["usage"]>,
): ProviderUsage {
  return {
    agent,
    ready: true,
    blocked: false,
    locked_until: null,
    usage: {
      five_hour: null,
      seven_day: null,
      models: {},
      updated_at: NOW / 1000,
      stale: false,
      source: null,
      ...usage,
    },
  };
}

describe("forecastWindow", () => {
  it("projects the window's own pace to its end", () => {
    // Half the week gone, 60 % used: 100 % after another 2/3 of that half.
    const f = forecastWindow({ percent: 60, resets_at: resetIn(WEEK_MS / 2) }, WEEK_MS, NOW);
    expect(f.kind).toBe("out");
    if (f.kind === "out") expect(f.at).toBeCloseTo(NOW + (WEEK_MS / 2) * (40 / 60), -3);
  });

  it("lasts until the reset when the pace stays below the limit", () => {
    const f = forecastWindow({ percent: 20, resets_at: resetIn(WEEK_MS / 2) }, WEEK_MS, NOW);
    expect(f).toEqual({ kind: "enough", resetsAt: NOW + WEEK_MS / 2 });
  });

  it("gives no projection for a window that has run too briefly, without a history", () => {
    const fresh = { percent: 5, resets_at: resetIn(WEEK_MS - HOUR) };
    expect(forecastWindow(fresh, WEEK_MS, NOW)).toEqual({ kind: "unknown" });
    // With finished weeks of 140 % worth of pace, those alone decide.
    const pace = 140 / WEEK_MS;
    expect(forecastWindow(fresh, WEEK_MS, NOW, pace).kind).toBe("out");
  });

  it("blends the history in with the credibility weight", () => {
    // A quarter of the week gone at 10 %: alone it lasts (40 % a week); a heavy history tips it.
    const window = { percent: 10, resets_at: resetIn((WEEK_MS * 3) / 4) };
    expect(forecastWindow(window, WEEK_MS, NOW).kind).toBe("enough");
    expect(forecastWindow(window, WEEK_MS, NOW, 300 / WEEK_MS).kind).toBe("out");
  });

  it("trusts the running week sooner: half after a day, three quarters after three", () => {
    expect(ownWeight(0)).toBe(0);
    expect(ownWeight(CREDIBILITY)).toBe(0.5);
    expect(ownWeight(3 * DAY)).toBe(0.75);
    expect(ownWeight(6 * DAY)).toBeCloseTo(6 / 7, 12);
  });

  it("does not let a quiet or busy first hours decide alone", () => {
    const history = 30 / WEEK_MS;
    // Busy: 10 % in the first 5 hours (a pace of 336 % a week) still lasts on a 30 % history.
    const busy = { percent: 10, resets_at: resetIn(WEEK_MS - 5 * HOUR) };
    expect(forecastWindow(busy, WEEK_MS, NOW, history).kind).toBe("enough");
    // Quiet: 0 % after 5 hours on a 150 % history still runs out.
    const quiet = { percent: 0, resets_at: resetIn(WEEK_MS - 5 * HOUR) };
    expect(forecastWindow(quiet, WEEK_MS, NOW, 150 / WEEK_MS).kind).toBe("out");
    // The same busy start without a history is too early to say.
    expect(forecastWindow(busy, WEEK_MS, NOW).kind).toBe("unknown");
  });

  it("is used up at a full window, unknown without a reset or after it", () => {
    expect(forecastWindow({ percent: 100, resets_at: resetIn(HOUR) }, 5 * HOUR, NOW)).toEqual({
      kind: "out",
      at: NOW,
      resetsAt: NOW + HOUR,
    });
    expect(forecastWindow({ percent: 50, resets_at: null }, 5 * HOUR, NOW).kind).toBe("unknown");
    expect(forecastWindow({ percent: 50, resets_at: resetIn(-1) }, 5 * HOUR, NOW).kind).toBe(
      "unknown",
    );
    expect(forecastWindow(null, 5 * HOUR, NOW).kind).toBe("unknown");
  });
});

/** A finished week `ago` weeks back, last reported `seen` ms before its reset. */
const week = (ago: number, peak: number, seen: number | null = HOUR) => {
  const resets = NOW - ago * WEEK_MS;
  return {
    resets_at: resets / 1000,
    peak,
    ...(seen === null ? {} : { last_seen: (resets - seen) / 1000 }),
  };
};

describe("historyPace", () => {
  it("averages the last four finished weeks, ignoring the running one", () => {
    const weeks = [10, 20, 30, 40, 50].map((peak, i) => week(5 - i, peak));
    const running = { resets_at: resetIn(WEEK_MS / 2), peak: 99, last_seen: NOW / 1000 };
    expect(historyPace([...weeks, running], NOW)).toBeCloseTo(35 / WEEK_MS, 12);
    expect(historyPace([running], NOW)).toBeNull();
  });

  it("counts a week only when it was reported at least four days into it", () => {
    // Last reported three days before its reset (four days in): counts; a day earlier not.
    expect(watched(week(1, 30, 3 * DAY))).toBe(true);
    expect(watched(week(1, 30, 3 * DAY + HOUR))).toBe(false);
    // Unknown coverage (written before #1846) does not count; a used-up week always does.
    expect(watched(week(1, 30, null))).toBe(false);
    expect(watched(week(1, 100, null))).toBe(true);
    expect(watched(week(1, 100, 6 * DAY))).toBe(true);
    // Partly seen weeks leave the average; with none left there is no history.
    expect(historyPace([week(2, 80), week(1, 10, 5 * DAY)], NOW)).toBeCloseTo(80 / WEEK_MS, 12);
    expect(historyPace([week(1, 10, 5 * DAY), week(2, 50, null)], NOW)).toBeNull();
  });
});

describe("the reported case (#1846)", () => {
  // Claude Code's week reset on 22 Nov 10:00; on 23 Nov 12:11, 26 h 11 min in, 36 % are used.
  // The only finished week holds 30 %, recorded before the last report was kept.
  const reset = Date.UTC(2026, 10, 29, 9); // 29 Nov 10:00 in Berlin
  const now = reset - WEEK_MS + 26 * HOUR + 11 * 60_000;
  const usage = (weeks: ProviderUsage["usage"]["weeks"]) =>
    provider("claude_code", {
      seven_day: { percent: 36, resets_at: reset / 1000 },
      weeks: [...(weeks ?? []), { resets_at: reset / 1000, peak: 36, last_seen: now / 1000 }],
    });

  it("runs out on day 3 at the week's own pace, the partly seen week left out", () => {
    const f = agentForecast(usage([{ resets_at: (reset - WEEK_MS) / 1000, peak: 30 }]), now);
    expect(f.forecast.kind).toBe("out");
    if (f.forecast.kind !== "out") return;
    // 36 % in 26.2 h: 100 % after 72.7 h, so on the third day after the reset.
    const sinceReset = (f.forecast.at - (reset - WEEK_MS)) / HOUR;
    expect(sinceReset).toBeCloseTo((26 + 11 / 60) * (100 / 36), 1);
    expect(sinceReset).toBeGreaterThan(2 * 24);
    expect(sinceReset).toBeLessThan(3 * 24 + 1);
  });

  it("still runs out when that week was watched whole, a day and a half later", () => {
    const watchedWeek = { resets_at: (reset - WEEK_MS) / 1000, peak: 30, last_seen: 0 };
    watchedWeek.last_seen = (reset - WEEK_MS) / 1000 - 3600;
    const f = agentForecast(usage([watchedWeek]), now);
    expect(f.forecast.kind).toBe("out");
    if (f.forecast.kind !== "out") return;
    const sinceReset = (f.forecast.at - (reset - WEEK_MS)) / HOUR;
    expect(sinceReset).toBeGreaterThan(4 * 24);
    expect(sinceReset).toBeLessThan(5 * 24);
  });
});

describe("early weekly consumption (#2461)", () => {
  it("projects Codex's 38 % after 2 h 33 min with only the running week recorded", () => {
    const elapsed = (2 * 60 + 33) * 60_000;
    const resets_at = resetIn(WEEK_MS - elapsed);
    const f = agentForecast(
      provider("codex", {
        seven_day: { percent: 38, resets_at },
        weeks: [{ peak: 38, resets_at, last_seen: NOW / 1000 }],
      }),
      NOW,
    );
    expect(f.forecast.kind).toBe("out");
    if (f.forecast.kind !== "out") return;
    expect((f.forecast.at - NOW) / HOUR).toBeCloseTo(4.16, 2);
    expect(f.basis).toEqual({
      percent: 38,
      startedAt: NOW - elapsed,
      pace: 38 / elapsed,
      blended: false,
    });
  });

  it("allows a quarter of the weekly quota after 30 minutes, keeping other early guards", () => {
    const early = (percent: number, elapsed: number, length = WEEK_MS) =>
      forecastWindow({ percent, resets_at: resetIn(length - elapsed) }, length, NOW);
    expect(early(25, HOUR / 2).kind).toBe("out");
    expect(early(24.99, HOUR / 2).kind).toBe("unknown");
    expect(early(38, HOUR / 2 - 1000).kind).toBe("unknown");
    expect(early(38, 0).kind).toBe("unknown");
    expect(early(38, -HOUR).kind).toBe("unknown");
    expect(early(38, HOUR / 2, DAY).kind).toBe("unknown");
    expect(early(100, 0).kind).toBe("out");
  });
});

describe("agentForecast", () => {
  it("takes the window that runs out first", () => {
    const p = provider("claude_code", {
      // Five hours: 2.5 h gone at 80 % → out in 37.5 min, before its reset.
      five_hour: { percent: 80, resets_at: resetIn(2.5 * HOUR) },
      seven_day: { percent: 10, resets_at: resetIn(WEEK_MS / 2) },
    });
    const f = agentForecast(p, NOW);
    expect(f.window).toBe("five_hour");
    expect(f.forecast.kind).toBe("out");
  });

  it("shows the weekly window while every window lasts", () => {
    const p = provider("codex", {
      five_hour: { percent: 10, resets_at: resetIn(2.5 * HOUR) },
      seven_day: { percent: 10, resets_at: resetIn(WEEK_MS / 2) },
    });
    expect(agentForecast(p, NOW)).toMatchObject({
      window: "seven_day",
      forecast: { kind: "enough" },
    });
  });

  it("treats Gemini CLI's quota per model as daily, Codex' other windows by their length", () => {
    const day = 24 * HOUR;
    const gemini = provider("gemini", {
      models: { "gemini-2.5-pro": { percent: 90, resets_at: resetIn(day / 2) } },
    });
    expect(agentForecast(gemini, NOW)).toMatchObject({ window: "day", forecast: { kind: "out" } });
    const codex = provider("codex", {
      models: { window_1440m: { percent: 10, resets_at: resetIn(day / 2) } },
    });
    expect(agentForecast(codex, NOW)).toMatchObject({
      window: "other",
      forecast: { kind: "enough" },
    });
  });

  it("is unknown without any window", () => {
    expect(agentForecast(provider("gemini", {}), NOW)).toEqual({
      agent: "gemini",
      forecast: { kind: "unknown" },
      window: null,
    });
  });
});

describe("byUrgency", () => {
  it("puts the first to run out first, then the lasting, then the unknown", () => {
    const out = (agent: ProviderUsage["agent"], at: number) => ({
      agent,
      window: "seven_day" as const,
      forecast: { kind: "out" as const, at, resetsAt: at + 1 },
    });
    const sorted = byUrgency([
      { agent: "gemini", window: null, forecast: { kind: "unknown" } },
      { agent: "codex", window: "seven_day", forecast: { kind: "enough", resetsAt: 1 } },
      out("claude_code", NOW + 2 * HOUR),
      out("codex", NOW + HOUR),
    ]);
    expect(sorted.map((f) => [f.agent, f.forecast.kind])).toEqual([
      ["codex", "out"],
      ["claude_code", "out"],
      ["codex", "enough"],
      ["gemini", "unknown"],
    ]);
  });
});

describe("longestLasting", () => {
  const out = (agent: ProviderUsage["agent"], at: number) => ({
    agent,
    window: "seven_day" as const,
    forecast: { kind: "out" as const, at, resetsAt: at + 1 },
  });

  it("follows an agent that lasts to its reset while another is used up", () => {
    const best = longestLasting([
      out("codex", NOW),
      { agent: "claude_code", window: "seven_day", forecast: { kind: "enough", resetsAt: 1 } },
    ]);
    expect(best?.agent).toBe("claude_code");
  });

  it("takes the latest run-out, and an unknown one only when nothing else is known", () => {
    expect(
      longestLasting([out("codex", NOW + HOUR), out("claude_code", NOW + 2 * HOUR)])?.agent,
    ).toBe("claude_code");
    expect(
      longestLasting([
        { agent: "gemini", window: null, forecast: { kind: "unknown" } },
        out("codex", NOW),
      ])?.agent,
    ).toBe("codex");
    expect(longestLasting<AgentForecast>([])).toBeUndefined();
  });
});

describe("agents at their limit (#1874)", () => {
  const week = (percent: number, ms: number) => ({ percent, resets_at: resetIn(ms) });

  it("names when an agent at its limit is free: its latest used-up reset, or a later pause", () => {
    const both = provider("claude_code", {
      five_hour: week(100, 2 * HOUR),
      seven_day: week(100, 30 * HOUR),
    });
    expect(agentForecast(both, NOW)).toMatchObject({
      window: "seven_day",
      freeAt: NOW + 30 * HOUR,
      forecast: { kind: "out", at: NOW },
    });
    const paused = { ...provider("codex", { seven_day: week(100, 20 * HOUR) }) };
    expect(
      agentForecast({ ...paused, locked_until: resetIn(23.6 * HOUR) }, NOW).freeAt,
    ).toBeCloseTo(NOW + 23.6 * HOUR, -3);
    // An agent with quota left has no free time.
    expect(
      agentForecast(provider("codex", { seven_day: week(40, 100 * HOUR) }), NOW),
    ).not.toHaveProperty("freeAt");
  });

  it("gives the checkable basis of the projection", () => {
    // 41 % in the 29 hours since the week started: at that pace used up in 41.7 hours.
    const p = provider("claude_code", { seven_day: week(41, 139 * HOUR) });
    const f = agentForecast(p, NOW);
    expect(f.basis).toEqual({
      percent: 41,
      startedAt: NOW - 29 * HOUR,
      pace: 41 / (29 * HOUR),
      blended: false,
    });
    expect(f.forecast.kind === "out" && (f.forecast.at - NOW) / HOUR).toBeCloseTo(41.73, 1);
    // With finished weeks the pace is the blend the projection uses, and says so.
    const past = 70 / WEEK_MS;
    const blended = windowBasis(week(41, 139 * HOUR), WEEK_MS, NOW, past);
    const weight = ownWeight(29 * HOUR);
    expect(blended?.blended).toBe(true);
    expect(blended?.pace).toBeCloseTo(weight * (41 / (29 * HOUR)) + (1 - weight) * past, 12);
  });

  it("leads with the agent work goes on with: one, two or all at their limit", () => {
    const empty = (agent: ProviderUsage["agent"], free: number): AgentForecast => ({
      agent,
      window: "seven_day",
      forecast: { kind: "out", at: NOW, resetsAt: free },
      freeAt: free,
    });
    const out: AgentForecast = {
      agent: "claude_code",
      window: "seven_day",
      forecast: { kind: "out", at: NOW + 41 * HOUR, resetsAt: NOW + 139 * HOUR },
    };
    // One at its limit: the other leads, although it runs out too.
    expect(longestLasting([empty("codex", NOW + HOUR), out])?.agent).toBe("claude_code");
    // Two at their limit: the third leads, even without a projection, since it still has quota.
    const unknown: AgentForecast = { agent: "gemini", window: null, forecast: { kind: "unknown" } };
    expect(
      longestLasting([empty("codex", NOW + HOUR), empty("claude_code", NOW + 2 * HOUR), unknown])
        ?.agent,
    ).toBe("gemini");
    // All at their limit: the first free again.
    expect(
      longestLasting([empty("claude_code", NOW + 90 * HOUR), empty("codex", NOW + 23 * HOUR)])
        ?.agent,
    ).toBe("codex");
    // The line below puts those at their limit first, the first free first.
    expect(
      byUrgency([out, empty("claude_code", NOW + 9 * HOUR), empty("codex", NOW + HOUR)]).map(
        (f) => [f.agent, f.freeAt ?? null],
      ),
    ).toEqual([
      ["codex", NOW + HOUR],
      ["claude_code", NOW + 9 * HOUR],
      ["claude_code", null],
    ]);
  });
});
