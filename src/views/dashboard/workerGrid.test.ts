import { describe, expect, it } from "vitest";
import type { DispatcherWorker, IssueModel, RepoModel, WorkerModelChoice } from "../../core/types";
import {
  labelParts,
  dashboardTiles,
  gridColumns,
  gridMove,
  latestLines,
  lastZoomedTile,
  parseWorkerKey,
  PREVIEW_MAX_SCALE,
  previewScale,
  repoQueue,
  partitionQueue,
  repoTiles,
  tileMinWidth,
  tileState,
  SILENT_MS,
  workerState,
} from "./workerGrid";

function repo(issues: Partial<IssueModel>[]): RepoModel {
  return {
    account_id: "acc",
    full_name: "acme/atlas",
    issues: issues.map((i) => ({ number: 1, title: "", readiness: "in-progress", ...i })),
  } as unknown as RepoModel;
}

function worker(issue: string, host: string, started?: number): DispatcherWorker {
  return {
    issue,
    worker: "w",
    host,
    restarts: 0,
    ...(started === undefined ? {} : { started_at: started }),
  };
}

describe("worker dashboard model", () => {
  it("splits worker keys and skips automation sessions", () => {
    expect(parseWorkerKey("acc/acme/atlas#12")).toEqual({
      account: "acc",
      repo: "acme/atlas",
      number: 12,
    });
    expect(parseWorkerKey("automation:triage")).toBeNull();
  });

  it("shows questions and review checks apart from plain work", () => {
    expect(tileState("needs-human")).toBe("asks");
    expect(tileState("needs-approval")).toBe("asks");
    expect(tileState("in-review")).toBe("checks");
    expect(tileState("in-progress")).toBe("working");
    expect(tileState(undefined)).toBe("working");
  });

  it("titles tiles from the read model, longest running first, local and remote alike", () => {
    const repos = [
      repo([
        { number: 7, title: "Seven", readiness: "needs-human" },
        { number: 9, title: "Nine" },
      ]),
    ];
    const tiles = dashboardTiles(
      [
        worker("acc/acme/atlas#9", "mac-mini", 2000),
        worker("acc/acme/atlas#7", "local", 1000),
        worker("acc/acme/atlas#3", "local"),
        worker("automation:x", "local", 10),
      ],
      repos,
    );
    expect(tiles.map((t) => t.key)).toEqual([
      "acc/acme/atlas#7",
      "acc/acme/atlas#9",
      "acc/acme/atlas#3",
    ]);
    expect(tiles[0]).toMatchObject({
      label: "acme/atlas #7",
      title: "Seven",
      state: "asks",
      startedAt: 1_000_000,
    });
    expect(tiles[1]?.host).toBe("mac-mini");
    expect(tiles[2]).toMatchObject({ title: "", startedAt: null, state: "working" });
  });

  it("retains the replacement model and refusal reason when the zoomed worker ends", () => {
    const issue = worker("acc/acme/atlas#7", "remote");
    const rule = { kind: "label", label: "model:requested" } as const;
    const initial = { model: "requested", rule };
    const replacement = {
      model: "worker-default",
      rule,
      fallback: { requested: "requested", reason: "refused_by_agent" },
    };
    const tile = (choice: WorkerModelChoice) =>
      dashboardTiles([{ ...issue, model_choice: choice }], [])[0] ?? null;
    const opened = lastZoomedTile(null, tile(initial));
    const restarted = lastZoomedTile(opened, tile(replacement));
    expect(lastZoomedTile(restarted, null)?.modelChoice).toEqual(replacement);
  });

  it("moves through the grid with arrows, Home and End and stops at the edges", () => {
    // 3 columns, 8 tiles: rows 0-2, 3-5, 6-7.
    expect(gridMove(0, "ArrowRight", 3, 8)).toBe(1);
    expect(gridMove(0, "ArrowLeft", 3, 8)).toBeNull();
    expect(gridMove(1, "ArrowDown", 3, 8)).toBe(4);
    expect(gridMove(5, "ArrowDown", 3, 8)).toBeNull();
    expect(gridMove(4, "ArrowUp", 3, 8)).toBe(1);
    expect(gridMove(4, "Home", 3, 8)).toBe(0);
    expect(gridMove(4, "End", 3, 8)).toBe(7);
    expect(gridMove(7, "End", 3, 8)).toBeNull();
    expect(gridMove(0, "Enter", 3, 8)).toBeNull();
    expect(gridMove(0, "ArrowRight", 3, 0)).toBeNull();
  });

  it("swaps left and right in a right-to-left grid", () => {
    expect(gridMove(1, "ArrowLeft", 3, 8, true)).toBe(2);
    expect(gridMove(1, "ArrowRight", 3, 8, true)).toBe(0);
    expect(gridMove(0, "ArrowRight", 3, 8, true)).toBeNull();
    expect(gridMove(1, "ArrowDown", 3, 8, true)).toBe(4);
  });

  it("counts grid columns from the computed template", () => {
    expect(gridColumns("260px 260px 260px")).toBe(3);
    expect(gridColumns("none")).toBe(1);
    expect(gridColumns("")).toBe(1);
  });

  it("scales a preview down to fit, never up", () => {
    const cell = { width: 4, height: 8 };
    expect(previewScale(100, 40, cell, { width: 200, height: 1000 })).toBe(0.5);
    expect(previewScale(100, 40, cell, { width: 1000, height: 160 })).toBe(0.5);
    expect(previewScale(10, 4, cell, { width: 1000, height: 1000 })).toBe(1);
    expect(previewScale(100, 40, cell, { width: 0, height: 0 })).toBe(1);
  });

  it("lets a tile's preview fill a wide tile, up to the cap (#933)", () => {
    const cell = { width: 4, height: 8 };
    const wide = { width: 800, height: Number.POSITIVE_INFINITY };
    // 100 columns draw 400 px: a 800 px tile shows them twice as large, no empty band beside.
    expect(previewScale(100, 40, cell, wide, PREVIEW_MAX_SCALE)).toBe(2);
    expect(previewScale(100, 40, cell, { width: 4000, height: 4000 }, PREVIEW_MAX_SCALE)).toBe(
      PREVIEW_MAX_SCALE,
    );
    expect(previewScale(100, 40, cell, { width: 200, height: 1000 }, PREVIEW_MAX_SCALE)).toBe(0.5);
  });

  it("keeps the last lines with text as the text alternative", () => {
    expect(latestLines(["a", "  b  ", "", "c", "   "], 2)).toEqual(["b", "c"]);
    expect(latestLines(["", ""], 3)).toEqual([]);
  });
});

