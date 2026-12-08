import { describe, expect, it, vi } from "vitest";

import type {
  IssueModel,
  PlannedRelease,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReason,
  ReleaseReport,
  RepoModel,
} from "../../core/types";
import { releaseProgress, releaseViewState, type ReleaseRepoView } from "./release";
import { canCut } from "./releaseEdit";
import {
  blockerHint,
  bringBlocker,
  followers,
  isMember,
  lateBlockers,
  memberRelease,
  memberRows,
  openPulled,
  plannedRanks,
} from "./releaseMembers";
import { revealState, revealTarget } from "./releaseReveal";
import { entryNodes, itemEntries } from "./releaseTree";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function item(
  number: number,
  state: ReleaseItemState = "open",
  reason: ReleaseReason = "milestone",
  via?: number,
): ReleaseItem {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    state,
    reason,
    ...(via === undefined ? {} : { via }),
  };
}

const pulled = (number: number, via: number, state: ReleaseItemState = "open") =>
  item(number, state, "dependency", via);

// v0.1.0 of the project's own repository as the forge lists it: ten issues in the milestone.
// #494 has three sub-tasks and #1416 a blocker, which the release pulls in without them being in it.
const MEMBERS = [1416, 494, 485, 484, 478, 202, 153, 152, 151, 147] as const;
const DONE = new Set([1416, 202]);
const V010: readonly ReleaseItem[] = [
  ...MEMBERS.map((n) => item(n, DONE.has(n) ? "merged" : n === 494 ? "in-progress" : "open")),
  pulled(495, 494),
  pulled(496, 494, "merged"),
  pulled(497, 494),
  pulled(1420, 1416),
];

const RELEASE: PlannedRelease = { id: 3, title: "v0.1.0", next: true, items: V010 };

function report(items: readonly ReleaseItem[]): ReleaseReport {
  return {
    polled_at: "2026-11-20T10:00:00Z",
    repos: [
      {
        account_id: "acc",
        full_name: "o/gitoodo",
        release: { enabled: true, items, releases: [{ ...RELEASE, items }] },
      },
    ],
  };
}

function view(items: readonly ReleaseItem[]): ReleaseRepoView {
  const state = releaseViewState(report(items));
  if (state.kind !== "ready") throw new Error(state.kind);
  const [repo] = state.repos;
  if (repo === undefined) throw new Error("no repo");
  return repo;
}

function issue(number: number, extra: Partial<IssueModel> = {}): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    labels: [],
    readiness: "ready",
    dependencies: [],
    cycle: false,
    score: 1,
    ...extra,
  };
}

function repoModel(issues: readonly IssueModel[], enabled = true): RepoModel {
  return {
    account_id: "acc",
    full_name: "o/gitoodo",
    state: "active",
    issues,
    release: { enabled, items: V010, releases: [RELEASE] },
  };
}

/** A dependency that joined the release (#1824): a member like any other, listed below `via`. */
const joined = (number: number, via: number, state: ReleaseItemState = "open") =>
  item(number, state, "milestone", via);

/** A dependency in another repo (#1824): shown under its member, never one. */
const foreign = (number: number, via: number, state: ReleaseItemState = "open"): ReleaseItem => ({
  ...item(number, state, "dependency", via),
  repo: "o/lib",
});

// The same release once its dependencies joined (#1824): #494's three sub-tasks and #1416's
// blocker are members now.
const JOINED: readonly ReleaseItem[] = [
  ...MEMBERS.map((n) => item(n, DONE.has(n) ? "merged" : n === 494 ? "in-progress" : "open")),
  joined(495, 494),
  joined(496, 494, "merged"),
  joined(497, 494),
  joined(1420, 1416),
];

