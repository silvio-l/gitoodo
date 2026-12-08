// The agents' token use in the browser demo (#1713): Claude Code and Codex sign in with a
// subscription, Gemini CLI with an API key and a monthly budget of 50 $ (`demoAgentBilling`).
// Its workers ran once a day since the start of last month, so the overview projects the budget
// to run out a few days before the month ends. `?spend=machines` (#1859): the worker machine
// "ubu" signs Claude Code in with an API key (a budget of 30 $) while this computer has a
// subscription, and "old-box" runs an older build that reports no spend.

import type { AgentBilling, AgentSpendReply, RunSpend } from "../../core/apiBudget";
import type { AgentKind } from "../../core/types";

const DAY_MS = 86_400_000;

/** `?spend=machines`: worker machines with their own billing (#1859). */
function withMachines(): boolean {
  const search = (globalThis.location as Location | undefined)?.search ?? "";
  return new URLSearchParams(search).get("spend") === "machines";
}

/** The demo's billing settings: a budget for Gemini CLI's API key (and Claude Code's on "ubu"). */
export function demoAgentBilling(): Readonly<Partial<Record<AgentKind, AgentBilling>>> {
  return {
    gemini: { mode: "auto", budget_cents: 5000 },
    ...(withMachines() ? { claude_code: { mode: "auto", budget_cents: 3000 } } : {}),
  };
}

/** Claude Code on "ubu" every other day at 15:00 since the start of last month, 1.10 $ each. */
function machineRuns(now: number): RunSpend[] {
  const d = new Date(now);
  const first = new Date(d.getFullYear(), d.getMonth() - 1, 1, 15).getTime();
  const runs: RunSpend[] = [];
  for (let at = first; at < now; at += 2 * DAY_MS) {
    runs.push({
      run: `demo-ubu-${String(at)}`,
      agent: "claude_code",
      from: at - 1_800_000,
      at,
      tokens: [{ model: "claude-opus-5-5", input: 20_000, output: 30_000, cache_read: 1_000_000 }],
      cost_micros: 1_100_000,
      machine: "ubu",
      billing: "api_key",
    });
  }
  return runs;
}

/** One Gemini run a day at 10:00 from the start of last month until now, about 1.82 $ each. */
function demoRuns(now: number): RunSpend[] {
  const d = new Date(now);
  const first = new Date(d.getFullYear(), d.getMonth() - 1, 1, 10).getTime();
  const runs: RunSpend[] = [];
  for (let at = first; at < now; at += DAY_MS) {
    runs.push({
      run: `demo-gemini-${String(at)}`,
      agent: "gemini",
      from: at - 3_600_000,
      at,
      tokens: [
        {
          model: "gemini-3.1-pro-preview",
          input: 400_000,
          output: 60_000,
          cache_read: 1_500_000,
        },
      ],
    });
  }
  return runs;
}

/** The demo's `?usage=limit` and `?usage=out` cases (see `demoAtLimit` in browser.ts). */
function atLimit(): boolean {
  const usage = new URLSearchParams(globalThis.location.search).get("usage");
  return usage === "limit" || usage === "out";
}

export const agentSpendHandlers: Readonly<Record<string, (args?: unknown) => unknown>> = {
  agent_spend: (args) => {
    const since = (args as { since?: number } | undefined)?.since ?? 0;
    const machines = withMachines();
    const now = Date.now();
    const reply: AgentSpendReply = {
      runs: [...demoRuns(now), ...(machines ? machineRuns(now) : [])].filter((r) => r.at >= since),
      billing: [
        { agent: "claude_code", detected: "subscription" },
        { agent: "codex", detected: "subscription" },
        // `?usage=limit` (#1874): the case of a subscription without limits, as reported then.
        { agent: "gemini", detected: atLimit() ? "subscription" : "api_key" },
      ],
      machines: machines
        ? [
            {
              name: "ubu",
              billing: [
                { agent: "claude_code", detected: "api_key" },
                { agent: "codex", detected: "subscription" },
                { agent: "gemini", detected: "unknown" },
              ],
            },
            { name: "old-box" },
          ]
        : [],
    };
    return reply;
  },
};
