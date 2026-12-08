import { describe, expect, it } from "vitest";
import type { ReadinessItem } from "../../core/api";
import type { DispatcherStatusReply, IssueModel, ReadModel } from "../../core/types";
import {
  START_WORKERS,
  activeKeys,
  addLabels,
  commonFallback,
  filterTargets,
  firstState,
  mergeFallback,
  NO_LABELS,
  proposedWorkers,
  readyCount,
  setAll,
  shownKeys,
  stateAction,
  suggestIssue,
} from "./firstRun";

const targets = [
  { account: "a", repo: "o/app" },
  { account: "a", repo: "o/site" },
  { account: "b", repo: "x/tools" },
];

function issue(number: number, readiness: IssueModel["readiness"], score = 0): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: "",
    labels: [],
    readiness,
    dependencies: [],
    cycle: false,
    score,
  };
}

function model(
  repos: readonly { state: "observed" | "paused" | "active"; issues: IssueModel[] }[],
): ReadModel {
  return {
    polled_at: "",
    repos: repos.map((r, i) => ({ account_id: "a", full_name: `o/r${String(i)}`, ...r })),
  };
}

function status(workers: number, max = 2, queued = 0): DispatcherStatusReply {
  return {
    state: "running",
    status: { workers, max_workers: max, queued },
  } as unknown as DispatcherStatusReply;
}

describe("proposedWorkers (#337)", () => {
  it("starts small: the stored count, but at most the start value", () => {
    expect(START_WORKERS).toBeLessThanOrEqual(2);
    expect(proposedWorkers("8")).toBe(String(START_WORKERS));
    expect(proposedWorkers("1")).toBe("1");
    expect(proposedWorkers(" 2 ")).toBe("2");
  });
  it("proposes the start value for an unreadable count", () => {
    expect(proposedWorkers("")).toBe(String(START_WORKERS));
    expect(proposedWorkers("0")).toBe(String(START_WORKERS));
    expect(proposedWorkers("x")).toBe(String(START_WORKERS));
    expect(proposedWorkers(null)).toBe(String(START_WORKERS));
  });
});

describe("repo picking (#337)", () => {
  it("ticks nothing on a first run and what already works on a re-run", () => {
    expect(activeKeys(targets, {}).size).toBe(0);
    const keys = activeKeys(targets, { a: { "o/app": "active", "o/site": "paused" } });
    expect([...keys]).toEqual(["a/o/app"]);
  });
  it("keeps the ticks of an earlier visit when the step is shown again", () => {
    const active = new Set(["a/o/app"]);
    expect([...shownKeys(targets, active, null)]).toEqual(["a/o/app"]);
    // Ticked before, then back and forward: the earlier ticks win, also an empty choice.
    expect([...shownKeys(targets, active, new Set(["a/o/site", "a/gone/repo"]))]).toEqual([
      "a/o/site",
    ]);
    expect(shownKeys(targets, active, new Set()).size).toBe(0);
  });
  it("keeps a repo the user unticked when going back to the step (#1130)", () => {
    const active = new Set(["a/o/app", "a/o/site", "b/x/tools"]);
    const picked = new Set(["a/o/app", "b/x/tools"]);
    const shown = shownKeys(targets, active, picked);
    expect(shown.size).toBe(2);
    expect(shown.has("a/o/site")).toBe(false);
  });
  it("searches by name and switches all shown on or off", () => {
    expect(filterTargets(targets, "  ").length).toBe(3);
    expect(filterTargets(targets, "SITE")).toEqual([{ account: "a", repo: "o/site" }]);
    const on = setAll(new Set(), filterTargets(targets, "o/"), true);
    expect([...on]).toEqual(["a/o/app", "a/o/site"]);
    expect([...setAll(on, [{ account: "a", repo: "o/app" }], false)]).toEqual(["a/o/site"]);
  });
  it("switches on only picked repos and takes unpicked ones back to read-only", () => {
    expect(stateAction(true, undefined)).toBe("adopt");
    expect(stateAction(true, "observed")).toBe("adopt");
    expect(stateAction(true, "paused")).toBe("active");
    expect(stateAction(true, "active")).toBe("keep");
    expect(stateAction(false, "active")).toBe("observe");
    expect(stateAction(false, "paused")).toBe("observe");
    expect(stateAction(false, "observed")).toBe("keep");
    expect(stateAction(false, undefined)).toBe("keep");
  });
});

describe("label tally", () => {
  it("adds the counts of every repo", () => {
    const sum = addLabels(addLabels(NO_LABELS, { renamed: 2, kept: 1 }), { created: 3 });
    expect(sum).toEqual({ renamed: 2, created: 3, kept: 1 });
  });
});

describe("merge styles (#367, #383)", () => {
  const item = (state: string, detail: string | null): ReadinessItem =>
    ({ id: "merge-styles", state, reason: null, detail, fixable: false }) as ReadinessItem;
  it("reads the fallback only where the configured style is refused", () => {
    expect(mergeFallback([item("needs-change", "fast-forward")])).toBe("fast-forward");
    expect(mergeFallback([item("ok", "squash")])).toBeNull();
    expect(mergeFallback([item("needs-change", null)])).toBeNull();
    expect(mergeFallback([])).toBeNull();
  });
  it("preselects one global style only when every checked repo needs the same", () => {
    expect(commonFallback(["fast-forward", "fast-forward"], 2)).toBe("fast-forward");
    expect(commonFallback(["fast-forward", null], 2)).toBeNull();
    expect(commonFallback(["fast-forward", "rebase"], 2)).toBeNull();
    expect(commonFallback([], 0)).toBeNull();
  });
});

describe("first job (#337)", () => {
  it("says the dispatcher is missing before anything else", () => {
    expect(firstState(null, null)).toEqual({ kind: "offline" });
    expect(firstState({ state: "offline" } as unknown as DispatcherStatusReply, null)).toEqual({
      kind: "offline",
    });
  });
  it("says no repo is switched on, with the workers still ready", () => {
    const m = model([{ state: "observed", issues: [issue(1, "ready")] }]);
    expect(firstState(status(0), m)).toEqual({ kind: "no_repo", free: 2, max: 2 });
  });
  it("waits for released issues in active repos only", () => {
    const m = model([
      { state: "active", issues: [issue(1, "ready"), issue(2, "needs-approval")] },
      { state: "observed", issues: [issue(3, "ready")] },
    ]);
    expect(readyCount(m)).toBe(1);
    expect(firstState(status(0, 2), m)).toEqual({
      kind: "waiting",
      free: 2,
      max: 2,
      ready: 1,
      repos: 1,
    });
  });
  it("shows running workers and the queue", () => {
    const m = model([{ state: "active", issues: [] }]);
    expect(firstState(status(1, 2, 3), m)).toEqual({
      kind: "working",
      running: 1,
      max: 2,
      queued: 3,
    });
  });
  it("suggests the best-scored issue waiting for a release in an active repo", () => {
    const m = model([
      { state: "observed", issues: [issue(9, "needs-approval", 99)] },
      {
        state: "active",
        issues: [
          issue(1, "needs-approval", 10),
          issue(2, "needs-clarification", 30),
          issue(3, "ready", 50),
        ],
      },
    ]);
    expect(suggestIssue(m)?.issue.number).toBe(2);
    expect(suggestIssue(model([{ state: "active", issues: [issue(1, "ready")] }]))).toBeNull();
    expect(suggestIssue(null)).toBeNull();
  });
});