describe("soft pause (#884)", () => {
  it("shows a held worker as paused, whatever its issue says", () => {
    const [tile] = dashboardTiles([{ ...worker("acc/acme/atlas#1", "local"), held: true }], []);
    expect(tile?.state).toBe("held");
    expect(tile?.held).toBe(true);
    const [running] = dashboardTiles([worker("acc/acme/atlas#2", "local")], []);
    expect(running?.state).toBe("working");
    expect(running?.held).toBe(false);
  });

  it("shows a worker paused for disk space as paused, without the soft pause's controls (#970)", () => {
    const [tile] = dashboardTiles(
      [{ ...worker("acc/acme/atlas#1", "local"), disk_paused: true }],
      [],
    );
    expect(tile?.state).toBe("held");
    expect(tile?.held).toBe(false);
  });
});

describe("tile states: working, idle, paused at the limit", () => {
  const key = "acc/acme/atlas#1";

  it("says working while the agent works", () => {
    const [tile] = dashboardTiles([worker(key, "local")], [repo([{ number: 1 }])]);
    expect(tile?.state).toBe("working");
    expect(tile?.limitedUntil).toBeNull();
  });

  it("shows a worker at its usage limit as paused until the reset", () => {
    const [tile] = dashboardTiles(
      [{ ...worker(key, "local"), limited: true, limited_until: 1_800_000_000 }],
      [repo([{ number: 1 }])],
    );
    expect(tile?.state).toBe("limit");
    expect(tile?.limitedUntil).toBe(1_800_000_000_000);
    // A reset nobody knows yet: still paused at the limit, without a time.
    const [open] = dashboardTiles([{ ...worker(key, "local"), limited: true }], []);
    expect(open?.state).toBe("limit");
    expect(open?.limitedUntil).toBeNull();
  });

  it("shows a worker whose turn ended without a result as idle, not working", () => {
    const [tile] = dashboardTiles([{ ...worker(key, "local"), idle: true }], []);
    expect(tile?.state).toBe("idle");
  });

  it("puts a pause first, then the limit, then idle, then the issue's readiness", () => {
    const all: DispatcherWorker = {
      ...worker(key, "local"),
      held: true,
      limited: true,
      idle: true,
    };
    expect(workerState(all, "needs-human")).toBe("held");
    expect(workerState({ ...all, held: false }, "needs-human")).toBe("limit");
    expect(workerState({ ...all, held: false, limited: false }, "needs-human")).toBe("idle");
    expect(workerState(worker(key, "local"), "needs-human")).toBe("asks");
    // The run on a stuck issue works like any other; the tile's kind says it is the resolver's.
    expect(workerState(worker(key, "local"), "stalled")).toBe("working");
    expect(workerState(all, "stalled")).toBe("held");
    // A reset time without the limit flag says nothing.
    const [tile] = dashboardTiles([{ ...worker(key, "local"), limited_until: 1 }], []);
    expect(tile?.limitedUntil).toBeNull();
  });
});