describe("counts (#1530, #1824)", () => {
  it("count every member, the dependencies that joined included", () => {
    const repo = view(JOINED);
    expect(repo.progress.total).toBe(14);
    expect(repo.progress.done).toBe(3);
    expect(repo.progress.counts).toEqual({ open: 10, "in-progress": 1, merged: 3, closed: 0 });
  });

  it("leave out what is not in the release, which still holds the close while open", () => {
    const repo = view(V010);
    expect(repo.progress.total).toBe(10);
    const allDone = MEMBERS.map((n) => item(n, "merged"));
    expect(canCut(view([...allDone, pulled(495, 494, "closed")]))).toBe(true);
    expect(canCut(view([...allDone, pulled(495, 494)]))).toBe(false);
    expect(canCut(view([...allDone, foreign(7, 494)]))).toBe(false);
    expect(canCut(view([...allDone, foreign(7, 494, "closed")]))).toBe(true);
    expect(
      openPulled([...allDone, pulled(495, 494), foreign(7, 494), pulled(496, 494, "merged")]),
    ).toBe(2);
    expect(releaseProgress([...allDone, foreign(7, 494)]).total).toBe(10);
  });
});

describe("dependencies below the issue needing them (#1824)", () => {
  it("sit below their issue, members or not; the rows keep their order", () => {
    const rows = memberRows([...JOINED, foreign(7, 494)]);
    expect(rows.map((r) => r.item.number)).toEqual([...MEMBERS]);
    expect(rows.find((r) => r.item.number === 494)?.children.map((i) => i.number)).toEqual([
      495, 496, 497, 7,
    ]);
    expect(rows.find((r) => r.item.number === 1416)?.children.map((i) => i.number)).toEqual([1420]);
  });

  it("go where their row goes: open rows first, finished ones behind N erledigt", () => {
    const key = "acc/o/gitoodo";
    const { active, done, doneCount } = itemEntries(view(JOINED).items);
    const shape = (entries: typeof active) =>
      entries.map((e) => [e.item.number, e.children.map((c) => c.number)]);
    expect(shape(active)).toEqual([
      [147, []],
      [151, []],
      [152, []],
      [153, []],
      [478, []],
      [484, []],
      [485, []],
      // Sorted like every list here: what is still open first.
      [494, [495, 497, 496]],
    ]);
    expect(shape(done)).toEqual([
      [202, []],
      [1416, [1420]],
    ]);
    expect(doneCount).toBe(2);
    const nodes = entryNodes(key, active);
    expect(nodes.slice(-4)).toEqual([
      `release-item:${key}#494`,
      `release-item:${key}#495`,
      `release-item:${key}#497`,
      `release-item:${key}#496`,
    ]);
  });

  it("are rows of their own when the issue needing them is not listed", () => {
    // #2 names a member the search hides; #3 comes from an older core that names none.
    const rows = memberRows([item(1), joined(2, 99), item(3, "open", "dependency")]);
    expect(rows.map((r) => [r.item.number, r.children.length])).toEqual([
      [1, 0],
      [2, 0],
      [3, 0],
    ]);
  });
});

describe("the release chip (#1530)", () => {
  it("only members get it, by their milestone", () => {
    const repo = repoModel([]);
    // In the milestone: the chip.
    expect(memberRelease(repo, issue(494, { milestone: "v0.1.0" }))?.id).toBe(3);
    // Pulled in: in the scope, no milestone of its own.
    expect(
      memberRelease(repo, issue(495, { release: "dependency", release_title: "v0.1.0" })),
    ).toBeUndefined();
    // A label alone never makes one.
    expect(
      memberRelease(repo, issue(77, { release: "label", labels: ["release:next"] })),
    ).toBeUndefined();
    // A milestone that is not an open release (a sprint, a closed one).
    expect(memberRelease(repo, issue(78, { milestone: "Sprint 3" }))).toBeUndefined();
    // Planning off.
    expect(
      memberRelease(repoModel([], false), issue(494, { milestone: "v0.1.0" })),
    ).toBeUndefined();
  });

  it("each member of v0.1.0 has one, nothing it pulls in has", () => {
    const repo = repoModel([]);
    const chips = V010.map((i) =>
      memberRelease(
        repo,
        issue(i.number, isMember(i) ? { milestone: "v0.1.0" } : { release: "dependency" }),
      ),
    ).filter((r) => r !== undefined);
    expect(chips).toHaveLength(10);
  });

  it("opens the release: the repo and the release, next or later, and that row in view", () => {
    const key = "acc/o/gitoodo";
    const next = revealState({}, key, { id: 3 });
    expect(next.state).toEqual({
      "release-repo:acc/o/gitoodo": true,
      "release-rel:acc/o/gitoodo:3": true,
    });
    expect(next.node).toBe("release-rel:acc/o/gitoodo:3");
    const later = revealState({ x: false }, key, { id: 9 });
    expect(later.state).toEqual({
      x: false,
      "release-repo:acc/o/gitoodo": true,
      "release-rel:acc/o/gitoodo:9": true,
    });
    expect(later.node).toBe("release-rel:acc/o/gitoodo:9");
    const raw = JSON.stringify({ node: later.node, at: 1000 });
    expect(revealTarget(raw, 5000)).toBe(later.node);
    expect(revealTarget(raw, 20_000)).toBeNull();
    expect(revealTarget("nonsense", 1000)).toBeNull();
    expect(revealTarget(null, 1000)).toBeNull();
  });
});

