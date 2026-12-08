import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { AGENTS } from "../core/aiModels";
import type { AgentKind } from "../core/types";
import { setLanguage } from "../i18n";
import { AgentIcon } from "./AgentIcon";

const render = (agent: AgentKind | null, size: 16 | 20 = 16) =>
  renderToStaticMarkup(createElement(AgentIcon, { agent, model: null, size }));

afterEach(() => {
  setLanguage("en");
});

describe("agent icon shows the agent's own mark (#966)", () => {
  it("draws each agent's mark, named by the icon, not by the picture", () => {
    setLanguage("en");
    for (const agent of AGENTS) {
      const html = render(agent);
      expect(html, agent).toContain('class="agent-logo"');
      expect(html, agent).toContain('viewBox="0 0 24 24"');
      // The mark itself is decorative; the icon carries the name.
      expect(html, agent).toContain('aria-hidden="true"');
      expect(html, agent).toContain('role="img"');
      expect(html, agent).not.toContain("<title");
      expect(html, agent).not.toContain("<text");
      expect(html, agent).not.toContain("<img");
    }
    expect(render("claude_code")).toContain('aria-label="Claude Code"');
    expect(render("codex")).toContain('aria-label="Codex"');
    expect(render("gemini")).toContain('title="Gemini CLI"');
  });

  it("colours Claude by token, Codex by the text colour, Gemini in its brand blue", () => {
    expect(render("claude_code")).toContain('fill="var(--color-agent-claude)"');
    expect(render("codex")).toContain('fill="currentColor"');
    expect(render("gemini")).toContain('fill="#3186FF"');
  });

  it("gives every Gemini sparkle its own gradient ids", () => {
    const html = renderToStaticMarkup(
      createElement(
        "div",
        null,
        createElement(AgentIcon, { agent: "gemini", model: null }),
        createElement(AgentIcon, { agent: "gemini", model: null }),
      ),
    );
    const ids = [...html.matchAll(/<linearGradient[^>]*\bid="([^"]+)"/g)].map((m) => m[1]);
    expect(ids).toHaveLength(6);
    expect(new Set(ids).size).toBe(6);
    for (const id of ids) expect(html).toContain(`url(#${String(id)})`);
  });

  it("draws the mark at the icon's size", () => {
    expect(render("codex", 20)).toContain('width="20"');
    expect(render("codex")).toContain('width="16"');
  });

  it("keeps the terminal glyph for a program without an agent", () => {
    setLanguage("en");
    const html = render(null);
    expect(html).not.toContain("agent-logo");
    expect(html).toContain('data-agent="other"');
    expect(html).toContain('aria-label="Other worker program"');
  });
});
