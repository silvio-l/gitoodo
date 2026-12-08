import { describe, expect, it } from "vitest";
import {
  createGroup,
  deriveTree,
  emptyFilters,
  emptyModel,
  moveRepo,
  placeRepo,
  reconcile,
  type GroupsModel,
  type RepoInfo,
} from "../../core/repoGroups";
import {
  ALL_OPEN,
  FAVORITES_FOLD,
  allFolds,
  chosenCount,
  filterOptions,
  flagOptions,
  foldedAll,
  isOpen,
  listFilterShown,
  parentIndex,
  parseFilters,
  parseFiltersOpen,
  setFolds,
  siblingFolds,
  withOverlay,
  type FoldState,
  planDrop,
  repoSiblings,
  repoStep,
  subjectOf,
  toggleFilter,
  visibleRows,
  withoutDisabled,
  type MoveStep,
} from "./sidebarModel";

const repo = (
  account: string,
  full: string,
  forge: string,
  state: RepoInfo["state"],
): RepoInfo => ({
  key: `${account}/${full}`,
  account,
  forge,
  kind: "gitea",
  owner: full.split("/")[0] ?? "",
  name: full.split("/")[1] ?? full,
  fullName: full,
  state,
  activity: null,
});

const REPOS = [
  repo("a", "me/one", "f.test", "active"),
  repo("a", "me/two", "f.test", "paused"),
  repo("b", "org/three", "gh.test", "active"),
];

function grouped() {
  const { model, id } = createGroup(emptyModel(), "Work");
  return { model: moveRepo(model, "a/me/two", id), id: id ?? "" };
}

const shape = (rows: ReturnType<typeof visibleRows>): string[] =>
  rows.map(
    (r) =>
      `${"  ".repeat(r.level - 1)}${r.id}${r.kind !== "repo" && !r.expanded ? "+" : ""}` +
      (r.kind === "repo" && r.showOwner ? " (owner)" : ""),
  );

describe("visibleRows", () => {
  it("builds an owner tree for repos outside every group, sorted by owner", () => {
    const rows = visibleRows(deriveTree(emptyModel(), [...REPOS].reverse()), ALL_OPEN);
    expect(shape(rows)).toEqual([
      "o:a/me",
      "  r:a/me/two",
      "  r:a/me/one",
      "o:b/org",
      "  r:b/org/three",
    ]);
    expect(rows[0]).toMatchObject({ count: 2, index: 0, siblings: 2, collapseId: "owner:a/me" });
    expect(rows[1]).toMatchObject({ index: 0, siblings: 2, groupId: null });
  });

  it("skips the owner level when every shown repo has the same owner", () => {
    const rows = visibleRows(deriveTree(emptyModel(), REPOS.slice(0, 2)), ALL_OPEN);
    expect(shape(rows)).toEqual(["r:a/me/one", "r:a/me/two"]);
    expect(rows[1]).toMatchObject({ index: 1, siblings: 2 });
    // A filter down to one owner flattens as well.
    const filtered = deriveTree(emptyModel(), REPOS, { ...emptyFilters(), owners: ["org"] });
    expect(shape(visibleRows(filtered, ALL_OPEN))).toEqual(["r:b/org/three"]);
  });

  it("puts user groups first; their repos leave the owner tree", () => {
    const { model, id } = grouped();
    const rows = visibleRows(deriveTree(model, REPOS), ALL_OPEN);
    expect(shape(rows)).toEqual([
      "g:g1",
      "  r:a/me/two",
      "o:a/me",
      "  r:a/me/one",
      "o:b/org",
      "  r:b/org/three",
    ]);
    expect(rows[0]).toMatchObject({ groupId: id, count: 1, index: 0, siblings: 3 });
    expect(rows[4]).toMatchObject({ index: 2, siblings: 3 });
    // Only the user group's own repos stand flat: same owners there, so no owner level.
    const single = visibleRows(deriveTree(model, REPOS.slice(0, 2)), ALL_OPEN);
    expect(shape(single)).toEqual(["g:g1", "  r:a/me/two", "r:a/me/one"]);
    expect(single[2]).toMatchObject({ level: 1, index: 1, siblings: 2 });
  });

  it("shows the owner inside a user group only when its owners differ", () => {
    const { model, id } = grouped();
    const mixed = moveRepo(model, "b/org/three", id);
    expect(shape(visibleRows(deriveTree(mixed, REPOS), ALL_OPEN))).toEqual([
      "g:g1",
      "  r:a/me/two (owner)",
      "  r:b/org/three (owner)",
      "o:a/me",
      "  r:a/me/one",
    ]);
  });

  it("tells same-named owners on different accounts apart", () => {
    const rows = visibleRows(
      deriveTree(emptyModel(), [...REPOS, repo("c", "me/four", "x.test", "observed")]),
      ALL_OPEN,
    );
    const owners = rows.filter((r) => r.kind === "owner");
    expect(owners.map((r) => [r.id, r.showAccount])).toEqual([
      ["o:a/me", true],
      ["o:c/me", true],
      ["o:b/org", false],
    ]);
  });

  it("starts folded; a search opens every node with a match, repos keep their state", () => {
    const { model } = grouped();
    const folded = foldedAll();
    const open = (state: FoldState) => (id: string, node: boolean) => isOpen(state, id, node);
    expect(shape(visibleRows(deriveTree(model, REPOS), open(folded)))).toEqual([
      "g:g1+",
      "o:a/me+",
      "o:b/org+",
    ]);
    const searching = withOverlay(folded, true);
    const filtered = deriveTree(model, REPOS, { ...emptyFilters(), search: "t" });
    expect(shape(visibleRows(filtered, open(searching)))).toEqual([
      "g:g1",
      "  r:a/me/two",
      "o:b/org",
      "  r:b/org/three",
    ]);
    // Folding during the search lasts only as long as the search.
    const narrowed = setFolds(searching, ["g1"], false);
    expect(shape(visibleRows(filtered, open(narrowed)))).toEqual([
      "g:g1+",
      "o:b/org",
      "  r:b/org/three",
    ]);
    const after = withOverlay(narrowed, false);
    expect(after.overlay).toBeNull();
    expect([...after.expanded]).toEqual([]);
    expect(isOpen(setFolds(after, ["g1"], true), "g1", true)).toBe(true);
  });
});

