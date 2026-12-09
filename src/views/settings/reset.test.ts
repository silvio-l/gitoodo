import { describe, expect, it } from "vitest";
import type { Settings } from "../../core/types";
import { DETAIL_PAGES } from "./structure";
import { DEFAULT_INTERVAL_SECS, isSectionDefault, resetFields, resetSection } from "./reset";

// Shape of `Settings::default()` in crates/core (what `default_settings` returns).
const defaults: Settings = {
  schema_version: 3,
  accounts: [],
  poll_interval_secs: 60,
  notifications: ["question"],
  language: "system",
  theme: "system",
  first_weekday: "auto",
  autostart: false,
  global_shortcut: null,
  views: [],
  disabled_repos: [],
  chat: { enabled: false, kind: "slack", include_text: false },
  reminder: { enabled: true, lead: "day" },
  ai: { language: "app", custom_language: "", append_summary: true },
  app_mode: "direct",
};

// A user's settings: every field differs from the factory value.
const user: Settings = {
  ...defaults,
  accounts: [
    { id: "a1", kind: "gitea", label: "Work", base_url: "https://forge.example", login: "u" },
  ],
  poll_interval_secs: 300,
  notifications: [],
  language: "de",
  theme: "dark",
  first_weekday: "sunday",
  autostart: true,
  global_shortcut: "CommandOrControl+Shift+G",
  views: [{ id: "custom" }],
  disabled_repos: [{ account_id: "a1", full_name: "o/r" }],
  chat: { enabled: true, kind: "teams", include_text: true },
  reminder: { enabled: false, lead: "two_hours" },
  ai: {
    language: "custom",
    custom_language: "Klingon",
    agent_consent: true,
    append_summary: false,
    session: { primer: "mine" },
    agents: { chat: "codex", drafting: "codex", orchestrator: "codex" },
    fallbacks: { chat: ["claude_code"] },
  },
  app_mode: "orchestrator",
  status_mapping: { a1: {} },
  stale: { days: 3, repos: {} },
};

/** Top-level keys whose value differs between two settings objects. */
function changedKeys(before: Settings, after: Settings): string[] {
  const keys = new Set([...Object.keys(before), ...Object.keys(after)]);
  return [...keys]
    .filter(
      (key) =>
        JSON.stringify(before[key as keyof Settings]) !==
        JSON.stringify(after[key as keyof Settings]),
    )
    .sort();
}

describe("restore defaults per page", () => {
  it("touches only the page's own keys", () => {
    const touched = Object.fromEntries(
      DETAIL_PAGES.map((page) => [page, changedKeys(user, resetSection(user, defaults, page))]),
    );
    expect(touched).toEqual({
      repos: ["disabled_repos"],
      views: ["poll_interval_secs", "views"],
      notifications: ["notifications", "reminder"],
      permissions: [],
      skill: [],
      prompts: [],
      memory: [],
      chat: ["chat"],
      mobile: [],
      language: ["ai", "first_weekday", "language"],
      codingAgents: ["ai"],
      aiAssist: ["ai"],
      theme: ["theme"],
      shortcut: [],
      mode: ["app_mode"],
      leitstand: ["stale", "status_mapping"],
      dispatcher: [],
      automations: [],
      hosts: [],
      wakeDevices: [],
      storage: [],
      help: [],
      about: [],
    });
  });

  it("sets the factory values and keeps accounts, consent and agent sessions", () => {
    const views = resetSection(user, defaults, "views");
    expect(views.poll_interval_secs).toBe(DEFAULT_INTERVAL_SECS);
    expect(views.views).toEqual([]);

    const language = resetSection(user, defaults, "language");
    expect(language.language).toBe("system");
    expect(language.first_weekday).toBe("auto");
    expect(language.ai).toEqual({ ...user.ai, language: "app", custom_language: "" });

    const assist = resetSection(user, defaults, "aiAssist");
    expect(assist.ai).toEqual({ ...user.ai, append_summary: true });

    // The agents, models and fallbacks of the roles reset on the coding agents page (#2206).
    const agents = resetSection(user, defaults, "codingAgents");
    expect(agents.ai).toEqual({
      language: "custom",
      custom_language: "Klingon",
      agent_consent: true,
      append_summary: false,
      session: { primer: "mine" },
    });

    const leitstand = resetSection(user, defaults, "leitstand");
    expect("stale" in leitstand || "status_mapping" in leitstand).toBe(false);

    for (const page of DETAIL_PAGES) {
      const next = resetSection(user, defaults, page);
      expect(next.accounts).toBe(user.accounts);
      expect(next.global_shortcut).toBe(user.global_shortcut);
      expect(next.autostart).toBe(true);
    }
  });

  it("reports whether a page already shows its defaults", () => {
    expect(isSectionDefault(user, defaults, "theme")).toBe(false);
    expect(isSectionDefault(resetSection(user, defaults, "theme"), defaults, "theme")).toBe(true);
    expect(isSectionDefault(user, defaults, "shortcut")).toBe(true);
    // Key order of nested objects does not matter.
    const reordered: Settings = {
      ...defaults,
      chat: { include_text: false, kind: "slack", enabled: false },
    };
    expect(isSectionDefault(reordered, defaults, "chat")).toBe(true);
    // Files from before the AI settings existed count as the factory language.
    const old = Object.fromEntries(
      Object.entries(defaults).filter(([key]) => key !== "ai"),
    ) as unknown as Settings;
    expect(isSectionDefault(old, defaults, "language")).toBe(true);
    expect(resetFields("help")).toEqual([]);
  });
});
