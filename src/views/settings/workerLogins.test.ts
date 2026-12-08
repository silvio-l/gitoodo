import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { DispatcherStatus } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { WorkerLoginCard } from "./WorkerLogins";

/** A running dispatcher that has not read this computer's sign-ins yet. */
const unreadStatus = (): DispatcherStatus => ({
  usage: {
    five_hour: null,
    seven_day: null,
    models: {},
    updated_at: null,
    stale: false,
    source: null,
  },
  threshold_percent: 90,
  throttled: false,
  locked_until: null,
  workers: 0,
  max_workers: 4,
  queued: 0,
});

const status = (over: Partial<DispatcherStatus> = {}): DispatcherStatus => ({
  ...unreadStatus(),
  login_offer: [
    { agent: "claude_code" },
    { agent: "codex", unavailable: "api_key" },
    { agent: "antigravity" },
    { agent: "gemini" },
  ],
  ...over,
});

/** The state line of `agent`'s row in the rendered card. */
function stateOf(html: string, agent: string): string {
  const id = `data-testid="settings-hosts-${agent}-login-state"`;
  const at = html.indexOf(id);
  if (at < 0) return "";
  return html.slice(html.indexOf(">", at) + 1, html.indexOf("</span>", at));
}

const card = (s: DispatcherStatus | null) =>
  renderToStaticMarkup(createElement(WorkerLoginCard, { status: s }));

describe("sign-in for worker machines (#1259, #963)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("lists all four agents, each with whether it is handed on (#1408)", () => {
    const html = card(status());
    expect(stateOf(html, "claude")).toBe(t("hosts.claudeLoginReady"));
    expect(stateOf(html, "codex")).toBe(t("hosts.loginWhyApiKey"));
    expect(stateOf(html, "antigravity")).toBe(t("hosts.antigravityLoginReady"));
    expect(stateOf(html, "gemini")).toBe(t("hosts.geminiLoginReady"));
    expect(t("hosts.loginsHint")).not.toContain("Gemini");
  });

  it("says why Antigravity's sign-in is not handed on, in its own words", () => {
    const html = card(
      status({
        login_offer: [{ agent: "claude_code" }, { agent: "antigravity", unavailable: "no_login" }],
      }),
    );
    expect(stateOf(html, "antigravity")).toBe(t("hosts.antigravityWhyNoLogin"));
  });

  it("says why Gemini CLI's sign-in is not handed on, in its own words", () => {
    const offer = (unavailable: "no_login" | "keyring" | "api_key") =>
      card(
        status({
          login_offer: [{ agent: "claude_code" }, { agent: "gemini", unavailable }],
        }),
      );
    expect(stateOf(offer("no_login"), "gemini")).toBe(t("hosts.geminiWhyNoLogin"));
    expect(stateOf(offer("keyring"), "gemini")).toBe(t("hosts.geminiWhyKeyring"));
    expect(stateOf(offer("api_key"), "gemini")).toBe(t("hosts.loginWhyApiKey"));
  });

  it("waits for the dispatcher like the other rows", () => {
    expect(stateOf(card(null), "gemini")).toBe(t("hosts.loginUnknown"));
    const unread = card(unreadStatus());
    expect(stateOf(unread, "codex")).toBe(t("hosts.loginUnknown"));
    expect(stateOf(unread, "gemini")).toBe(t("hosts.loginUnknown"));
  });
});
