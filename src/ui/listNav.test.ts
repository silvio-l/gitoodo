import { describe, expect, it } from "vitest";
import { listStep } from "./listNav";

describe("listStep", () => {
  it("steps one row, clamped at the ends, and jumps to the ends", () => {
    expect(listStep("list.next", 0, 3)).toBe(1);
    expect(listStep("list.next", 2, 3)).toBe(2);
    expect(listStep("list.prev", 1, 3)).toBe(0);
    expect(listStep("list.prev", 0, 3)).toBe(0);
    expect(listStep("list.first", 2, 3)).toBe(0);
    expect(listStep("list.last", 0, 3)).toBe(2);
  });

  it("does not move in an empty list", () => {
    expect(listStep("list.next", 0, 0)).toBeNull();
  });
});
