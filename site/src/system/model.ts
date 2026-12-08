// Scene model of the landing page's system graphic (#748): nodes, paths and the token timeline.
// Pure data and functions, no DOM and no three.js, so the static SVG, the HTML label chips and the
// WebGL scene are built from one source and the timeline is unit-tested.
//
// Every stage mirrors the real pipeline (docs/orchestrator/spec.md §3, §6, §7; dispatcher.md;
// satellites.md) and the code that runs it (crates/cli/src/dispatcher.rs, crates/core/src/
// orchestration): the forge holds the issue; the triage (docs/orchestrator/triage.md, run in the
// classifier's poll before it reconciles) assesses a new issue once with the smallest model and labels
// priority and size where no person did; the classifier (the single status label writer) sets `ready`
// in the intake, the dispatcher takes ready issues by score (priority first) and starts a size S
// issue's worker on the smaller model, and places each on the least loaded
// host with a free slot (`place` in dispatch/host.rs: this machine or a remote machine over SSH). A
// worker only exists while it runs: the dispatcher starts it for one issue (lease, worktree, agent
// process) and it ends when it hands over the pull request or parks on a question (`gitoodo ask`,
// `needs-human`); its slot is free again and the next ready issue starts there. When every slot is
// taken, ready issues wait in the queue. Failing checks restart the worker on its host and branch
// (`restart_or_stall`, at most `max_restarts`, then `stalled`). A `stalled` issue goes at once to the
// resolver: an AI run of the orchestrator that takes the next free worker slot ahead of the queued
// ready issues, on any machine that can take the issue (the one it stalled on first; `resolver_place`
// in crates/cli/src/dispatcher_resolver.rs), works in the issue's worktree and branch, finds out why
// it got stuck and fixes it, and ends resolved (the issue is `ready` again and the next worker
// continues on its branch and pull request: checks, merge) or with a question to you. One attempt
// per stall, never a loop; the issue keeps `stalled` while the resolver runs. The answer goes to the issue, the
// classifier sets `ready` again and a new worker continues with the answer in its brief. The
// dispatcher waits for the checks and merges in the configured style, then removes the worktree.

/** Stations of the pipeline that get a label chip. */
export const STATIONS = [
  "idea",
  "forge",
  "triage",
  "classifier",
  "dispatcher",
  "local",
  "remote",
  "human",
  "pr",
  "checks",
  "resolver",
  "merge",
] as const;
export type StationId = (typeof STATIONS)[number];

export const WORKERS = ["local-1", "local-2", "remote-1", "remote-2"] as const;
type WorkerId = (typeof WORKERS)[number];
/** The slots on this machine: the ones the resolver runs in here (#41 stalled on this machine). */
export const LOCAL_SLOTS = ["local-1", "local-2"] as const;
type LocalSlot = (typeof LOCAL_SLOTS)[number];

export type NodeId = StationId | WorkerId;

/**
 * Role groups (DESIGN.md, "System graphic roles"): one hue per group, so what belongs together reads
 * as one at a glance. `owner`: you, from outside the pipeline (the idea and the Gitoodo app);
 * `forge`: what lives on the forge (issues, pull request, checks, merge); `brain`: the orchestrator's
 * decisions (triage, classifier, dispatcher and resolver); `workers`: the machines and the agents on
 * them.
 */
export type Group = "owner" | "forge" | "brain" | "workers";

export const GROUPS: Readonly<Record<NodeId, Group>> = {
  idea: "owner",
  human: "owner",
  forge: "forge",
  pr: "forge",
  checks: "forge",
  merge: "forge",
  triage: "brain",
  classifier: "brain",
  dispatcher: "brain",
  resolver: "brain",
  local: "workers",
  remote: "workers",
  "local-1": "workers",
  "local-2": "workers",
  "remote-1": "workers",
  "remote-2": "workers",
};

/**
 * How a node is drawn: a station slab, a host base plate, a worker slab on it, the Gitoodo app's
 * card (id `human`: where ideas become issues and questions reach you).
 */
type NodeKind = "station" | "host" | "worker" | "card";

export interface SceneNode {
  readonly id: NodeId;
  readonly kind: NodeKind;
  /** Centre on the ground plane (x to the right, z toward the viewer), in scene units. */
  readonly x: number;
  readonly z: number;
  /** Footprint along x and z, and height. */
  readonly w: number;
  readonly d: number;
  readonly h: number;
  /** Height the node stands on (workers stand on their host plate). */
  readonly base: number;
}

export type Vec2 = readonly [number, number];
export type Vec3 = readonly [number, number, number];

export interface Edge {
  readonly id: EdgeId;
  readonly from: NodeId;
  readonly to: NodeId;
  /** Polyline on the lane plane from the centre of `from` to the centre of `to`. */
  readonly points: readonly Vec2[];
}

export type EdgeId =
  | "intake"
  | "assess"
  | "recheck"
  | "queue"
  | `assign-${WorkerId}`
  | `deliver-${WorkerId}`
  | `rework-${WorkerId}`
  | "checks"
  | "merge"
  | "ask"
  | "answer"
  | "idea"
  | "direct"
  | "stall"
  | `solve-${LocalSlot}`;

/**
 * Dashed lanes: the idea's way in, the question out to the app and the answer (or a new issue) back
 * to the forge, and a stalled issue's way from the checks to the resolver. Each carries an arrowhead
 * at its end, so the direction reads without motion.
 */
export const DASHED: readonly EdgeId[] = ["idea", "direct", "ask", "answer", "stall"];
/** The quieter of the two ways in: an issue opened directly in the forge. */
export const FAINT: readonly EdgeId[] = ["direct"];
/**
 * Ways a token travels that are not drawn: a restart runs back from the checks to the worker's slot
 * on the lanes that already lead there (pull request and delivery lane), and an answered issue runs
 * from the forge past the triage (which assesses an issue only once) to the classifier on the intake
 * lanes, so neither needs a lane of its own.
 */
export const UNDRAWN: readonly EdgeId[] = ["recheck", ...WORKERS.map((w): EdgeId => `rework-${w}`)];

export type LayoutId = "wide" | "tall";

export interface View {
  /** Azimuth around the vertical axis and elevation above the ground, in degrees. */
  readonly azimuth: number;
  readonly elevation: number;
}

export interface Layout {
  readonly id: LayoutId;
  readonly nodes: readonly SceneNode[];
  readonly edges: readonly Edge[];
  readonly view: View;
  /** The tall layout mirrored for right-to-left pages: the flow's chips on the right. */
  readonly mirrored?: boolean;
}

/** Height of the lanes the paths and travelling tokens run on. */
export const LANE = 0.13;
/** How far a dwelling token floats above the top of its node. */
const HOVER = 0.16;
/** Length of one loop of the animation in seconds; every token repeats with this period. */
export const LOOP = 52;

const STATION_H = 0.26;
const HOST_H = 0.1;
const WORKER_H = 0.22;

function station(id: StationId, x: number, z: number, size = 1.3): SceneNode {
  return { id, kind: "station", x, z, w: size, d: size, h: STATION_H, base: 0 };
}

function host(id: "local" | "remote", x: number, z: number, w: number, d: number): SceneNode {
  return { id, kind: "host", x, z, w, d, h: HOST_H, base: 0 };
}

function worker(id: WorkerId, x: number, z: number, w: number, d: number): SceneNode {
  return { id, kind: "worker", x, z, w, d, h: WORKER_H, base: HOST_H };
}

