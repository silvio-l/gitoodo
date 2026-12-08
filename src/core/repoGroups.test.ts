import { describe, expect, it } from "vitest";
import {
  activityOf,
  createGroup,
  deleteGroup,
  deriveTree,
  emptyFilters,
  emptyModel,
  loadGroups,
  renameRepo,
  canNest,
  childGroups,
  groupPath,
  moveGroupBy,
  moveRepo,
  nestGroup,
  placeGroup,
  moveRepoBy,
  parse,
  placeRepo,
  reconcile,
  renameGroup,
  restoreGroup,
  repoInfos,
  repoKey,
  saveGroups,
  serialize,
  setSort,
  STORAGE_KEY,
  type GroupsModel,
  type RepoInfo,
} from "./repoGroups";
import type { AccountConfig, RepoModel } from "./types";

const ACCOUNTS: AccountConfig[] = [
  { id: "a1", kind: "gitea", label: "NAS", base_url: "https://forgejo.test", login: "x" },
  { id: "a2", kind: "github", label: "GH", base_url: "https://github.test", login: "y" },
];
const model = (account: string, full: string, state: RepoModel["state"] = "active"): RepoModel => ({
  account_id: account,
  full_name: full,
  state,
  issues: [],
});
const ACT = new Map([
  [repoKey("a1", "me/beta"), 300],
  [repoKey("a1", "me/alpha"), 100],
]);
const REPOS: RepoInfo[] = repoInfos(
  ACCOUNTS,
  [
    model("a1", "me/gamma"),
    model("a1", "me/alpha", "paused"),
    model("a1", "me/beta"),
    model("a2", "org/delta", "observed"),
    model("zz", "x/unknown-account"),
  ],
  ACT,
);
const K = (full: string, account = "a1"): string => repoKey(account, full);

function build(): { m: GroupsModel; g1: string; g2: string } {
  const a = createGroup(emptyModel(), "Work");
  const b = createGroup(a.model, "Play");
  let m = b.model;
  const g1 = a.id ?? "";
  const g2 = b.id ?? "";
  m = moveRepo(m, K("me/gamma"), g1);
  m = moveRepo(m, K("me/alpha"), g1);
  m = moveRepo(m, K("me/beta"), g1);
  return { m, g1, g2 };
}
const names = (list: readonly RepoInfo[]): string[] => list.map((r) => r.fullName);

describe("repo identity", () => {
  it("joins accounts, drops unknown accounts, keeps forge host and owner", () => {
    expect(REPOS).toHaveLength(4);
    const d = REPOS.find((r) => r.name === "delta");
    expect(d).toMatchObject({ key: "a2/org/delta", forge: "github.test", owner: "org" });
    expect(activityOf({ issues: [{ last_movement: "2026-01-01T00:00:00Z" } as never] })).toBe(
      Date.parse("2026-01-01T00:00:00Z"),
    );
    expect(activityOf({})).toBeNull();
  });
});

describe("operations", () => {
  it("creates, renames, reorders and deletes groups; repos become ungrouped", () => {
    const { m, g1, g2 } = build();
    expect(createGroup(m, "  ").id).toBeNull();
    expect(renameGroup(m, g2, "Fun").groups[1]?.name).toBe("Fun");
    expect(moveGroupBy(m, g2, -1).groups.map((g) => g.id)).toEqual([g2, g1]);
    expect(moveGroupBy(m, g1, -1)).toBe(m);
    const after = deleteGroup(m, g1);
    expect(after.groups.map((g) => g.id)).toEqual([g2]);
    const tree = deriveTree(after, REPOS);
    expect(names(tree.ungrouped).sort()).toEqual(["me/alpha", "me/beta", "me/gamma", "org/delta"]);
  });

  it("moves repos between groups, to ungrouped and within a group", () => {
    const { m, g1, g2 } = build();
    const moved = moveRepo(m, K("me/beta"), g2);
    expect(moved.groups[0]?.repos).toEqual([K("me/gamma"), K("me/alpha")]);
    expect(moved.groups[1]?.repos).toEqual([K("me/beta")]);
    expect(moveRepo(moved, K("me/beta"), null).groups[1]?.repos).toEqual([]);
    expect(moveRepoBy(m, K("me/beta"), -1).groups[0]?.repos).toEqual([
      K("me/gamma"),
      K("me/beta"),
      K("me/alpha"),
    ]);
    expect(moveRepoBy(m, K("me/gamma"), -1)).toBe(m);
    expect(moveRepo(m, K("me/beta"), "nope")).toBe(m);
    expect(groupOfFirst(m, g1)).toBe(K("me/gamma"));
  });
});
const groupOfFirst = (m: GroupsModel, id: string): string | undefined =>
  m.groups.find((g) => g.id === id)?.repos[0];

