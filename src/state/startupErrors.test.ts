import { describe, expect, it } from "vitest";
import type { CmdError } from "../core/types";
import { withStartupErrors, withoutShortcutErrors } from "./startupErrors";

const autostart: CmdError = { kind: "autostart", message: "switched off" };
const shortcut: CmdError = { kind: "shortcut_conflict", message: "taken" };

describe("withStartupErrors", () => {
  it("shows an error from the event and from the answer once", () => {
    const fromEvent = withStartupErrors([], [autostart]);
    expect(withStartupErrors(fromEvent, [autostart, shortcut])).toEqual([autostart, shortcut]);
  });

  it("keeps the list when nothing is new", () => {
    const shown = [autostart];
    expect(withStartupErrors(shown, [autostart])).toBe(shown);
  });
});

describe("withoutShortcutErrors", () => {
  it("drops only the shortcut's errors", () => {
    const invalid: CmdError = { kind: "invalid_shortcut", message: "bad" };
    expect(withoutShortcutErrors([invalid, autostart, shortcut])).toEqual([autostart]);
  });

  it("keeps the list when it holds no shortcut error", () => {
    const shown = [autostart];
    expect(withoutShortcutErrors(shown)).toBe(shown);
  });
});