describe("lost local network (#2682)", () => {
  it("marks a tile whose session lost the local network", () => {
    const key = "acc/acme/atlas#1";
    const [lost] = dashboardTiles([{ ...worker(key, "local"), network_lost: true }], []);
    const [fine] = dashboardTiles([worker(key, "local")], []);
    expect(lost?.networkLost).toBe(true);
    expect(fine?.networkLost).toBe(false);
  });
});

describe("repo view (#879)", () => {
  it("keeps only the sessions of one repository", () => {
    const tiles = dashboardTiles(
      [worker("acc/acme/atlas#1", "local"), worker("acc/acme/atlas-web#2", "local")],
      [],
    );
    const own = repoTiles(tiles, "acc", "acme/atlas");
    expect(own.map((tile) => tile.number)).toEqual([1]);
    expect(own[0]?.label).toBe("#1");
  });

  it("shrinks the tiles as sessions add up", () => {
    const widths = [1, 2, 4, 9, 12].map(tileMinWidth);
    expect([...widths].sort((a, b) => b - a)).toEqual(widths);
    expect(tileMinWidth(1)).toBeGreaterThan(tileMinWidth(12));
  });

  it("never lets one or two tiles stretch across a wide window (#933)", () => {
    // The grid fills each row with empty tracks of the minimum width (auto-fill), so a tile stays
    // under twice it: a lone session in a 1900 px pane is at most this wide, not 1900 px.
    expect(2 * tileMinWidth(1)).toBeLessThanOrEqual(1120);
    expect(tileMinWidth(2)).toBeLessThan(tileMinWidth(1));
    // A few sessions still get large tiles: two share a 1000 px pane side by side only above it.
    expect(tileMinWidth(2)).toBeGreaterThanOrEqual(400);
  });

  it("queues ready issues nobody holds, boosted first, then by score", () => {
    const model = repo([
      { number: 1, readiness: "ready", score: 1 },
      { number: 2, readiness: "ready", score: 5 },
      { number: 3, readiness: "ready", score: 0, boosted: true },
      { number: 4, readiness: "in-progress", score: 9 },
      { number: 5, readiness: "ready", score: 9, lease: { host: "studio" } as never },
      { number: 6, readiness: "ready", score: 2, host_wait: { os: "windows", since: 1 } },
    ]);
    const queue = repoQueue([model], { account: "acc", repo: "acme/atlas" });
    expect(queue.map((entry) => entry.number)).toEqual([3, 2, 6, 1]);
    expect(queue.find((entry) => entry.number === 6)?.waitsFor).toBe("windows");
    expect(repoQueue([model], { account: "acc", repo: "other/repo" })).toEqual([]);
    // All repositories (#880): the same order, each entry naming its repo.
    expect(repoQueue([model], null).map((entry) => entry.repo)).toEqual([
      "acme/atlas",
      "acme/atlas",
      "acme/atlas",
      "acme/atlas",
    ]);
  });

  it("queues the next release before older issues with a higher score", () => {
    const model = repo([
      { number: 1, readiness: "ready", score: 316 },
      { number: 2, readiness: "ready", score: 300, next_release: true },
      { number: 3, readiness: "ready", score: 30, boosted: true },
    ]);
    const queue = repoQueue([model], { account: "acc", repo: "acme/atlas" });
    expect(queue.map((entry) => entry.number)).toEqual([3, 2, 1]);
  });
});

