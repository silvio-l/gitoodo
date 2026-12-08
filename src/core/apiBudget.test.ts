import { describe, expect, it } from "vitest";
import {
  agentBudget,
  apiBudgets,
  billingOf,
  budgetStops,
  monthOf,
  parseBudget,
  billingElsewhere,
  periodSpend,
  runBilling,
  runCost,
  unreportedMachines,
  withAgentBilling,
  type AgentSpendReply,
  type RunSpend,
} from "./apiBudget";
import type { Settings } from "./types";

const DAY = 86_400_000;
/** 16 Nov 2026, noon: the month has run 15.5 of its 30 days. */
const NOW = new Date(2026, 10, 16, 12).getTime();

/** A run of `agent` read at `at` with a million input tokens of `model`. */
function run(
  agent: RunSpend["agent"],
  at: number,
  model: string,
  extra: Partial<RunSpend> = {},
): RunSpend {
  return {
    run: `${agent}-${String(at)}`,
    agent,
    from: at - 3_600_000,
    at,
    tokens: [{ model, input: 1_000_000, output: 0 }],
    ...extra,
  };
}

describe("run cost (#1713)", () => {
  it("estimates every agent from its tokens", () => {
    expect(runCost(run("claude_code", NOW, "claude-opus-5-5"))).toEqual({
      usd: 4,
      estimated: true,
      unpriced: [],
    });
    expect(runCost(run("codex", NOW, "gpt-6-astra")).usd).toBeCloseTo(10, 6);
    expect(runCost(run("gemini", NOW, "gemini-3.1-pro-preview")).usd).toBeCloseTo(2, 6);
  });

  it("takes Claude Code's own cost over the estimate", () => {
    const own = run("claude_code", NOW, "claude-opus-5-5", { cost_micros: 1_250_000 });
    expect(runCost(own)).toEqual({ usd: 1.25, estimated: false, unpriced: [] });
  });

  it("names a model without a price instead of guessing", () => {
    const odd = run("codex", NOW, "gpt-9-nova");
    expect(runCost(odd)).toEqual({ usd: 0, estimated: true, unpriced: ["gpt-9-nova"] });
  });
});

describe("month and budget (#1713)", () => {
  const month = monthOf(NOW);

  it("counts the runs of the agent in the month", () => {
    const runs = [
      run("gemini", month.start + DAY, "gemini-3.1-pro-preview"),
      run("gemini", month.start - DAY, "gemini-3.1-pro-preview"),
      run("codex", month.start + DAY, "gpt-6-astra"),
    ];
    const spent = periodSpend(runs, "gemini", month.start, month.end);
    expect(spent.runs).toBe(1);
    expect(spent.usd).toBeCloseTo(2, 6);
  });

  it("has no forecast without a budget", () => {
    const b = agentBudget([run("gemini", NOW, "gemini-3.1-pro-preview")], "gemini", null, NOW);
    expect(b.budgetUsd).toBeNull();
    expect(b.forecast).toBeNull();
  });

  it("lasts when the pace stays below the budget", () => {
    // 4 $ in 15.5 days, about 7.7 $ by the month's end: 50 $ last.
    const runs = [run("claude_code", NOW - DAY, "claude-opus-5-5")];
    expect(agentBudget(runs, "claude_code", 5000, NOW).forecast).toEqual({
      kind: "enough",
      resetsAt: month.end,
    });
  });

  it("runs out on the day the pace reaches the budget", () => {
    // 30 $ in 15.5 days: 50 $ are reached after 25.8 days, on 26 Nov.
    const runs = [0, 1, 2].map((i) => run("codex", NOW - DAY * (i + 1), "gpt-6-astra"));
    const b = agentBudget(runs, "codex", 5000, NOW);
    expect(b.spent.usd).toBeCloseTo(30, 6);
    expect(b.forecast?.kind).toBe("out");
    const at = b.forecast?.kind === "out" ? b.forecast.at : 0;
    expect(new Date(at).getDate()).toBe(26);
  });

  it("is used up once the spend reaches the budget", () => {
    const runs = [run("codex", NOW - DAY, "gpt-6-astra")];
    expect(agentBudget(runs, "codex", 1000, NOW).forecast).toMatchObject({ kind: "out", at: NOW });
  });

  it("does not project a month that has only just begun", () => {
    const early = monthOf(NOW).start + DAY;
    const runs = [run("codex", early - 1000, "gpt-6-astra")];
    expect(agentBudget(runs, "codex", 5000, early).forecast).toEqual({ kind: "unknown" });
  });

  it("projects nothing while a model has no price", () => {
    const runs = [run("codex", NOW - DAY, "gpt-9-nova")];
    const b = agentBudget(runs, "codex", 5000, NOW);
    expect(b.forecast).toBeNull();
    expect(b.spent.unpriced).toEqual(["gpt-9-nova"]);
  });
});

