import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import type { AgentModels } from "../../core/types";
import { modelSourceText } from "./ModelSource";

const CODEX: AgentModels = {
  kind: "codex",
  source: "cli",
  cli_version: "0.169.0",
  read_at: Math.floor(new Date(2026, 10, 24, 14, 50).getTime() / 1000),
  models: [{ id: "gpt-6.2-astra", label: "GPT-6.2-Astra" }],
  recommended: {
    chat: "gpt-6.2-astra",
    drafting: "gpt-6-luna",
    orchestrator: "gpt-6.2-astra",
    triage: "gpt-6-luna",
  },
};

afterEach(() => {
  setLanguage("en");
});

describe("where a model list comes from (#341)", () => {
  it("names the CLI, its version and the time of the read", () => {
    setLanguage("de");
    const now = new Date(2026, 10, 24, 18, 0).getTime();
    const text = modelSourceText(CODEX, now) ?? "";
    expect(text).toContain("Codex 0.169.0");
    expect(text).toContain("heute 14:50");
    expect(modelSourceText(CODEX, now + 86_400_000)).not.toContain("heute");
  });

  it("says when the list is Gitoodo's own or the aliases run the newest model", () => {
    expect(modelSourceText(undefined, 0)).toBeNull();
    const built = { ...CODEX, source: "built_in" as const, cli_version: null, read_at: null };
    expect(modelSourceText(built, 0)).toContain("Gitoodo");
    const aliases = { ...built, kind: "claude_code" as const, source: "aliases" as const };
    expect(modelSourceText(aliases, 0)).toContain("Claude Code");
  });
});