/**
 * Wide layout (from 768px): the issue enters at the forge on the left, passes the triage, the
 * classifier and the dispatcher and leaves merged on the right; the two hosts sit in the middle, this machine in front, the remote machine behind it. In
 * front of the forge sit the idea and the Gitoodo card: the idea goes through the app into the
 * forge (or, fainter, straight into the forge), and the question comes back to the app along the
 * front lane, so the answer visibly flows on to the forge. The resolver sits in front of the pull
 * request and the checks: a stalled issue comes down from the checks to it, and its run goes on to
 * this machine along the lane its workers deliver on.
 */
function wide(): Layout {
  const ROW = 3.2;
  const RESOLVER_X = 13.35;
  const nodes: SceneNode[] = [
    station("forge", 0, 0, 1.5),
    station("triage", 2.3, 0),
    station("classifier", 4.6, 0),
    station("dispatcher", 6.9, 0),
    host("remote", 9.6, -1.45, 2.3, 1.5),
    worker("remote-1", 9.1, -1.45, 0.85, 1.0),
    worker("remote-2", 10.1, -1.45, 0.85, 1.0),
    host("local", 9.6, 1.45, 2.3, 1.5),
    worker("local-1", 9.1, 1.45, 0.85, 1.0),
    worker("local-2", 10.1, 1.45, 0.85, 1.0),
    station("pr", 12.3, 0),
    station("checks", 14.4, 0),
    station("resolver", RESOLVER_X, 1.45, 1.0),
    station("merge", 16.5, 0),
    station("idea", -2.5, ROW, 0.9),
    { id: "human", kind: "card", x: 0, z: ROW, w: 1.6, d: 0.95, h: 0.14, base: 0 },
  ];
  const fan = 8.2; // x where the dispatcher's lanes split toward the workers
  const join = 11.2; // x where the workers' lanes join toward the pull request
  const assign = (w: WorkerId, x: number, z: number): Edge => ({
    id: `assign-${w}`,
    from: "dispatcher",
    to: w,
    points: [
      [6.9, 0],
      [fan, 0],
      [fan, z],
      [x, z],
    ],
  });
  const deliver = (w: WorkerId, x: number, z: number): Edge => ({
    id: `deliver-${w}`,
    from: w,
    to: "pr",
    points: [
      [x, z],
      [join, z],
      [join, 0],
      [12.3, 0],
    ],
  });
  const solve = (w: LocalSlot, x: number): Edge => ({
    id: `solve-${w}`,
    from: "resolver",
    to: w,
    points: [
      [RESOLVER_X, 1.45],
      [x, 1.45],
    ],
  });
  const rework = (w: WorkerId, x: number, z: number): Edge => ({
    id: `rework-${w}`,
    from: "checks",
    to: w,
    points: [
      [14.4, 0],
      [12.3, 0],
      [join, 0],
      [join, z],
      [x, z],
    ],
  });
  const edges: Edge[] = [
    {
      id: "intake",
      from: "forge",
      to: "triage",
      points: [
        [0, 0],
        [2.3, 0],
      ],
    },
    {
      id: "assess",
      from: "triage",
      to: "classifier",
      points: [
        [2.3, 0],
        [4.6, 0],
      ],
    },
    {
      id: "recheck",
      from: "forge",
      to: "classifier",
      points: [
        [0, 0],
        [4.6, 0],
      ],
    },
    {
      id: "queue",
      from: "classifier",
      to: "dispatcher",
      points: [
        [4.6, 0],
        [6.9, 0],
      ],
    },
    assign("remote-1", 9.1, -1.45),
    assign("remote-2", 10.1, -1.45),
    assign("local-1", 9.1, 1.45),
    assign("local-2", 10.1, 1.45),
    deliver("remote-1", 9.1, -1.45),
    deliver("remote-2", 10.1, -1.45),
    deliver("local-1", 9.1, 1.45),
    deliver("local-2", 10.1, 1.45),
    rework("remote-1", 9.1, -1.45),
    rework("remote-2", 10.1, -1.45),
    rework("local-1", 9.1, 1.45),
    rework("local-2", 10.1, 1.45),
    {
      id: "checks",
      from: "pr",
      to: "checks",
      points: [
        [12.3, 0],
        [14.4, 0],
      ],
    },
    {
      id: "stall",
      from: "checks",
      to: "resolver",
      points: [
        [14.4, 0],
        [14.4, 1.45],
        [RESOLVER_X, 1.45],
      ],
    },
    solve("local-1", 9.1),
    solve("local-2", 10.1),
    {
      id: "merge",
      from: "checks",
      to: "merge",
      points: [
        [14.4, 0],
        [16.5, 0],
      ],
    },
    {
      id: "ask",
      from: "local-2",
      to: "human",
      points: [
        [10.1, 1.45],
        [10.1, ROW],
        [0, ROW],
      ],
    },
    {
      id: "answer",
      from: "human",
      to: "forge",
      points: [
        [0, ROW],
        [0, 0],
      ],
    },
    {
      id: "idea",
      from: "idea",
      to: "human",
      points: [
        [-2.5, ROW],
        [0, ROW],
      ],
    },
    {
      id: "direct",
      from: "idea",
      to: "forge",
      points: [
        [-2.5, ROW],
        [-2.5, 0],
        [0, 0],
      ],
    },
  ];
  return { id: "wide", nodes, edges, view: { azimuth: -20, elevation: 42 } };
}

/**
 * Tall layout (below 768px): the same graph turned so the issue flows down the screen (forge,
 * triage, classifier, dispatcher). The idea sits above the forge, the Gitoodo card beside it at the top of the right-hand return lane. The
 * local host sits lower than the remote one, so the chips below them never meet; the resolver stands
 * beside the pull request and the checks, under this machine, and its run goes straight up into it.
 * Every station's chip but the resolver's sits left of its node; the resolver's sits right of it, clear
 * of the lanes, below the return lane's end.
 */
