import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { RepoOptions } from "../../core/api";
import {
  recommendedTriageModel,
  rulesLength,
  smallTaskModel,
  TRIAGE_RULES_MAX,
  triageModel,
  triageModels,
  triageRules,
  withSmallTaskModel,
  withTriageModel,
  withTriageRules,
} from "../../core/triage";
import type { AiConfig } from "../../core/types";
import { LANGS, setLanguage, tIn } from "../../i18n";
import { handlers } from "../../platform/browser";
import { TriageItem } from "./TriageItem";
import { rulesFit } from "./TriageRules";

const call = (command: string, args: Record<string, unknown>) => {
  const handler = handlers[command];
  if (handler === undefined) throw new Error(`no demo handler for ${command}`);
  return handler(args) as RepoOptions;
};

const AI: AiConfig = { language: "app", custom_language: "" };

describe("triage models (docs/orchestrator/triage.md)", () => {
  it("default to each agent's smallest model", () => {
    expect(triageModel(AI, "claude_code")).toBe("haiku");
    expect(triageModel(AI, "gemini")).toBe("flash-lite");
    expect(triageModel(AI, "codex")).toBe("gpt-6-luna");
    for (const kind of ["claude_code", "gemini", "codex"] as const) {
      expect(triageModels(kind)).toContain(recommendedTriageModel(kind));
    }
  });

  it("keep one agent's choice and ignore a model of another agent", () => {
    const sonnet = withTriageModel(AI, "claude_code", "sonnet");
    expect(triageModel(sonnet, "claude_code")).toBe("sonnet");
    expect(triageModel(sonnet, "gemini")).toBe("flash-lite");
    const both = withTriageModel(sonnet, "gemini", "flash");
    expect(both.triage?.models).toEqual({ claude_code: "sonnet", gemini: "flash" });
    expect(triageModel(withTriageModel(AI, "codex", "opus"), "codex")).toBe("gpt-6-luna");
  });

  it("switch the smaller worker model for small tasks, on by default", () => {
    expect(smallTaskModel(AI)).toBe(true);
    const off = withSmallTaskModel(withTriageModel(AI, "claude_code", "sonnet"), false);
    expect(smallTaskModel(off)).toBe(false);
    expect(off.triage?.models?.claude_code).toBe("sonnet");
    expect(smallTaskModel(withSmallTaskModel(off, true))).toBe(true);
  });

  it("render all three agents and the small-task switch", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(TriageItem, { ai: AI, disabled: false, onChange: () => undefined }),
    );
    expect(html).toContain('data-testid="settings-aiAssist-triage-claude_code"');
    expect(html).toContain('data-testid="settings-aiAssist-triage-gemini"');
    expect(html).toContain('data-testid="settings-aiAssist-triage-codex"');
    expect(html).toContain("Triage model on Claude Code");
    expect(html).toContain("Haiku · recommended");
    expect(html).toContain('data-testid="settings-aiAssist-triage-small" checked=""');
  });
});

describe("triage switch of a repository", () => {
  it("is on by default and round-trips per repository", () => {
    const repo = { account: "acc", repo: "o/triage" };
    expect(call("repo_options", repo).triage).toBe(true);
    expect(call("set_repo_triage", { ...repo, on: false }).triage).toBe(false);
    expect(call("repo_options", repo).triage).toBe(false);
    expect(call("repo_options", { account: "acc", repo: "o/other" }).triage).toBe(true);
    expect(call("set_repo_triage", { ...repo, on: true }).triage).toBe(true);
  });

  it("has its own texts in every language", () => {
    const keys = [
      "triage.title",
      "triage.hint",
      "triage.smallLabel",
      "triage.smallHint",
      "triage.repoLabel",
      "triage.repoHint",
    ] as const;
    for (const key of keys) {
      const seen = new Set(LANGS.map((language) => tIn(language, key)));
      expect(seen.size, key).toBe(LANGS.length);
      expect(seen.has(key)).toBe(false);
    }
    for (const language of LANGS) {
      expect(tIn(language, "triage.modelOn")).toContain("{agent}");
    }
  });
});

