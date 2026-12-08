import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { RepoState } from "../../core/repoGroups";
import { setLanguage } from "../../i18n";
import { AutopilotSwitch } from "./AutopilotSwitch";

const html = (state: RepoState | undefined) =>
  renderToStaticMarkup(
    createElement(AutopilotSwitch, { account: "acc", repo: "homelab/delta-web", state }),
  );

describe("autopilot on the repository page (#1075)", () => {
  it("shows a paused repo's state and a switch that is off", () => {
    setLanguage("de");
    const out = html("paused");
    expect(out).toContain('role="switch"');
    expect(out).toContain('aria-checked="false"');
    expect(out).toContain('aria-label="Autopilot für homelab/delta-web"');
    expect(out).toMatch(/data-testid="repo-autopilot-state"[^>]*>Pausiert</);
  });

  it("reads a repo that never worked as paused, as the sidebar does", () => {
    setLanguage("en");
    const out = html("observed");
    expect(out).toContain('aria-checked="false"');
    expect(out).toMatch(/data-testid="repo-autopilot-state"[^>]*>Paused</);
  });

  it("shows an active repo's switch on", () => {
    setLanguage("en");
    const out = html("active");
    expect(out).toContain('aria-checked="true"');
    expect(out).toMatch(/data-testid="repo-autopilot-state"[^>]*>On</);
    // The visible word is part of the accessible name (WCAG 2.5.3).
    expect(out).toContain('aria-label="Autopilot for homelab/delta-web"');
  });

  it("shows nothing where the repo offers no switch", () => {
    expect(html("off")).toBe("");
    expect(html(undefined)).toBe("");
  });

  it("sits in the head of the repository page, which the compact layouts show alone", () => {
    const page = readFileSync(new URL("./RepoView.tsx", import.meta.url), "utf8");
    const head = page.slice(page.indexOf('data-testid="repo-head"'), page.indexOf("</header>"));
    expect(head).toContain("<AutopilotSwitch");
  });
});