function tall(): Layout {
  const LOCAL = 2.0;
  const PR = 6.6;
  const CHECKS = 8.6;
  const MERGE = 10.6;
  const FORGE = -8.5;
  const TRIAGE = -6.5;
  const TOP = -10.7;
  const APP = 2.3;
  const RESOLVER = 7.6;
  const nodes: SceneNode[] = [
    station("forge", 0, FORGE, 1.5),
    station("triage", 0, TRIAGE),
    station("classifier", 0, -4.5),
    station("dispatcher", 0, -2.3),
    host("remote", -1.5, 0.6, 1.7, 2.4),
    worker("remote-1", -1.5, 0.05, 1.05, 0.85),
    worker("remote-2", -1.5, 1.15, 1.05, 0.85),
    host("local", 1.5, LOCAL, 1.7, 2.4),
    worker("local-1", 1.5, LOCAL - 0.55, 1.05, 0.85),
    worker("local-2", 1.5, LOCAL + 0.55, 1.05, 0.85),
    station("pr", 0, PR),
    station("checks", 0, CHECKS),
    station("resolver", 1.5, RESOLVER, 1.0),
    station("merge", 0, MERGE),
    station("idea", 0, TOP, 0.9),
    { id: "human", kind: "card", x: APP, z: TOP, w: 1.0, d: 1.5, h: 0.14, base: 0 },
  ];
  const fan = -1.0;
  const join = 4.5;
  const assign = (w: WorkerId, x: number, z: number): Edge => ({
    id: `assign-${w}`,
    from: "dispatcher",
    to: w,
    points: [
      [0, -2.3],
      [0, fan],
      [x, fan],
      [x, z],
    ],
  });
  const deliver = (w: WorkerId, x: number, z: number): Edge => ({
    id: `deliver-${w}`,
    from: w,
    to: "pr",
    points: [
      [x, z],
      [x, join],
      [0, join],
      [0, PR],
    ],
  });
  const solve = (w: LocalSlot, z: number): Edge => ({
    id: `solve-${w}`,
    from: "resolver",
    to: w,
    points: [
      [1.5, RESOLVER],
      [1.5, z],
    ],
  });
  const rework = (w: WorkerId, x: number, z: number): Edge => ({
    id: `rework-${w}`,
    from: "checks",
    to: w,
    points: [
      [0, CHECKS],
      [0, PR],
      [0, join],
      [x, join],
      [x, z],
    ],
  });
  const edges: Edge[] = [
    {
      id: "intake",
      from: "forge",
      to: "triage",
      points: [
        [0, FORGE],
        [0, TRIAGE],
      ],
    },
    {
      id: "assess",
      from: "triage",
      to: "classifier",
      points: [
        [0, TRIAGE],
        [0, -4.5],
      ],
    },
    {
      id: "recheck",
      from: "forge",
      to: "classifier",
      points: [
        [0, FORGE],
        [0, -4.5],
      ],
    },
    {
      id: "queue",
      from: "classifier",
      to: "dispatcher",
      points: [
        [0, -4.5],
        [0, -2.3],
      ],
    },
    assign("remote-1", -1.5, 0.05),
    assign("remote-2", -1.5, 1.15),
    assign("local-1", 1.5, LOCAL - 0.55),
    assign("local-2", 1.5, LOCAL + 0.55),
    deliver("remote-1", -1.5, 0.05),
    deliver("remote-2", -1.5, 1.15),
    deliver("local-1", 1.5, LOCAL - 0.55),
    deliver("local-2", 1.5, LOCAL + 0.55),
    rework("remote-1", -1.5, 0.05),
    rework("remote-2", -1.5, 1.15),
    rework("local-1", 1.5, LOCAL - 0.55),
    rework("local-2", 1.5, LOCAL + 0.55),
    {
      id: "checks",
      from: "pr",
      to: "checks",
      points: [
        [0, PR],
        [0, CHECKS],
      ],
    },
    {
      id: "stall",
      from: "checks",
      to: "resolver",
      points: [
        [0, CHECKS],
        [1.5, CHECKS],
        [1.5, RESOLVER],
      ],
    },
    solve("local-1", LOCAL - 0.55),
    solve("local-2", LOCAL + 0.55),
    {
      id: "merge",
      from: "checks",
      to: "merge",
      points: [
        [0, CHECKS],
        [0, MERGE],
      ],
    },
    {
      id: "ask",
      from: "local-2",
      to: "human",
      points: [
        [1.5, LOCAL + 0.55],
        [3.3, LOCAL + 0.55],
        [3.3, TOP],
        [APP, TOP],
      ],
    },
    {
      id: "answer",
      from: "human",
      to: "forge",
      points: [
        [APP, TOP],
        [APP, FORGE],
        [0, FORGE],
      ],
    },
    {
      id: "idea",
      from: "idea",
      to: "human",
      points: [
        [0, TOP],
        [APP, TOP],
      ],
    },
    {
      id: "direct",
      from: "idea",
      to: "forge",
      points: [
        [0, TOP],
        [0, FORGE],
      ],
    },
  ];
  return { id: "tall", nodes, edges, view: { azimuth: 16, elevation: 36 } };
}

export const LAYOUTS: Readonly<Record<LayoutId, Layout>> = { wide: wide(), tall: tall() };

/** A layout's mirror image (x and the azimuth negated), so the screen picture flips exactly. */
function mirror(layout: Layout): Layout {
  return {
    ...layout,
    nodes: layout.nodes.map((n) => ({ ...n, x: -n.x })),
    edges: layout.edges.map((e) => ({ ...e, points: e.points.map(([x, z]): Vec2 => [-x, z]) })),
    view: { ...layout.view, azimuth: -layout.view.azimuth },
    mirrored: true,
  };
}

const TALL_RTL = mirror(LAYOUTS.tall);

/**
 * The layout for a page direction. Right-to-left pages get the tall layout mirrored: the question
 * branch on the left and the chips on the right, so the phone's floating contact button (bottom
 * left there) never covers a label. The wide layout keeps the flow left to right everywhere.
 */
export function layoutFor(id: LayoutId, rtl: boolean): Layout {
  return id === "tall" && rtl ? TALL_RTL : LAYOUTS[id];
}

/** Media query that selects the wide layout; below it the tall one is used. */
export const WIDE_QUERY = "(min-width: 768px)";

export function node(layout: Layout, id: NodeId): SceneNode {
  const found = layout.nodes.find((n) => n.id === id);
  if (found === undefined) throw new Error(`unknown node ${id}`);
  return found;
}

export function edge(layout: Layout, id: EdgeId): Edge {
  const found = layout.edges.find((e) => e.id === id);
  if (found === undefined) throw new Error(`unknown edge ${id}`);
  return found;
}

/** Length of a polyline. */
function length(points: readonly Vec2[]): number {
  let total = 0;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (a === undefined || b === undefined) continue;
    total += Math.hypot(b[0] - a[0], b[1] - a[1]);
  }
  return total;
}

/** The point at distance `s` along a polyline (clamped to its ends). */
function along(points: readonly Vec2[], s: number): Vec2 {
  const first = points[0] ?? [0, 0];
  if (s <= 0) return first;
  let left = s;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (a === undefined || b === undefined) continue;
    const seg = Math.hypot(b[0] - a[0], b[1] - a[1]);
    if (left <= seg && seg > 0) {
      const f = left / seg;
      return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
    }
    left -= seg;
  }
  return points[points.length - 1] ?? first;
}

// ---------------------------------------------------------------------------------------------
// Token timeline

/**
 * Colour role of a token: teal while handled, magenta only while it waits on a human, ink while its
 * checks have failed and its worker restarts, and on its way to the resolver once it is stalled (the
 * board shows failing checks in ink, too). The resolver's handling is teal again.
 */
export type Tone = "teal" | "waiting" | "failed";

/**
 * What the status line under the graphic says about an issue (localised in copy.ts). The words are
 * the product's labels: `ready`, `in-progress`, `needs-human`.
 */
export type StateId =
  | "idea"
  | "filed"
  | "opened"
  | "triage"
  | "triaged-s"
  | "triaged-m"
  | "ready"
  | "queued"
  | "full"
  | "assigned"
  | "spawned"
  | "small"
  | "working"
  | "asked"
  | "parked"
  | "waiting"
  | "answered"
  | "pr"
  | "checks"
  | "failed"
  | "restart"
  | "stalled"
  | "resolver"
  | "solving"
  | "resolved"
  | "resumed"
  | "merged";

/**
 * The status label an issue carries on the forge, as the classifier writes it (labels.tsv,
 * catalog.rs): `ready` from the intake or after an answer, `in-progress` when the dispatcher's
 * `next` reserves it for a worker, `needs-human` when a worker asks, `stalled` when its restarts run
 * out (kept while the resolver runs; resolved, it is `ready` again and the dispatcher hands it to
 * the next worker, `in-progress`). It keeps `in-progress` while
 * the dispatcher waits for the checks and merges (`in-review` is only written by `done` after the
 * merge or for a forge or manual merge, `finish` in dispatcher.rs), and a merged issue is closed.
 */
