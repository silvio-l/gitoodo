import { describe, expect, it } from "vitest";
import {
  screenReaderOn,
  setTerminalScreenReader,
  subscribeTerminalScreenReader,
  terminalScreenReader,
} from "./terminalReader";

describe("terminal screen reader mode (#1385)", () => {
  it("is on for the setting or a reported assistive technology", () => {
    expect(screenReaderOn(false, false)).toBe(false);
    expect(screenReaderOn(true, false)).toBe(true);
    expect(screenReaderOn(false, true)).toBe(true);
    expect(screenReaderOn(true, true)).toBe(true);
  });

  it("tells open terminals when the setting changes, once per change", () => {
    const seen: boolean[] = [];
    const stop = subscribeTerminalScreenReader((on) => seen.push(on));
    setTerminalScreenReader(true);
    setTerminalScreenReader(true);
    expect(terminalScreenReader()).toBe(true);
    setTerminalScreenReader(undefined);
    stop();
    setTerminalScreenReader(true);
    expect(seen).toEqual([true, false]);
    setTerminalScreenReader(false);
  });
});
