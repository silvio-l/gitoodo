import { describe, expect, it } from "vitest";
import {
  signInCommand,
  agentViews,
  CHECK_PAUSE_MS,
  checkAllowed,
  compactLine,
  highestPercent,
  meteredAgents,
  inLabel,
  resumeResult,
  thresholdsValid,
  usageView,
} from "./agentUsage";
import type { DispatcherStatus, ProviderUsage } from "./types";

const NOW = 1_000_000 * 1000;

function status(over: Partial<DispatcherStatus> = {}): DispatcherStatus {
  return {
    usage: {
      five_hour: { percent: 42, resets_at: 1_003_600 },
      seven_day: { percent: 95, resets_at: 999_000 },
      models: {},
      updated_at: 999_400,
      stale: false,
      source: "status_line",
    },
    threshold_percent: 90,
    throttled: false,
    locked_until: null,
    workers: 2,
    max_workers: 4,
    queued: 3,
    ...over,
  };
}

describe("usage view of the metered agent", () => {
  it("shows nothing outside orchestrator mode, before a reply and without a socket", () => {
    const running = { state: "running", status: status() } as const;
    expect(usageView(false, running, NOW).kind).toBe("hidden");
    expect(usageView(true, null, NOW).kind).toBe("hidden");
    expect(usageView(true, { state: "unsupported", status: null }, NOW).kind).toBe("hidden");
    expect(usageView(true, { state: "offline", status: null }, NOW).kind).toBe("offline");
  });

  it("maps windows to ms and resets a window whose time passed", () => {
    const view = usageView(true, { state: "running", status: status() }, NOW);
    expect(view).toMatchObject({
      kind: "ready",
      tone: "ok",
      fiveHour: { percent: 42, resetsAt: 1_003_600_000 },
      sevenDay: { percent: 0, resetsAt: null },
      updatedAt: 999_400_000,
      workers: 2,
      maxWorkers: 4,
      queued: 3,
    });
  });

  it("prefers the lock over the threshold and drops a lock that has passed", () => {
    const locked = status({ throttled: true, locked_until: 1_000_300 });
    expect(usageView(true, { state: "running", status: locked }, NOW)).toMatchObject({
      tone: "locked",
      lockedUntil: 1_000_300_000,
    });
    const passed = status({ throttled: true, locked_until: 999_999 });
    expect(usageView(true, { state: "running", status: passed }, NOW)).toMatchObject({
      tone: "throttled",
      lockedUntil: null,
    });
  });

  it("passes the stale flag through", () => {
    const stale = status();
    const reply = {
      state: "running",
      status: { ...stale, usage: { ...stale.usage, stale: true } },
    } as const;
    expect(usageView(true, reply, NOW)).toMatchObject({ stale: true });
  });
});

describe("provider isolation", () => {
  it("keeps locks, stale windows and stable identifiers separate", () => {
    const usage = { ...status().usage, seven_day: null, updated_at: NOW / 1000 };
    const reply = {
      state: "running",
      status: status({
        providers: [
          {
            agent: "claude_code",
            ready: true,
            blocked: true,
            locked_until: NOW / 1000 + 300,
            usage,
          },
          { agent: "codex", ready: true, blocked: false, locked_until: null, usage },
        ],
      }),
    } as const;
    expect(agentViews(reply, NOW).map(({ id, view }) => [id, view.tone, view.stale])).toEqual([
      ["claude_code", "locked", false],
      ["codex", "ok", false],
    ]);
    const expired = agentViews(reply, NOW + 3_600_001);
    expect(expired[1]?.view).toMatchObject({ stale: true, fiveHour: null });
    expect(agentViews({ state: "offline", status: null }, NOW)).toEqual([]);
  });
});

function provider(
  agent: ProviderUsage["agent"],
  over: Partial<ProviderUsage["usage"]> = {},
): ProviderUsage {
  return {
    agent,
    ready: true,
    blocked: false,
    locked_until: null,
    usage: { ...status().usage, seven_day: { percent: 21, resets_at: 1_500_000 }, ...over },
  };
}