describe("triage rules (docs/orchestrator/triage.md, Own rules)", () => {
  it("store the own rules for all repositories trimmed and keep the other settings", () => {
    expect(triageRules(AI)).toBe("");
    const own = withTriageRules(
      withTriageModel(AI, "claude_code", "sonnet"),
      "  UI cosmetics p3\r\n",
    );
    expect(triageRules(own)).toBe("UI cosmetics p3");
    expect(own.triage?.models?.claude_code).toBe("sonnet");
    expect(triageRules(withTriageRules(own, ""))).toBe("");
  });

  it("count characters as the core does and refuse a text over the limit", () => {
    expect(TRIAGE_RULES_MAX).toBe(1_500);
    expect(rulesLength("  äöü \n")).toBe(3);
    expect(rulesFit("x".repeat(TRIAGE_RULES_MAX))).toBe(true);
    expect(rulesFit(`\n${"x".repeat(TRIAGE_RULES_MAX)}\n`)).toBe(true);
    expect(rulesFit("x".repeat(TRIAGE_RULES_MAX + 1))).toBe(false);
  });

  it("show the built-in rules, the own rules and where the model is chosen", () => {
    setLanguage("en");
    const ai = withTriageRules(AI, "Security findings are at least p1.");
    const html = renderToStaticMarkup(
      createElement(TriageItem, { ai, disabled: false, onChange: () => undefined }),
    );
    expect(html).toContain('data-testid="settings-aiAssist-triage-builtin"');
    expect(html).toContain("Built-in rules");
    for (const code of ["p0", "p1", "p2", "p3", "S", "M", "L", "area:ui", "needs_decision"]) {
      expect(html).toContain(`<code lang="en">${code}</code>`);
    }
    expect(html).toContain("Broken for everyone, data loss or security");
    expect(html).toContain('data-testid="settings-aiAssist-triage-rules-text"');
    expect(html).toContain("Security findings are at least p1.</textarea>");
    expect(html).toContain("34 of 1500 characters");
    expect(html).toContain('data-testid="settings-aiAssist-triage-rules-model"');
    expect(html).not.toContain('data-testid="settings-aiAssist-triage-rules-error"');
  });

  it("are stored per repository by the demo core, empty by default", () => {
    const repo = { account: "acc", repo: "o/rules" };
    expect(call("repo_options", repo).triage_rules).toBe("");
    expect(
      call("set_repo_triage_rules", { ...repo, rules: " UI cosmetics p3\n" }).triage_rules,
    ).toBe("UI cosmetics p3");
    expect(call("repo_options", { account: "acc", repo: "o/other" }).triage_rules).toBe("");
    expect(() =>
      call("set_repo_triage_rules", { ...repo, rules: "x".repeat(TRIAGE_RULES_MAX + 1) }),
    ).toThrow();
    expect(call("repo_options", repo).triage_rules).toBe("UI cosmetics p3");
    expect(call("set_repo_triage_rules", { ...repo, rules: "" }).triage_rules).toBe("");
  });

  it("have their texts in every language, the variables kept", () => {
    const keys = [
      "triage.rulesTitle",
      "triage.rulesIntro",
      "triage.ruleP0",
      "triage.ruleP2",
      "triage.ruleL",
      "triage.ruleDecision",
      "triage.ownLabel",
      "triage.ownHint",
      "triage.ownModelHint",
      "triage.repoRulesLabel",
      "triage.repoRulesHint",
      "triage.repoRulesOpen",
    ] as const;
    for (const key of keys) {
      const seen = new Set(LANGS.map((language) => tIn(language, key)));
      expect(seen.size, key).toBe(LANGS.length);
      expect(seen.has(key)).toBe(false);
    }
    for (const language of LANGS) {
      expect(tIn(language, "triage.ownCount")).toContain("{count}");
      expect(tIn(language, "triage.ownCount")).toContain("{max}");
      expect(tIn(language, "triage.ownTooLong")).toContain("{max}");
    }
  });
});
