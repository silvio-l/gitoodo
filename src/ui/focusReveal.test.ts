import { describe, expect, it } from "vitest";
import { needsReveal } from "./focusReveal";

describe("needsReveal", () => {
  const box = { top: 50, bottom: 240 };

  it("leaves a control alone that shows whole", () => {
    expect(needsReveal({ top: 60, bottom: 100 }, box)).toBe(false);
  });

  it("reveals a control cut at either edge", () => {
    expect(needsReveal({ top: 213, bottom: 348 }, box)).toBe(true);
    expect(needsReveal({ top: 30, bottom: 80 }, box)).toBe(true);
  });

  it("ignores sub-pixel rounding", () => {
    expect(needsReveal({ top: 49.5, bottom: 240.5 }, box)).toBe(false);
  });
});