export type IssueLabel = "ready" | "in-progress" | "needs-human" | "stalled";

/** The label an issue carries in each state; `null` before the intake and once it is merged. */
export const LABELS: Readonly<Record<StateId, IssueLabel | null>> = {
  idea: null,
  filed: null,
  opened: null,
  triage: null,
  "triaged-s": null,
  "triaged-m": null,
  ready: "ready",
  queued: "ready",
  full: "ready",
  assigned: "in-progress",
  spawned: "in-progress",
  small: "in-progress",
  working: "in-progress",
  asked: "needs-human",
  parked: "needs-human",
  waiting: "needs-human",
  answered: "needs-human",
  pr: "in-progress",
  checks: "in-progress",
  failed: "in-progress",
  restart: "in-progress",
  stalled: "stalled",
  resolver: "stalled",
  solving: "stalled",
  resolved: "ready",
  resumed: "in-progress",
  merged: null,
};

type Leg =
  | {
      readonly kind: "dwell";
      readonly at: NodeId;
      readonly seconds: number;
      readonly state: StateId;
      readonly tone?: Tone;
    }
  | {
      readonly kind: "move";
      readonly edge: EdgeId;
      readonly seconds: number;
      readonly state: StateId;
      readonly tone?: Tone;
    };

export interface Token {
  readonly id: string;
  /** Issue number shown in the status line and on the issue's label tag. */
  readonly issue: number;
  /** The token whose state the status line follows while nothing else needs saying. */
  readonly main: boolean;
  /** Start within the loop, in seconds. */
  readonly offset: number;
  readonly legs: readonly Leg[];
}

const dwell = (at: NodeId, seconds: number, state: StateId, tone?: Tone): Leg =>
  tone === undefined
    ? { kind: "dwell", at, seconds, state }
    : { kind: "dwell", at, seconds, state, tone };
const move = (e: EdgeId, seconds: number, state: StateId, tone?: Tone): Leg =>
  tone === undefined
    ? { kind: "move", edge: e, seconds, state }
    : { kind: "move", edge: e, seconds, state, tone };

/** How long the classifier's decision stays in view above its tile. */
const DECIDE = 1.6;

/**
 * From the forge through the triage (one call to the smallest model: priority, size, readiness,
 * duplicates; it labels what no person set) and the classifier's decision into the dispatcher's
 * queue. `verdict` is what the triage found: priority P1 and size S, or P2 and M.
 */
function intake(verdict: "triaged-s" | "triaged-m" = "triaged-m"): Leg[] {
  return [
    dwell("forge", 1.0, "opened"),
    move("intake", 1.2, "opened"),
    dwell("triage", 0.6, "triage"),
    dwell("triage", 1.0, verdict),
    move("assess", 1.2, verdict),
    dwell("classifier", DECIDE, "ready"),
    move("queue", 1.4, "ready"),
  ];
}

/**
 * The issue waits at the dispatcher (`queued` by priority and age, or `full` while every slot is
 * taken), then the dispatcher's `next` reserves it (`in-progress`) and starts a worker in `w`'s slot:
 * lease, worktree and agent (the smaller model for a size S issue, `small`); then the agent works.
 */
function dispatch(
  w: WorkerId,
  work: number,
  wait = 0.4,
  state: StateId = "queued",
  spawned: StateId = "spawned",
): Leg[] {
  return [
    dwell("dispatcher", wait, state),
    dwell("dispatcher", 0.6, "assigned"),
    move(`assign-${w}`, 1.6, "assigned"),
    dwell(w, 1.0, spawned),
    dwell(w, work - 0.2, "working"),
  ];
}

/** The worker hands over its pull request and ends; the checks start. */
function review(w: WorkerId): Leg[] {
  return [move(`deliver-${w}`, 1.6, "pr"), dwell("pr", 0.8, "pr"), move("checks", 1.2, "checks")];
}

/** The worker hands over its pull request and ends; the dispatcher waits for the checks, merges. */
function merge(w: WorkerId): Leg[] {
  return [
    move(`deliver-${w}`, 1.6, "pr"),
    dwell("pr", 0.8, "pr"),
    move("checks", 1.2, "checks"),
    dwell("checks", 1.6, "checks"),
    move("merge", 1.2, "merged"),
    dwell("merge", 1.4, "merged"),
  ];
}

/**
 * The issues of one loop (52 s). Four slots, two per machine (`host_capacity`: one worker per
 * `cores_per_worker` cores). The dispatcher fills them in the order `place` picks: the least loaded
 * host first, this machine on a tie, so #43 starts on this machine, #42 on the remote one, #44 and
 * #46 take the second slots. #42 is the issue the status line follows: it starts the loop as an idea
 * that the Gitoodo app files in the forge. #41 is the stuck one: its checks fail, the dispatcher
 * restarts its worker on the same host and branch, they fail again and its restarts are used up, so
 * it is `stalled` and goes to the resolver. Both slots on this machine are taken, so the resolver waits
 * for one, and #45 waits in the queue because every slot is taken. When #44 asks its question, that
 * worker parks and ends: the resolver takes the freed slot first, #45 the next one. The resolver
 * resolves #41, which is `ready` again; the next worker continues on its branch (the dispatcher
 * prefers the machine that has its worktree) and updates its pull request, then checks and merge. #44's answer makes it
 * `ready` again; a new worker continues it on this machine (now the least loaded host, so its
 * worktree is reused).
 */
export const TOKENS: readonly Token[] = [
  {
    id: "t42",
    issue: 42,
    main: true,
    offset: 0,
    legs: [
      dwell("idea", 1.0, "idea"),
      move("idea", 1.4, "idea"),
      dwell("human", 1.0, "filed"),
      move("answer", 1.4, "opened"),
      dwell("forge", 0.6, "opened"),
      ...intake("triaged-s").slice(1),
      ...dispatch("remote-1", 9.2, 0.4, "queued", "small"),
      ...merge("remote-1"),
    ],
  },
  {
    id: "t43",
    issue: 43,
    main: false,
    offset: 1.4,
    legs: [...intake(), ...dispatch("local-1", 7.8), ...merge("local-1")],
  },
  {
    id: "t44",
    issue: 44,
    main: false,
    offset: 6.0,
    legs: [
      ...intake(),
      ...dispatch("local-2", 1.6),
      dwell("local-2", 0.8, "asked", "waiting"),
      move("ask", 2.6, "parked", "waiting"),
      dwell("human", 2.4, "waiting", "waiting"),
      move("answer", 2.0, "answered"),
      dwell("forge", 0.6, "answered"),
      // The triage has assessed #44 already: the answered issue passes it on to the classifier.
      move("recheck", 2.0, "answered"),
      dwell("classifier", DECIDE, "ready"),
      move("queue", 1.4, "ready"),
      ...dispatch("local-1", 4.5),
      ...merge("local-1"),
    ],
  },
  {
    id: "t46",
    issue: 46,
    main: false,
    offset: 8.2,
    legs: [...intake(), ...dispatch("remote-2", 3.0), ...merge("remote-2")],
  },
  {
    id: "t45",
    issue: 45,
    main: false,
    offset: 10.4,
    legs: [...intake(), ...dispatch("local-1", 6.5, 2.8, "full"), ...merge("local-1")],
  },
  {
    id: "t41",
    issue: 41,
    main: false,
    offset: 36.6,
    legs: [
      ...intake(),
      ...dispatch("local-1", 3.0),
      ...review("local-1"),
      dwell("checks", 1.8, "failed", "failed"),
      move("rework-local-1", 2.0, "restart", "failed"),
      dwell("local-1", 0.8, "restart"),
      dwell("local-1", 2.0, "working"),
      ...review("local-1"),
      // The restarts are used up: `stalled`, and the dispatcher hands it to the resolver at once.
      dwell("checks", 1.8, "stalled", "failed"),
      move("stall", 1.2, "stalled", "failed"),
      // Both slots on this machine are taken: the resolver waits for the next one, ahead of the queue.
      dwell("resolver", 4.6, "resolver"),
      move("solve-local-2", 1.6, "solving"),
      dwell("local-2", 5.9, "solving"),
      dwell("local-2", 0.8, "resolved"),
      // Resolved: `ready` again; the next worker continues on its branch and updates the pull
      // request, then the checks and the merge.
      move("deliver-local-2", 1.6, "resumed"),
      dwell("pr", 0.8, "resumed"),
      move("checks", 1.2, "checks"),
      dwell("checks", 1.6, "checks"),
      move("merge", 1.2, "merged"),
      dwell("merge", 1.4, "merged"),
    ],
  },
];