describe("reconcile and sort", () => {
  it("drops vanished repos lazily, keeps groups, ignores an empty live list", () => {
    const { m } = build();
    const live = REPOS.filter((r) => r.name !== "beta");
    const r = reconcile(m, live);
    expect(r.groups[0]?.repos).toEqual([K("me/gamma"), K("me/alpha")]);
    expect(r.groups).toHaveLength(2);
    expect(reconcile(m, [])).toBe(m);
    const filled = reconcile(m, REPOS);
    expect(filled.order).toEqual([K("org/delta", "a2")]);
    expect(reconcile(filled, REPOS)).toBe(filled);
    // a repo added later shows up ungrouped
    expect(names(deriveTree(m, REPOS).ungrouped)).toEqual(["org/delta"]);
  });

  it("sorts without destroying the manual order", () => {
    const { m, g1 } = build();
    const work = (model: GroupsModel) =>
      names(deriveTree(model, REPOS).groups.find((g) => g.id === g1)?.repos ?? []);
    expect(work(m)).toEqual(["me/gamma", "me/alpha", "me/beta"]);
    expect(work(setSort(m, "alphabetical"))).toEqual(["me/alpha", "me/beta", "me/gamma"]);
    expect(work(setSort(m, "activity"))).toEqual(["me/beta", "me/alpha", "me/gamma"]);
    expect(work(setSort(setSort(m, "activity"), "manual"))).toEqual([
      "me/gamma",
      "me/alpha",
      "me/beta",
    ]);
  });

  it("orders the groups by the sort as well, nested ones among their siblings (#1810)", () => {
    const { m } = build();
    // Stored order: Work, Play; a nested pair under Work in the order Zulu, Alpha.
    const z = createGroup(m, "Zulu");
    const a = createGroup(z.model, "Alpha");
    let n = nestGroup(
      nestGroup(a.model, z.id ?? "", m.groups[0]?.id ?? ""),
      a.id ?? "",
      m.groups[0]?.id ?? "",
    );
    n = moveRepo(n, K("org/delta", "a2"), z.id ?? "");
    const order = (model: GroupsModel) =>
      deriveTree(model, REPOS).groups.map((g) => `${"-".repeat(g.depth)}${g.name}`);
    expect(order(n)).toEqual(["Work", "-Zulu", "-Alpha", "Play"]);
    expect(order(setSort(n, "alphabetical"))).toEqual(["Play", "Work", "-Alpha", "-Zulu"]);
    // By the newest movement inside: Work holds beta; groups without any movement go last,
    // among themselves by name.
    expect(order(setSort(n, "activity"))).toEqual(["Work", "-Alpha", "-Zulu", "Play"]);
    // The stored order is untouched.
    expect(order(setSort(setSort(n, "alphabetical"), "manual"))).toEqual(order(n));
  });
});