describe("labelParts (#912)", () => {
  it("splits owner, repository and number", () => {
    expect(labelParts("tools-team/prism-infra #25")).toEqual({
      owner: "tools-team/",
      repo: "prism-infra",
      number: "#25",
    });
  });
  it("keeps a repo-only label and a bare number", () => {
    expect(labelParts("pegelstand #7")).toEqual({ owner: "", repo: "pegelstand", number: "#7" });
    expect(labelParts("#203")).toEqual({ owner: "", repo: "", number: "#203" });
  });
});

describe("machine waits in the repository queue", () => {
  it("keeps machine availability separate from slot waits, preserving priority", () => {
    const queue = repoQueue(
      [
        repo([
          {
            number: 1,
            readiness: "ready",
            score: 100,
            host_wait: { since: 1, os: "linux", reason: "no_platform" },
          },
          {
            number: 2,
            readiness: "ready",
            score: 90,
            host_wait: { since: 1, reason: "host_limit", limit: { host: "macstudio", max: 6 } },
          },
          { number: 3, readiness: "ready", score: 80 },
          {
            number: 4,
            readiness: "ready",
            score: 70,
            host_wait: { since: 1, host: "missing", reason: "unknown_host" },
          },
        ]),
      ],
      null,
    );
    const groups = partitionQueue(queue);
    expect(groups.next.map((e) => e.number)).toEqual([2, 3]);
    expect(groups.machines.map((e) => e.number)).toEqual([1, 4]);
    expect(groups.machines[1]?.hostWait?.host).toBe("missing");
  });
  it("carries a reported desktop wait into the running tile", () => {
    const wait = { target: "local", reason: "busy" as const, position: 2, since: 1, updated: 1 };
    const tiles = dashboardTiles(
      [worker("acc/acme/atlas#1", "local")],
      [repo([{ desktop_wait: wait }])],
    );
    expect(tiles[0]?.desktopWait).toEqual(wait);
  });
  it("carries the emergency brake's note into the running tile", () => {
    const stop = { program: "vite", reason: "deleted_open", freed: 65, at: 1 };
    const tiles = dashboardTiles(
      [worker("acc/acme/atlas#1", "local")],
      [repo([{ emergency_stop: stop }])],
    );
    expect(tiles[0]?.emergencyStop).toEqual(stop);
  });
  it("carries the machine a run was moved to for its desktop tests", () => {
    const tiles = dashboardTiles(
      [worker("acc/acme/atlas#1", "laptop")],
      [repo([{ desktop_moved: "laptop" }])],
    );
    expect(tiles[0]?.desktopMoved).toBe("laptop");
    expect(tiles[0]?.desktopWait).toBeUndefined();
  });
});