describe("favourites, hidden repos and repo folds (#758)", () => {
  const WORK = new Set(["a/me/one"]);

  it("pins the favourites on top as shortcuts, in the user's order while manual", () => {
    const { model } = grouped();
    const tree = deriveTree(model, REPOS);
    const rows = visibleRows(tree, ALL_OPEN, { favorites: ["b/org/three", "a/me/two"] });
    expect(shape(rows)).toEqual([
      "f:",
      "  fav:b/org/three (owner)",
      "  fav:a/me/two (owner)",
      "g:g1",
      "  r:a/me/two",
      "o:a/me",
      "  r:a/me/one",
      "o:b/org",
      "  r:b/org/three",
    ]);
    expect(rows[0]).toMatchObject({ kind: "favorites", count: 2, siblings: 4 });
    // The favourite keeps the group it belongs to, for "Move to group".
    expect(rows[2]).toMatchObject({ favorite: true, starred: true, groupId: "g1" });
    // Its own row stays where it belongs, marked as a favourite.
    expect(rows[4]).toMatchObject({ favorite: false, starred: true, groupId: "g1" });
    expect(rows[3]).toMatchObject({ kind: "group", count: 1 });
    // An automatic sort orders the favourites too.
    const sorted = visibleRows(tree, ALL_OPEN, {
      favorites: ["b/org/three", "a/me/two"],
      sort: "alphabetical",
    });
    expect(shape(sorted).slice(1, 3)).toEqual([
      "  fav:a/me/two (owner)",
      "  fav:b/org/three (owner)",
    ]);
    // Folded, the section shows only its header.
    const folded = visibleRows(tree, (id, node) => id !== FAVORITES_FOLD && node, {
      favorites: ["a/me/two"],
    });
    expect(shape(folded)[0]).toBe("f:+");
  });

  it("leaves hidden repos out unless they are asked for, then marks them", () => {
    const tree = deriveTree(emptyModel(), REPOS);
    const hidden = new Set(["a/me/two"]);
    expect(shape(visibleRows(tree, ALL_OPEN, { hidden }))).toEqual([
      "o:a/me",
      "  r:a/me/one",
      "o:b/org",
      "  r:b/org/three",
    ]);
    const shown = visibleRows(tree, ALL_OPEN, { hidden, showHidden: true });
    expect(shown.find((r) => r.id === "r:a/me/two")).toMatchObject({ hidden: true });
  });

  it("folds a repo only when issues stand under it", () => {
    const tree = deriveTree(emptyModel(), REPOS.slice(0, 2));
    const closed = visibleRows(tree, () => false, { work: WORK });
    expect(closed.map((r) => r.kind === "repo" && [r.foldable, r.expanded])).toEqual([
      [true, false],
      [false, false],
    ]);
    const open = visibleRows(tree, ALL_OPEN, { work: WORK });
    expect(open.map((r) => r.kind === "repo" && r.expanded)).toEqual([true, false]);
  });

  it("collapses everything shown, and finds the folds of one level (Alt-click, *)", () => {
    const { model } = grouped();
    const tree = deriveTree(model, REPOS);
    const marks = { work: WORK, favorites: ["a/me/two"] };
    expect(allFolds(tree, marks)).toEqual([
      FAVORITES_FOLD,
      "g1",
      "owner:a/me",
      "repo:a/me/one",
      "owner:b/org",
    ]);
    const rows = visibleRows(tree, ALL_OPEN, marks);
    const at = rows.findIndex((r) => r.id === "g:g1");
    expect(siblingFolds(rows, at)).toEqual([FAVORITES_FOLD, "g1", "owner:a/me", "owner:b/org"]);
    const repoAt = rows.findIndex((r) => r.id === "r:a/me/one");
    expect(siblingFolds(rows, repoAt)).toEqual(["repo:a/me/one"]);
    // A leaf has no fold.
    expect(
      siblingFolds(
        rows,
        rows.findIndex((r) => r.id === "r:b/org/three"),
      ),
    ).toEqual([]);
  });

  it("moves favourites among themselves, by keys and by dragging", () => {
    const tree = deriveTree(emptyModel(), REPOS);
    const rows = visibleRows(tree, ALL_OPEN, { favorites: ["a/me/one", "b/org/three"] });
    const at = rows.findIndex((r) => r.id === "fav:b/org/three");
    expect(repoSiblings(rows, at).map((r) => r.repo.key)).toEqual(["a/me/one", "b/org/three"]);
    expect(repoStep(rows, at, "first")).toEqual({
      target: "a/me/one",
      after: false,
      pos: 1,
      count: 2,
    });
    const fav = need(rows[at]);
    const first = need(rows.find((r) => r.id === "fav:a/me/one"));
    const manual = { manual: true, groups: [] };
    // A favourite dragged within the favourites takes the place there.
    expect(planDrop(need(subjectOf(fav)), first, 0.2, manual)).toEqual({
      rowId: "fav:a/me/one",
      where: "before",
      action: { kind: "fav-place", key: "b/org/three", target: "a/me/one", after: false },
    });
    // A repo that is no favourite yet joins them where it is dropped.
    const other = need(rows.find((r) => r.id === "r:a/me/two"));
    expect(planDrop(need(subjectOf(other)), fav, 0.8, manual)?.action).toEqual({
      kind: "fav-place",
      key: "a/me/two",
      target: "b/org/three",
      after: true,
    });
    const header = need(rows.find((r) => r.id === "f:"));
    expect(planDrop(need(subjectOf(other)), header, 0.5, manual)).toEqual({
      rowId: "f:",
      where: "into",
      action: { kind: "fav-place", key: "a/me/two", target: null, after: true },
    });
    // An existing favourite on the header: nothing to do.
    expect(planDrop(need(subjectOf(fav)), header, 0.5, manual)).toBeNull();
    // While sorted, a new favourite still joins; an old one cannot be reordered.
    const auto = { manual: false, groups: [] };
    expect(planDrop(need(subjectOf(other)), fav, 0.8, auto)).toMatchObject({
      rowId: "f:",
      where: "into",
      action: { kind: "fav-place", target: null },
    });
    expect(planDrop(need(subjectOf(fav)), first, 0.2, auto)?.action).toEqual({
      kind: "auto-sorted",
    });
    // The dragged row is the one picked up, not the repo's other copy.
    expect(subjectOf(fav)?.rowId).toBe("fav:b/org/three");
  });

  it("shows a favourite moved into a group in that group at once (no empty hint)", () => {
    // The reported case: a favourite moved into an empty group via "Move to".
    const { model, id } = createGroup(emptyModel(), "Paste tools");
    const marks = { favorites: ["a/me/one"] };
    const before = visibleRows(deriveTree(model, REPOS), ALL_OPEN, marks);
    expect(before.find((r) => r.id === "g:g1")).toMatchObject({ count: 0 });
    const moved = moveRepo(model, "a/me/one", id ?? "");
    const rows = visibleRows(deriveTree(moved, REPOS), ALL_OPEN, marks);
    expect(rows.find((r) => r.id === "g:g1")).toMatchObject({ count: 1 });
    expect(shape(rows).slice(0, 4)).toEqual(["f:", "  fav:a/me/one", "g:g1", "  r:a/me/one"]);
    // Dragging the favourite's copy onto the group does the same.
    const fav = need(before.find((r) => r.id === "fav:a/me/one"));
    const group = need(before.find((r) => r.id === "g:g1"));
    expect(
      planDrop(need(subjectOf(fav)), group, 0.5, { manual: true, groups: [{ id: id ?? "" }] })
        ?.action,
    ).toEqual({ kind: "repo-into", key: "a/me/one", groupId: id });
  });
});

