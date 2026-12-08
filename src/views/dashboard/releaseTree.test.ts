import { describe, expect, it } from "vitest";

import { emptyModel, type GroupsModel, type RepoInfo } from "../../core/repoGroups";
import type { IssueModel, ReleaseItem, ReleaseItemState, RepoRelease } from "../../core/types";
import { releaseViewState, type ReleaseRepoView } from "./release";
import {
  buildReleaseTree,
  hasReleaseWork,
  laterReleases,
  looseItems,
  parseReleaseOpen,
  releaseBranchNode,
  releaseDefaultOpen,
  releaseClosedNode,
  releaseDoneNode,
  releaseGroupNode,
  releaseLooseNode,
  releaseNodeOpen,
  releaseRepoNode,
  repoBranches,
  setReleaseOpen,
  withLoose,
  splitDone,
  treeKeyStep,
  FAVORITES_NODE,
  releaseOwnerNode,
  type ReleaseNode,
  type TreeKeyNode,
} from "./releaseTree";
import type { SidebarLayout } from "../sidebar/sidebarOrder";

function item(number: number, state: ReleaseItemState): ReleaseItem {
  return { number, title: `Issue ${String(number)}`, html_url: "u", state, reason: "label" };
}

function repo(fullName: string, states: readonly ReleaseItemState[]): RepoRelease {
  return {
    account_id: "acc",
    full_name: fullName,
    release: { enabled: true, items: states.map((s, i) => item(i + 1, s)) },
  };
}

function views(...repos: RepoRelease[]): readonly ReleaseRepoView[] {
  const state = releaseViewState({ polled_at: "t", repos });
  if (state.kind !== "ready") throw new Error(state.kind);
  return state.repos;
}

const names = (list: readonly ReleaseRepoView[]) => list.map((r) => r.fullName);

describe("splitDone", () => {
  it("keeps open and in-progress items apart from merged and closed ones, in order", () => {
    const items = [item(2, "open"), item(4, "in-progress"), item(3, "merged"), item(5, "closed")];
    const { active, done } = splitDone(items);
    expect(active.map((i) => i.number)).toEqual([2, 4]);
    expect(done.map((i) => i.number)).toEqual([3, 5]);
  });

  it("handles a release with nothing finished or nothing left", () => {
    expect(splitDone([item(1, "open")]).done).toEqual([]);
    expect(splitDone([item(1, "closed")]).active).toEqual([]);
    expect(splitDone([])).toEqual({ active: [], done: [] });
  });
});

/** The sidebar's view of the repos, as the shared workspace has it. */
function info(key: string, activity: number | null = null): RepoInfo {
  const [account = "", owner = "", name = ""] = key.split("/");
  return {
    key,
    account,
    forge: "forge.example",
    kind: "gitea",
    owner,
    name,
    fullName: `${owner}/${name}`,
    state: "active",
    activity,
  };
}

function layout(
  groups: GroupsModel = emptyModel(),
  repos: readonly RepoInfo[] = [],
  favorites: readonly string[] = [],
): SidebarLayout {
  return { groups, repos, favorites };
}

/** The tree as text: sections with their children, repos by their shown name. */
function shape(nodes: readonly ReleaseNode[]): unknown[] {
  return nodes.map((n) =>
    n.kind === "repo" ? n.display : { [`${n.section}:${n.name}`]: shape(n.children) },
  );
}

