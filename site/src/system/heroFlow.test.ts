import { describe, expect, it } from "vitest";

import { at, curve, ROLE_STOPS, routes, STATIONS } from "./heroFlow";

/** Smallest distance from a station's centre to any sample of the route. */
function closest(route: ReturnType<typeof curve>, x: number, z: number): number {
  let best = Infinity;
  for (let i = 0; i < route.xs.length; i++) {
    best = Math.min(best, Math.hypot((route.xs[i] ?? 0) - x, (route.zs[i] ?? 0) - z));
  }
  return best;
}

describe("hero flow", () => {
  it("runs every route from the left edge to the right edge", () => {
    for (const r of routes()) {
      expect(at(r, 0)[0]).toBeLessThan(-25);
      expect(at(r, 1)[0]).toBeGreaterThan(25);
    }
  });

  it("passes every route through an idea, the forge, the orchestrator, a worker and the merge", () => {
    const all = routes();
    expect(all).toHaveLength(9);
    const [forge, brain, merge] = [STATIONS[3], STATIONS[4], STATIONS[8]];
    for (const r of all) {
      for (const s of [forge, brain, merge]) {
        expect(closest(r, s?.x ?? 0, s?.z ?? 0)).toBeLessThan(0.01);
      }
    }
    // Each idea and each worker is on three routes.
    for (const s of [...STATIONS.slice(0, 3), ...STATIONS.slice(5, 8)]) {
      expect(all.filter((r) => closest(r, s.x, s.z) < 0.01)).toHaveLength(3);
    }
  });

  it("keeps ideas and forge left of the copy and workers and merge right of it", () => {
    for (const s of STATIONS.slice(0, 4)) expect(s.x).toBeLessThan(-6.5);
    for (const s of STATIONS.slice(5)) expect(s.x).toBeGreaterThan(6.5);
    expect(ROLE_STOPS.idea).toBeLessThan(ROLE_STOPS.forge);
    expect(ROLE_STOPS.forge).toBeLessThan(ROLE_STOPS.brain);
    expect(ROLE_STOPS.brain).toBeLessThan(ROLE_STOPS.done);
  });

  it("samples by arc length and clamps outside 0..1", () => {
    const line = curve(
      [
        [0, 0],
        [10, 0],
      ],
      10,
    );
    expect(at(line, 0.25)[0]).toBeCloseTo(2.5, 5);
    expect(at(line, -1)).toEqual([0, 0]);
    expect(at(line, 2)[0]).toBeCloseTo(10, 5);
  });
});