describe("the order of dependencies across releases (#2046)", () => {
  const waits = (
    number: number,
    blockers: readonly number[],
    reason: ReleaseReason = "milestone",
  ) => ({
    ...item(number, "open", reason),
    blockers,
  });
  const release = (id: number, items: readonly ReleaseItem[], next = false): PlannedRelease => ({
    id,
    title: `v1.${String(id)}.0`,
    items,
    ...(next ? { next: true } : {}),
  });
  // Next: #249 waits for #2160, which is only shown (it is in v1.2.0); #247 waits for nothing.
  // v1.1.0: #154 waits for #247 and #249. v1.2.0: #2160 and #300, which waits for #154.
  const next = [waits(247, []), waits(249, [2160]), waits(2160, [], "dependency")];
  const releases = [
    release(10, next, true),
    release(11, [waits(154, [247, 249])]),
    release(12, [waits(2160, []), waits(300, [154])]),
  ] as const;

  it("plans the next release first, then the later ones; a dependency it only shows has no place", () => {
    const ranks = plannedRanks(next, releases);
    expect([...ranks.entries()].sort((a, b) => a[0] - b[0])).toEqual([
      [154, 1],
      [247, 0],
      [249, 0],
      [300, 2],
      [2160, 2],
    ]);
  });

  it("names a blocker’s release and assigns just that blocker to the waiting issue’s release", async () => {
    expect(blockerHint(2160, releases[2].title)).toBe("Waiting for #2160 from v1.12.0");
    expect(blockerHint(999, null)).toBe("Waiting for #999 (in no release)");
    invoke.mockResolvedValue([2160]);
    await bringBlocker("acc", "o/r", 2160, null);
    await bringBlocker("acc", "o/r", 2160, releases[1]);
    expect(invoke.mock.calls).toEqual([
      ["release_assign", { account: "acc", repo: "o/r", numbers: [2160], to: { kind: "next" } }],
      [
        "release_assign",
        { account: "acc", repo: "o/r", numbers: [2160], to: { kind: "release", id: 11 } },
      ],
    ]);
  });

  it("flags a blocker planned after the issue that waits for it, or in no release", () => {
    const ranks = plannedRanks(next, releases);
    expect(lateBlockers(waits(249, [2160]), 0, ranks)).toEqual([2160]);
    expect(lateBlockers(waits(154, [247, 249]), 1, ranks)).toEqual([]);
    expect(lateBlockers(waits(1, [999]), 0, ranks)).toEqual([999]);
    expect(lateBlockers(item(2), 0, ranks)).toEqual([]);
  });

  it("names the issues of earlier releases that go along into a later one, transitively", () => {
    expect(followers(247, 2, next, releases)).toEqual([154]);
    expect(followers(247, 1, next, releases)).toEqual([]);
    expect(followers(2160, 3, next, releases)).toEqual([154, 249, 300]);
    expect(followers(247, 0, next, releases)).toEqual([]);
  });
});
