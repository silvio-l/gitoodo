import { afterEach, describe, expect, it } from "vitest";
import type { DesktopStatus } from "../../core/api";
import { setLanguage } from "../../i18n";
import { checklistItems, desktopSystem, localAction, localLine } from "./DesktopControl";

const READY: DesktopStatus = {
  supported: true,
  installed: "1.3.1",
  latest: "1.3.1",
  permissions: [
    { name: "accessibility", state: "granted" },
    { name: "screen_recording", state: "granted" },
  ],
  checked: true,
  stale: [],
  denied: false,
  busy: false,
  error: null,
};

const missing = (over: Partial<DesktopStatus> = {}): DesktopStatus => ({
  ...READY,
  permissions: [
    { name: "accessibility", state: "denied" },
    { name: "screen_recording", state: "granted" },
  ],
  ...over,
});

describe("Agent Desktop here (#1449, #1451)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("offers a version step only for installing and updating, never for permissions", () => {
    expect(localAction({ ...READY, installed: null })).toBe("install");
    expect(localAction({ ...READY, latest: "1.4.0" })).toBe("update");
    expect(localAction(READY)).toBeNull();
    expect(localAction(missing())).toBeNull();
  });

  it("calls a version ready only while the workers' program has every permission", () => {
    setLanguage("en");
    expect(localLine(READY)).toContain("1.3.1");
    const ready = localLine(READY);
    expect(localLine(missing())).not.toBe(ready);
    // A worker's refusal says so instead of the plain "needs a permission".
    expect(localLine(missing({ denied: true }))).not.toBe(localLine(missing()));
    expect(localLine(missing({ denied: true }))).toContain("refused");
  });
});

describe("the permission checklist of a new machine (#1487)", () => {
  it("tells the desktop system from what the setup reports", () => {
    expect(desktopSystem("Darwin arm64")).toBe("macos");
    expect(desktopSystem("macos")).toBe("macos");
    expect(desktopSystem("Windows x86_64")).toBe("windows");
    expect(desktopSystem("Linux x86_64")).toBe("linux");
    expect(checklistItems("linux").map((i) => i.name)).toEqual(["accessibility"]);
    expect(desktopSystem("")).toBeNull();
  });

  it("lists both macOS grants and the signed-in session on Windows", () => {
    expect(checklistItems("macos").map((i) => i.name)).toEqual([
      "accessibility",
      "screen_recording",
    ]);
    expect(checklistItems("windows").map((i) => i.name)).toEqual(["interactive_session"]);
  });
});

describe("desk-ctl__subhead", () => {
  it("ranks at least as strong as the field labels (primary colour, semibold)", async () => {
    const { readFileSync } = await import("node:fs");
    const css = readFileSync(new URL("./Settings.css", import.meta.url), "utf8");
    const rule = /\.desk-ctl__subhead\s*\{([^}]*)\}/.exec(css)?.[1] ?? "";
    expect(rule).toContain("color: var(--color-text);");
    expect(rule).toContain("font-weight: var(--weight-semibold);");
  });
});
