import { describe, expect, it } from "vitest";
import type { LoadProgress } from "./loading";
import { loadLine } from "./loadLine";

const progress = (over: Partial<LoadProgress>): LoadProgress => ({
  complete: false,
  total: 33,
  loaded: 12,
  unknownAccounts: 0,
  fromEarlier: false,
  ...over,
});

describe("load line (#1421)", () => {
  it("counts the repositories with a percent rounded down", () => {
    expect(loadLine(progress({}))).toEqual({ done: 12, total: 33, percent: 36 });
    expect(loadLine(progress({ loaded: 32 }))?.percent).toBe(96);
    expect(loadLine(progress({ total: 3, loaded: 2 }))?.percent).toBe(66);
  });

  it("runs without a count while the total is not known", () => {
    expect(loadLine(progress({ total: null, loaded: 4 }))).toEqual({
      done: 4,
      total: null,
      percent: null,
    });
    expect(loadLine(progress({ total: 0, loaded: 0 }))?.total).toBeNull();
  });

  it("goes once everything is in, unless the list still waits for its own source", () => {
    expect(loadLine(progress({ complete: true, loaded: 33 }))).toBeNull();
    expect(loadLine(progress({ complete: true, loaded: 33 }), true)).toEqual({
      done: 0,
      total: null,
      percent: null,
    });
  });

  it("never counts past the total", () => {
    expect(loadLine(progress({ total: 5, loaded: 9 }))).toEqual({
      done: 5,
      total: 5,
      percent: 100,
    });
  });
});
