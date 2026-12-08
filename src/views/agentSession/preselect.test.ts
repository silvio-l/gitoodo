import { describe, expect, it } from "vitest";
import { preselectAgent } from "./AgentSessionDialog";

describe("preselectAgent", () => {
  it("keeps the last agent of the repo while it is installed", () => {
    expect(preselectAgent("codex", "claude_code", ["claude_code", "codex"])).toBe("codex");
  });

  it("falls back to the chat agent, then to the first installed one", () => {
    expect(preselectAgent("gemini", "claude_code", ["claude_code", "codex"])).toBe("claude_code");
    expect(preselectAgent(undefined, "gemini", ["codex"])).toBe("codex");
  });

  it("keeps the chat agent when none is found, so the error can name it", () => {
    expect(preselectAgent(undefined, "codex", [])).toBe("codex");
  });
});
