import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// #1330 (WCAG 2.5.3): the visible placeholder text must be part of the field's accessible name.
describe("settings search field", () => {
  it("labels the field with the same string as its placeholder", () => {
    const src = readFileSync(new URL("./SettingsGroups.tsx", import.meta.url), "utf8");
    const label = /<label[^>]*htmlFor="settings-search"[^>]*>\s*\{t\("([^"]+)"\)\}/.exec(src);
    const placeholder = /placeholder=\{t\("(settingsNav\.[^"]+)"\)\}/.exec(src);
    expect(label?.[1]).toBeDefined();
    expect(label?.[1]).toBe(placeholder?.[1]);
  });
});
