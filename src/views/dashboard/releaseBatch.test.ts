import { describe, expect, it } from "vitest";

import { DEFAULT_PRIORITY_NAMES } from "../../core/priority";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import type { ReleaseRepoView } from "./release";
import { releaseProgress } from "./release";
import {
  appliedLabels,
  batchLabelChange,
  batchReleaseChoices,
  batchResult,
  byRepo,
  editableLabel,
  filtered,
  labelStates,
  matchesItem,
  narrows,
  nextLabelState,
  NO_RELEASE_FILTER,
  parseReleaseSort,
  parseStateFilter,
  placeOf,
  releaseFilterOf,
  releaseFilterValue,
  releaseTitles,
  repoShows,
  selectedItems,
  selectionAfterBatch,
  selectRange,
  selectShown,
  shownItems,
  sortItems,
  toggleOne,
  withPriority,
} from "./releaseBatch";

const NAMES = DEFAULT_PRIORITY_NAMES;

function item(
  number: number,
  title: string,
  labels: readonly string[] = [],
  state: ReleaseItem["state"] = "open",
): ReleaseItem {
  return { number, title, html_url: "", state, reason: "milestone", labels };
}

function repo(
  name: string,
  items: readonly ReleaseItem[],
  releases?: readonly PlannedRelease[],
): ReleaseRepoView {
  return {
    key: `acc/${name}`,
    accountId: "acc",
    fullName: name,
    items,
    progress: releaseProgress(items),
    ...(releases === undefined ? {} : { releases }),
  };
}

describe("matchesItem", () => {
  const login = item(12, "Login fails on Safari", ["bug", "area:auth"]);
  it("finds by title words, number and label", () => {
    const by = (query: string) =>
      matchesItem(login, login.labels ?? [], { ...NO_RELEASE_FILTER, query }, NAMES);
    expect(by("login safari")).toBe(true);
    expect(by("#12")).toBe(true);
    expect(by("12")).toBe(true);
    expect(by("auth")).toBe(true);
    expect(by("login chrome")).toBe(false);
  });

  it("filters by the priority the dispatcher reads, defaults included", () => {
    const plain = item(3, "Docs", []);
    const at = (priority: number) => ({ ...NO_RELEASE_FILTER, priority });
    // A bug without a priority label is P1, anything else P2.
    expect(matchesItem(login, login.labels ?? [], at(1), NAMES)).toBe(true);
    expect(matchesItem(plain, [], at(2), NAMES)).toBe(true);
    expect(matchesItem(plain, ["priority:p0"], at(0), NAMES)).toBe(true);
    expect(matchesItem(plain, [], at(0), NAMES)).toBe(false);
  });

  it("filters by type, and by no type", () => {
    expect(matchesItem(login, ["bug"], { ...NO_RELEASE_FILTER, type: "bug" }, NAMES)).toBe(true);
    expect(matchesItem(login, ["bug"], { ...NO_RELEASE_FILTER, type: "none" }, NAMES)).toBe(false);
    expect(matchesItem(login, [], { ...NO_RELEASE_FILTER, type: "none" }, NAMES)).toBe(true);
  });

  it("knows when it narrows", () => {
    expect(narrows(NO_RELEASE_FILTER)).toBe(false);
    expect(narrows({ ...NO_RELEASE_FILTER, query: "  " })).toBe(false);
    expect(narrows({ ...NO_RELEASE_FILTER, priority: 0 })).toBe(true);
    expect(narrows({ ...NO_RELEASE_FILTER, release: { kind: "next" } })).toBe(true);
    // The state filter only hides items: it never narrows, but "reset" brings it back.
    expect(narrows({ ...NO_RELEASE_FILTER, state: "all" })).toBe(false);
    expect(filtered({ ...NO_RELEASE_FILTER, state: "all" })).toBe(true);
    expect(filtered(NO_RELEASE_FILTER)).toBe(false);
  });

  it("keeps open work by default and filters by state", () => {
    const at = (state: ReleaseItem["state"], filter: (typeof NO_RELEASE_FILTER)["state"]) =>
      matchesItem(item(1, "x", [], state), [], { ...NO_RELEASE_FILTER, state: filter }, NAMES);
    expect(at("open", "open")).toBe(true);
    expect(at("in-progress", "open")).toBe(true);
    expect(at("merged", "open")).toBe(false);
    expect(at("closed", "open")).toBe(false);
    expect(at("open", "in-progress")).toBe(false);
    expect(at("in-progress", "in-progress")).toBe(true);
    expect(at("merged", "done")).toBe(true);
    expect(at("closed", "done")).toBe(true);
    expect(at("open", "done")).toBe(false);
    expect(at("merged", "all")).toBe(true);
    expect(parseStateFilter("done")).toBe("done");
    expect(parseStateFilter("nonsense")).toBe("open");
    expect(parseStateFilter(null)).toBe("open");
  });
});

