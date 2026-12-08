import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import { WindowSizeRow } from "./SectionPages";
import {
  DOCKED_DEFAULT,
  WINDOW_DEFAULT,
  clearWindowSizeReset,
  freshReset,
  setWindowSizeReset,
  windowSizeStatus,
} from "./windowSizeReset";

function rustConst(file: string, name: string): number {
  const source = readFileSync(
    new URL(`../../../crates/core/src/store/${file}`, import.meta.url),
    "utf8",
  );
  const match = new RegExp(`const ${name}: f64 = ([\\d.]+);`).exec(source);
  if (match?.[1] === undefined) throw new Error(`${name} missing in ${file}`);
  return Number(match[1]);
}

afterEach(() => {
  clearWindowSizeReset();
});

describe("window size reset (#1326)", () => {
  it("names the sizes the app really resets to", () => {
    expect(DOCKED_DEFAULT.width).toBe(rustConst("window.rs", "MIN_WIDTH"));
    expect(DOCKED_DEFAULT.height).toBe(rustConst("window.rs", "DEFAULT_HEIGHT"));
    expect(WINDOW_DEFAULT.width).toBe(rustConst("detached.rs", "DETACHED_DEFAULT_WIDTH"));
    expect(WINDOW_DEFAULT.height).toBe(rustConst("detached.rs", "DETACHED_DEFAULT_HEIGHT"));
  });

  it("confirms the reset with the new size of the window that was reset", () => {
    const docked = windowSizeStatus({ outcome: "done", mode: "popover", at: 1 }, "popover");
    expect(docked).toEqual({ key: "settings.windowSizeResetDone", vars: { size: "400 × 680" } });
    const window = windowSizeStatus({ outcome: "done", mode: "detached", at: 1 }, "detached");
    expect(window.vars).toEqual({ size: "900 × 700" });
  });

  it("says before the reset what it resets", () => {
    const idle = { outcome: "idle", mode: null, at: 0 } as const;
    expect(windowSizeStatus(idle, "popover")).toEqual({
      key: "settings.windowSizeHintDocked",
      vars: { size: "400 × 680" },
    });
    expect(windowSizeStatus(idle, "detached")).toEqual({
      key: "settings.windowSizeHintWindow",
      vars: { size: "900 × 700", docked: "400 × 680" },
    });
    expect(windowSizeStatus(idle, null).key).toBe("settings.windowSizeHint");
  });

  // Shrinking 900x700 to 400x680 crosses the split breakpoint and remounts the row.
  it("keeps the confirmation in a row mounted after the reset", () => {
    setLanguage("de");
    setWindowSizeReset({ outcome: "done", mode: "popover", at: Date.now() });
    const html = renderToStaticMarkup(createElement(WindowSizeRow));
    expect(html).toContain("Standardgröße wiederhergestellt: 400 × 680.");
    expect(html).toMatch(/role="status"/);
  });

  it("shows the hint again once settings closed", () => {
    setLanguage("de");
    setWindowSizeReset({ outcome: "done", mode: "popover", at: Date.now() });
    clearWindowSizeReset();
    const html = renderToStaticMarkup(createElement(WindowSizeRow));
    expect(html).not.toContain("wiederhergestellt");
  });

  it("pulls the focus back only right after a reset", () => {
    const done = { outcome: "done", mode: "popover", at: 1000 } as const;
    expect(freshReset(done, 1500)).toBe(true);
    expect(freshReset(done, 5000)).toBe(false);
    expect(freshReset({ ...done, outcome: "failed" }, 1500)).toBe(false);
  });
});
