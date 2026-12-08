import { describe, expect, it } from "vitest";
import { resolveContrast, resolveReduceMotion, resolveTheme } from "./theme";

describe("resolveTheme", () => {
  it("follows the system appearance for system", () => {
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
  });

  it("keeps an explicit choice regardless of the system", () => {
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
  });
});

describe("resolveContrast", () => {
  it("turns high contrast on by the setting or the system's increased contrast", () => {
    expect(resolveContrast(false, false)).toBe(false);
    expect(resolveContrast(true, false)).toBe(true);
    expect(resolveContrast(false, true)).toBe(true);
    expect(resolveContrast(true, true)).toBe(true);
  });
});

describe("resolveReduceMotion", () => {
  it("reduces motion by the app setting even while the system allows motion (#1387)", () => {
    expect(resolveReduceMotion(false, false)).toBe(false);
    expect(resolveReduceMotion(true, false)).toBe(true);
    expect(resolveReduceMotion(false, true)).toBe(true);
    expect(resolveReduceMotion(true, true)).toBe(true);
  });
});