/** Total running time of a token's legs. */
export function duration(token: Token): number {
  return token.legs.reduce((sum, leg) => sum + leg.seconds, 0);
}

export interface TokenFrame {
  readonly visible: boolean;
  /** Position in scene units (x, height, z). */
  readonly position: Vec3;
  /** 0..1, fades in at the forge and out at the merge. */
  readonly opacity: number;
  readonly tone: Tone;
  readonly state: StateId;
  /** The status label the issue carries now (see LABELS). */
  readonly label: IssueLabel | null;
  /**
   * While the classifier decides (its dwell), 0..1 through the decision; the label it replaces
   * (`needs-human` after an answer) shows for the first part. Null elsewhere.
   */
  readonly decision: { readonly progress: number; readonly from: IssueLabel | null } | null;
  /** The node the token dwells at, if any. */
  readonly at: NodeId | null;
  /** The edge it travels, and how far along it (0..1). */
  readonly edge: EdgeId | null;
  readonly progress: number;
  /** Seconds into the current leg and the leg's length (for node progress rings). */
  readonly legTime: number;
  readonly legSeconds: number;
}

const FADE = 0.5;

function smooth(t: number): number {
  const c = Math.min(1, Math.max(0, t));
  return c * c * (3 - 2 * c);
}

/** Top height of a node, where a dwelling token floats. */
function top(n: SceneNode): number {
  return n.base + n.h + HOVER;
}

/**
 * Height of a travelling token at (x, z): on the lane, rising smoothly onto a node it enters, so
 * a token never vanishes into a slab.
 */
function heightAt(layout: Layout, x: number, z: number): number {
  let y = LANE;
  for (const n of layout.nodes) {
    if (n.kind === "host") continue;
    // Signed distance outside the footprint (negative inside).
    const dx = Math.abs(x - n.x) - n.w / 2;
    const dz = Math.abs(z - n.z) - n.d / 2;
    const outside = Math.max(dx, dz);
    const rise = smooth((0.35 - outside) / 0.5);
    y = Math.max(y, LANE + (top(n) - LANE) * rise);
  }
  return y;
}

/** The token's time into its own run at loop time `t`. */
function localTime(token: Token, t: number): number {
  return (((t - token.offset) % LOOP) + LOOP) % LOOP;
}

/** Where a token is and what it shows at loop time `t` (seconds, any value; wraps by LOOP). */
export function tokenAt(layout: Layout, token: Token, t: number): TokenFrame {
  const total = duration(token);
  const local = localTime(token, t);
  const hidden: TokenFrame = {
    visible: false,
    position: [0, 0, 0],
    opacity: 0,
    tone: "teal",
    state: "opened",
    label: null,
    decision: null,
    at: null,
    edge: null,
    progress: 0,
    legTime: 0,
    legSeconds: 0,
  };
  if (local >= total) return hidden;
  const opacity = Math.min(smooth(local / FADE), smooth((total - local) / FADE));
  let start = 0;
  let before: IssueLabel | null = null;
  for (const leg of token.legs) {
    if (local < start + leg.seconds) {
      const into = local - start;
      const tone = leg.tone ?? "teal";
      const label = LABELS[leg.state];
      if (leg.kind === "dwell") {
        const n = node(layout, leg.at);
        return {
          visible: true,
          position: [n.x, top(n), n.z],
          opacity,
          tone,
          state: leg.state,
          label,
          decision:
            leg.at === "classifier" || (leg.at === "dispatcher" && before !== label)
              ? { progress: into / leg.seconds, from: before === label ? null : before }
              : null,
          at: leg.at,
          edge: null,
          progress: 0,
          legTime: into,
          legSeconds: leg.seconds,
        };
      }
      const e = edge(layout, leg.edge);
      const f = smoothMove(into / leg.seconds);
      const [x, z] = along(e.points, f * length(e.points));
      return {
        visible: true,
        position: [x, heightAt(layout, x, z), z],
        opacity,
        tone,
        state: leg.state,
        label,
        decision: null,
        at: null,
        edge: leg.edge,
        progress: f,
        legTime: into,
        legSeconds: leg.seconds,
      };
    }
    before = LABELS[leg.state];
    start += leg.seconds;
  }
  return hidden;
}

/** Ease of a move: gentle start and stop, nearly constant speed in between. */
function smoothMove(t: number): number {
  const c = Math.min(1, Math.max(0, t));
  // Blend of linear and smoothstep: calm, never a game-like snap.
  return 0.35 * c + 0.65 * smooth(c);
}

/** Nodes that hold a token at time `t`, with the tone of the token (waiting wins, then failed). */
export function activeNodes(layout: Layout, t: number): Map<NodeId, Tone> {
  const rank: Record<Tone, number> = { teal: 0, failed: 1, waiting: 2 };
  const active = new Map<NodeId, Tone>();
  for (const token of TOKENS) {
    const f = tokenAt(layout, token, t);
    if (!f.visible || f.at === null) continue;
    const had = active.get(f.at);
    if (had === undefined || rank[f.tone] > rank[had]) active.set(f.at, f.tone);
  }
  return active;
}

// ---------------------------------------------------------------------------------------------
// Worker slots: a worker exists only while it runs

/** Worker slots per machine: `host_capacity` gives one per `cores_per_worker` (2) cores. */
export const SLOTS_PER_HOST = 2;

/** Seconds a worker tile takes to rise when it starts and to sink when it ends. */
const RISE = 0.6;

/** A slot's worker at one moment. */
export interface Worker {
  /** The issue it works on. */
  readonly issue: number;
  /** 0 gone .. 1 fully there: rises at the end of the assignment, sinks as the token leaves. */
  readonly presence: number;
  /** Started again after failing checks. */
  readonly restarted: boolean;
  /** The resolver's run, not a worker's: the tile carries the resolver's icon and hue. */
  readonly resolver: boolean;
}