describe("filter panel (#758)", () => {
  it("always offers 'only with work'; the others only where they change something", () => {
    const none = { favorites: 0, hidden: 0 };
    expect(flagOptions(emptyFilters(), none)).toEqual(["work"]);
    expect(flagOptions(emptyFilters(), { favorites: 2, hidden: 1 })).toEqual([
      "favorites",
      "work",
      "showHidden",
    ]);
    // A flag that is on stays offered, so it can be switched off again.
    expect(flagOptions({ ...emptyFilters(), showHidden: true }, none)).toEqual([
      "work",
      "showHidden",
    ]);
    expect(chosenCount({ ...emptyFilters(), favorites: true, work: true })).toBe(2);
  });

  it("shows a list filter with two values, or one already chosen", () => {
    expect(listFilterShown(["a"], [])).toBe(false);
    expect(listFilterShown(["a", "b"], [])).toBe(true);
    expect(listFilterShown(["a"], ["a"])).toBe(true);
  });

  it("restores the on/off filters from storage", () => {
    const f = { ...emptyFilters(), favorites: true, showHidden: true };
    expect(parseFilters(JSON.stringify(f))).toEqual(f);
    expect(parseFilters('{"work":"yes"}').work).toBe(false);
  });
});

describe("keyboard navigation", () => {
  it("finds the node a child belongs to (ArrowLeft)", () => {
    const rows = visibleRows(deriveTree(grouped().model, REPOS), ALL_OPEN);
    expect(parentIndex(rows, 1)).toBe(0);
    expect(parentIndex(rows, 5)).toBe(4);
    expect(parentIndex(rows, 2)).toBeNull();
    expect(parentIndex(rows, 0)).toBeNull();
  });
});

