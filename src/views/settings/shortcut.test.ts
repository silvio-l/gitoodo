import { describe, expect, it } from "vitest";

import {
  formatShortcut,
  isMacPlatform,
  parseAccelerator,
  recordKey,
  sameShortcut,
  toAccelerator,
  type KeyLabels,
  type KeyPress,
} from "./shortcut";

const LABELS: KeyLabels = {
  ctrl: "Strg",
  alt: "Alt",
  shift: "Umschalt",
  meta: "Win",
  space: "Leertaste",
  delete: "Entf",
};

function press(code: string, mods: Partial<Omit<KeyPress, "code">> = {}): KeyPress {
  return { code, ctrl: false, alt: false, shift: false, meta: false, ...mods };
}

describe("recordKey", () => {
  it("writes the main modifier as CmdOrCtrl on both platforms", () => {
    expect(recordKey(press("KeyG", { meta: true, shift: true }), true)).toEqual({
      kind: "ok",
      accelerator: "CmdOrCtrl+Shift+G",
    });
    expect(recordKey(press("KeyG", { ctrl: true, shift: true }), false)).toEqual({
      kind: "ok",
      accelerator: "CmdOrCtrl+Shift+G",
    });
  });

  it("keeps the secondary modifiers per platform", () => {
    expect(recordKey(press("KeyK", { ctrl: true, alt: true }), true)).toEqual({
      kind: "ok",
      accelerator: "Ctrl+Alt+K",
    });
    expect(recordKey(press("Digit5", { meta: true, alt: true }), false)).toEqual({
      kind: "ok",
      accelerator: "Super+Alt+5",
    });
    expect(recordKey(press("Space", { alt: true, shift: true }), true)).toEqual({
      kind: "ok",
      accelerator: "Alt+Shift+Space",
    });
  });

  it("waits while only modifiers are held", () => {
    expect(recordKey(press("ShiftLeft", { shift: true }), true)).toEqual({
      kind: "pending",
      mods: { ctrl: false, alt: false, shift: true, meta: false },
    });
  });

  it("cancels on Escape and lets Tab and Shift+Tab move focus", () => {
    expect(recordKey(press("Escape"), true)).toEqual({ kind: "cancel" });
    expect(recordKey(press("Tab"), false)).toEqual({ kind: "pass" });
    expect(recordKey(press("Tab", { shift: true }), true)).toEqual({ kind: "pass" });
  });

  it("needs Cmd, Ctrl, Alt or Win unless the key is a function key", () => {
    expect(recordKey(press("KeyG"), true)).toEqual({
      kind: "rejected",
      reason: "needs_modifier",
    });
    expect(recordKey(press("KeyG", { shift: true }), false)).toEqual({
      kind: "rejected",
      reason: "needs_modifier",
    });
    expect(recordKey(press("F13"), true)).toEqual({ kind: "ok", accelerator: "F13" });
  });

  it("rejects keys the native parser does not know", () => {
    expect(recordKey(press("IntlBackslash", { meta: true }), true)).toEqual({
      kind: "rejected",
      reason: "unsupported_key",
    });
    expect(recordKey(press("F25", { meta: true }), true)).toEqual({
      kind: "rejected",
      reason: "unsupported_key",
    });
  });

  it("rejects combinations the system and every app use", () => {
    expect(recordKey(press("KeyC", { meta: true }), true)).toEqual({
      kind: "rejected",
      reason: "reserved",
    });
    expect(recordKey(press("Space", { meta: true }), true)).toEqual({
      kind: "rejected",
      reason: "reserved",
    });
    expect(recordKey(press("F4", { alt: true }), false)).toEqual({
      kind: "rejected",
      reason: "reserved",
    });
    // Ctrl+C is only reserved where Ctrl is the main modifier.
    expect(recordKey(press("KeyC", { ctrl: true }), true)).toEqual({
      kind: "ok",
      accelerator: "Ctrl+C",
    });
  });
});

describe("parseAccelerator", () => {
  it("follows the native parser's spellings", () => {
    expect(parseAccelerator("command+option+up", true)).toEqual({
      mods: { ctrl: false, alt: true, shift: false, meta: true },
      code: "ArrowUp",
    });
    expect(parseAccelerator("CmdOrCtrl+,", false)?.code).toBe("Comma");
    expect(parseAccelerator("Ctrl+Num5", false)?.code).toBe("Numpad5");
    expect(parseAccelerator("F12", true)?.code).toBe("F12");
  });

  it("rejects malformed strings", () => {
    expect(parseAccelerator("Shift+Nonsense", true)).toBeNull();
    expect(parseAccelerator("Ctrl+C+Shift", true)).toBeNull();
    expect(parseAccelerator("Ctrl++", true)).toBeNull();
    expect(parseAccelerator("Shift", true)).toBeNull();
  });

  it("round-trips through toAccelerator", () => {
    const combo = parseAccelerator("Shift+CmdOrCtrl+g", true);
    expect(combo).not.toBeNull();
    if (combo !== null) expect(toAccelerator(combo, true)).toBe("CmdOrCtrl+Shift+G");
  });
});

describe("sameShortcut", () => {
  it("compares the combination, not the spelling", () => {
    expect(sameShortcut("Command+Shift+G", "CmdOrCtrl+Shift+G", true)).toBe(true);
    expect(sameShortcut("Command+Shift+G", "CmdOrCtrl+Shift+G", false)).toBe(false);
    expect(sameShortcut(null, "CmdOrCtrl+Shift+G", true)).toBe(false);
    expect(sameShortcut(null, null, true)).toBe(true);
  });
});

describe("formatShortcut", () => {
  it("shows macOS symbols in Apple's order", () => {
    expect(formatShortcut("CmdOrCtrl+Shift+G", true, LABELS)).toBe("⇧⌘G");
    expect(formatShortcut("Shift+Ctrl+Alt+Cmd+Enter", true, LABELS)).toBe("⌃⌥⇧⌘↩");
  });

  it("shows localized names joined by + elsewhere", () => {
    expect(formatShortcut("CmdOrCtrl+Shift+G", false, LABELS)).toBe("Strg+Umschalt+G");
    expect(formatShortcut("Super+Alt+Space", false, LABELS)).toBe("Win+Alt+Leertaste");
    expect(formatShortcut("Ctrl+Delete", false, LABELS)).toBe("Strg+Entf");
  });

  it("falls back to the raw string when it cannot parse", () => {
    expect(formatShortcut("Hyper+G", true, LABELS)).toBe("Hyper+G");
  });
});

describe("isMacPlatform", () => {
  it("detects macOS from navigator.platform", () => {
    expect(isMacPlatform("MacIntel")).toBe(true);
    expect(isMacPlatform("Win32")).toBe(false);
  });
});
