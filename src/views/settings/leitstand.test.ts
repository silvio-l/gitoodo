import { describe, expect, it } from "vitest";
import type { Settings, StaleConfig, StatusMapping } from "../../core/types";
import {
  daysFor,
  labelsFor,
  overrideCount,
  parseDays,
  reposWithOverrides,
  setRepoDays,
  setStatusLabels,
  staleOf,
  withMapping,
} from "./leitstand";

const mapping: StatusMapping = { Waiting: "blocked", wip: "in_progress", Doing: "in_progress" };

describe("label mapping", () => {
  it("lists the labels of one status", () => {
    const cases: [StatusMapping | undefined, string[]][] = [
      [undefined, []],
      [mapping, ["wip", "Doing"]],
      [{ Waiting: "blocked" }, []],
    ];
    for (const [given, want] of cases) {
      expect(labelsFor(given, "in_progress")).toEqual(want);
    }
  });

  it("replaces the labels of a status and moves labels taken from another status", () => {
    const cases: [string, string[], StatusMapping][] = [
      ["replace", ["review"], { Waiting: "blocked", review: "in_progress" }],
      ["clear", [], { Waiting: "blocked" }],
      ["move", ["waiting"], { waiting: "in_progress" }],
      ["trim and skip blanks", [" busy ", " "], { Waiting: "blocked", busy: "in_progress" }],
    ];
    for (const [name, labels, want] of cases) {
      expect(setStatusLabels(mapping, "in_progress", labels), name).toEqual(want);
    }
    expect(setStatusLabels(undefined, "open", ["new"])).toEqual({ new: "open" });
  });

  it("keeps other accounts and drops an emptied mapping", () => {
    const settings = { status_mapping: { a1: mapping, a2: { x: "open" } } } as unknown as Settings;
    const cases: [StatusMapping, Record<string, StatusMapping>][] = [
      [{ y: "blocked" }, { a1: { y: "blocked" }, a2: { x: "open" } }],
      [{}, { a2: { x: "open" } }],
    ];
    for (const [next, want] of cases) {
      expect(withMapping(settings, "a1", next).status_mapping).toEqual(want);
    }
  });
});

describe("stale threshold", () => {
  const stale: StaleConfig = { days: 5, repos: { a1: { "o/app": 9 } } };

  it("parses typed days", () => {
    const cases: [string, number | null | "invalid"][] = [
      ["", null],
      ["  ", null],
      ["4", 4],
      [" 12 ", 12],
      ["365", 365],
      ["0", "invalid"],
      ["366", "invalid"],
      ["2.5", "invalid"],
      ["-1", "invalid"],
      ["abc", "invalid"],
    ];
    for (const [text, want] of cases) {
      expect(parseDays(text), JSON.stringify(text)).toEqual(want);
    }
  });

  it("defaults to three days for files without the key", () => {
    expect(staleOf({} as Settings)).toEqual({ days: 3, repos: {} });
    expect(staleOf({ stale } as unknown as Settings)).toBe(stale);
  });

  it("resolves the override first, then the global value", () => {
    const cases: [string, string, number][] = [
      ["a1", "o/app", 9],
      ["a1", "o/lib", 5],
      ["a2", "o/app", 5],
    ];
    for (const [account, repo, want] of cases) {
      expect(daysFor(stale, account, repo), `${account} ${repo}`).toBe(want);
    }
  });

  it("sets an override and resets it to the global value", () => {
    const cases: [string, string, string, number | null, StaleConfig["repos"]][] = [
      ["add", "a1", "o/lib", 2, { a1: { "o/app": 9, "o/lib": 2 } }],
      ["change", "a1", "o/app", 1, { a1: { "o/app": 1 } }],
      ["other account", "a2", "o/x", 7, { a1: { "o/app": 9 }, a2: { "o/x": 7 } }],
      ["reset drops the empty account", "a1", "o/app", null, {}],
      ["reset of a missing override", "a2", "o/x", null, { a1: { "o/app": 9 } }],
    ];
    for (const [name, account, repo, days, want] of cases) {
      const next = setRepoDays(stale, account, repo, days);
      expect(next.repos, name).toEqual(want);
      expect(next.days, name).toBe(5);
    }
  });

  it("counts overrides and lists overridden repos missing from the listing", () => {
    const two: StaleConfig = { days: 3, repos: { a1: { "o/z": 4, "o/a": 2 }, a2: { "o/b": 1 } } };
    expect(overrideCount(two)).toBe(3);
    expect(overrideCount({ days: 3, repos: {} })).toBe(0);
    expect(reposWithOverrides(["o/a", "o/c"], two, "a1")).toEqual(["o/a", "o/c", "o/z"]);
    expect(reposWithOverrides([], two, "a3")).toEqual([]);
  });
});