function running(...providers: ProviderUsage[]) {
  return { state: "running", status: status({ providers }) } as const;
}

describe("one view per coding agent (#759)", () => {
  it("names each agent and keeps its own windows", () => {
    const views = agentViews(
      running(
        provider("claude_code"),
        provider("codex", { five_hour: { percent: 7, resets_at: 1_003_600 } }),
      ),
      NOW,
    );
    expect(views.map((v) => [v.id, v.name, highestPercent(v), v.empty, v.reason])).toEqual([
      ["claude_code", "Claude Code", 42, false, null],
      ["codex", "Codex", 21, false, null],
    ]);
  });

  it("explains an agent without values instead of leaving it blank", () => {
    const empty = { five_hour: null, seven_day: null, updated_at: null };
    const views = agentViews(
      running(
        provider("claude_code", { ...empty, problem: { kind: "rate_limited", until: 1_000_600 } }),
        provider("codex", { ...empty, problem: { kind: "not_signed_in" } }),
        provider("gemini", { ...empty, problem: { kind: "unsupported" } }),
      ),
      NOW,
    );
    expect(views.map((v) => [v.id, v.empty, v.reason])).toEqual([
      ["claude_code", true, { kind: "rate_limited", until: 1_000_600_000 }],
      ["codex", true, { kind: "not_signed_in" }],
      ["gemini", true, { kind: "unsupported" }],
    ]);
    expect(views.map(inLabel)).toEqual([true, true, false]);
  });

  it("lists every agent taking part, Gemini CLI as reporting no limits (#963)", () => {
    const none = {
      five_hour: null,
      seven_day: null,
      updated_at: null,
      problem: { kind: "unsupported" },
    } as const;
    const views = agentViews(
      running(
        { ...provider("claude_code"), share: 50 },
        // Share 0 and not installed: neither takes workers nor serves own sessions.
        { ...provider("codex"), share: 0, ready: false },
        { ...provider("gemini", none), share: 50 },
      ),
      NOW,
    );
    expect(views.map((v) => [v.id, v.empty, v.reason])).toEqual([
      ["claude_code", false, null],
      ["gemini", true, { kind: "unsupported" }],
    ]);
    // Installed with share 0: still listed, its own sessions use it.
    const own = agentViews(running({ ...provider("gemini", none), share: 0 }), NOW);
    expect(own.map((v) => v.id)).toEqual(["gemini"]);
    // Older dispatchers send no share: everything they list shows.
    const older = agentViews(running({ ...provider("codex"), ready: false }), NOW);
    expect(older.map((v) => v.id)).toEqual(["codex"]);
  });

  it("waits for the first answer when there is neither a value nor a problem", () => {
    const [view] = agentViews(
      running(provider("claude_code", { five_hour: null, seven_day: null, updated_at: null })),
      NOW,
    );
    expect(view?.reason).toEqual({ kind: "waiting" });
  });

  it("keeps the last good value through a rate limit and marks it stale with the reason", () => {
    const old = NOW / 1000 - 22 * 60;
    const [view] = agentViews(
      running(
        provider("claude_code", {
          updated_at: old,
          problem: { kind: "rate_limited", until: 1_000_300 },
        }),
      ),
      NOW,
    );
    expect(view).toMatchObject({
      empty: false,
      view: { stale: true, fiveHour: { percent: 42 }, updatedAt: old * 1000 },
      reason: { kind: "rate_limited", until: 1_000_300_000 },
    });
  });

  it("marks a value stale only after the poll interval plus one retry (20 minutes)", () => {
    const fresh = agentViews(
      running(provider("claude_code", { updated_at: NOW / 1000 - 19 * 60 })),
      NOW,
    );
    const old = agentViews(
      running(provider("claude_code", { updated_at: NOW / 1000 - 21 * 60 })),
      NOW,
    );
    expect(fresh[0]?.view.stale).toBe(false);
    expect(old[0]?.view.stale).toBe(true);
  });
});