describe("filters", () => {
  it("offers sorted unique values and only the states present", () => {
    expect(filterOptions(REPOS)).toEqual({
      forges: ["f.test", "gh.test"],
      accounts: ["a", "b"],
      owners: ["me", "org"],
      states: ["paused", "active"],
    });
  });

  it("toggles values, counts them and restores them from storage defensively", () => {
    const f = toggleFilter(toggleFilter(emptyFilters(), "forges", "x"), "states", "paused");
    expect(chosenCount(f)).toBe(2);
    expect(toggleFilter(f, "forges", "x").forges).toEqual([]);
    expect(parseFilters(JSON.stringify({ ...f, search: "q" }))).toEqual({ ...f, search: "q" });
    expect(parseFilters('{"states":["bogus","active"],"owners":[1]}')).toEqual({
      ...emptyFilters(),
      states: ["active"],
    });
    expect(parseFilters("{")).toEqual(emptyFilters());
  });

  it("offers one paused chip for paused and never-worked repos (#1810)", () => {
    const list = [...REPOS, repo("a", "me/four", "f.test", "observed")];
    expect(filterOptions(list).states).toEqual(["paused", "active"]);
    expect(filterOptions([repo("a", "me/four", "f.test", "observed")]).states).toEqual(["paused"]);
    const tree = deriveTree(emptyModel(), list, { ...emptyFilters(), states: ["paused"] });
    expect(tree.ungrouped.map((r) => r.name).sort()).toEqual(["four", "two"]);
    // A filter stored before keeps working as the one chip.
    expect(parseFilters('{"states":["observed","paused"]}').states).toEqual(["paused"]);
  });

  it("keeps the filter panel closed unless the user opened it (#1810)", () => {
    expect(parseFiltersOpen(null)).toBe(false);
    expect(parseFiltersOpen("0")).toBe(false);
    expect(parseFiltersOpen("1")).toBe(true);
  });
});