describe("filters", () => {
  it("filters by forge, account, owner, state and text; reports empty", () => {
    const { m } = build();
    const f = emptyFilters();
    expect(deriveTree(m, REPOS, f)).toMatchObject({ filtersActive: false, empty: false, shown: 4 });
    const t = deriveTree(m, REPOS, { ...f, states: ["paused"] });
    expect(names(t.groups[0]?.repos ?? [])).toEqual(["me/alpha"]);
    expect(t.groups).toHaveLength(1);
    expect(deriveTree(m, REPOS, { ...f, forges: ["github.test"] }).ungrouped).toHaveLength(1);
    expect(deriveTree(m, REPOS, { ...f, accounts: ["a1"] }).shown).toBe(3);
    expect(deriveTree(m, REPOS, { ...f, owners: ["org"] }).shown).toBe(1);
    expect(deriveTree(m, REPOS, { ...f, search: " BET " }).shown).toBe(1);
    const none = deriveTree(m, REPOS, { ...f, search: "zzz" });
    expect(none).toMatchObject({ empty: true, filtersActive: true, shown: 0, total: 4 });
  });

  it("narrows to favourites and to repos with open work; showing hidden ones narrows nothing", () => {
    const { m } = build();
    const f = emptyFilters();
    const marks = { favorites: new Set([K("me/beta")]), busy: new Set([K("org/delta", "a2")]) };
    const fav = deriveTree(m, REPOS, { ...f, favorites: true }, marks);
    expect(fav).toMatchObject({ filtersActive: true, shown: 1 });
    expect(names(fav.groups[0]?.repos ?? [])).toEqual(["me/beta"]);
    expect(names(deriveTree(m, REPOS, { ...f, work: true }, marks).ungrouped)).toEqual([
      "org/delta",
    ]);
    expect(deriveTree(m, REPOS, { ...f, favorites: true, work: true }, marks).empty).toBe(true);
    expect(deriveTree(m, REPOS, { ...f, showHidden: true }, marks)).toMatchObject({
      filtersActive: false,
      shown: 4,
    });
  });

  it("stays cheap on many repos", () => {
    const many: RepoInfo[] = Array.from({ length: 5000 }, (_, i) => ({
      key: `a1/o/r${i}`,
      account: "a1",
      forge: "forgejo.test",
      kind: "gitea",
      owner: "o",
      name: `r${i}`,
      fullName: `o/r${i}`,
      state: "active",
      activity: i,
    }));
    const t0 = performance.now();
    const t = deriveTree(setSort(emptyModel(), "alphabetical"), many, {
      ...emptyFilters(),
      search: "r4",
    });
    expect(t.shown).toBeGreaterThan(0);
    expect(performance.now() - t0).toBeLessThan(500);
  });
});

describe("persistence", () => {
  it("round-trips through storage", () => {
    const { m } = build();
    const store = new Map<string, string>();
    saveGroups(setSort(m, "activity"), { setItem: (k, v) => void store.set(k, v) });
    expect(store.has(STORAGE_KEY)).toBe(true);
    const back = loadGroups({ getItem: (k) => store.get(k) ?? null });
    expect(back).toEqual(setSort(m, "activity"));
    expect(parse(serialize(m))).toEqual(m);
  });

  it("never throws on corrupt or old data", () => {
    expect(parse("{not json")).toEqual(emptyModel());
    expect(parse(null)).toEqual(emptyModel());
    expect(parse('{"version":0,"groups":[]}')).toEqual(emptyModel());
    expect(parse('{"version":1,"groups":"x"}')).toEqual(emptyModel());
    const messy = parse(
      JSON.stringify({
        version: 1,
        sort: "bogus",
        groups: [
          { id: "g1", name: "A", repos: ["k", "k", 5] },
          { id: "g1", name: "dup", repos: [] },
          { id: "g2", name: "B", repos: ["k", "j"] },
          { id: "g3", name: " ", repos: [] },
          null,
        ],
      }),
    );
    expect(messy).toEqual({
      version: 1,
      sort: "manual",
      groups: [
        { id: "g1", name: "A", repos: ["k"] },
        { id: "g2", name: "B", repos: ["j"] },
      ],
      order: [],
    });
    const throwing = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
    };
    expect(loadGroups(throwing)).toEqual(emptyModel());
    expect(() => {
      saveGroups(emptyModel(), throwing);
    }).not.toThrow();
  });
});

