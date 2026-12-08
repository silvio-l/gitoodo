import { describe, expect, it } from "vitest";
import { tabTarget } from "./Tabs";

describe("tab list keys (#1216)", () => {
  it("moves on with Right left-to-right and wraps at the ends", () => {
    expect(tabTarget("ArrowRight", 0, 2, false)).toBe(1);
    expect(tabTarget("ArrowRight", 2, 2, false)).toBe(0);
    expect(tabTarget("ArrowLeft", 0, 2, false)).toBe(2);
  });

  it("mirrors Left and Right right-to-left, as the row is drawn", () => {
    expect(tabTarget("ArrowLeft", 0, 2, true)).toBe(1);
    expect(tabTarget("ArrowLeft", 2, 2, true)).toBe(0);
    expect(tabTarget("ArrowRight", 1, 2, true)).toBe(0);
    expect(tabTarget("ArrowRight", 0, 2, true)).toBe(2);
  });

  it("keeps Up, Down, Home and End in list order in both directions", () => {
    for (const rtl of [false, true]) {
      expect(tabTarget("ArrowDown", 0, 2, rtl)).toBe(1);
      expect(tabTarget("ArrowUp", 0, 2, rtl)).toBe(2);
      expect(tabTarget("Home", 2, 2, rtl)).toBe(0);
      expect(tabTarget("End", 0, 2, rtl)).toBe(2);
      expect(tabTarget("Enter", 1, 2, rtl)).toBeNull();
    }
  });
});