describe("withoutDisabled", () => {
  const repo = (account_id: string, full_name: string) => ({ account_id, full_name });

  it("drops repos switched off for their account only", () => {
    const repos = [repo("a", "x/one"), repo("a", "x/two"), repo("b", "x/one")];
    expect(withoutDisabled(repos, [repo("a", "x/one")])).toEqual([
      repo("a", "x/two"),
      repo("b", "x/one"),
    ]);
  });

  it("keeps everything when nothing is switched off", () => {
    expect(withoutDisabled([repo("a", "x/one")], [])).toEqual([repo("a", "x/one")]);
  });
});

describe("keyboard moves (#724)", () => {
  // Three loose repos of one owner (flat) plus a group with two.
  const LOOSE = [
    repo("a", "me/one", "f.test", "active"),
    repo("a", "me/two", "f.test", "active"),
    repo("a", "me/three", "f.test", "active"),
    repo("a", "me/four", "f.test", "active"),
    repo("a", "me/five", "f.test", "active"),
  ];
  function arranged(): GroupsModel {
    const { model, id } = createGroup(emptyModel(), "Work");
    let m = moveRepo(model, "a/me/four", id ?? "");
    m = moveRepo(m, "a/me/five", id ?? "");
    return reconcile(m, LOOSE);
  }
  const rowsOf = (m: GroupsModel) => visibleRows(deriveTree(m, LOOSE), ALL_OPEN);
  const at = (m: GroupsModel, key: string) => rowsOf(m).findIndex((r) => r.id === `r:${key}`);
  const apply = (m: GroupsModel, key: string, step: MoveStep): GroupsModel => {
    const move = repoStep(rowsOf(m), at(m, key), step);
    return move === null ? m : placeRepo(m, key, move.target, move.after);
  };

  it("finds the siblings of a repo: its group, or the loose repos", () => {
    const m = arranged();
    const rows = rowsOf(m);
    expect(shape(rows)).toEqual([
      "g:g1",
      "  r:a/me/four",
      "  r:a/me/five",
      "r:a/me/one",
      "r:a/me/two",
      "r:a/me/three",
    ]);
    expect(repoSiblings(rows, 1).map((r) => r.repo.name)).toEqual(["four", "five"]);
    expect(repoSiblings(rows, 4).map((r) => r.repo.name)).toEqual(["one", "two", "three"]);
    expect(repoSiblings(rows, 0)).toEqual([]);
  });

  it("moves a loose repo up, down, to the top and to the bottom", () => {
    const m = arranged();
    const names = (x: GroupsModel) =>
      rowsOf(x)
        .filter((r) => r.kind === "repo" && r.groupId === null)
        .map((r) => (r.kind === "repo" ? r.repo.name : ""));
    expect(names(apply(m, "a/me/three", -1))).toEqual(["one", "three", "two"]);
    expect(names(apply(m, "a/me/one", 1))).toEqual(["two", "one", "three"]);
    expect(names(apply(m, "a/me/three", "first"))).toEqual(["three", "one", "two"]);
    expect(names(apply(m, "a/me/one", "last"))).toEqual(["two", "three", "one"]);
    expect(repoStep(rowsOf(m), at(m, "a/me/one"), -1)).toBeNull();
    expect(repoStep(rowsOf(m), at(m, "a/me/three"), "last")).toBeNull();
    expect(repoStep(rowsOf(m), at(m, "a/me/two"), "first")).toEqual({
      target: "a/me/one",
      after: false,
      pos: 1,
      count: 3,
    });
  });

  it("moves a grouped repo only within its group", () => {
    const m = arranged();
    const moved = apply(m, "a/me/five", -1);
    expect(moved.groups[0]?.repos).toEqual(["a/me/five", "a/me/four"]);
    expect(moved.order).toEqual(m.order);
    expect(repoStep(rowsOf(m), at(m, "a/me/five"), 1)).toBeNull();
  });
});