/** One stay of a worker in a slot: from the assignment (or restart) to the end of its teardown. */
export interface Stay {
  readonly token: string;
  readonly issue: number;
  readonly slot: WorkerId;
  /** Loop-relative start (the dispatcher starts it) and the moment it is gone, in seconds. */
  readonly from: number;
  readonly until: number;
  readonly restart: boolean;
  /** The resolver's run for a stalled issue (always on this machine). */
  readonly resolver: boolean;
  /** End of the move into the slot (the worker stands) and start of the leg that leaves it. */
  readonly arrive: number;
  readonly leave: number;
}

const isWorker = (id: NodeId | undefined): id is WorkerId =>
  id !== undefined && (WORKERS as readonly string[]).includes(id);

/**
 * Every stay of a worker in a slot over one loop, from the token legs: the dispatcher's `assign-` or
 * `rework-` move or the resolver's `solve-` move starts it, the dwell at the slot is its run, and the
 * leg after it (the hand-over to the pull request or the question to you) ends it. Times are token times plus the offset (they may
 * pass LOOP; compare modulo LOOP).
 */
export function stays(): Stay[] {
  const out: Stay[] = [];
  for (const token of TOKENS) {
    let t = token.offset;
    const legs = token.legs;
    for (let i = 0; i < legs.length; i++) {
      const leg = legs[i];
      if (leg === undefined) continue;
      const begin = t;
      t += leg.seconds;
      if (leg.kind !== "move") continue;
      const m = /^(assign|rework|solve)-(.+)$/.exec(leg.edge);
      const slot = m?.[2] as NodeId | undefined;
      if (m === null || !isWorker(slot)) continue;
      // The slot is the issue's from the moment the dispatcher reserves it.
      const prev = legs[i - 1];
      const from =
        prev?.kind === "dwell" && prev.at === "dispatcher" && prev.state === "assigned"
          ? begin - prev.seconds
          : begin;
      let end = t;
      for (let j = i + 1; j < legs.length; j++) {
        const next = legs[j];
        if (next?.kind !== "dwell" || next.at !== slot) break;
        end += next.seconds;
      }
      out.push({
        token: token.id,
        issue: token.issue,
        slot,
        from,
        until: end + RISE,
        restart: m[1] === "rework",
        resolver: m[1] === "solve",
        arrive: t,
        leave: end,
      });
    }
  }
  return out;
}

const STAYS = stays();

/** Seconds since `from` at loop time `t`, wrapped into the loop. */
function since(from: number, t: number): number {
  return (((t - from) % LOOP) + LOOP) % LOOP;
}

/** The workers in their slots at loop time `t`. */
export function workersAt(t: number): Map<WorkerId, Worker> {
  const out = new Map<WorkerId, Worker>();
  for (const s of STAYS) {
    const into = since(s.from, t);
    if (into >= s.until - s.from) continue;
    // Rises over the end of the move into the slot, sinks as the token leaves it.
    const rise = smooth((into - (s.arrive - s.from - RISE)) / RISE);
    const sink = 1 - smooth((into - (s.leave - s.from)) / RISE);
    out.set(s.slot, {
      issue: s.issue,
      presence: Math.min(rise, sink),
      restarted: s.restart,
      resolver: s.resolver,
    });
  }
  return out;
}

/** Workers running at loop time `t` (slots taken), for the dispatcher's slot meter. */
export function busySlots(t: number): number {
  return workersAt(t).size;
}

// ---------------------------------------------------------------------------------------------
// Label tags: the issue's label rides with it where a station decides it

/** The tag an issue shows next to its token. */
export interface Tag {
  readonly label: IssueLabel;
  /** The label the classifier is replacing (shown struck through before the new one). */
  readonly struck: boolean;
  /** Shown at the classifier: the decision itself, set off from the tags that ride along. */
  readonly decision: boolean;
}

/**
 * Edges on which a token carries its tag, and over which part of it (clear of the chips near the
 * worker and the forge): the way to the dispatcher, `needs-human` to you and back to the classifier,
 * and `stalled` on the way to the resolver.
 */
const TAGGED_EDGES: Readonly<Partial<Record<EdgeId, readonly [number, number]>>> = {
  queue: [0, 1],
  ask: [0.55, 1],
  answer: [0, 0.6],
  recheck: [0.7, 1],
  stall: [0.45, 1],
};
/** Stations where a token shows its tag; at a worker and after it the status line speaks. */
const TAGGED_NODES: readonly NodeId[] = ["classifier", "dispatcher", "resolver", "human"];

/**
 * Whether and which label tag a token shows: the classifier's decision above its tile (after a
 * moment of reading; the old label struck through first when it replaces one), the label riding
 * to the dispatcher and waiting there, the dispatcher's `in-progress` replacing `ready` as it
 * reserves the issue for a worker, `needs-human` on its way to you and back, `stalled` on its way to
 * the resolver and while it waits there. Not while a worker or the pull request has it: the status
 * line and the tiles say that. In the tall layout the lanes to you and back run along the stage's
 * edge, so the tag shows only at the app card there, and the resolver's lanes and chip leave no room
 * beside it, so its tag stays off there.
 */
export function tagAt(layout: Layout, f: TokenFrame): Tag | null {
  if (!f.visible || f.label === null) return null;
  if (f.decision !== null) {
    const { progress, from } = f.decision;
    if (from !== null && progress < 0.4) return { label: from, struck: true, decision: true };
    if (from === null && progress < 0.2) return null;
    return { label: f.label, struck: false, decision: true };
  }
  // Tall: the lanes to you and back run along the stage's edge, with no room beside them.
  const edgeShown =
    f.edge !== null && !(layout.id === "tall" && /^(ask|answer|stall)$/.test(f.edge));
  const span = f.edge === null || !edgeShown ? undefined : TAGGED_EDGES[f.edge];
  const nodeShown =
    f.at !== null && TAGGED_NODES.includes(f.at) && !(layout.id === "tall" && f.at === "resolver");
  const shown = nodeShown || (span !== undefined && f.progress >= span[0] && f.progress <= span[1]);
  return shown ? { label: f.label, struck: false, decision: false } : null;
}

/**
 * Where a tag sits next to its token: above in the wide layout; in the tall one on the side away
 * from the chips, or below the app card, which stands at the stage's edge.
 */
export type TagPlace = "above" | "below" | "left" | "right";

export function tagPlace(layout: Layout, f: TokenFrame): TagPlace {
  if (layout.id === "wide") return "above";
  if (f.at === "human") return "below";
  return layout.mirrored === true ? "left" : "right";
}

/** States of an issue in the resolver's hands (or just out of them), for the status line. */
const RESOLVER_STATES: readonly StateId[] = ["resolver", "solving", "resolved", "resumed"];
/** The main issue's triage verdict and the smaller model it earns, for the status line. */
const TRIAGE_STATES: readonly StateId[] = ["triage", "triaged-s", "triaged-m", "small"];

/**
 * What the status line follows at time `t`, most telling first: a question while one is out (the
 * moment the human is needed), the main issue's triage and the smaller model its size earns,
 * failing checks, the restart and the stall, an issue waiting for a free slot, the resolver at work,
 * an answered issue on its way back, else the main issue, else any visible one; null when none is
 * visible.
 */