describe("buildReleaseTree", () => {
  const repos = views(
    repo("o/c", ["open"]),
    repo("o/a", ["open", "merged"]),
    repo("o/idle", []),
    repo("o/b", ["closed"]),
  );
  const sidebar = ["acc/o/a", "acc/o/b", "acc/o/c", "acc/o/idle"].map((k) => info(k));

  it("without groups: every repo flat, as the sidebar lists one owner; idle ones in place", () => {
    const tree = buildReleaseTree(repos, layout(emptyModel(), sidebar));
    expect(shape(tree.nodes)).toEqual(["a", "b", "c", "idle"]);
    expect(tree.planned).toBe(3);
  });

  it("follows the sidebar groups and their manual order; empty groups drop out", () => {
    const groups: GroupsModel = {
      version: 1,
      order: [],
      sort: "manual",
      groups: [
        { id: "g1", name: "Work", repos: ["acc/o/c", "acc/o/a", "acc/o/idle"] },
        { id: "g2", name: "Empty", repos: ["acc/gone/x"] },
      ],
    };
    const tree = buildReleaseTree(repos, layout(groups, sidebar));
    expect(shape(tree.nodes)).toEqual([{ "group:Work": ["c", "a", "idle"] }, "b"]);
    expect(tree.nodes[0]?.kind === "section" && tree.nodes[0].id).toBe(releaseGroupNode("g1"));
  });

  it("keeps a group inside another group nested, not as a section of its own", () => {
    const groups: GroupsModel = {
      version: 1,
      order: [],
      sort: "manual",
      groups: [
        { id: "apps", name: "Apps", repos: ["acc/o/b"] },
        { id: "inner", name: "Inner", repos: ["acc/o/a"], parent: "apps" },
        { id: "lonely", name: "Lonely", repos: [], parent: "apps" },
      ],
    };
    const tree = buildReleaseTree(repos, layout(groups, sidebar));
    expect(shape(tree.nodes)).toEqual([
      { "group:Apps": [{ "group:Inner": ["a"] }, "b"] },
      "c",
      "idle",
    ]);
    const apps = tree.nodes[0];
    expect(apps?.kind === "section" && names(apps.repos)).toEqual(["o/a", "o/b"]);
  });

  it("sorts like the sidebar: by name, or by activity", () => {
    const groups = (sort: GroupsModel["sort"]): GroupsModel => ({
      version: 1,
      order: [],
      sort,
      groups: [{ id: "g1", name: "Work", repos: ["acc/o/c", "acc/o/a", "acc/o/b"] }],
    });
    const busy = [info("acc/o/a", 1), info("acc/o/b", 3), info("acc/o/c", 2)];
    expect(shape(buildReleaseTree(repos, layout(groups("alphabetical"), busy)).nodes)).toEqual([
      { "group:Work": ["a", "b", "c"] },
      "idle",
    ]);
    expect(shape(buildReleaseTree(repos, layout(groups("activity"), busy)).nodes)).toEqual([
      { "group:Work": ["b", "c", "a"] },
      "idle",
    ]);
  });

  it("puts the favourites on top in the user's order and does not repeat them", () => {
    const groups: GroupsModel = {
      version: 1,
      order: [],
      sort: "manual",
      groups: [{ id: "g1", name: "Work", repos: ["acc/o/a", "acc/o/c"] }],
    };
    const tree = buildReleaseTree(repos, layout(groups, sidebar, ["acc/o/c", "acc/o/b"]));
    expect(shape(tree.nodes)).toEqual([
      { "favorites:": ["c", "b"] },
      { "group:Work": ["a"] },
      "idle",
    ]);
    expect(tree.nodes[0]?.kind === "section" && tree.nodes[0].id).toBe(FAVORITES_NODE);
    expect(tree.planned).toBe(3);
  });

  it("shows loose repos of several owners under their owner, like the sidebar", () => {
    const mixed = views(repo("x/one", ["open"]), repo("y/two", ["open"]));
    const tree = buildReleaseTree(
      mixed,
      layout(emptyModel(), [info("acc/x/one"), info("acc/y/two")]),
    );
    expect(shape(tree.nodes)).toEqual([{ "owner:x": ["one"] }, { "owner:y": ["two"] }]);
    expect(tree.nodes[0]?.kind === "section" && tree.nodes[0].id).toBe(
      releaseOwnerNode("acc", "x"),
    );
  });

  it("names the owner in a group of mixed owners, as the sidebar does", () => {
    const mixed = views(repo("x/one", ["open"]), repo("y/two", ["open"]));
    const groups: GroupsModel = {
      version: 1,
      order: [],
      sort: "manual",
      groups: [{ id: "g", name: "Mixed", repos: ["acc/x/one", "acc/y/two"] }],
    };
    const tree = buildReleaseTree(mixed, layout(groups, [info("acc/x/one"), info("acc/y/two")]));
    expect(shape(tree.nodes)).toEqual([{ "group:Mixed": ["x/one", "y/two"] }]);
  });

  it("lists a release repo the sidebar does not know yet among the loose repos", () => {
    const tree = buildReleaseTree(repos, layout(emptyModel(), [info("acc/o/c")]));
    expect(shape(tree.nodes)).toEqual(["c", "a", "b", "idle"]);
  });

  it("lists a repo with nothing planned but counts no planned repo", () => {
    const tree = buildReleaseTree(views(repo("o/x", [])), layout());
    expect(shape(tree.nodes)).toEqual(["x"]);
    expect(tree.planned).toBe(0);
  });
});

