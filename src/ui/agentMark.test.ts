import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { AGENT_NAME, AGENTS } from "../core/aiModels";
import { LANGS, setLanguage, tIn } from "../i18n";
import { agentIconName, agentIconTitle } from "./agentMark";

const root = fileURLToPath(new URL("../..", import.meta.url));
const read = (name: string) => readFileSync(join(root, name), "utf8");

afterEach(() => {
  setLanguage("en");
});

describe("agent icon (#966)", () => {
  it("is named after the agent, and a program without an agent says so in every language", () => {
    setLanguage("en");
    for (const agent of AGENTS) expect(agentIconName(agent)).toBe(AGENT_NAME[agent]);
    expect(agentIconName(null)).toBe("Other worker program");
    for (const language of LANGS) {
      const name = tIn(language, "workers.agentUnknown");
      expect(name, language).not.toBe("workers.agentUnknown");
      expect(name.trim(), language).not.toBe("");
    }
  });

  it("adds the model to the tooltip where one is known", () => {
    setLanguage("en");
    expect(agentIconTitle("claude_code", "opus")).toBe("Claude Code · Opus");
    expect(agentIconTitle("codex", "gpt-6-astra")).toBe("Codex · gpt-6-astra");
    expect(agentIconTitle("gemini", null)).toBe("Gemini CLI");
    expect(agentIconTitle(null, "opus")).toBe("Other worker program");
  });

  it("colours Claude's mark by token in light and dark, with no tint for the other agents", () => {
    const tokens = read("src/ui/tokens.css");
    // Light, dark pinned and dark from the system; high contrast inherits.
    expect(tokens.split("--color-agent-claude:").length - 1).toBe(3);
    expect(tokens).not.toMatch(/--color-agent-(codex|gemini):/);
    expect(read("src/ui/AgentLogo.tsx")).toContain("var(--color-agent-claude)");
  });

  it("bundles the marks as paths with their sources, without a fetched or separate picture", () => {
    const logo = read("src/ui/AgentLogo.tsx");
    expect(logo).not.toMatch(/https?:\/\/|fetch\(|<title|<image/);
    const notice = read("src/ui/AgentLogo.NOTICE.txt");
    for (const name of ["Claude", "Codex", "Gemini", "CC0 1.0", "MIT License"]) {
      expect(notice, name).toContain(name);
    }
    const pictures = readdirSync(join(root, "src"), { recursive: true, encoding: "utf8" }).filter(
      (name) => /\.(svg|png|webp)$/.test(name) && /claude|codex|gemini/i.test(name),
    );
    expect(pictures).toEqual([]);
  });

  it("replaces the agent's name as text where workers are shown", () => {
    for (const view of [
      "src/views/dashboard/WorkerTile.tsx",
      "src/views/overview/OverviewView.tsx",
      "src/views/sidebar/RepoSidebar.tsx",
      "src/views/shell/AgentUsage.tsx",
    ]) {
      expect(read(view), view).toMatch(/<AgentIcon\b/);
    }
    expect(read("src/views/dashboard/WorkerTile.tsx")).not.toContain("AGENT_NAME");
    expect(read("src/views/sidebar/RepoSidebar.tsx")).not.toContain("repo-work__agent");
  });
});