describe("free order", () => {
  const ungroupedNames = (m: GroupsModel): string[] => names(deriveTree(m, REPOS).ungrouped);
  const DELTA = K("org/delta", "a2");

  it("migrates settings without an order: the live order stays as it was", () => {
    const old = parse('{"version":1,"sort":"manual","groups":[]}');
    expect(old.order).toEqual([]);
    expect(ungroupedNames(old)).toEqual(["me/gamma", "me/alpha", "me/beta", "org/delta"]);
    const filled = reconcile(old, REPOS);
    expect(filled.order).toEqual([K("me/gamma"), K("me/alpha"), K("me/beta"), DELTA]);
    expect(ungroupedNames(filled)).toEqual(ungroupedNames(old));
    expect(parse(serialize(filled))).toEqual(filled);
  });

  it("moves within the ungrouped repos by step and by placing", () => {
    const m = reconcile(emptyModel(), REPOS);
    expect(ungroupedNames(moveRepoBy(m, K("me/beta"), -1))).toEqual([
      "me/gamma",
      "me/beta",
      "me/alpha",
      "org/delta",
    ]);
    expect(moveRepoBy(m, K("me/gamma"), -1)).toBe(m);
    const top = placeRepo(m, DELTA, K("me/gamma"), false);
    expect(ungroupedNames(top)).toEqual(["org/delta", "me/gamma", "me/alpha", "me/beta"]);
    const end = placeRepo(m, K("me/gamma"), DELTA, true);
    expect(ungroupedNames(end)).toEqual(["me/alpha", "me/beta", "org/delta", "me/gamma"]);
    // Already in place, onto itself, or onto an unknown target: unchanged.
    expect(placeRepo(m, K("me/alpha"), K("me/beta"), false)).toBe(m);
    expect(placeRepo(m, K("me/alpha"), K("me/alpha"), true)).toBe(m);
    expect(placeRepo(m, K("me/alpha"), "a1/x/nope", true)).toBe(m);
  });

  it("inserts within and across groups and back to the free order", () => {
    const { m: built, g1, g2 } = build();
    const m = reconcile(built, REPOS);
    expect(m.order).toEqual([DELTA]);
    const first = placeRepo(m, K("me/beta"), K("me/gamma"), false);
    expect(first.groups[0]?.repos).toEqual([K("me/beta"), K("me/gamma"), K("me/alpha")]);
    const across = placeRepo(moveRepo(m, K("me/alpha"), g2), DELTA, K("me/alpha"), true);
    expect(across.groups[1]?.repos).toEqual([K("me/alpha"), DELTA]);
    expect(across.order).toEqual([]);
    const out = placeRepo(m, K("me/gamma"), DELTA, false);
    expect(out.order).toEqual([K("me/gamma"), DELTA]);
    expect(out.groups.find((g) => g.id === g1)?.repos).toEqual([K("me/alpha"), K("me/beta")]);
    // Deleting a group hands its repos to the free order where the group stood (#1355): groups
    // show before the free repos, so its repos come first, in the group's order.
    const gone = deleteGroup(m, g1);
    expect(gone.order).toEqual([K("me/gamma"), K("me/alpha"), K("me/beta"), DELTA]);
    // Undo brings the group back with its repos and the free order as it was.
    const back = restoreGroup(gone, m, g1);
    expect(back.groups).toEqual(m.groups);
    expect(back.order).toEqual(m.order);
    expect(restoreGroup(back, m, g1)).toBe(back);
  });

  it("appends new repos, drops removed ones, keeps accounts that are still loading", () => {
    const m = reconcile(
      emptyModel(),
      REPOS.filter((r) => r.name !== "beta"),
    );
    expect(m.order).toEqual([K("me/gamma"), K("me/alpha"), DELTA]);
    const arranged = moveRepoBy(m, DELTA, -2);
    expect(reconcile(arranged, REPOS).order).toEqual([
      DELTA,
      K("me/gamma"),
      K("me/alpha"),
      K("me/beta"),
    ]);
    const live = REPOS.filter((r) => r.name !== "gamma");
    expect(reconcile(arranged, live).order).not.toContain(K("me/gamma"));
    const onlyA1 = REPOS.filter((r) => r.account === "a1");
    expect(reconcile(arranged, onlyA1).order[0]).toBe(DELTA);
    expect(reconcile(arranged, onlyA1, new Set(["a1"])).order).not.toContain(DELTA);
  });

  it("keeps the free order apart from automatic sorting", () => {
    const m = moveRepoBy(reconcile(emptyModel(), REPOS), K("me/beta"), -2);
    expect(ungroupedNames(setSort(m, "alphabetical"))).toEqual([
      "me/alpha",
      "me/beta",
      "me/gamma",
      "org/delta",
    ]);
    expect(ungroupedNames(setSort(setSort(m, "alphabetical"), "manual"))).toEqual(
      ungroupedNames(m),
    );
  });
});

