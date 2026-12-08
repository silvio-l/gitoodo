// Layout of the hero's background flow (#748): pure geometry, unit-tested, used by hero.ts.
// Ideas enter on the left, pass the forge and the orchestrator, fan out to workers and converge on
// the merge on the right, echoing the system graphic below. Units are scene units on the ground
// plane (x to the right, z toward the viewer). On wide screens the hero copy covers about
// |x| < 6.5, so ideas and forge sit left of it and workers and merge right of it.

/** One station of the flow: a flat slab on the ground. */
export interface Station {
  readonly x: number;
  readonly z: number;
  /** Edge length of the slab. */
  readonly size: number;
  /** Draws a second, inner outline (forge and merge). */
  readonly double: boolean;
}

/** x positions where the role colours change (hero.ts blends between them). */
export const ROLE_STOPS = { idea: -11, forge: -8, brain: 0, done: 7 } as const;

const IDEAS: readonly Station[] = [
  { x: -13, z: -12, size: 0.7, double: false },
  { x: -12.5, z: -7, size: 0.7, double: false },
  { x: -11.5, z: -2, size: 0.7, double: false },
];
const FORGE: Station = { x: -8, z: -6.5, size: 1.2, double: true };
const BRAIN: Station = { x: 0, z: -8, size: 1.4, double: false };
const WORKERS: readonly Station[] = [
  { x: 7, z: -12, size: 0.8, double: false },
  { x: 7.5, z: -7.5, size: 0.8, double: false },
  { x: 8, z: -3, size: 0.8, double: false },
];
const MERGE: Station = { x: 12, z: -7, size: 1.3, double: true };

/** Every station; index order is stable (hero.ts keys the arrival pulses on it). */
export const STATIONS: readonly Station[] = [...IDEAS, FORGE, BRAIN, ...WORKERS, MERGE];

/** A route as a polyline with cumulative arc length, sampled by `at`. */
export interface Route {
  readonly xs: Float32Array;
  readonly zs: Float32Array;
  readonly len: Float32Array;
}

function catmull(p0: number, p1: number, p2: number, p3: number, t: number): number {
  const t2 = t * t;
  const t3 = t2 * t;
  return (
    0.5 *
    (2 * p1 +
      (-p0 + p2) * t +
      (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2 +
      (-p0 + 3 * p1 - 3 * p2 + p3) * t3)
  );
}

/** A smooth curve through `points` (Catmull-Rom), `steps` samples per segment. */
export function curve(points: readonly (readonly [number, number])[], steps: number): Route {
  const n = (points.length - 1) * steps + 1;
  const xs = new Float32Array(n);
  const zs = new Float32Array(n);
  const len = new Float32Array(n);
  const p = (i: number): readonly [number, number] =>
    points[Math.max(0, Math.min(points.length - 1, i))] ?? [0, 0];
  let k = 0;
  for (let s = 0; s < points.length - 1; s++) {
    const [a, b, c, d] = [p(s - 1), p(s), p(s + 1), p(s + 2)];
    for (let j = s === 0 ? 0 : 1; j <= steps; j++) {
      const t = j / steps;
      xs[k] = catmull(a[0], b[0], c[0], d[0], t);
      zs[k] = catmull(a[1], b[1], c[1], d[1], t);
      if (k > 0) {
        len[k] =
          (len[k - 1] ?? 0) +
          Math.hypot((xs[k] ?? 0) - (xs[k - 1] ?? 0), (zs[k] ?? 0) - (zs[k - 1] ?? 0));
      }
      k++;
    }
  }
  return { xs, zs, len };
}

/** The point at fraction `u` (0..1) of the route's length. */
export function at(route: Route, u: number): [number, number] {
  const n = route.len.length;
  const total = route.len[n - 1] ?? 0;
  const target = Math.max(0, Math.min(1, u)) * total;
  let lo = 0;
  let hi = n - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if ((route.len[mid] ?? 0) < target) lo = mid;
    else hi = mid;
  }
  const a = route.len[lo] ?? 0;
  const b = route.len[hi] ?? 0;
  const f = b > a ? (target - a) / (b - a) : 0;
  const x0 = route.xs[lo] ?? 0;
  const z0 = route.zs[lo] ?? 0;
  return [x0 + ((route.xs[hi] ?? 0) - x0) * f, z0 + ((route.zs[hi] ?? 0) - z0) * f];
}

/** Every idea to every worker: enter from the left edge, leave past the merge to the right. */
export function routes(steps = 18): Route[] {
  const out: Route[] = [];
  for (const idea of IDEAS) {
    for (const worker of WORKERS) {
      out.push(
        curve(
          [
            [-30, idea.z * 1.3 + 2],
            [idea.x, idea.z],
            [FORGE.x, FORGE.z],
            [BRAIN.x, BRAIN.z],
            [worker.x, worker.z],
            [MERGE.x, MERGE.z],
            [30, MERGE.z + 3],
          ],
          steps,
        ),
      );
    }
  }
  return out;
}