describe("release filter", () => {
  const next: PlannedRelease = { id: 1, title: "v1.4.0", next: true, items: [item(1, "Now")] };
  const later: PlannedRelease = { id: 2, title: "v1.10.0", items: [item(5, "Later")] };
  const mid: PlannedRelease = { id: 3, title: "v1.9.0", items: [item(6, "Mid")] };
  const r = repo("a/app", [item(1, "Now")], [next, later, mid]);
  const at = (n: number, value: string) =>
    matchesItem(
      item(n, "x"),
      [],
      { ...NO_RELEASE_FILTER, release: releaseFilterOf(value) },
      NAMES,
      placeOf(r, n),
    );

  it("places an item in the next or a later release", () => {
    expect(placeOf(r, 1)).toEqual({ next: true, title: "v1.4.0" });
    expect(placeOf(r, 5)).toEqual({ next: false, title: "v1.10.0" });
    expect(placeOf(repo("b/x", [item(1, "Now")]), 1)).toEqual({ next: true, title: null });
  });

  it("keeps the next, the later or one release by title", () => {
    expect(at(1, "")).toBe(true);
    expect(at(1, "next")).toBe(true);
    expect(at(5, "next")).toBe(false);
    expect(at(5, "later")).toBe(true);
    expect(at(1, "later")).toBe(false);
    expect(at(5, "title:v1.10.0")).toBe(true);
    expect(at(6, "title:v1.10.0")).toBe(false);
    expect(at(1, "title:v1.4.0")).toBe(true);
  });

  it('places an issue of "Ohne Release" in none, and only "Ohne Release" keeps it', () => {
    const loose = { ...r, loose: [item(8, "Loose")] };
    expect(placeOf(loose, 8)).toEqual({ next: false, title: null, none: true });
    const atLoose = (n: number, value: string) =>
      matchesItem(
        item(n, "x"),
        [],
        { ...NO_RELEASE_FILTER, release: releaseFilterOf(value) },
        NAMES,
        placeOf(loose, n),
      );
    expect(atLoose(8, "none")).toBe(true);
    expect(atLoose(8, "")).toBe(true);
    expect(atLoose(8, "next")).toBe(false);
    expect(atLoose(8, "later")).toBe(false);
    expect(atLoose(1, "none")).toBe(false);
    expect(atLoose(5, "none")).toBe(false);
  });

  it("lists every release title once, in version order, and round-trips the value", () => {
    const other = repo("b/lib", [], [{ id: 9, title: "v1.4.0", next: true, items: [] }]);
    expect(releaseTitles([r, other])).toEqual(["v1.4.0", "v1.9.0", "v1.10.0"]);
    for (const value of ["", "next", "later", "none", "title:v1.9.0"]) {
      expect(releaseFilterValue(releaseFilterOf(value))).toBe(value);
    }
  });
});