describe("open state", () => {
  it('shows the sections; repos, releases, "Ohne Release" and finished items start closed', () => {
    expect(releaseDefaultOpen(releaseGroupNode("g1"))).toBe(true);
    expect(releaseDefaultOpen(FAVORITES_NODE)).toBe(true);
    expect(releaseDefaultOpen(releaseOwnerNode("acc", "o"))).toBe(true);
    const branch = releaseBranchNode("acc/o/a", 2);
    for (const id of [
      releaseRepoNode("acc/o/a"),
      releaseBranchNode("acc/o/a", null),
      branch,
      releaseLooseNode("acc/o/a"),
      releaseDoneNode(branch),
      // The closed releases show on demand only (#1419).
      releaseClosedNode("acc/o/a"),
    ]) {
      expect(releaseDefaultOpen(id)).toBe(false);
    }
  });

  it("a remembered choice wins over the default, in both directions", () => {
    const branch = releaseBranchNode("acc/o/a", 2);
    const shown = setReleaseOpen({}, branch, true);
    expect(releaseNodeOpen(branch, shown)).toBe(true);
    const closed = setReleaseOpen(shown, releaseOwnerNode("acc", "o"), false);
    expect(releaseNodeOpen(releaseOwnerNode("acc", "o"), closed)).toBe(false);
    expect(releaseNodeOpen(branch, closed)).toBe(true);
    expect(releaseNodeOpen(releaseLooseNode("acc/o/a"), closed)).toBe(false);
  });

  it("keeps what is open across a reload, as the stored text", () => {
    const state = setReleaseOpen(setReleaseOpen({}, releaseRepoNode("acc/o/a"), true), "x", false);
    const back = parseReleaseOpen(JSON.stringify(state));
    expect(releaseNodeOpen(releaseRepoNode("acc/o/a"), back)).toBe(true);
    expect(releaseNodeOpen("x", back)).toBe(false);
  });

  it.each<[string | null, Record<string, boolean>]>([
    [null, {}],
    ["", {}],
    ["nope", {}],
    ["[1]", {}],
    ["null", {}],
    ['{"a":true,"b":"yes","c":false}', { a: true, c: false }],
  ])("parses %j", (raw, expected) => {
    expect(parseReleaseOpen(raw)).toEqual(expected);
  });
});

describe("treeKeyStep", () => {
  // section (open) > repo (open) > item, done (closed); idle (closed)
  const nodes: readonly TreeKeyNode[] = [
    { id: "s", level: 1, expanded: true },
    { id: "r", level: 2, expanded: true },
    { id: "i", level: 3, expanded: null },
    { id: "d", level: 3, expanded: false },
    { id: "idle", level: 1, expanded: false },
  ];

  it.each<[string, number, unknown]>([
    ["ArrowDown", 0, { focus: 1 }],
    ["ArrowDown", 4, { focus: 4 }],
    ["ArrowUp", 0, { focus: 0 }],
    ["ArrowUp", 3, { focus: 2 }],
    ["Home", 3, { focus: 0 }],
    ["End", 1, { focus: 4 }],
    ["ArrowRight", 0, { focus: 1 }],
    ["ArrowRight", 3, { toggle: "d", open: true }],
    ["ArrowRight", 2, null],
    ["ArrowLeft", 1, { toggle: "r", open: false }],
    ["ArrowLeft", 2, { focus: 1 }],
    ["ArrowLeft", 3, { focus: 1 }],
    ["ArrowLeft", 4, null],
    ["x", 0, null],
  ])("%s on node %i", (key, index, move) => {
    expect(treeKeyStep(key, nodes, index)).toEqual(move);
  });

  it("swaps the horizontal keys in right-to-left text", () => {
    expect(treeKeyStep("ArrowLeft", nodes, 3, true)).toEqual({ toggle: "d", open: true });
    expect(treeKeyStep("ArrowRight", nodes, 2, true)).toEqual({ focus: 1 });
  });

  it("does not enter an open node without visible children", () => {
    const flat: TreeKeyNode[] = [
      { id: "a", level: 1, expanded: true },
      { id: "b", level: 1, expanded: false },
    ];
    expect(treeKeyStep("ArrowRight", flat, 0)).toBeNull();
    expect(treeKeyStep("ArrowRight", flat, 5)).toBeNull();
  });
});

describe("later releases", () => {
  it("a repo with only a later release has release work and lists that release", () => {
    const [view] = views({
      account_id: "acc",
      full_name: "o/later",
      release: {
        enabled: true,
        items: [],
        releases: [
          { id: 1, title: "v1.4.0", next: true, items: [] },
          { id: 2, title: "v1.5.0", items: [item(7, "open")] },
        ],
      },
    });
    if (view === undefined) throw new Error("no view");
    expect(laterReleases(view).map((r) => r.title)).toEqual(["v1.5.0"]);
    expect(hasReleaseWork(view)).toBe(true);
    expect(buildReleaseTree([view], layout()).planned).toBe(1);
  });

  it("a repo with empty releases only has no release work", () => {
    const [view] = views({
      account_id: "acc",
      full_name: "o/idle",
      release: { enabled: true, items: [], releases: [{ id: 3, title: "v2", items: [] }] },
    });
    if (view === undefined) throw new Error("no view");
    expect(hasReleaseWork(view)).toBe(false);
    expect(buildReleaseTree([view], layout()).planned).toBe(0);
  });
});

