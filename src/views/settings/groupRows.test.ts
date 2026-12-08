import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LANGS, tIn } from "../../i18n";
import { SettingsRow } from "./GeneralPages";
import { GROUP_HINTS, GROUP_TITLES, SETTINGS_GROUPS } from "./structure";

const noop = (): void => undefined;

// #1057: the settings overview shows every group the same way, its summary as a second line.
describe("settings group rows", () => {
  it("always set the summary under the title, whatever its length", () => {
    for (const value of ["AI assist", "Language, appearance, shortcut, backup, storage, help"]) {
      const html = renderToStaticMarkup(
        createElement(SettingsRow, {
          id: "g",
          label: "Group",
          value,
          subtitle: true,
          onOpen: noop,
        }),
      );
      expect(html).toContain("list-row--stack");
      expect(html).not.toContain("list-row--wrap");
    }
  });

  it("keeps the label-and-value layout for other rows", () => {
    const html = renderToStaticMarkup(
      createElement(SettingsRow, { id: "x", label: "Theme", value: "Dark", onOpen: noop }),
    );
    expect(html).toContain("list-row--wrap");
  });

  it("do not repeat the group title in its summary", () => {
    for (const lang of LANGS) {
      for (const group of SETTINGS_GROUPS) {
        const parts = tIn(lang, GROUP_TITLES[group])
          .split(/\s*(?:&|与|और|\sy\s|\sو)\s*/u)
          .map((part) => part.trim().toLocaleLowerCase(lang));
        const items = tIn(lang, GROUP_HINTS[group])
          .split(/[,،、]/u)
          .map((item) => item.trim().toLocaleLowerCase(lang));
        expect(
          items.filter((item) => parts.includes(item)),
          `${lang} ${group}`,
        ).toEqual([]);
      }
    }
  });
});
