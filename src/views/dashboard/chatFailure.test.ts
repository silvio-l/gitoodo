import { afterEach, describe, expect, it } from "vitest";
import { agentFailureDetail } from "../../core/agent";
import { setLanguage } from "../../i18n";
import { failureHasLog, failureText } from "./chatFailure";

afterEach(() => {
  setLanguage("en");
});

describe("failureText", () => {
  it("names the agent, the program and the fix instead of pointing to the settings", () => {
    setLanguage("en");
    const text = failureText({
      failure: "chat_start_failed",
      failureAgent: { agent: "claude_code", program: "/Users/a/.local/bin/claude", fix: null },
    });
    expect(text).toBe(
      "Claude Code could not be started from /Users/a/.local/bin/claude. The log shows why.",
    );
    expect(text).not.toContain("Settings");
  });

  it("adds the command that installs a missing Codex; the chat needs nothing else", () => {
    setLanguage("en");
    expect(
      failureText({
        failure: "agent_not_installed",
        failureAgent: { agent: "codex", program: null, fix: "npm install -g @openai/codex" },
      }),
    ).toBe("Codex is not installed. Install it in a terminal: npm install -g @openai/codex");
  });

  it("falls back to the general text without agent details", () => {
    setLanguage("en");
    expect(failureText({ failure: "chat_start_failed", failureAgent: null })).toBe(
      "The chat could not be started. The log shows why.",
    );
    expect(failureText({ failure: null, failureAgent: null })).toBe("");
  });

  it("offers the log only where it says more than the bar", () => {
    expect(failureHasLog("chat_start_failed")).toBe(true);
    expect(failureHasLog("agent_not_installed")).toBe(false);
    expect(failureHasLog("cli_missing")).toBe(false);
  });
});

describe("agentFailureDetail", () => {
  it("reads agent, program and fix from a refused command", () => {
    expect(
      agentFailureDetail({
        kind: "agent",
        reason: "start_failed",
        agent: "claude_code",
        program: "/opt/homebrew/bin/claude",
      }),
    ).toEqual({ agent: "claude_code", program: "/opt/homebrew/bin/claude", fix: null });
  });

  it("ignores errors that name no known agent", () => {
    expect(agentFailureDetail({ kind: "agent", reason: "start_failed" })).toBeNull();
    expect(agentFailureDetail({ agent: "other" })).toBeNull();
    expect(agentFailureDetail("boom")).toBeNull();
  });
});