describe("nested groups (#337)", () => {
  // Work › (Web › Mobile), Play; gamma in Web, alpha in Mobile, beta in Work.
  function nested() {
    let m = emptyModel();
    const add = (name: string, parent: string | null = null): string => {
      const r = createGroup(m, name, parent);
      m = r.model;
      return r.id ?? "";
    };
    const work = add("Work");
    const play = add("Play");
    const web = add("Web", work);
    const mobile = add("Mobile", web);
    m = moveRepo(m, K("me/gamma"), web);
    m = moveRepo(m, K("me/alpha"), mobile);
    m = moveRepo(m, K("me/beta"), work);
    return { m, work, play, web, mobile };
  }

  it("creates a group inside another one, never inside an unknown one", () => {
    const { m, work, web } = nested();
    expect(childGroups(m, work).map((g) => g.id)).toEqual([web]);
    expect(groupPath(m, nested().mobile)).toEqual(["Work", "Web", "Mobile"]);
    expect(createGroup(m, "X", "nope").id).toBeNull();
  });

  it("derives the tree depth first with each group before what it holds", () => {
    const { m } = nested();
    const tree = deriveTree(m, REPOS);
    expect(tree.groups.map((g) => [g.name, g.depth, names(g.repos)])).toEqual([
      ["Work", 0, ["me/beta"]],
      ["Web", 1, ["me/gamma"]],
      ["Mobile", 2, ["me/alpha"]],
      ["Play", 0, []],
    ]);
  });

  it("keeps a group under a filter while a group inside it matches", () => {
    const { m } = nested();
    const tree = deriveTree(m, REPOS, { ...emptyFilters(), search: "alpha" });
    expect(tree.groups.map((g) => g.name)).toEqual(["Work", "Web", "Mobile"]);
    expect(tree.shown).toBe(1);
  });

  it("refuses to move a group into itself or anything inside it", () => {
    const { m, work, web, mobile, play } = nested();
    expect(canNest(m, work, mobile)).toBe(false);
    expect(canNest(m, work, work)).toBe(false);
    expect(nestGroup(m, work, mobile)).toBe(m);
    expect(placeGroup(m, work, mobile, true)).toBe(m);
    expect(canNest(m, mobile, play)).toBe(true);
    const moved = nestGroup(m, web, play);
    expect(childGroups(moved, play).map((g) => g.id)).toEqual([web]);
    expect(groupPath(moved, mobile)).toEqual(["Play", "Web", "Mobile"]);
    const top = nestGroup(moved, web, null);
    expect(childGroups(top, null).map((g) => g.id)).toEqual([work, play, web]);
    expect(top.groups.find((g) => g.id === web)).not.toHaveProperty("parent");
  });

  it("reorders among the groups of the same parent and places next to any group", () => {
    const { m: base, work, play, web } = nested();
    const extra = createGroup(base, "API", work);
    const m = extra.model;
    const api = extra.id ?? "";
    expect(childGroups(moveGroupBy(m, api, -1), work).map((g) => g.id)).toEqual([api, web]);
    expect(moveGroupBy(m, web, -1)).toBe(m);
    const beside = placeGroup(m, play, web, false);
    expect(childGroups(beside, work).map((g) => g.id)).toEqual([play, web, api]);
  });

  it("deleting a group moves its groups and repos up one level", () => {
    const { m, work, web, mobile } = nested();
    const gone = deleteGroup(m, web);
    expect(childGroups(gone, work).map((g) => g.id)).toEqual([mobile]);
    expect(gone.groups.find((g) => g.id === work)?.repos).toEqual([K("me/gamma"), K("me/beta")]);
    const top = deleteGroup(m, work);
    expect(childGroups(top, null).map((g) => g.id)).toContain(web);
    expect(top.order).toEqual([K("me/beta")]);
  });

  it("undoing a delete restores the group, its groups and its place (#1355)", () => {
    const { m, work, play, web, mobile } = nested();
    const back = restoreGroup(deleteGroup(m, web), m, web);
    expect(back.groups).toEqual(m.groups);
    expect(back.order).toEqual(m.order);
    const top = restoreGroup(deleteGroup(m, work), m, work);
    expect(top.groups).toEqual(m.groups);
    expect(childGroups(top, null).map((g) => g.id)).toEqual([work, play]);
    // What moved meanwhile keeps its new place; the rest returns.
    const moved = moveRepo(deleteGroup(m, web), K("me/gamma"), play);
    const partly = restoreGroup(moved, m, web);
    expect(partly.groups.find((g) => g.id === web)?.repos).toEqual([]);
    expect(partly.groups.find((g) => g.id === play)?.repos).toEqual([K("me/gamma")]);
    expect(childGroups(partly, web).map((g) => g.id)).toEqual([mobile]);
    // A parent deleted meanwhile: the group comes back at the top level.
    const orphan = restoreGroup(deleteGroup(deleteGroup(m, web), work), m, web);
    expect(childGroups(orphan, null).map((g) => g.id)).toContain(web);
    expect(orphan.groups.find((g) => g.id === web)?.repos).toEqual([K("me/gamma")]);
    expect(orphan.order).not.toContain(K("me/gamma"));
    expect(restoreGroup(m, m, "nope")).toBe(m);
  });

  it("migrates flat groups as top level and breaks stored loops and dangling parents", () => {
    const flat = parse({
      version: 1,
      groups: [{ id: "g1", name: "A", repos: [] }],
      sort: "manual",
    });
    expect(flat.groups[0]).toEqual({ id: "g1", name: "A", repos: [] });
    const bad = parse({
      version: 1,
      sort: "manual",
      groups: [
        { id: "a", name: "A", repos: [], parent: "b" },
        { id: "b", name: "B", repos: [], parent: "a" },
        { id: "c", name: "C", repos: [], parent: "gone" },
        { id: "d", name: "D", repos: [], parent: "d" },
        { id: "e", name: "E", repos: [], parent: "b" },
      ],
    });
    expect(bad.groups.map((g) => g.parent ?? null)).toEqual([null, "a", null, null, "b"]);
    expect(parse(serialize(bad))).toEqual(bad);
    expect(deriveTree(bad, REPOS).groups.map((g) => [g.id, g.depth])).toEqual([
      ["a", 0],
      ["b", 1],
      ["e", 2],
      ["c", 0],
      ["d", 0],
    ]);
  });
});

describe("renameRepo (#2524)", () => {
  const base = {
    ...emptyModel(),
    groups: [{ id: "g1", name: "Infra", repos: ["a/o/old", "a/o/kept"] }],
    order: ["a/o/free"],
  };

  it("keeps the renamed repository in its group and place", () => {
    const next = renameRepo(base, "a/o/old", "a/o/new");
    expect(next.groups[0]?.repos).toEqual(["a/o/new", "a/o/kept"]);
    expect(next.order).toEqual(["a/o/free"]);
    expect(renameRepo(base, "a/o/free", "a/o/moved").order).toEqual(["a/o/moved"]);
  });

  it("changes nothing without the old key or when the new one is placed already", () => {
    expect(renameRepo(base, "a/o/none", "a/o/new")).toBe(base);
    expect(renameRepo(base, "a/o/old", "a/o/free")).toBe(base);
  });
});
