import { describe, expect, it } from "vitest";

import type { AgentList, AgentRow } from "../../core/agent";
import { agentCheck, agentReady, checkedAgent, setupOutcome } from "./agentCheck";

function list(workers: readonly AgentRow[], store_build = false): AgentList {
  return { store_build, agents: [], workers };
}

const claude = (state: AgentRow["state"], fix: string | null = null): AgentRow => ({
  kind: "claude_code",
  state,
  version: state === "ready" ? "2.1.0" : null,
  fix,
});

describe("agentCheck (#714)", () => {
  it("reads the worker program of the chosen agent", () => {
    expect(agentCheck(null, "claude_code")).toEqual({ state: "checking", kind: "claude_code" });
    expect(agentCheck("failed", "claude_code")).toEqual({ state: "unknown", kind: "claude_code" });
    expect(agentCheck(list([claude("ready")]), "claude_code")).toEqual({
      state: "ready",
      kind: "claude_code",
      version: "2.1.0",
    });
    expect(agentCheck(list([claude("not_installed", "npm i -g x")]), "claude_code")).toEqual({
      state: "not_installed",
      kind: "claude_code",
      fix: "npm i -g x",
    });
    expect(agentCheck(list([claude("ready")]), "codex")).toEqual({
      state: "unknown",
      kind: "codex",
    });
    expect(agentCheck(list([claude("ready")], true), "claude_code").state).toBe("store");
  });
});

describe('setupOutcome: the precheck gates "Fertig" (#714)', () => {
  it("says done only when every part ran and the worker agent is ready", () => {
    const ready = agentCheck(list([claude("ready")]), "claude_code");
    expect(agentReady(ready)).toBe(true);
    expect(setupOutcome(true, ready)).toBe("done");
  });

  it("holds back done while the agent is missing, signed out, unknown or still checked", () => {
    for (const check of [
      agentCheck(list([claude("not_installed", "npm i -g x")]), "claude_code"),
      agentCheck(list([claude("not_logged_in", "claude login")]), "claude_code"),
      agentCheck("failed", "claude_code"),
      agentCheck(null, "claude_code"),
    ]) {
      expect(agentReady(check)).toBe(false);
      expect(setupOutcome(true, check)).toBe("agent");
    }
  });

  it("reports a failed part before the agent", () => {
    expect(setupOutcome(false, agentCheck(list([claude("ready")]), "claude_code"))).toBe("partial");
  });
});

describe("the worker agents the precheck names (#963)", () => {
  const codex: AgentRow = { kind: "codex", state: "ready", version: "0.80.0", fix: null };
  const gemini: AgentRow = { kind: "gemini", state: "not_installed", version: null, fix: "npm i" };

  it("takes the first ready agent with a share, else the first to fix", () => {
    const found = list([claude("not_logged_in"), codex, gemini]);
    expect(checkedAgent(found, ["claude_code", "codex"])).toBe("codex");
    expect(agentReady(agentCheck(found, checkedAgent(found, ["claude_code", "codex"])))).toBe(true);
    expect(checkedAgent(found, ["claude_code", "gemini"])).toBe("claude_code");
    expect(checkedAgent(null, ["gemini", "codex"])).toBe("gemini");
    expect(checkedAgent(found, [])).toBe("claude_code");
  });
});