/** The value, or a test failure: no non-null assertions in tests either. */
function need<T>(value: T | null | undefined): T {
  if (value === null || value === undefined) throw new Error("missing test fixture");
  return value;
}

describe("planDrop (#724)", () => {
  const { model, id } = grouped();
  const m = reconcile(model, REPOS);
  const rows = visibleRows(deriveTree(m, REPOS), ALL_OPEN);
  const row = (rid: string) => need(rows.find((r) => r.id === rid));
  const subject = (rid: string) => need(subjectOf(row(rid)));
  const ctx = { manual: true, groups: [{ id }] };

  it("refuses owner nodes as subjects and drops onto themselves", () => {
    expect(subjectOf(row("o:a/me"))).toBeNull();
    expect(planDrop(subject("r:a/me/one"), row("r:a/me/one"), 0.2, ctx)).toBeNull();
  });

  it("drops a repo into a group, out of a group, and beside another repo", () => {
    expect(planDrop(subject("r:a/me/one"), row("g:g1"), 0.5, ctx)).toEqual({
      rowId: "g:g1",
      where: "into",
      action: { kind: "repo-into", key: "a/me/one", groupId: id },
    });
    // Into the group it already sits in: nothing to do.
    expect(planDrop(subject("r:a/me/two"), row("g:g1"), 0.5, ctx)).toBeNull();
    expect(planDrop(subject("r:a/me/two"), row("o:a/me"), 0.5, ctx)?.action).toEqual({
      kind: "repo-into",
      key: "a/me/two",
      groupId: null,
    });
    expect(planDrop(subject("r:a/me/one"), row("o:b/org"), 0.5, ctx)).toBeNull();
    expect(planDrop(subject("r:a/me/one"), row("r:a/me/two"), 0.8, ctx)).toEqual({
      rowId: "r:a/me/two",
      where: "after",
      action: { kind: "repo-place", key: "a/me/one", target: "a/me/two", after: true },
    });
  });

  it("keeps loose repos in their owner node", () => {
    expect(planDrop(subject("r:a/me/one"), row("r:b/org/three"), 0.2, ctx)).toBeNull();
    // A grouped repo may land among the loose ones of another owner: it leaves its group.
    expect(planDrop(subject("r:a/me/two"), row("r:b/org/three"), 0.2, ctx)?.where).toBe("before");
  });

  it("refuses a reorder within one list while the list sorts itself", () => {
    const auto = { ...ctx, manual: false };
    const flat = visibleRows(deriveTree(m, REPOS.slice(0, 2)), ALL_OPEN);
    const one = need(flat.find((r) => r.id === "r:a/me/one"));
    const two = need(flat.find((r) => r.id === "r:a/me/two"));
    expect(planDrop(need(subjectOf(one)), two, 0.2, auto)?.action).toEqual({
      kind: "repo-into",
      key: "a/me/one",
      groupId: id,
    });
    const g = createGroup(m, "Other");
    const twoGroups = moveRepo(g.model, "a/me/one", g.id ?? "");
    const rows2 = visibleRows(deriveTree(twoGroups, REPOS.slice(0, 2)), ALL_OPEN);
    const r1 = need(rows2.find((r) => r.id === "r:a/me/one"));
    expect(planDrop(need(subjectOf(r1)), r1, 0.2, auto)).toBeNull();
    const looseRows = visibleRows(
      deriveTree(reconcile(emptyModel(), REPOS), REPOS.slice(0, 2)),
      ALL_OPEN,
    );
    const l1 = need(looseRows[0]);
    const l2 = need(looseRows[1]);
    expect(planDrop(need(subjectOf(l1)), l2, 0.2, { manual: false, groups: [] })).toEqual({
      rowId: l2.id,
      where: null,
      action: { kind: "auto-sorted" },
    });
  });

  it("reorders groups before or after another group", () => {
    const two = createGroup(m, "Second");
    const r2 = visibleRows(deriveTree(two.model, REPOS), ALL_OPEN);
    const g1 = need(r2.find((r) => r.id === "g:g1"));
    const g2 = need(r2.find((r) => r.id === `g:${two.id ?? ""}`));
    const groupCtx = { manual: true, groups: [{ id }, { id: two.id ?? "" }] };
    expect(planDrop(need(subjectOf(g2)), g1, 0.2, groupCtx)).toEqual({
      rowId: "g:g1",
      where: "before",
      action: { kind: "group-place", id: two.id, target: id, after: false },
    });
    // Right after itself's predecessor = where it already is.
    expect(planDrop(need(subjectOf(g2)), g1, 0.8, groupCtx)).toBeNull();
    expect(planDrop(need(subjectOf(g1)), need(r2[1]), 0.5, groupCtx)).toBeNull();
  });

  it("refuses to reorder groups while the list sorts itself, but still nests them (#1810)", () => {
    const two = createGroup(m, "Second");
    const r2 = visibleRows(deriveTree(two.model, REPOS), ALL_OPEN);
    const g1 = need(r2.find((r) => r.id === "g:g1"));
    const g2 = need(r2.find((r) => r.id === `g:${two.id ?? ""}`));
    const auto = { manual: false, groups: [{ id }, { id: two.id ?? "" }] };
    expect(planDrop(need(subjectOf(g2)), g1, 0.1, auto)).toEqual({
      rowId: "g:g1",
      where: null,
      action: { kind: "auto-sorted" },
    });
    expect(planDrop(need(subjectOf(g2)), g1, 0.5, auto)).toMatchObject({
      where: "into",
      action: { kind: "group-into", id: two.id, parent: id },
    });
  });
});