describe("selection", () => {
  const later: PlannedRelease = { id: 7, title: "v2.0.0", items: [item(5, "Later")] };
  const a = repo(
    "o/a",
    [item(1, "One"), item(2, "Two", [], "merged"), item(3, "Three")],
    [{ id: 6, title: "v1.0.0", next: true, items: [] }, later],
  );
  const b = repo("o/b", [item(9, "Nine")]);
  const all = () => true;

  it("lists the open issues of every release, done ones left out", () => {
    expect(shownItems([a, b], all).map((s) => s.key)).toEqual([
      "acc/o/a#1",
      "acc/o/a#3",
      "acc/o/a#5",
      "acc/o/b#9",
    ]);
    expect(repoShows(b, (_, i) => i.number === 1)).toBe(false);
  });

  it("toggles, ranges and selects all shown", () => {
    const order = shownItems([a, b], all).map((s) => s.key);
    const one = toggleOne(new Set(), "acc/o/a#1");
    expect([...one]).toEqual(["acc/o/a#1"]);
    expect(toggleOne(one, "acc/o/a#1").size).toBe(0);
    expect([...selectRange(one, order, "acc/o/a#1", "acc/o/a#5")]).toEqual([
      "acc/o/a#1",
      "acc/o/a#3",
      "acc/o/a#5",
    ]);
    // Without an anchor in view only the clicked one.
    expect([...selectRange(new Set(), order, "gone", "acc/o/b#9")]).toEqual(["acc/o/b#9"]);
    const every = selectShown(new Set(["elsewhere"]), order);
    expect(every.size).toBe(5);
    expect([...selectShown(every, order)]).toEqual(["elsewhere"]);
  });

  it("keeps only issues still in the view and groups them by repo", () => {
    const chosen = selectedItems([a, b], new Set(["acc/o/a#3", "acc/o/b#9", "acc/o/a#2", "x#1"]));
    expect(chosen.map((s) => s.key)).toEqual(["acc/o/a#3", "acc/o/b#9"]);
    expect(byRepo(chosen).map((g) => [g.repo.fullName, g.items.map((i) => i.number)])).toEqual([
      ["o/a", [3]],
      ["o/b", [9]],
    ]);
  });
});

describe("labels", () => {
  it("leaves priority and status labels to their own menus", () => {
    expect(editableLabel("area:auth", NAMES)).toBe(true);
    expect(editableLabel("frontend", NAMES)).toBe(true);
    expect(editableLabel("priority:p1", NAMES)).toBe(false);
    expect(editableLabel("ready", NAMES)).toBe(false);
  });

  it("shows each label as all, some or none and changes only what was touched", () => {
    const was = labelStates(["ui", "docs", "api"], [["ui", "api"], ["UI"]]);
    expect([...was]).toEqual([
      ["ui", "all"],
      ["docs", "none"],
      ["api", "some"],
    ]);
    const now = new Map(was).set("ui", "none").set("docs", "all");
    expect(batchLabelChange(was, now)).toEqual({ add: ["docs"], remove: ["ui"] });
    expect(batchLabelChange(was, was)).toEqual({ add: [], remove: [] });
  });

  it("cycles a mixed box through all and none back to mixed", () => {
    expect(nextLabelState("some", "some")).toBe("all");
    expect(nextLabelState("all", "some")).toBe("none");
    expect(nextLabelState("none", "some")).toBe("some");
    expect(nextLabelState("none", "none")).toBe("all");
    expect(nextLabelState("all", "all")).toBe("none");
  });

  it("applies a change and a priority", () => {
    expect(appliedLabels(["a", "B"], { add: ["c", "a"], remove: ["b"] })).toEqual(["a", "c"]);
    expect(withPriority(["bug", "prio:3", "priority:p2"], 0, NAMES)).toEqual([
      "bug",
      "priority:p0",
    ]);
  });
});