describe("an agent paused at its usage limit", () => {
  const locked = (over: Partial<ProviderUsage> = {}): ProviderUsage => ({
    ...provider("codex"),
    blocked: true,
    locked_until: 1_006_000,
    ...over,
  });

  it("shows the pause with its end and nothing while no agent is paused", () => {
    const views = agentViews(running(provider("claude_code"), locked()), NOW);
    expect(views.map((v) => [v.id, v.paused, v.view.tone])).toEqual([
      ["claude_code", null, "ok"],
      ["codex", { until: 1_006_000_000 }, "locked"],
    ]);
    expect(agentViews(running(provider("claude_code"), provider("codex")), NOW)).toSatisfy(
      (all: readonly { paused: unknown }[]) => all.every((v) => v.paused === null),
    );
  });

  it("takes a full window as a pause until it resets, open without a reset time", () => {
    const full = provider("claude_code", { five_hour: { percent: 100, resets_at: 1_002_000 } });
    expect(agentViews(running(full), NOW)[0]?.paused).toEqual({ until: 1_002_000_000 });
    const open = provider("claude_code", { five_hour: { percent: 100, resets_at: null } });
    expect(agentViews(running(open), NOW)[0]?.paused).toEqual({ until: null });
    // Blocked by the agent with no window full and no lock end: the end is unknown.
    expect(agentViews(running(locked({ locked_until: null })), NOW)[0]?.paused).toEqual({
      until: null,
    });
    // A window that already reset and a lock that ran out pause nothing.
    const passed = provider("claude_code", { five_hour: { percent: 100, resets_at: 999_000 } });
    expect(agentViews(running(passed), NOW)[0]?.paused).toBeNull();
    const ran = locked({ blocked: false, locked_until: 999_999 });
    expect(agentViews(running(ran), NOW)[0]?.paused).toBeNull();
    // An agent that is not ready waits for another reason.
    expect(agentViews(running(locked({ ready: false })), NOW)[0]?.paused).toBeNull();
  });

  it("says what Resume now found", () => {
    expect(resumeResult(running(locked()), "codex", NOW)).toEqual({
      kind: "still",
      until: 1_006_000_000,
    });
    expect(resumeResult(running(provider("codex")), "codex", NOW)).toEqual({ kind: "free" });
    const throttled = locked({
      usage: { ...provider("codex").usage, problem: { kind: "rate_limited", until: 1_000_900 } },
    });
    expect(resumeResult(running(throttled), "codex", NOW)).toEqual({
      kind: "rate_limited",
      until: 1_000_900_000,
    });
    // No dispatcher, or one without that agent: nothing holds it back any more.
    expect(resumeResult({ state: "offline", status: null }, "codex", NOW)).toEqual({
      kind: "free",
    });
  });
});

describe("Check limits now", () => {
  it("runs at most once every 30 seconds", () => {
    expect(CHECK_PAUSE_MS).toBe(30_000);
    expect(checkAllowed(null, NOW)).toBe(true);
    expect(checkAllowed(NOW, NOW)).toBe(false);
    expect(checkAllowed(NOW, NOW + 29_999)).toBe(false);
    expect(checkAllowed(NOW, NOW + 30_000)).toBe(true);
  });

  it("asks every agent with a usage source, not Gemini", () => {
    const views = agentViews(
      running(
        provider("claude_code"),
        provider("codex"),
        provider("antigravity"),
        provider("gemini"),
        provider("opencode"),
      ),
      NOW,
    );
    expect(meteredAgents(views)).toEqual(["claude_code", "codex", "antigravity"]);
    // An older dispatcher without an agent list meters Claude Code only.
    expect(meteredAgents([])).toEqual(["claude_code"]);
  });

  it("clears the pause when the fresh answer is free and keeps it when still limited", () => {
    const locked = (): ProviderUsage => ({
      ...provider("codex"),
      blocked: true,
      locked_until: 1_006_000,
    });
    // A changed plan: the fresh answer no longer locks Codex.
    expect(resumeResult(running(provider("codex")), "codex", NOW)).toEqual({ kind: "free" });
    expect(agentViews(running(provider("codex")), NOW)[0]?.paused).toBeNull();
    // Still at the limit: the pause and its end stay, with the fresh numbers.
    expect(resumeResult(running(locked()), "codex", NOW).kind).toBe("still");
    expect(agentViews(running(locked()), NOW)[0]?.paused).not.toBeNull();
  });
});