describe("nested groups (#337)", () => {
  // Outer › Inner (holds one); two stays loose.
  function nested() {
    const outer = createGroup(reconcile(emptyModel(), REPOS), "Outer");
    const inner = createGroup(outer.model, "Inner", outer.id);
    const m = moveRepo(inner.model, "a/me/one", inner.id ?? "");
    return { m, outer: outer.id ?? "", inner: inner.id ?? "" };
  }

  it("indents a group per level, its groups before its repos, counts summed upwards", () => {
    const { m, outer, inner } = nested();
    const rows = visibleRows(deriveTree(m, REPOS), ALL_OPEN);
    const g = rows.flatMap((r) => (r.kind === "group" ? [r] : []));
    expect(g.map((r) => [r.id, r.level, r.count, r.parentId])).toEqual([
      [`g:${outer}`, 1, 1, null],
      [`g:${inner}`, 2, 1, outer],
    ]);
    const one = need(rows.find((r) => r.id === "r:a/me/one"));
    expect(one).toMatchObject({ level: 3, groupId: inner });
    // Folded outer group: only its header, still counting the repo inside.
    const folded = visibleRows(deriveTree(m, REPOS), (id) => id !== outer);
    expect(folded.find((r) => r.id === `g:${inner}`)).toBeUndefined();
    expect(folded.find((r) => r.id === `g:${outer}`)).toMatchObject({ count: 1, expanded: false });
    expect(parentIndex(rows, rows.indexOf(one))).toBe(rows.findIndex((r) => r.id === `g:${inner}`));
  });

  it("drops a group into another, next to one, never into itself or its own groups", () => {
    const { m, outer, inner } = nested();
    const extra = createGroup(m, "Extra");
    const rows = visibleRows(deriveTree(extra.model, REPOS), ALL_OPEN);
    const row = (rid: string) => need(rows.find((r) => r.id === rid));
    const ctx = { manual: true, groups: extra.model.groups };
    const outerSubject = need(subjectOf(row(`g:${outer}`)));
    expect(planDrop(outerSubject, row(`g:${inner}`), 0.5, ctx)).toBeNull();
    expect(planDrop(outerSubject, row(`g:${inner}`), 0.1, ctx)).toBeNull();
    expect(planDrop(outerSubject, row(`g:${extra.id ?? ""}`), 0.5, ctx)?.action).toEqual({
      kind: "group-into",
      id: outer,
      parent: extra.id,
    });
    const innerSubject = need(subjectOf(row(`g:${inner}`)));
    // Into the group it already sits in: nothing; the edges place it next to it, one level up.
    expect(planDrop(innerSubject, row(`g:${outer}`), 0.5, ctx)).toBeNull();
    expect(planDrop(innerSubject, row(`g:${outer}`), 0.9, ctx)?.action).toEqual({
      kind: "group-place",
      id: inner,
      target: outer,
      after: true,
    });
  });
});