describe("billing (#1713)", () => {
  const base = {} as Settings;

  it("follows the login unless the person chose", () => {
    expect(billingOf(undefined, "api_key")).toBe("api_key");
    expect(billingOf("auto", "subscription")).toBe("subscription");
    expect(billingOf("api_key", "subscription")).toBe("api_key");
    expect(billingOf("subscription", "api_key")).toBe("subscription");
  });

  it("lists only the agents billed by API key", () => {
    const settings = withAgentBilling(base, "codex", { mode: "api_key", budget_cents: 2000 });
    const reply = {
      runs: [run("codex", NOW - DAY, "gpt-6-astra")],
      billing: [
        { agent: "claude_code", detected: "subscription" },
        { agent: "codex", detected: "subscription" },
        { agent: "gemini", detected: "api_key" },
      ],
    } as const;
    const budgets = apiBudgets(reply, settings, NOW);
    expect(budgets.map((b) => [b.agent, b.budgetUsd])).toEqual([
      ["codex", 20],
      ["gemini", null],
    ]);
  });

  it("keeps only what differs from the defaults", () => {
    const set = withAgentBilling(base, "gemini", { mode: "auto", budget_cents: 5000 });
    expect(set.agent_billing).toEqual({ gemini: { mode: "auto", budget_cents: 5000 } });
    expect(withAgentBilling(set, "gemini", { mode: "auto" }).agent_billing).toEqual({});
  });

  it("reads a budget typed in dollars", () => {
    expect(parseBudget("50")).toBe(5000);
    expect(parseBudget(" 12,50 $")).toBe(1250);
    expect(parseBudget("")).toBeNull();
    expect(parseBudget("0")).toBeNull();
    expect(parseBudget("viel")).toBeUndefined();
    expect(parseBudget("1.234")).toBeUndefined();
  });
});

describe("worker machines (#1859)", () => {
  const base = {} as Settings;
  const onSat = (at: number, billing?: RunSpend["billing"], machine = "hpbox") =>
    run("claude_code", at, "claude-opus-5-5", {
      run: `sat-${String(at)}`,
      machine,
      ...(billing === undefined ? {} : { billing }),
    });

  it("counts a run there by the login there, unknown by the one here", () => {
    const here = run("claude_code", NOW, "claude-opus-5-5");
    expect(runBilling(here, "subscription")).toBe("subscription");
    expect(runBilling(onSat(NOW, "api_key"), "subscription")).toBe("api_key");
    expect(runBilling(onSat(NOW, "subscription"), "api_key")).toBe("subscription");
    expect(runBilling(onSat(NOW, "unknown"), "api_key")).toBe("api_key");
    expect(runBilling(onSat(NOW), "subscription")).toBe("subscription");
  });

  it("counts a satellite on an API key while this computer has a subscription", () => {
    const settings = withAgentBilling(base, "claude_code", { mode: "auto", budget_cents: 5000 });
    const reply: AgentSpendReply = {
      runs: [
        // Here on the subscription: not counted.
        run("claude_code", NOW - DAY, "claude-opus-5-5"),
        onSat(NOW - DAY, "api_key"),
        onSat(NOW - 2 * DAY, "api_key"),
      ],
      billing: [{ agent: "claude_code", detected: "subscription" }],
      machines: [
        { name: "hpbox", billing: [{ agent: "claude_code", detected: "api_key" }] },
        { name: "old-box" },
      ],
    };
    const [b, ...rest] = apiBudgets(reply, settings, NOW);
    expect(rest).toEqual([]);
    expect(b?.agent).toBe("claude_code");
    expect(b?.here).toBe(false);
    expect(b?.machines).toEqual(["hpbox"]);
    expect(b?.spent.runs).toBe(2);
    expect(b?.spent.usd).toBeCloseTo(8, 6);
    expect(b?.budgetUsd).toBe(50);
    expect(b?.forecast?.kind).toBe("enough");
    expect(b?.unreported).toEqual(["old-box"]);
  });

  it("leaves out a satellite on a subscription while this computer is on an API key", () => {
    const reply: AgentSpendReply = {
      runs: [
        run("codex", NOW - DAY, "gpt-6-astra"),
        {
          ...run("codex", NOW, "gpt-6-astra"),
          run: "s",
          machine: "hpbox",
          billing: "subscription",
        },
      ],
      billing: [{ agent: "codex", detected: "api_key" }],
      machines: [{ name: "hpbox", billing: [{ agent: "codex", detected: "subscription" }] }],
    };
    const [b] = apiBudgets(reply, base, NOW);
    expect(b?.here).toBe(true);
    expect(b?.machines).toEqual([]);
    expect(b?.spent.runs).toBe(1);
  });

  it("counts nothing where the billing is unknown everywhere", () => {
    const reply: AgentSpendReply = {
      runs: [onSat(NOW - DAY, "unknown")],
      billing: [{ agent: "claude_code", detected: "unknown" }],
      machines: [{ name: "hpbox", billing: [{ agent: "claude_code", detected: "unknown" }] }],
    };
    expect(apiBudgets(reply, base, NOW)).toEqual([]);
    // The person says "API key" here: the satellite whose login tells nothing counts with it.
    const settings = withAgentBilling(base, "claude_code", { mode: "api_key" });
    const [b] = apiBudgets(reply, settings, NOW);
    expect(b?.spent.runs).toBe(1);
    expect(b?.machines).toEqual(["hpbox"]);
  });

  it("names the machines whose billing differs and those that report nothing", () => {
    const reply: AgentSpendReply = {
      runs: [],
      billing: [{ agent: "gemini", detected: "subscription" }],
      machines: [
        { name: "hpbox", billing: [{ agent: "gemini", detected: "api_key" }] },
        { name: "mac2", billing: [{ agent: "gemini", detected: "subscription" }] },
        { name: "pi", billing: [{ agent: "gemini", detected: "unknown" }] },
        { name: "old-box" },
      ],
    };
    expect(billingElsewhere(reply, "gemini", "subscription")).toEqual([
      { machine: "hpbox", billing: "api_key" },
    ]);
    expect(unreportedMachines(reply)).toEqual(["old-box"]);
    // An older app's reply has no machines at all.
    expect(unreportedMachines({ runs: [], billing: [] })).toEqual([]);
    // A satellite on an API key shows up before its first run.
    expect(apiBudgets(reply, base, NOW).map((b) => [b.agent, b.here, b.machines])).toEqual([
      ["gemini", false, ["hpbox"]],
    ]);
  });
});