describe("the agents of the popover", () => {
  const none = { five_hour: null, seven_day: null, updated_at: null };
  it("shows an agent without limits and a dead Gemini CLI sign-in as one line", () => {
    const ended: ProviderUsage = {
      ...provider("gemini", { ...none, problem: { kind: "not_signed_in" } }),
      ready: false,
      share: 0,
      subscription_ended: true,
    };
    const views = agentViews(
      running(provider("antigravity"), provider("opencode", none), ended),
      NOW,
    );
    expect(views.map((v) => [v.id, compactLine(v)])).toEqual([
      ["antigravity", false],
      ["opencode", true],
      ["gemini", true],
    ]);
    expect(views[1]?.reason).toEqual({ kind: "unsupported" });
    expect(views[2]?.subscriptionEnded).toBe(true);
    // Neither takes a place in the bar's label.
    expect(views.filter(inLabel).map((v) => v.id)).toEqual(["antigravity"]);
    // An agent neither installed nor given workers stays out.
    expect(agentViews(running({ ...provider("pi", none), ready: false, share: 0 }), NOW)).toEqual(
      [],
    );
  });

  it("lists each worker machine's own windows under its agent", () => {
    const reply = {
      state: "running",
      status: status({
        providers: [provider("antigravity")],
        machine_usage: [
          {
            name: "hpbox",
            agent: "antigravity",
            five_hour: { percent: 12, resets_at: 1_003_000 },
            seven_day: { percent: 3, resets_at: 1_500_000 },
          },
          // A passed reset leaves nothing to show.
          { name: "old", agent: "antigravity", five_hour: { percent: 50, resets_at: 999_000 } },
          { name: "hpbox", agent: "codex", five_hour: { percent: 7, resets_at: 1_003_000 } },
        ],
      }),
    } as const;
    const [view] = agentViews(reply, NOW);
    expect(view?.machines).toEqual([
      {
        name: "hpbox",
        fiveHour: { percent: 12, resetsAt: 1_003_000_000 },
        sevenDay: { percent: 3, resetsAt: 1_500_000_000 },
        lockedUntil: null,
      },
    ]);
  });
});

describe("warning thresholds (#759)", () => {
  it("accepts up to four whole percents from 1 to 100, each once", () => {
    expect(thresholdsValid([80, 95])).toBe(true);
    expect(thresholdsValid([])).toBe(true);
    expect(thresholdsValid([1, 100])).toBe(true);
    expect(thresholdsValid([0])).toBe(false);
    expect(thresholdsValid([101])).toBe(false);
    expect(thresholdsValid([80.5])).toBe(false);
    expect(thresholdsValid([80, 80])).toBe(false);
    expect(thresholdsValid([10, 20, 30, 40, 50])).toBe(false);
  });
});

describe("signInCommand", () => {
  it("opens the agent's own sign-in for the agents whose account switch is followed", () => {
    expect(signInCommand("claude_code")).toBe("claude /login");
    expect(signInCommand("codex")).toBe("codex login");
  });

  it("offers none for agents without a followed account switch", () => {
    expect(signInCommand("gemini")).toBeNull();
    expect(signInCommand("acp")).toBeNull();
  });
});