export function statusAt(layout: Layout, t: number): { issue: number; state: StateId } | null {
  const frames = TOKENS.map((token) => ({ token, f: tokenAt(layout, token, t) })).filter(
    (x) => x.f.visible,
  );
  const pick =
    frames.find((x) => x.f.tone === "waiting") ??
    frames.find((x) => x.token.main && TRIAGE_STATES.includes(x.f.state)) ??
    frames.find((x) => x.f.tone === "failed" || x.f.state === "restart") ??
    frames.find((x) => x.f.state === "full") ??
    frames.find((x) => RESOLVER_STATES.includes(x.f.state)) ??
    frames.find((x) => x.f.state === "answered") ??
    frames.find((x) => x.token.main) ??
    frames[0];
  return pick === undefined ? null : { issue: pick.token.issue, state: pick.f.state };
}

/**
 * The moment of the static frame (reduced motion, no WebGL): all four slots are taken, so #45 waits
 * in the queue with `ready` and the stalled #41 waits at the resolver with `stalled`, while #44 has
 * asked its question: it carries `needs-human` to you, and its worker on this machine ends, so the
 * resolver gets that slot next (ahead of the queue) and #45 the one after.
 */
export const STILL = 20.0;

// ---------------------------------------------------------------------------------------------
// Projection shared by the SVG, the label chips and the WebGL camera

/** Unit vectors of the screen's right and up axes in scene space for a view. */
export function axes(view: View): { right: Vec3; up: Vec3; back: Vec3 } {
  const a = (view.azimuth * Math.PI) / 180;
  const e = (view.elevation * Math.PI) / 180;
  return {
    right: [Math.cos(a), 0, -Math.sin(a)],
    up: [-Math.sin(e) * Math.sin(a), Math.cos(e), -Math.sin(e) * Math.cos(a)],
    // From the target toward the camera.
    back: [Math.sin(a) * Math.cos(e), Math.sin(e), Math.cos(a) * Math.cos(e)],
  };
}

/** Screen coordinates (x right, y down) of a scene point for an orthographic view. */
export function project(view: View, p: Vec3): Vec2 {
  const { right, up } = axes(view);
  const x = p[0] * right[0] + p[1] * right[1] + p[2] * right[2];
  const y = p[0] * up[0] + p[1] * up[1] + p[2] * up[2];
  return [x, -y];
}

