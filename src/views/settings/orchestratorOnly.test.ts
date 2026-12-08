import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { stepWaitsForOrchestrator } from "../../core/aiModels";
import type { AppMode, Settings } from "../../core/types";
import { t } from "../../i18n";
import { RouterProvider } from "../../state/router";
import { AgentsPage } from "./AgentsPage";
import { GroupPage, settingsSearchSource } from "./SettingsGroups";
import { LAYOUT, entryShown, entryWaitsForOrchestrator } from "./structure";

// #1372: settings that act only in orchestrator mode say so in direct mode.

const noop = (): void => undefined;

function settings(app_mode: AppMode | undefined): Settings {
  return {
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
    ...(app_mode === undefined ? {} : { app_mode }),
  };
}

const ORCHESTRATOR_ROWS = ["dispatcher", "automations", "hosts"] as const;

describe("orchestrator-only settings entries", () => {
  it("note dispatcher, automations and worker machines in direct mode only", () => {
    for (const mode of ["direct", undefined] as const) {
      for (const entry of ORCHESTRATOR_ROWS)
        expect(entryWaitsForOrchestrator(entry, mode)).toBe(true);
      expect(entryWaitsForOrchestrator("mode", mode)).toBe(false);
      expect(entryWaitsForOrchestrator("leitstand", mode)).toBe(false);
      expect(entryShown("worker", mode)).toBe(false);
    }
    for (const entry of [...LAYOUT.automation.common, ...LAYOUT.automation.advanced]) {
      expect(entryWaitsForOrchestrator(entry, "orchestrator")).toBe(false);
      expect(entryShown(entry, "orchestrator")).toBe(true);
    }
    expect(entryShown("worker", "orchestrator")).toBe(true);
  });

  it("keep the entries findable in direct mode, without the orchestrator account", () => {
    const direct = settingsSearchSource(settings("direct")).items.map((item) => item.id);
    expect(direct).toEqual(expect.arrayContaining([...ORCHESTRATOR_ROWS]));
    expect(direct).not.toContain("worker");
    const orch = settingsSearchSource(settings("orchestrator")).items.map((item) => item.id);
    expect(orch).toContain("worker");
  });

  it("mark the rows of the orchestration group in direct mode", () => {
    const render = (mode: AppMode) =>
      renderToStaticMarkup(
        createElement(GroupPage, {
          group: "automation",
          settings: settings(mode),
          onSaved: noop,
          onOpen: noop,
          accounts: null,
        }),
      );
    const note = t("settingsNav.orchestratorOnly");
    const direct = render("direct");
    expect(direct.split(note).length - 1).toBe(ORCHESTRATOR_ROWS.length);
    expect(render("orchestrator")).not.toContain(note);
  });
});

describe("orchestrator-only AI steps", () => {
  it("are the orchestrator chat and the workers, in direct mode only", () => {
    expect(stepWaitsForOrchestrator("chat", "direct")).toBe(true);
    expect(stepWaitsForOrchestrator("orchestrator", undefined)).toBe(true);
    expect(stepWaitsForOrchestrator("drafting", "direct")).toBe(false);
    for (const step of ["chat", "drafting", "orchestrator"] as const)
      expect(stepWaitsForOrchestrator(step, "orchestrator")).toBe(false);
  });

  it("follow the note on the coding agents page in direct mode", () => {
    const render = (mode: AppMode) =>
      renderToStaticMarkup(
        createElement(
          RouterProvider,
          null,
          createElement(AgentsPage, {
            settings: settings(mode),
            onSaved: noop,
            onBack: noop,
          }),
        ),
      );
    const direct = render("direct");
    const note = direct.indexOf('data-testid="settings-agents-orchestrator-only"');
    expect(note).toBeGreaterThan(-1);
    expect(direct.indexOf('data-testid="settings-agents-role-drafting"')).toBeLessThan(note);
    expect(direct.indexOf('data-testid="settings-agents-role-titles"')).toBeLessThan(note);
    expect(direct.indexOf('data-testid="settings-agents-role-chat"')).toBeGreaterThan(note);
    expect(direct.indexOf('data-testid="settings-agents-role-workers"')).toBeGreaterThan(note);
    const orch = render("orchestrator");
    expect(orch).not.toContain("settings-agents-orchestrator-only");
    expect(orch.indexOf('data-testid="settings-agents-role-workers"')).toBeLessThan(
      orch.indexOf('data-testid="settings-agents-role-chat"'),
    );
  });
});
