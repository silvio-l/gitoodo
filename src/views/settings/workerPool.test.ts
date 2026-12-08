import { describe, expect, it } from "vitest";
import type { DispatcherForm } from "../../core/api";
import type { AgentKind } from "../../core/types";
import {
  canToggleAgent,
  comebackShare,
  leadAgent,
  poolAgents,
  poolShares,
  sharesForm,
  toggleAgent,
  withShare,
  type RememberedShares,
  type Shares,
} from "./workerPool";

const form: DispatcherForm = {
  max_workers: "2",
  clone_root: "~/src",
  worktree_root: "~/wt",
  merge_method: "fast-forward",
  repo_merge_methods: [],
  trusted_authors: "",
  usage_threshold_percent: "90",
};

const all = () => true;
const sum = (shares: Shares) => Object.values(shares).reduce((a, b) => a + b, 0);
/** Every agent at 0 but those given. */
const at = (given: Partial<Shares>): Shares => ({
  claude_code: 0,
  codex: 0,
  antigravity: 0,
  gemini: 0,
  opencode: 0,
  pi: 0,
  acp: 0,
  ...given,
});

describe("worker agents", () => {
  it("reads the shares the core stores: Codex and Gemini CLI, Claude Code the rest", () => {
    const pool = { ...form, worker_pool_enabled: true, codex_percent: "30", gemini_percent: "20" };
    expect(poolShares(pool)).toEqual(at({ claude_code: 50, codex: 30, gemini: 20 }));
    expect(poolAgents(poolShares(pool))).toEqual(["claude_code", "codex", "gemini"]);
    const noClaude = { ...pool, codex_percent: "60", gemini_percent: "40" };
    expect(poolAgents(poolShares(noClaude))).toEqual(["codex", "gemini"]);
  });

  // The core sends a file without a distribution as the one its dispatcher follows; an older
  // core still sends it switched off, and then every start goes to the AI settings' agent.
  it("shows the old single choice as the equivalent distribution", () => {
    const single = {
      ...form,
      worker_pool_enabled: true,
      codex_percent: "100",
      gemini_percent: "0",
    };
    expect(poolShares(single)).toEqual(at({ claude_code: 0, codex: 100, gemini: 0 }));
    const off = { ...form, worker_pool_enabled: false, codex_percent: "50" };
    expect(poolShares(off, "gemini")).toEqual(at({ claude_code: 0, codex: 0, gemini: 100 }));
    expect(poolShares(off)).toEqual(at({ claude_code: 100, codex: 0, gemini: 0 }));
    // Never above 100, whatever the file holds.
    const over = { ...form, worker_pool_enabled: true, codex_percent: "80", gemini_percent: "50" };
    expect(sum(poolShares(over))).toBe(100);
  });

  it("keeps the sum at 100 and evens out the others", () => {
    const start: Shares = at({ claude_code: 50, codex: 30, gemini: 20 });
    const listed = (kind: AgentKind) => ["claude_code", "codex", "gemini"].includes(kind);
    // Lowered: the smallest of the listed ready others gets first, the first on a tie.
    expect(withShare(start, "claude_code", 0, listed)).toEqual(at({ codex: 50, gemini: 50 }));
    expect(withShare(start, "claude_code", 40, listed)).toEqual(
      at({ claude_code: 40, codex: 30, gemini: 30 }),
    );
    // Raised: the largest of the others gives first, the last on a tie.
    expect(withShare(start, "gemini", 60, listed)).toEqual(
      at({ claude_code: 20, codex: 20, gemini: 60 }),
    );
    for (const kind of ["claude_code", "codex", "gemini", "opencode", "acp"] as AgentKind[]) {
      for (const value of [0, 7, 33, 50, 99, 100, 150, -5]) {
        const shares = withShare(start, kind, value, all);
        expect(sum(shares)).toBe(100);
        expect(Object.values(shares).every((s) => s >= 0 && s <= 100)).toBe(true);
      }
    }
  });

  it("keeps the four agents in the pool through the December 1 edits (#2736)", () => {
    // Recorded shares (Claude Code, Codex, Antigravity, Pi):
    // 60/14/13/13 → 33/14/40/13 → 33/0/40/27 → 60/0/20/20 → 60/0/40/0.
    const kinds = ["claude_code", "codex", "antigravity", "pi"] as const;
    const takes = (kind: AgentKind) => kinds.some((listed) => listed === kind);
    let shares = at({ claude_code: 60, codex: 14, antigravity: 13, pi: 13 });
    for (const [kind, value] of [
      ["antigravity", 40],
      ["pi", 27],
      ["claude_code", 60],
      ["antigravity", 40],
    ] as const) {
      shares = withShare(shares, kind, value, takes);
      expect(shares[kind]).toBe(value);
      expect(poolAgents(shares)).toEqual(kinds);
      expect(sum(shares)).toBe(100);
    }
  });

  it("limits a requested 100 % to leave one point for each other agent with a share (#2736)", () => {
    const start = at({ claude_code: 33, codex: 14, antigravity: 40, pi: 13 });
    // Even agents that cannot receive a freed share keep their last point.
    const shares = withShare(start, "pi", 100, () => false);
    expect(shares).toEqual(at({ claude_code: 1, codex: 1, antigravity: 1, pi: 97 }));
    expect(withShare(shares, "codex", 0, () => false).codex).toBe(0);
  });

  // #2504: with the others splitting the rest in their old ratio, an agent once at 0 never got
  // a share again. The settings went Claude Code 40 / Codex 40 / Antigravity 20, then Pi 100,
  // then Codex and Antigravity up, then Pi down, and Claude Code stayed at 0 for 39 hours.
  it("never leaves a ready agent at 0 after the log's history", () => {
    const listed = (kind: AgentKind) =>
      ["claude_code", "codex", "antigravity", "pi"].includes(kind);
    const start = at({ claude_code: 40, codex: 40, antigravity: 20 });
    // Dragging Pi up evens the others down, leaving each at least one point.
    for (const value of [10, 30, 60, 90, 97]) {
      const up = withShare(start, "pi", value, listed);
      expect(sum(up)).toBe(100);
      expect(up.claude_code).toBeGreaterThan(0);
      expect(up.codex).toBeGreaterThan(0);
      expect(up.antigravity).toBeGreaterThan(0);
    }
    expect(withShare(start, "pi", 60, listed)).toEqual(
      at({ claude_code: 14, codex: 13, antigravity: 13, pi: 60 }),
    );
    let shares = withShare(start, "pi", 100, listed);
    expect(shares).toEqual(at({ claude_code: 1, codex: 1, antigravity: 1, pi: 97 }));
    // Raising Codex and Antigravity takes from Pi, the largest.
    shares = withShare(shares, "codex", 20, listed);
    shares = withShare(shares, "antigravity", 20, listed);
    expect(shares).toEqual(at({ claude_code: 1, codex: 20, antigravity: 20, pi: 59 }));
    // Lowering Pi gives to the smallest first.
    shares = withShare(shares, "pi", 40, listed);
    expect(shares).toEqual(at({ claude_code: 20, codex: 20, antigravity: 20, pi: 40 }));
    // An agent the list does not show or that is not ready takes nothing.
    expect(withShare(at({ claude_code: 50, pi: 50 }), "pi", 0, listed)).toEqual(
      at({ claude_code: 50, codex: 25, antigravity: 25 }),
    );
  });

  it("gives the rest only to the agents that take it, else to the first", () => {
    const codexOnly: Shares = at({ claude_code: 0, codex: 100, gemini: 0 });
    const listed = (kind: AgentKind) => ["claude_code", "codex", "gemini"].includes(kind);
    expect(withShare(codexOnly, "codex", 60, listed)).toEqual(
      at({ claude_code: 20, codex: 60, gemini: 20 }),
    );
    // Claude Code not ready: the others that take it share the rest.
    const notClaude = (kind: AgentKind) => kind !== "claude_code" && listed(kind);
    expect(withShare(codexOnly, "codex", 60, notClaude)).toEqual(at({ codex: 60, gemini: 40 }));
    // None takes it and none has a share: the first of the others gets it.
    expect(withShare(codexOnly, "codex", 60, () => false)).toEqual(
      at({ claude_code: 40, codex: 60 }),
    );
    // None takes it: those with a share keep the agents in use.
    expect(withShare(at({ codex: 50, gemini: 50 }), "codex", 20, () => false)).toEqual(
      at({ codex: 20, gemini: 80 }),
    );
  });

  // #1821: OpenCode, Pi and the ACP agent take shares like the others, cut to what the agents
  // before them leave, as the core refuses more.
  it("reads and keeps the shares of OpenCode, Pi and the ACP agent", () => {
    const pool = {
      ...form,
      worker_pool_enabled: true,
      codex_percent: "20",
      gemini_percent: "10",
      opencode_percent: "30",
      pi_percent: "15",
      acp_percent: "40",
    };
    expect(poolShares(pool)).toEqual(
      at({ claude_code: 0, codex: 20, gemini: 10, opencode: 30, pi: 15, acp: 25 }),
    );
    const start = at({ claude_code: 40, codex: 20, opencode: 20, acp: 20 });
    const next = withShare(start, "acp", 60, all);
    expect(next).toEqual(at({ claude_code: 14, codex: 13, opencode: 13, acp: 60 }));
    // Uneven splits still add up to exactly 100.
    expect(sum(withShare(at({ codex: 33, opencode: 33, pi: 34 }), "claude_code", 1, all))).toBe(
      100,
    );
    expect(sharesForm(next)).toMatchObject({ opencode_percent: "13", acp_percent: "60" });
  });

  it("writes what the core stores and names the lead agent like the core", () => {
    const shares: Shares = at({ claude_code: 20, codex: 40, gemini: 40 });
    expect(sharesForm(shares)).toEqual({
      worker_pool_enabled: true,
      codex_percent: "40",
      antigravity_percent: "0",
      gemini_percent: "40",
      opencode_percent: "0",
      pi_percent: "0",
      acp_percent: "0",
    });
    // The first of the largest in the order of the lists (`WorkerPool::lead`).
    expect(leadAgent(shares)).toBe("codex");
    expect(leadAgent(at({ claude_code: 50, codex: 50, gemini: 0 }))).toBe("claude_code");
  });

  it("remembers the last share when toggled off and restores it when toggled on (#2505)", () => {
    const listed = (kind: AgentKind) => ["claude_code", "codex", "antigravity"].includes(kind);
    const start = at({ claude_code: 40, codex: 40, antigravity: 20 });
    const off = toggleAgent(start, {}, "antigravity", false, listed);
    expect(off.shares).toEqual(at({ claude_code: 50, codex: 50, antigravity: 0 }));
    expect(off.remembered).toEqual({ antigravity: 20 });

    const backOn = toggleAgent(off.shares, off.remembered, "antigravity", true, listed);
    expect(backOn.shares).toEqual(at({ claude_code: 40, codex: 40, antigravity: 20 }));
    expect(sum(backOn.shares)).toBe(100);
  });

  it("gives an even share when toggling on an agent with no remembered share (#2505)", () => {
    const listed = (kind: AgentKind) => ["claude_code", "codex", "antigravity"].includes(kind);
    const single = at({ claude_code: 100 });
    const two = toggleAgent(single, {}, "codex", true, listed);
    expect(two.shares).toEqual(at({ claude_code: 50, codex: 50 }));

    const three = toggleAgent(two.shares, two.remembered, "antigravity", true, listed);
    expect(three.shares).toEqual(at({ claude_code: 34, codex: 33, antigravity: 33 }));
    expect(sum(three.shares)).toBe(100);
  });

  it("hands a switched-off share only to agents that have one, never to one switched off (#2505)", () => {
    const listed = (kind: AgentKind) => ["claude_code", "codex", "antigravity"].includes(kind);
    // Antigravity was switched off before and is ready: switching off Codex leaves it off.
    const off = toggleAgent(at({ claude_code: 50, codex: 50 }), {}, "codex", false, listed);
    expect(off.shares).toEqual(at({ claude_code: 100 }));
    expect(off.remembered).toEqual({ codex: 50 });
    // Only when no agent that takes one has a share, a ready one at 0 gets it.
    const unready = (kind: AgentKind) => kind !== "claude_code" && listed(kind);
    const handed = toggleAgent(at({ claude_code: 50, codex: 50 }), {}, "codex", false, unready);
    expect(handed.shares).toEqual(at({ claude_code: 50, antigravity: 50 }));
  });

  it("restores a remembered share only as far as every other agent with one keeps one (#2505)", () => {
    const listed = (kind: AgentKind) => ["claude_code", "codex", "antigravity"].includes(kind);
    // Codex was at 100 % when switched off; meanwhile Claude Code and Antigravity share the work.
    const back = toggleAgent(
      at({ claude_code: 50, antigravity: 50 }),
      { codex: 100 },
      "codex",
      true,
      listed,
    );
    expect(back.shares.claude_code).toBeGreaterThan(0);
    expect(back.shares.antigravity).toBeGreaterThan(0);
    expect(back.shares).toEqual(at({ claude_code: 1, codex: 98, antigravity: 1 }));
    expect(sum(back.shares)).toBe(100);
  });

  it("refuses to toggle off the last ready agent and blocks toggling on an unready one (#2505)", () => {
    const onlyClaude = (kind: AgentKind) => kind === "claude_code";
    const single = at({ claude_code: 100 });
    expect(canToggleAgent(single, "claude_code", true, onlyClaude)).toBe(false);
    expect(canToggleAgent(single, "codex", false, onlyClaude)).toBe(false);
    expect(canToggleAgent(single, "codex", true, onlyClaude)).toBe(true);

    // Toggling off the sole ready agent is a no-op.
    const remembered: RememberedShares = {};
    const unchanged = toggleAgent(single, remembered, "claude_code", false, onlyClaude);
    expect(unchanged.shares).toEqual(single);
    expect(unchanged.remembered).toEqual({});

    // When another ready agent exists, turning off the 100% agent hands 100% to it.
    const twoReady = (kind: AgentKind) => ["claude_code", "codex"].includes(kind);
    expect(canToggleAgent(single, "claude_code", true, twoReady)).toBe(true);
    const handedOver = toggleAgent(single, {}, "claude_code", false, twoReady);
    expect(handedOver.shares).toEqual(at({ codex: 100 }));
    expect(handedOver.remembered).toEqual({ claude_code: 100 });
  });
});

describe("an agent at 0 % comes back (#2504)", () => {
  it("keeps an existing 0 % share when the other agents' shares rise", () => {
    let shares = at({ pi: 100 });
    shares = withShare(shares, "codex", 20, all);
    shares = withShare(shares, "antigravity", 20, all);
    // Raising the others takes from the largest share first, so an agent at 0 stays there.
    expect(shares.claude_code).toBe(0);
    expect(sum(shares)).toBe(100);
    expect(shares.pi).toBeGreaterThan(0);
  });

  it("gives it an equal part beside the agents that have one, and the sum stays 100", () => {
    const shares = at({ codex: 30, antigravity: 30, pi: 40 });
    const back = comebackShare(shares, "claude_code");
    expect(back).toBe(25);
    const next = withShare(shares, "claude_code", back, all);
    expect(next.claude_code).toBe(25);
    expect(sum(next)).toBe(100);
    expect(poolAgents(next)).toEqual(expect.arrayContaining(["claude_code", "codex", "pi"]));
  });

  it("gives the whole share when no other agent has one", () => {
    expect(comebackShare(at({ claude_code: 100 }), "claude_code")).toBe(100);
    expect(comebackShare(at({ claude_code: 100 }), "codex")).toBe(50);
  });
});