export interface Frame {
  /** Screen box of the scene with padding: left, top, width, height (scene units). */
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** The eight corners of a node's box. */
function corners(n: SceneNode): Vec3[] {
  const out: Vec3[] = [];
  for (const sx of [-1, 1])
    for (const sz of [-1, 1])
      for (const y of [n.base, n.base + n.h])
        out.push([n.x + (sx * n.w) / 2, y, n.z + (sz * n.d) / 2]);
  return out;
}

/** Room for a label chip beside its anchor, in screen units. */
const CHIP_ROOM = 0.62;
/** Room for a chip set left of a node in the tall layout, in screen units. */
const CHIP_SIDE = 2.4;

/** Half width of the app card's chip, in screen units of each layout. */
const CARD_HALF_TALL = 1.85;
const CARD_HALF_WIDE = 0.8;

/** Where a label chip sits relative to its anchor. */
export type ChipPlace = "above" | "below" | "left" | "right";

/**
 * Host chips hang below the plate's front edge, so they never cover the workers on it. In the tall
 * layout the stations stack closely, so their chips sit to their left (right when mirrored).
 */
export function chipPlace(layout: Layout, n: SceneNode): ChipPlace {
  // Wide: the remote machine's chip stands behind its plate, so it never covers this machine's plate
  // in front of it on narrower screens.
  if (n.kind === "host") return layout.id === "wide" && n.id === "remote" ? "above" : "below";
  // The app card and the idea: their chips stay off the lanes into the forge.
  if (n.kind === "card") return layout.id === "tall" ? "above" : "below";
  if (n.id === "idea" && layout.id === "wide") return "below";
  // The resolver: below its tile in the wide layout (the lane from the checks comes in above it); in
  // the tall one on the side away from the pull request and the checks.
  if (n.id === "resolver")
    return layout.id === "wide" ? "below" : layout.mirrored === true ? "left" : "right";
  // The classifier's decision and the dispatcher's queue show their issue's label above the tile,
  // so their own chips hang below it.
  if ((n.id === "classifier" || n.id === "dispatcher") && layout.id === "wide") return "below";
  if (layout.id === "tall") return layout.mirrored === true ? "right" : "left";
  return "above";
}

/** Screen frame that holds every node, path and chip of a layout, with a margin. */
export function frame(layout: Layout, margin = 0.35): Frame {
  const pts: Vec2[] = [];
  for (const n of layout.nodes) {
    for (const c of corners(n)) pts.push(project(layout.view, c));
    if (n.kind === "worker") continue;
    const [x, y] = project(layout.view, chipAnchor(layout, n));
    const place = chipPlace(layout, n);
    if (place === "left") pts.push([x - CHIP_SIDE, y]);
    else if (place === "right") pts.push([x + CHIP_SIDE, y]);
    else pts.push([x, place === "below" ? y + CHIP_ROOM : y - CHIP_ROOM]);
    // The app card's chip (logo and name) is centred on the card near the frame's edge: room for
    // its half width on both sides, so it never overhangs the stage.
    if (n.kind === "card") {
      const half = layout.id === "tall" ? CARD_HALF_TALL : CARD_HALF_WIDE;
      // Tall: the chip stands above the card, a little taller than other chips (its logo).
      const top = place === "above" ? y - 1.0 : y;
      pts.push([x - half, top], [x + half, top]);
    }
  }
  for (const e of layout.edges)
    for (const [x, z] of e.points) pts.push(project(layout.view, [x, LANE, z]));
  const xs = pts.map((p) => p[0]);
  const ys = pts.map((p) => p[1]);
  const minX = Math.min(...xs) - margin;
  const minY = Math.min(...ys) - margin;
  return {
    x: minX,
    y: minY,
    width: Math.max(...xs) + margin - minX,
    height: Math.max(...ys) + margin - minY,
  };
}

/**
 * Where a node's label chip is anchored: the back edge of the top (the chip floats above the slab
 * and leaves its icon free), a host's front edge, or the left edge of a node in the tall layout.
 */
export function chipAnchor(layout: Layout, n: SceneNode): Vec3 {
  const place = chipPlace(layout, n);
  // Tall layout: the two host chips lean outwards, clear of the other host's plate.
  const out = layout.id === "tall" && n.kind === "host" ? Math.sign(n.x) * 0.55 : 0;
  if (place === "below") return [n.x + out, n.base, n.z + n.d / 2];
  if (place === "left") return [n.x - n.w / 2, n.base + n.h, n.z];
  if (place === "right") return [n.x + n.w / 2, n.base + n.h, n.z];
  return [n.x, n.base + n.h, n.z - n.d / 2];
}

// ---------------------------------------------------------------------------------------------
// Glyphs on the top faces: small line icons that say what a station does

/** A primitive in a node's top-face coordinates: u along x, v along z, both -0.5..0.5. */
export type Glyph =
  | { readonly kind: "line"; readonly points: readonly Vec2[] }
  | { readonly kind: "dot"; readonly at: Vec2; readonly r: number }
  | { readonly kind: "ring"; readonly at: Vec2; readonly r: number };

const line = (...points: Vec2[]): Glyph => ({ kind: "line", points });
const dot = (u: number, v: number, r = 0.035): Glyph => ({ kind: "dot", at: [u, v], r });
const ring = (u: number, v: number, r = 0.06): Glyph => ({ kind: "ring", at: [u, v], r });

/** The resolver's icon, on its tile and on a worker tile while the resolver's run holds that slot. */
export const RESOLVER_GLYPH: readonly Glyph[] = [
  ring(-0.06, -0.08, 0.19),
  line([0.074, 0.054], [0.25, 0.23]),
  line([-0.2, -0.08], [-0.14, -0.08], [-0.1, -0.17], [-0.04, 0.02], [0.0, -0.08], [0.06, -0.08]),
];

export const GLYPHS: Readonly<Partial<Record<NodeId, readonly Glyph[]>>> = {
  // Stacked issue cards: the front card with an issue's open dot and its text.
  forge: [
    line([-0.16, -0.33], [0.32, -0.33], [0.32, 0.12]),
    line([-0.28, -0.22], [0.2, -0.22], [0.2, 0.25], [-0.28, 0.25], [-0.28, -0.22]),
    ring(-0.13, -0.07, 0.065),
    dot(-0.13, -0.07, 0.022),
    line([0.0, -0.07], [0.1, -0.07]),
    line([-0.18, 0.1], [0.1, 0.1]),
  ],
  // A ranked list: bars by priority, longest first, each with its size dot (the triage's verdict).
  triage: [
    dot(-0.26, -0.22, 0.06),
    line([-0.12, -0.22], [0.3, -0.22]),
    dot(-0.26, 0, 0.045),
    line([-0.12, 0], [0.18, 0]),
    dot(-0.26, 0.22, 0.03),
    line([-0.12, 0.22], [0.06, 0.22]),
  ],
  // A funnel: many issues in, the ready ones out of the spout.
  classifier: [
    dot(-0.14, -0.36, 0.03),
    dot(0.04, -0.38, 0.03),
    dot(0.18, -0.34, 0.03),
    line(
      [-0.28, -0.24],
      [0.28, -0.24],
      [0.06, 0.02],
      [0.06, 0.2],
      [-0.06, 0.27],
      [-0.06, 0.02],
      [-0.28, -0.24],
    ),
  ],
  // A hub: one input fanned out to several outputs.
  dispatcher: [
    line([-0.34, 0], [-0.15, 0]),
    ring(-0.07, 0, 0.08),
    line([0.0, -0.04], [0.12, -0.2], [0.28, -0.2]),
    line([0.01, 0], [0.28, 0]),
    line([0.0, 0.04], [0.12, 0.2], [0.28, 0.2]),
    dot(0.31, -0.2, 0.03),
    dot(0.31, 0, 0.03),
    dot(0.31, 0.2, 0.03),
  ],
  // A pull request: base and head branches, the arrow toward the base.
  pr: [
    ring(-0.18, -0.22),
    line([-0.18, -0.15], [-0.18, 0.15]),
    ring(-0.18, 0.22),
    ring(0.18, 0.22),
    line([0.18, 0.15], [0.18, -0.1], [0.04, -0.22]),
    line([0.11, -0.29], [0.03, -0.22], [0.11, -0.15]),
  ],
  // A checklist: three ticks, three lines.
  checks: [
    line([-0.28, -0.19], [-0.22, -0.13], [-0.13, -0.25]),
    line([-0.04, -0.19], [0.26, -0.19]),
    line([-0.28, 0.01], [-0.22, 0.07], [-0.13, -0.05]),
    line([-0.04, 0.01], [0.26, 0.01]),
    line([-0.28, 0.21], [-0.22, 0.27], [-0.13, 0.15]),
    line([-0.04, 0.21], [0.2, 0.21]),
  ],
  // Merged: two branches join and end in a ticked circle.
  merge: [
    ring(-0.3, -0.2, 0.05),
    ring(-0.3, 0.2, 0.05),
    line([-0.26, -0.16], [-0.1, 0], [0.04, 0]),
    line([-0.26, 0.16], [-0.1, 0]),
    ring(0.18, 0, 0.14),
    line([0.11, 0.0], [0.16, 0.05], [0.25, -0.05]),
  ],
  // A light bulb glowing: five short rays fan out over its top. The idea a new issue starts from.
  idea: [
    ring(0, -0.02, 0.15),
    line([-0.07, 0.17], [0.07, 0.17]),
    line([-0.045, 0.24], [0.045, 0.24]),
    line([0, -0.24], [0, -0.34]),
    line([-0.15, -0.19], [-0.22, -0.26]),
    line([0.15, -0.19], [0.22, -0.26]),
    line([-0.21, -0.04], [-0.31, -0.06]),
    line([0.21, -0.04], [0.31, -0.06]),
  ],
  // The Gitoodo app: its mark's shape, a tray with two bars over it and the check.
  human: [
    line(
      [-0.36, -0.02],
      [-0.16, -0.02],
      [-0.12, 0.07],
      [0.12, 0.07],
      [0.16, -0.02],
      [0.36, -0.02],
      [0.36, 0.22],
      [-0.36, 0.22],
      [-0.36, -0.02],
    ),
    line([-0.2, -0.3], [0.08, -0.3]),
    line([-0.2, -0.16], [0.02, -0.16]),
    ring(0.27, -0.23, 0.1),
    line([0.22, -0.23], [0.26, -0.19], [0.32, -0.27]),
  ],
  // A magnifier with a pulse in its lens: the resolver finds out why an issue got stuck and fixes it.
  resolver: RESOLVER_GLYPH,
  ...workerGlyphs(),
};

/** Every worker tile: a terminal prompt `>_`, the coding agent at work (its bar runs below). */
function workerGlyphs(): Record<WorkerId, readonly Glyph[]> {
  const prompt: readonly Glyph[] = [
    line([-0.22, -0.2], [-0.08, -0.07], [-0.22, 0.06]),
    line([0.0, 0.07], [0.22, 0.07]),
  ];
  return Object.fromEntries(WORKERS.map((w) => [w, prompt])) as Record<WorkerId, readonly Glyph[]>;
}

/** A glyph point in scene coordinates on a node's top face (scaled by the shorter side). */
export function glyphPoint(n: SceneNode, p: Vec2): Vec3 {
  const s = Math.min(n.w, n.d);
  return [n.x + p[0] * s, n.base + n.h + 0.002, n.z + p[1] * s];
}

/** A node's chip anchor as a percentage of the layout's frame (left, top). */
export function chipPercent(layout: Layout, id: StationId): Vec2 {
  const f = frame(layout);
  const [x, y] = project(layout.view, chipAnchor(layout, node(layout, id)));
  return [((x - f.x) / f.width) * 100, ((y - f.y) / f.height) * 100];
}

/** Arrowhead of a dashed lane: a triangle on the lane plane, tip just before the target node. */
export function arrowHead(layout: Layout, e: Edge): readonly [Vec2, Vec2, Vec2] {
  const b = e.points[e.points.length - 1] ?? [0, 0];
  const a = e.points[e.points.length - 2] ?? b;
  const len = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
  const dx = (b[0] - a[0]) / len;
  const dz = (b[1] - a[1]) / len;
  const target = node(layout, e.to);
  // Lanes run along the axes, so the node's half extent along the lane is exact.
  const half = (Math.abs(dx) * target.w) / 2 + (Math.abs(dz) * target.d) / 2;
  const tip: Vec2 = [b[0] - dx * (half + 0.07), b[1] - dz * (half + 0.07)];
  const back: Vec2 = [tip[0] - dx * 0.24, tip[1] - dz * 0.24];
  return [
    tip,
    [back[0] - dz * 0.12, back[1] + dx * 0.12],
    [back[0] + dz * 0.12, back[1] - dx * 0.12],
  ];
}
