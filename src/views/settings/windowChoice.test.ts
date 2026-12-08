import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { tIn } from "../../i18n";
import { Header } from "../../ui/Header";
import { LAYOUT, searchSettings, searchTerms } from "./structure";

// The regular window is the default and docking to the tray icon is a choice (#1614): the
// settings offer the choice next to start at login, and only a docked window offers the header
// button that detaches and docks it.

function header(onToggleWindow?: () => void): string {
  return renderToStaticMarkup(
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
      onToggleWindow,
      statusLabel: "Status",
      statusHint: null,
      onStatus: () => undefined,
    }),
  );
}

describe("window choice", () => {
  it("offers docking right before start at login", () => {
    const general = LAYOUT.general.common;
    expect(general.indexOf("docked")).toBe(general.indexOf("autostart") - 1);
  });

  it("finds the docking switch by window, menu bar and taskbar words in German and English", () => {
    for (const lang of ["de", "en"] as const) {
      const items = (["docked", "autostart"] as const).map((id) => ({
        id,
        label: id,
        group: "General",
        value: "",
        keywords: searchTerms(
          id,
          (key) => tIn(lang, key),
          (key) => tIn("en", key),
        ),
      }));
      const find = (query: string) => searchSettings(query, items).map((hit) => hit.id);
      expect(find("taskbar")).toContain("docked");
      expect(find(lang === "de" ? "Menüleiste" : "menu bar")).toContain("docked");
    }
  });

  it("names the tray in the dock and login texts of every language", () => {
    for (const lang of ["de", "en", "es", "ar", "hi", "zh-Hans"] as const) {
      for (const key of [
        "settings.docked",
        "settings.dockedOther",
        "settings.dockedHint",
        "settings.dockedHintOther",
        "settings.autostartHidden",
        "settings.autostartHiddenOther",
        "settings.autostartHiddenHint",
        "settingsNav.synDocked",
      ] as const) {
        expect(tIn(lang, key).length, `${lang} ${key}`).toBeGreaterThan(0);
      }
    }
  });

  it("shows the detach button only when the window is docked", () => {
    expect(header()).not.toContain("shell-detach");
    expect(header(() => undefined)).toContain('data-testid="shell-detach"');
  });
});
