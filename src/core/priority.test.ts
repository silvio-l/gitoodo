import { describe, expect, it } from "vitest";
import {
  DEFAULT_PRIORITY_NAMES,
  DEFAULT_PRIORITY_WEIGHTS,
  canStep,
  priorityOf,
  rescored,
  swapPriority,
} from "./priority";

const names = DEFAULT_PRIORITY_NAMES;

describe("an issue's dispatch priority", () => {
  it("counts the best priority label, and p2 without one", () => {
    expect(priorityOf(["bug", "priority:p3"], names)).toBe(3);
    expect(priorityOf(["priority:p3", "priority:p0"], names)).toBe(0);
    expect(priorityOf(["typ:feature"], names)).toBe(2);
    expect(priorityOf([], names)).toBe(2);
    // Legacy labels and renamed ones count the same.
    expect(priorityOf(["prio:1"], names)).toBe(1);
    expect(priorityOf(["Dringend"], ["Dringend", "Bald", "Normal", "Später"])).toBe(0);
  });

  it("counts a bug without a priority label as p1, like the dispatcher (#1635)", () => {
    expect(priorityOf(["bug"], names)).toBe(1);
    expect(priorityOf(["typ:bug"], names)).toBe(1);
    expect(priorityOf(["Kind/Bug"], names)).toBe(1);
    expect(priorityOf(["typ:aufgabe"], names)).toBe(2);
    expect(priorityOf(["debug"], names)).toBe(2);
  });

  it("cannot go above p0 or below p3", () => {
    expect(canStep(0, "up")).toBe(false);
    expect(canStep(0, "down")).toBe(true);
    expect(canStep(3, "down")).toBe(false);
    expect(swapPriority(["priority:p0"], "up", names)).toBeNull();
    expect(swapPriority(["priority:p3"], "down", names)).toBeNull();
  });

  it("swaps the label for the next one and keeps every other label", () => {
    expect(swapPriority(["bug", "priority:p2"], "up", names)).toEqual({
      from: 2,
      to: 1,
      labels: ["bug", "priority:p1"],
    });
    expect(swapPriority(["prio:1", "priority:p3"], "down", names)?.labels).toEqual(["priority:p2"]);
  });

  it("starts an issue without a label at the default, then moves one step", () => {
    expect(swapPriority(["typ:feature"], "up", names)).toEqual({
      from: 2,
      to: 1,
      labels: ["typ:feature", "priority:p1"],
    });
    expect(swapPriority(["bug"], "up", names)).toEqual({
      from: 1,
      to: 0,
      labels: ["bug", "priority:p0"],
    });
    expect(swapPriority([], "down", names)?.labels).toEqual(["priority:p3"]);
  });

  it("moves the score by the difference of the weights", () => {
    expect(rescored(150, 2, 1, DEFAULT_PRIORITY_WEIGHTS)).toBe(350);
    expect(rescored(350, 1, 3, DEFAULT_PRIORITY_WEIGHTS)).toBe(80);
  });
});
