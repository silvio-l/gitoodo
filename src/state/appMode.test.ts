import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { saveSettings } = await import("../core/api");
const { refreshAppMode, useOrchestratorMode } = await import("./appMode");
const { visibleTabs } = await import("../views/shell/tabs");
const { Header } = await import("../ui/Header");
import type { Settings } from "../core/types";

let stored: Partial<Settings> = { app_mode: "direct" };

/** What the shell draws from the mode: its tabs and the header with or without the stop. */
function Probe({ view }: { view: string }) {
  const orchestrator = useOrchestratorMode(view);
  return createElement(
    "div",
    null,
    createElement("nav", null, visibleTabs(orchestrator === true).join(",")),
    createElement(Header, {
      home: { label: "Home", onOpen: () => undefined },
      syncing: false,
      busy: false,
      syncLabel: "Sync",
      syncingLabel: "Syncing",
      settingsLabel: "Settings",
      detached: false,
      windowLabel: "Detach",
      onSync: () => undefined,
      onSettings: () => undefined,
      onToggleWindow: () => undefined,
      statusLabel: "Status",
      statusHint: null,
      onStatus: () => undefined,
      stop:
        orchestrator === true
          ? {
              halted: false,
              label: "Alles anhalten",
              hint: "hint",
              disabled: false,
              onToggle: () => undefined,
            }
          : null,
    }),
  );
}

const shell = () => renderToStaticMarkup(createElement(Probe, { view: "settings" }));

// The Betriebsart page saves at once; header and tabs follow without leaving the settings (#1371).
describe("app mode in the shell", () => {
  beforeEach(async () => {
    stored = { app_mode: "direct" };
    invoke.mockReset();
    invoke.mockImplementation((command: string, args?: { settings: Settings }) => {
      if (command === "get_settings") return Promise.resolve(stored);
      if (command === "save_settings" && args !== undefined) {
        stored = args.settings;
        return Promise.resolve(stored);
      }
      return Promise.resolve(undefined);
    });
    await refreshAppMode();
  });

  it("shows the chat tab and the stop once orchestrator mode is saved, without a view change", async () => {
    expect(shell()).toContain("<nav>home,dashboard,questions</nav>");
    expect(shell()).not.toContain('data-testid="shell-halt"');
    await saveSettings({ ...stored, app_mode: "orchestrator" } as Settings);
    expect(shell()).toContain("<nav>home,dashboard,questions,chat</nav>");
    expect(shell()).toContain('data-testid="shell-halt"');
    await saveSettings({ ...stored, app_mode: "direct" } as Settings);
    expect(shell()).toContain("<nav>home,dashboard,questions</nav>");
    expect(shell()).not.toContain('data-testid="shell-halt"');
  });

  it("ignores a read that started before a save", async () => {
    let answer: (settings: Partial<Settings>) => void = () => undefined;
    invoke.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    const reading = refreshAppMode();
    await saveSettings({ ...stored, app_mode: "orchestrator" } as Settings);
    answer({ app_mode: "direct" });
    await reading;
    expect(shell()).toContain("<nav>home,dashboard,questions,chat</nav>");
  });

  it("keeps a failed save from changing the mode", async () => {
    invoke.mockRejectedValueOnce(new Error("refused"));
    await expect(
      saveSettings({ ...stored, app_mode: "orchestrator" } as Settings),
    ).rejects.toThrow();
    expect(shell()).toContain("<nav>home,dashboard,questions</nav>");
  });
});