describe("work kinds", () => {
  it("marks the resolver's session and leaves a worker's plain", () => {
    const repos = [
      repo([
        {
          number: 4,
          title: "Stuck",
          readiness: "stalled",
          resolver: { state: "running", since: 1, agent: "codex" },
        },
        { number: 5, title: "Plain" },
      ]),
    ];
    const tiles = dashboardTiles(
      [worker("acc/acme/atlas#4", "local", 1), worker("acc/acme/atlas#5", "local", 2)],
      repos,
    );
    expect(tiles.map((tile) => [tile.number, tile.kind, tile.state])).toEqual([
      [4, "resolver", "working"],
      [5, "worker", "working"],
    ]);
  });

  it("lists triage first in its order, then the resolver's attempts, then new work", () => {
    const model = repo([
      { number: 1, readiness: "ready", score: 9, triage_waiting: 1 },
      { number: 2, readiness: "ready", score: 1, triage_waiting: 0 },
      { number: 3, readiness: "ready", score: 5 },
      {
        number: 4,
        readiness: "stalled",
        resolver: { state: "queued", backlog: true, since: 10 },
      },
      { number: 5, readiness: "stalled", resolver: { state: "queued", since: 20 } },
      // Running: a session, not a queue entry; stuck without the resolver: not queued at all.
      { number: 6, readiness: "stalled", resolver: { state: "running", since: 5 } },
      { number: 7, readiness: "stalled" },
      // Held by a worker: triage no longer waits for it.
      { number: 8, readiness: "ready", triage_waiting: 2, lease: { host: "x", until: 1 } },
    ] as Partial<IssueModel>[]);
    const queue = repoQueue([model], { account: "acc", repo: "acme/atlas" });
    expect(queue.map((entry) => [entry.number, entry.kind])).toEqual([
      [2, "triage"],
      [1, "triage"],
      [5, "resolver"],
      [4, "resolver"],
      [3, "worker"],
    ]);
  });
});

describe("live session state (#1427)", () => {
  const key = "o/r#9";
  const now = 1_000_000_000_000;
  const at = (ms: number) => Math.floor(ms / 1000);
  const live = (
    state: "working" | "needs_you" | "dialog" | "done",
    signalMs = now,
  ): DispatcherWorker => ({
    ...worker(key, "local"),
    live: { state, signal_at: at(signalMs), hook_at: at(signalMs) },
  });

  it("a working session works, whatever the lagging labels say", () => {
    expect(workerState(live("working"), "needs-human", now)).toBe("working");
    expect(workerState(live("working"), "needs-approval", now)).toBe("working");
    expect(workerState(live("working"), "needs-clarification", now)).toBe("working");
  });

  it("a permission or a question in the session asks", () => {
    expect(workerState(live("needs_you"), "in-progress", now)).toBe("asks");
  });

  it("a dialog of the agent's own shows as its own state", () => {
    expect(workerState(live("dialog"), "in-progress", now)).toBe("dialog");
    expect(workerState({ ...live("dialog"), limited: true }, undefined, now)).toBe("limit");
  });

  it("after its turn the issue's question counts again", () => {
    expect(workerState(live("done"), "needs-human", now)).toBe("asks");
    expect(workerState(live("done"), "in-progress", now)).toBe("done");
    expect(workerState({ ...live("done"), idle: true }, "in-progress", now)).toBe("idle");
  });

  it("long silence is said as such, never as waiting", () => {
    expect(workerState(live("working", now - SILENT_MS + 1000), "needs-human", now)).toBe(
      "working",
    );
    expect(workerState(live("working", now - SILENT_MS), "needs-human", now)).toBe("silent");
  });

  it("a pause and the limit still come first", () => {
    expect(workerState({ ...live("working"), held: true }, undefined, now)).toBe("held");
    expect(workerState({ ...live("needs_you"), limited: true }, undefined, now)).toBe("limit");
  });

  it("the tile carries the times for its hint", () => {
    const w: DispatcherWorker = {
      ...worker(key, "local"),
      live: { state: "working", source: "terminal", signal_at: 5, tool_since: 4 },
    };
    const [tile] = dashboardTiles([w], [], 5000);
    expect(tile).toMatchObject({ signalAt: 5000, toolSince: 4000, fromTerminal: true });
    const [bare] = dashboardTiles([worker(key, "local")], []);
    expect(bare).toMatchObject({ signalAt: null, toolSince: null, fromTerminal: false });
  });
});
