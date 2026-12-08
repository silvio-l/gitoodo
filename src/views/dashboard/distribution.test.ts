import { describe, expect, it } from "vitest";
import type { RepoWeight } from "../../core/api";
import type { ControlState, DispatcherStatusReply, MachinePlaces } from "../../core/types";
import { availableSlots, buildDistribution } from "./distribution";

function running(max_workers: number, places?: readonly MachinePlaces[]): DispatcherStatusReply {
  return {
    state: "running",
    status: {
      usage: {
        five_hour: null,
        seven_day: null,
        models: {},
        updated_at: null,
        stale: false,
        source: null,
      },
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers,
      queued: 0,
      ...(places === undefined ? {} : { places }),
    },
  };
}

const control = (max_workers: number): ControlState => ({
  paused: false,
  held: [],
  vetoed: [],
  max_workers,
});

describe("distribution view model (#2364)", () => {
  it("caps online unpaused machine places by max_workers and falls back to control when offline", () => {
    expect(
      availableSlots(
        running(8, [
          { name: "mac", online: true, running: 1, places: 6 },
          { name: "win", online: true, running: 0, places: 4 },
        ]),
        control(4),
      ),
    ).toEqual({ slots: 8, fromConfig: false });

    expect(
      availableSlots(
        running(8, [
          { name: "mac", online: true, running: 1, places: 3 },
          { name: "win", online: false, running: 0, places: 4 },
          { name: "lin", online: true, paused: true, running: 0, places: 4 },
        ]),
        control(8),
      ),
    ).toEqual({ slots: 3, fromConfig: false });

    expect(availableSlots(running(6), control(4))).toEqual({ slots: 6, fromConfig: false });
    expect(availableSlots({ state: "offline", status: null }, control(6))).toEqual({
      slots: 6,
      fromConfig: true,
    });
    expect(availableSlots(null, control(5))).toEqual({ slots: 5, fromConfig: true });
  });

  it("lists only active repositories in order with live weighted share preview", () => {
    const repos = [
      { key: "a/o/app", account: "a", fullName: "o/app", state: "active" as const },
      { key: "a/o/paused", account: "a", fullName: "o/paused", state: "paused" as const },
      { key: "a/o/lib", account: "a", fullName: "o/lib", state: "active" as const },
      { key: "a/o/obs", account: "a", fullName: "o/obs", state: "observed" as const },
      { key: "a/o/docs", account: "a", fullName: "o/docs", state: "active" as const },
    ];
    const weights = new Map<string, RepoWeight>([
      ["a/o/app", "high"],
      ["a/o/paused", "high"],
      ["a/o/docs", "low"],
    ]);

    const working = new Set(repos.map((r) => r.key));
    const rows = buildDistribution(repos, weights, 8, working);
    expect(rows.map((r) => [r.fullName, r.weight, r.share])).toEqual([
      ["o/app", "high", 4],
      ["o/lib", "normal", 2],
      ["o/docs", "low", 1],
    ]);

    expect(
      buildDistribution(repos, weights, 8, new Set(["a/o/lib"])).map((r) => [r.share, r.ratio]),
    ).toEqual([
      [0, 0],
      [8, 1],
      [0, 0],
    ]);

    // Switching o/docs from low to high immediately recalculates all active shares (4+2+4=10).
    const next = buildDistribution(
      repos,
      new Map<string, RepoWeight>([
        ["a/o/app", "high"],
        ["a/o/docs", "high"],
      ]),
      8,
      working,
    );
    expect(next.map((r) => [r.fullName, r.weight, r.share])).toEqual([
      ["o/app", "high", 3],
      ["o/lib", "normal", 1],
      ["o/docs", "high", 3],
    ]);
  });
});
