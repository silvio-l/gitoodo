import { afterAll, describe, expect, it } from "vitest";
import { usageGates } from "../../core/agentUsage";
import type { DispatcherStatus, ProviderUsage, UsageWait } from "../../core/types";
import { setLanguage } from "../../i18n";
import { LANGS } from "../../i18n/define";
import { gateText } from "./RepoSessions";

const NOW = 1_800_000_000 * 1000;
const WEEK_RESET = 1_800_000_000 + 2 * 86_400;

function provider(agent: ProviderUsage["agent"], wait?: UsageWait): ProviderUsage {
  return {
    agent,
    ready: true,
    usage: {
      five_hour: null,
      seven_day: null,
      models: {},
      updated_at: null,
      stale: true,
      source: null,
    },
    blocked: false,
    locked_until: null,
    ...(wait === undefined ? {} : { wait }),
  };
}

function running(over: Partial<DispatcherStatus>) {
  return {
    state: "running" as const,
    status: {
      usage: provider("claude_code").usage,
      threshold_percent: 90,
      throttled: true,
      locked_until: null,
      workers: 0,
      max_workers: 6,
      queued: 278,
      ...over,
    },
  };
}

const allGated = [
  provider("claude_code", { kind: "limit", window: "week", until: WEEK_RESET }),
  provider("codex", { kind: "checking" }),
];

afterAll(() => {
  setLanguage("en");
});

describe("why no session starts (#988)", () => {
  it("names every agent while all wait for their usage and issues are ready", () => {
    const gates = usageGates(running({ providers: allGated }), NOW);
    expect(gates).toEqual([
      {
        id: "claude_code",
        name: "Claude Code",
        gate: { kind: "limit", window: "week", until: WEEK_RESET * 1000 },
      },
      { id: "codex", name: "Codex", gate: { kind: "checking" } },
    ]);
    setLanguage("en");
    expect(gates?.map((g) => gateText(g, NOW)).join(" · ")).toMatch(
      /^Claude Code: weekly limit until .+ · Codex: checking usage …$/,
    );
  });

  it("stays away while an agent is open, nothing waits or no dispatcher answers", () => {
    const oneOpen = [...allGated.slice(0, 1), provider("codex")];
    expect(usageGates(running({ providers: oneOpen, throttled: false }), NOW)).toBeNull();
    expect(usageGates(running({ providers: oneOpen }), NOW)).toBeNull();
    expect(usageGates(running({ providers: allGated, queued: 0 }), NOW)).toBeNull();
    expect(usageGates(running({ providers: allGated, throttled: false }), NOW)).toBeNull();
    // An older dispatcher without reasons.
    expect(usageGates(running({ providers: [provider("codex")] }), NOW)).toBeNull();
    expect(usageGates({ state: "offline", status: null }, NOW)).toBeNull();
    expect(usageGates(null, NOW)).toBeNull();
  });

  it("counts only the agents that take new workers (#963)", () => {
    const withShares = [
      {
        ...provider("claude_code", { kind: "limit", window: "week", until: WEEK_RESET }),
        share: 60,
      },
      { ...provider("codex", { kind: "checking" }), share: 40 },
      // Not installed and no share: holds nothing back and is not named.
      { ...provider("gemini", { kind: "not_ready" }), share: 0, ready: false },
    ];
    expect(usageGates(running({ providers: withShares }), NOW)?.map((g) => g.id)).toEqual([
      "claude_code",
      "codex",
    ]);
    // Gemini CLI with a share and no limits: it can still take work, so nothing is "all gated".
    const geminiFree = [...withShares.slice(0, 2), { ...provider("gemini"), share: 20 }];
    expect(usageGates(running({ providers: geminiFree }), NOW)).toBeNull();
  });

  it("drops a reset time that passed and tells sign-in from installation", () => {
    const signedOut = provider("claude_code", { kind: "not_ready" });
    const gates = usageGates(
      running({
        providers: [
          { ...signedOut, usage: { ...signedOut.usage, problem: { kind: "not_signed_in" } } },
          provider("codex", { kind: "limit", window: "five_hour", until: 1_700_000_000 }),
        ],
      }),
      NOW,
    );
    expect(gates?.map((g) => g.gate)).toEqual([
      { kind: "not_signed_in" },
      { kind: "limit", window: "five_hour", until: null },
    ]);
    expect(
      usageGates(running({ providers: [provider("codex", { kind: "not_ready" })] }), NOW)?.[0]
        ?.gate,
    ).toEqual({ kind: "not_installed" });
  });

  it("reads in all six languages with the agent and the time filled in", () => {
    const gates = usageGates(running({ providers: allGated }), NOW) ?? [];
    for (const lang of LANGS) {
      setLanguage(lang);
      const [claude, codex] = gates.map((g) => gateText(g, NOW));
      expect(claude, lang).toContain("Claude Code");
      expect(claude, lang).not.toMatch(/[{}]/);
      expect(codex, lang).toContain("Codex");
      expect(codex, lang).not.toMatch(/[{}]/);
      for (const gate of [
        { kind: "limit", window: "five_hour", until: null },
        { kind: "limit", window: null, until: NOW + 3_600_000 },
        { kind: "not_signed_in" },
        { kind: "not_installed" },
      ] as const) {
        expect(gateText({ id: "codex", name: "Codex", gate }, NOW), lang).not.toMatch(/[{}]/);
      }
    }
  });
});