describe("batchReleaseChoices", () => {
  const rel = (id: number, title: string, next = false): PlannedRelease => ({
    id,
    title,
    next,
    items: [],
  });
  it("offers the releases every repo plans, next and none", () => {
    const choices = batchReleaseChoices([
      [rel(1, "v1.0.0", true), rel(2, "v1.1.0")],
      [rel(8, "v1.1.0", true), rel(9, "v2.0.0")],
    ]);
    expect(choices.map((c) => c.key)).toEqual(["next", "title:v1.1.0", "none"]);
  });
});

describe("batchResult", () => {
  it("counts changed, unchanged and refused issues", () => {
    expect(
      batchResult([
        {
          repo: "acc/o/a",
          outcomes: [
            { number: 1, change: { add: ["priority:p0"], remove: [] } },
            { number: 2, change: { add: [], remove: [] } },
            { number: 3, error: { kind: "forge", message: "403" } },
          ],
        },
      ]),
    ).toEqual({ changed: 1, unchanged: 1, failed: [{ key: "acc/o/a#3", number: 3 }] });
  });
});

describe("sort (#1716)", () => {
  const queued = (number: number, queue: number | undefined, labels: readonly string[] = []) => ({
    ...item(number, `t${String(number)}`, labels),
    ...(queue === undefined ? {} : { queue }),
  });
  const items = [
    queued(70, 2, ["priority:p2"]),
    queued(190, 0, ["priority:p1"]),
    queued(147, 1, ["priority:p2"]),
    queued(5, undefined, ["priority:p0"]),
  ];
  const numbers = (sort: Parameters<typeof sortItems>[1]) =>
    sortItems(items, sort, (i) => i.labels ?? [], NAMES).map((i) => i.number);

  it("follows the dispatcher's order by default, issues without a place last", () => {
    expect(numbers("queue")).toEqual([190, 147, 70, 5]);
  });

  it("puts priority first, the dispatcher's order inside a priority", () => {
    expect(numbers("priority")).toEqual([5, 190, 147, 70]);
  });

  it("sorts by number and newest first", () => {
    expect(numbers("number")).toEqual([5, 70, 147, 190]);
    expect(numbers("newest")).toEqual([190, 147, 70, 5]);
  });

  it("falls back to the number without places (older cores)", () => {
    const plain = [item(9, "a"), item(3, "b")];
    expect(sortItems(plain, "queue", () => [], NAMES).map((i) => i.number)).toEqual([3, 9]);
  });

  it("reads a stored sort, the dispatcher's order for anything else", () => {
    expect(parseReleaseSort("newest")).toBe("newest");
    expect(parseReleaseSort("bogus")).toBe("queue");
    expect(parseReleaseSort(null)).toBe("queue");
  });
});

describe("selectionAfterBatch (#2054)", () => {
  const a = repo("a", [item(1, "Eins"), item(2, "Zwei"), item(3, "Drei")]);
  const b = repo("b", [item(4, "Vier")]);
  const all = new Set(["acc/a#1", "acc/a#2", "acc/a#3", "acc/b#4"]);
  const batch = byRepo(selectedItems([a, b], new Set(["acc/a#1", "acc/a#2", "acc/b#4"])));

  it("clears the batch's issues once it ran", () => {
    const after = selectionAfterBatch(new Set(["acc/a#1", "acc/a#2", "acc/b#4"]), batch, {
      failed: [],
    });
    expect([...after]).toEqual([]);
  });

  it("keeps refused issues and those selected while it ran", () => {
    const after = selectionAfterBatch(all, batch, { failed: [{ key: "acc/a#2", number: 2 }] });
    expect([...after].sort()).toEqual(["acc/a#2", "acc/a#3"]);
  });

  it("returns the same selection when nothing of the batch is selected any more", () => {
    const rest = new Set(["acc/a#3"]);
    expect(selectionAfterBatch(rest, batch, { failed: [] })).toBe(rest);
  });
});