describe("hard stop at the budget (#2373)", () => {
  const base = {} as Settings;
  /** Claude Code on an API key here with `usd` spent this month in one run. */
  const reply = (usd: number): AgentSpendReply => ({
    runs: [run("claude_code", NOW - DAY, "x", { cost_micros: usd * 1_000_000, tokens: [] })],
    billing: [{ agent: "claude_code", detected: "api_key" }],
  });
  const stopping = withAgentBilling(base, "claude_code", {
    budget_cents: 1000,
    stop_at_budget: true,
  });

  it("stops only with the setting on, once the month costs the budget, until the next month", () => {
    expect(budgetStops(reply(10), stopping, NOW)).toEqual([
      { agent: "claude_code", until: monthOf(NOW).end, spentUsd: 10, budgetUsd: 10 },
    ]);
    expect(budgetStops(reply(9.99), stopping, NOW)).toEqual([]);
    const off = withAgentBilling(base, "claude_code", { budget_cents: 1000 });
    expect(budgetStops(reply(50), off, NOW)).toEqual([]);
    const noBudget = withAgentBilling(base, "claude_code", { stop_at_budget: true });
    expect(budgetStops(reply(50), noBudget, NOW)).toEqual([]);
  });

  it("never stops an agent on a subscription", () => {
    const plan = { ...reply(50), billing: [{ agent: "claude_code", detected: "subscription" }] };
    expect(budgetStops(plan as AgentSpendReply, stopping, NOW)).toEqual([]);
  });

  it("resuming holds for the rest of that month only", () => {
    const resumed = withAgentBilling(stopping, "claude_code", {
      ...stopping.agent_billing?.claude_code,
      resumed_at: NOW - DAY / 2,
    });
    expect(budgetStops(reply(50), resumed, NOW)).toEqual([]);
    const next = monthOf(NOW).end + DAY;
    const later = {
      ...reply(0),
      runs: [run("claude_code", next, "x", { cost_micros: 50_000_000, tokens: [] })],
    };
    expect(budgetStops(later, resumed, next).map((s) => s.agent)).toEqual(["claude_code"]);
  });

  it("keeps the stop setting when the rest of the entry is at its defaults", () => {
    const set = withAgentBilling(base, "gemini", { stop_at_budget: true });
    expect(set.agent_billing).toEqual({ gemini: { mode: "auto", stop_at_budget: true } });
  });
});
