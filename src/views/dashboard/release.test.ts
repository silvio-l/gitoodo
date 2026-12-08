import { describe, expect, it } from "vitest";

import type {
  IssueModel,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReport,
  RepoRelease,
} from "../../core/types";
import {
  isDone,
  openOutside,
  releaseFailure,
  releaseNotice,
  releaseProgress,
  releaseViewState,
  type ReleaseViewState,
} from "./release";

function item(number: number, state: ReleaseItemState): ReleaseItem {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    state,
    reason: "label",
  };
}

function repo(fullName: string, items: readonly ReleaseItem[], enabled = true): RepoRelease {
  return { account_id: "acc", full_name: fullName, release: { enabled, items } };
}

describe("isDone", () => {
  it.each<[ReleaseItemState, boolean]>([
    ["open", false],
    ["in-progress", false],
    ["merged", true],
    ["closed", true],
  ])("%s -> %s", (state, done) => {
    expect(isDone(state)).toBe(done);
  });
});

describe("releaseProgress", () => {
  it.each<[string, readonly ReleaseItemState[], number, number, number]>([
    ["empty release", [], 0, 0, 0],
    ["nothing finished", ["open", "in-progress"], 0, 2, 0],
    ["merged and closed both count", ["open", "merged", "closed"], 2, 3, 67],
    ["all finished", ["merged", "merged"], 2, 2, 100],
    ["rounds to whole percent", ["merged", "open", "open", "open", "open", "open"], 1, 6, 17],
  ])("%s", (_name, states, done, total, percent) => {
    const progress = releaseProgress(states.map((s, i) => item(i + 1, s)));
    expect([progress.done, progress.total, progress.percent]).toEqual([done, total, percent]);
  });

  it("counts every state, absent ones as 0", () => {
    const progress = releaseProgress([item(1, "open"), item(2, "open"), item(3, "closed")]);
    expect(progress.counts).toEqual({ open: 2, "in-progress": 0, merged: 0, closed: 1 });
  });
});

describe("openOutside", () => {
  // #2160 of a later release is listed under its member #254 but not counted: the summary names it.
  it("counts open items the release only lists, never members or finished ones", () => {
    const pulled = (n: number, state: ReleaseItemState): ReleaseItem => ({
      ...item(n, state),
      reason: "dependency",
      via: 254,
    });
    const items = [
      item(161, "open"),
      item(254, "open"),
      item(2039, "in-progress"),
      pulled(2160, "in-progress"),
      pulled(2161, "closed"),
    ];
    expect(releaseProgress(items).total).toBe(3);
    expect(openOutside(items)).toBe(1);
    expect(openOutside(items.slice(0, 3))).toBe(0);
  });
});

describe("releaseViewState", () => {
  const cases: readonly [string, ReleaseReport, unknown][] = [
    ["no repos before the first poll is busy", { polled_at: null, repos: [] }, { kind: "busy" }],
    ["missing polled_at is busy too", { repos: [] }, { kind: "busy" }],
    [
      "no repos after a poll is empty",
      { polled_at: "t", repos: [] },
      { kind: "empty", polledAt: "t" },
    ],
    [
      "repos without polled_at are no first poll",
      { repos: [repo("o/a", [], false)] },
      { kind: "empty", polledAt: null },
    ],
    [
      "planning off is left out",
      { polled_at: "t", repos: [repo("o/a", [item(1, "open")], false)] },
      { kind: "empty", polledAt: "t" },
    ],
  ];
  it.each(cases)("%s", (_name, report, expected) => {
    expect(releaseViewState(report)).toEqual(expected);
  });

  it("sorts repos by name and items by state, then number", () => {
    const state = releaseViewState({
      polled_at: "t",
      repos: [
        repo("o/b", [
          item(5, "closed"),
          item(3, "merged"),
          item(9, "open"),
          item(2, "open"),
          item(4, "in-progress"),
        ]),
        repo("o/a", []),
      ],
    });
    expect(state.kind).toBe("ready");
    if (state.kind !== "ready") return;
    expect(state.repos.map((r) => r.fullName)).toEqual(["o/a", "o/b"]);
    expect(state.repos[1]?.items.map((i) => i.number)).toEqual([2, 9, 4, 3, 5]);
    expect(state.repos[1]?.progress).toMatchObject({ done: 2, total: 5, percent: 40 });
    expect(state.repos[0]?.progress).toMatchObject({ done: 0, total: 0, percent: 0 });
    expect(state.repos[0]?.key).toBe("acc/o/a");
  });
});

describe("releaseViewState for a repository without autopilot", () => {
  it("lists it, marks it without autopilot and keeps the report's issues", () => {
    const issues = [{ number: 7 }] as unknown as readonly IssueModel[];
    const state = releaseViewState({
      polled_at: "t",
      repos: [
        { ...repo("o/on", []), state: "active" },
        { ...repo("o/paused", []), state: "paused" },
        { ...repo("o/off", []), state: "observed", issues },
        { ...repo("o/old", []) },
      ],
    });
    if (state.kind !== "ready") throw new Error(state.kind);
    const byName = new Map(state.repos.map((r) => [r.fullName, r]));
    expect(byName.get("o/off")?.autopilotOff).toBe(true);
    expect(byName.get("o/off")?.autopilotPaused).toBeUndefined();
    expect(byName.get("o/off")?.issues).toBe(issues);
    expect(byName.get("o/paused")?.autopilotOff).toBeUndefined();
    expect(byName.get("o/paused")?.autopilotPaused).toBe(true);
    expect(byName.get("o/on")?.autopilotOff).toBeUndefined();
    expect(byName.get("o/on")?.autopilotPaused).toBeUndefined();
    // A core before the field: as before, with the autopilot's controls.
    expect(byName.get("o/old")?.autopilotOff).toBeUndefined();
    expect(byName.get("o/old")?.autopilotPaused).toBeUndefined();
  });
});

describe("releaseFailure", () => {
  it.each<[unknown, string]>([
    [{ kind: "orchestrator", reason: "cli_missing" }, "cli_missing"],
    [{ kind: "orchestrator", reason: "unreachable" }, "unreachable"],
    [{ kind: "orchestrator", reason: "busy" }, "busy"],
    [{ kind: "orchestrator", reason: "other" }, "unknown"],
    [{ kind: "io", reason: "unreachable" }, "unknown"],
    ["boom", "unknown"],
    [null, "unknown"],
  ])("%j -> %s", (err, reason) => {
    expect(releaseFailure(err)).toBe(reason);
  });
});

describe("releaseNotice", () => {
  const loading: ReleaseViewState = { kind: "loading" };
  const busy: ReleaseViewState = { kind: "busy" };
  const empty: ReleaseViewState = { kind: "empty", polledAt: "t" };

  it("shows loading exactly once and only before the first answer", () => {
    expect(releaseNotice(loading, null, null)).toBe("loading");
    expect(releaseNotice(empty, null, null)).toBeNull();
  });

  it("says busy instead of loading or an error while the classifier cannot answer", () => {
    expect(releaseNotice(busy, null, null)).toBe("busy");
    expect(releaseNotice(loading, "busy", null)).toBe("busy");
    expect(releaseNotice(loading, "busy", "busy")).toBe("busy");
    expect(releaseNotice(empty, "busy", null)).toBe("busy");
  });

  it("leaves a failure the board already names to the board", () => {
    expect(releaseNotice(loading, "unreachable", "unreachable")).toBe("unavailable");
    expect(releaseNotice(loading, "unreachable", null)).toBe("error");
    expect(releaseNotice(empty, "protocol", "unreachable")).toBe("error");
  });
});