function issue(number: number, extra: Partial<IssueModel> = {}): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: "u",
    labels: [],
    readiness: "ready",
    dependencies: [],
    score: 0,
    ...extra,
  } as IssueModel;
}

/** A repo with v1.4.0 (next: #1, #2), v1.5.0 (#3) and the dependency #4 pulled into v1.4.0. */
function planned(): ReleaseRepoView {
  const [view] = views({
    account_id: "acc",
    full_name: "o/app",
    release: {
      enabled: true,
      items: [
        item(1, "open"),
        item(2, "in-progress"),
        { ...item(4, "open"), reason: "dependency" },
      ],
      releases: [
        { id: 1, title: "v1.4.0", next: true, items: [item(1, "open"), item(2, "in-progress")] },
        { id: 2, title: "v1.5.0", items: [item(3, "open")] },
      ],
    },
  });
  if (view === undefined) throw new Error("no view");
  return view;
}

describe("repoBranches", () => {
  it('lists the next release first, then the later ones, then "Ohne Release"', () => {
    const repo = withLoose(planned(), [issue(1), issue(3), issue(5)]);
    const { releases, loose, direct } = repoBranches(repo);
    expect(releases.map((b) => [b.id, b.release?.title, b.next])).toEqual([
      [releaseBranchNode("acc/o/app", 1), "v1.4.0", true],
      [releaseBranchNode("acc/o/app", 2), "v1.5.0", false],
    ]);
    expect(releases[0]?.items.map((i) => i.number).sort()).toEqual([1, 2, 4]);
    expect(loose?.id).toBe(releaseLooseNode("acc/o/app"));
    expect(loose?.items.map((i) => i.number)).toEqual([5]);
    expect(direct).toEqual([]);
  });

  it('leaves out "Ohne Release" while the issues of the repo are not known', () => {
    expect(repoBranches(withLoose(planned(), null)).loose).toBeNull();
  });

  it('keeps an empty "Ohne Release" once the issues are known, so the node says so', () => {
    expect(repoBranches(withLoose(planned(), [issue(1)])).loose?.items).toEqual([]);
  });

  it("names a next release without a version while `release:next` gives it issues", () => {
    const [view] = views(repo("o/x", ["open"]));
    if (view === undefined) throw new Error("no view");
    const { releases } = repoBranches(view);
    expect(releases.map((b) => [b.id, b.release, b.next])).toEqual([
      [releaseBranchNode("acc/o/x", null), null, true],
    ]);
  });

  it("lists the issues of a repo without any release directly, without a lone node", () => {
    const [view] = views(repo("o/x", []));
    if (view === undefined) throw new Error("no view");
    const { releases, loose, direct } = repoBranches(withLoose(view, [issue(7), issue(8)]));
    expect(releases).toEqual([]);
    expect(loose).toBeNull();
    expect(direct.map((i) => i.number)).toEqual([7, 8]);
  });
});

describe("looseItems", () => {
  it("is unknown while the board has no issues for the repo", () => {
    expect(looseItems(planned(), null)).toBeUndefined();
  });

  it("holds every open issue no release lists, members and pulled ones alike", () => {
    const loose = looseItems(
      planned(),
      [1, 2, 3, 4, 5, 6].map((n) => issue(n)),
    );
    expect(loose?.map((i) => i.number)).toEqual([5, 6]);
  });

  it("keeps an issue of another repo with the same number apart", () => {
    const base = planned();
    const foreign = { ...item(5, "open"), repo: "other/lib", reason: "dependency" as const };
    const repo = { ...base, items: [...base.items, foreign] };
    expect(looseItems(repo, [issue(5)])?.map((i) => i.number)).toEqual([5]);
  });

  it("maps the board's state, the open blockers of the same repo and its order", () => {
    const loose = looseItems(planned(), [
      issue(5, { readiness: "in-progress", score: 1, labels: ["bug"] }),
      issue(6, { readiness: "in-review", score: 3 }),
      issue(7, { dependencies: ["o/app#5", "o/app#99", "other/x#6", "o/app#1"], score: 2 }),
    ]);
    expect(loose).toEqual([
      {
        number: 5,
        title: "Issue 5",
        html_url: "u",
        state: "in-progress",
        reason: "label",
        labels: ["bug"],
        queue: 2,
      },
      {
        number: 6,
        title: "Issue 6",
        html_url: "u",
        state: "in-progress",
        reason: "label",
        queue: 0,
      },
      {
        number: 7,
        title: "Issue 7",
        html_url: "u",
        state: "open",
        reason: "label",
        blockers: [5],
        queue: 1,
      },
    ]);
  });

  it("drops the issues again once the board forgets them", () => {
    const repo = withLoose(planned(), [issue(5)]);
    expect(repo.loose).toHaveLength(1);
    expect(withLoose(repo, null).loose).toBeUndefined();
  });
});
