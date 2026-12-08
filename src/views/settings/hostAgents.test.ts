import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { AgentReport } from "../../core/hostsApi";
import { setLanguage, t } from "../../i18n";
import { AgentStatusList, agentState } from "./HostParts";

const READY: AgentReport = {
  agent: "claude",
  installed: true,
  login: "yes",
  version: "2.1.300",
  ready: true,
};
const SIGNED_OUT: AgentReport = {
  agent: "codex",
  installed: true,
  login: "no",
  version: "codex-cli 0.160.0",
  ready: false,
};
/** #994: "Logged in" by its status, but its usage query says the login no longer works. */
const EXPIRED: AgentReport = {
  agent: "codex",
  installed: true,
  login: "expired",
  version: "codex-cli 0.169.0",
  ready: false,
};
const MISSING: AgentReport = {
  agent: "gemini",
  installed: false,
  login: "no",
  version: null,
  ready: false,
};

beforeEach(() => {
  setLanguage("en");
});

function render(
  agents: readonly AgentReport[] | null,
  off: readonly AgentReport["agent"][],
  onOpenWorkerAgents?: () => void,
) {
  return renderToStaticMarkup(
    createElement(AgentStatusList, {
      testId: "row-agents",
      agents,
      off,
      aside: createElement("span", { "data-testid": "row-agents-checked-at" }, "Checked now"),
      ...(onOpenWorkerAgents === undefined ? {} : { onOpenWorkerAgents }),
    }),
  );
}

describe("coding agents per machine (#957, #2505)", () => {
  it("shows every agent's read-only state without switches and links to Coding agents", () => {
    const html = render([READY, SIGNED_OUT, MISSING], [], () => undefined);
    // No duplicate on/off switches on the worker machines page (#2505).
    expect(html).not.toContain('role="switch"');
    // The command to run there is code, not prose.
    expect(html).toContain(
      'Not signed in: run <code dir="ltr">codex login</code> once on the machine.',
    );
    expect(html).toContain("Not installed");
    expect(html).toContain("Ready · ⁨2.1.300⁩");
    // The action beside the title and the link to Coding agents -> Workers.
    expect(html).toContain('data-testid="row-agents-checked-at"');
    expect(html).toContain('data-testid="row-agents-open-agents"');
    expect(html).toContain(t("hosts.agentsManage"));

    const off = render([READY, SIGNED_OUT, MISSING], ["claude"], () => undefined);
    expect(off).toContain('data-testid="row-agents-claude-state">Switched off</span>');
    expect(off).toContain("host-agents__item--off");
  });

  it("shows not-checked state before the first check and still marks switched-off agents", () => {
    const html = render(null, ["gemini"]);
    expect(html).toContain('data-testid="row-agents-gemini-state">Switched off</span>');
    // Five unchecked + one switched off across the six agents a worker machine runs (#1821).
    expect(html.match(/Not checked yet/g)).toHaveLength(5);
  });

  it("asks to sign in again where a login no longer works, with the command as code (#994)", () => {
    const html = render([READY, EXPIRED, MISSING], []);
    expect(html).toContain(
      'Sign in again on this machine: the login no longer works. Run <code dir="ltr">codex login</code> there.',
    );
    expect(html).not.toContain("Not signed in");
  });

  it("names the group for screen readers", () => {
    const html = render([READY], []);
    expect(html).toContain('role="group" aria-labelledby="row-agents-title"');
    expect(html).toContain(`id="row-agents-title">${t("hosts.agentsTitle")}</span>`);
  });

  it("has every text in every language", () => {
    for (const lang of ["de", "en", "es", "ar", "hi", "zh-Hans"] as const) {
      setLanguage(lang);
      for (const key of [
        "hosts.agentNotChecked",
        "hosts.agentsSaved",
        "hosts.agentOff",
        "hosts.agentsManage",
      ] as const) {
        expect(t(key, { name: "pc" }), `${lang} ${key}`).not.toBe(key);
      }
      expect(t("hosts.agentsCheckedAt", { when: "WHEN" })).toContain("WHEN");
      const state = renderToStaticMarkup(createElement("p", null, agentState(SIGNED_OUT)));
      expect(state, lang).toContain('<code dir="ltr">codex login</code>');
      const expired = renderToStaticMarkup(createElement("p", null, agentState(EXPIRED)));
      expect(expired, lang).toContain('<code dir="ltr">codex login</code>');
      expect(expired, lang).not.toBe(state);
      expect(t("hosts.missingNoAgent", { agents: "X" }), lang).toContain("Gitoodo");
    }
  });
});
