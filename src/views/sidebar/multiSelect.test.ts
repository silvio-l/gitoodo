import { describe, expect, it } from "vitest";
import {
  NO_PICK,
  bulkPlan,
  clickMode,
  clickPick,
  extendPick,
  isMulti,
  movePlan,
  pickAll,
  pickedGroup,
  prunePick,
  rangeKeys,
  rowSelected,
} from "./multiSelect";
import type { SidebarRow } from "./sidebarModel";

const repo = (key: string, id = `r:${key}`) =>
  ({ id, kind: "repo", repo: { key } }) as unknown as SidebarRow;
const node = (id: string) =>
  ({ id, kind: id.startsWith("g:") ? "group" : "owner" }) as unknown as SidebarRow;

// A group with a, b; an owner with c, d; the favourite copy of b on top.
const ROWS: readonly SidebarRow[] = [
  node("favorites"),
  repo("b", "fav:b"),
  node("g:1"),
  repo("a"),
  repo("b"),
  node("owner:x"),
  repo("c"),
  repo("d"),
];

const keys = { shiftKey: false, metaKey: false, ctrlKey: false };

describe("clickMode", () => {
  it.each([
    ["plain click", keys, true, "plain"],
    ["shift on macOS", { ...keys, shiftKey: true }, true, "range"],
    ["shift on Windows", { ...keys, shiftKey: true }, false, "range"],
    ["cmd on macOS", { ...keys, metaKey: true }, true, "toggle"],
    ["ctrl on macOS is the context menu", { ...keys, ctrlKey: true }, true, "plain"],
    ["ctrl on Windows/Linux", { ...keys, ctrlKey: true }, false, "toggle"],
    ["meta (Windows key) elsewhere", { ...keys, metaKey: true }, false, "plain"],
  ])("%s", (_, event, mac, want) => {
    expect(clickMode(event, mac)).toBe(want);
  });
});

describe("rangeKeys", () => {
  it("takes the repos between both rows in list order, either direction, each once", () => {
    expect(rangeKeys(ROWS, "r:a", "r:d")).toEqual(["a", "b", "c", "d"]);
    expect(rangeKeys(ROWS, "r:d", "r:a")).toEqual(["a", "b", "c", "d"]);
    expect(rangeKeys(ROWS, "fav:b", "r:b")).toEqual(["b", "g:1", "a"]);
  });
  it("takes groups, skips automatic nodes, falls back to the target when the anchor is gone", () => {
    expect(rangeKeys(ROWS, "g:1", "r:a")).toEqual(["g:1", "a"]);
    expect(rangeKeys(ROWS, "owner:x", "r:c")).toEqual(["c"]);
    expect(rangeKeys(ROWS, "r:gone", "r:c")).toEqual(["c"]);
    expect(rangeKeys(ROWS, "r:a", "r:gone")).toEqual([]);
  });
});

describe("clickPick", () => {
  it("a plain click picks one repo and sets the anchor", () => {
    expect(clickPick({ keys: ["a", "c"], anchor: "r:a" }, ROWS, "r:d", "plain")).toEqual({
      keys: ["d"],
      anchor: "r:d",
    });
  });
  it("cmd/ctrl adds and drops single repos, starting from the repo shown", () => {
    const one = clickPick(NO_PICK, ROWS, "r:c", "toggle", "a");
    expect(one.keys).toEqual(["a", "c"]);
    const two = clickPick(one, ROWS, "r:a", "toggle");
    expect(two.keys).toEqual(["c"]);
    expect(isMulti(two)).toBe(false);
  });
  it("shift picks the range from the anchor, which stays", () => {
    const start = clickPick(NO_PICK, ROWS, "r:a", "plain");
    const range = clickPick(start, ROWS, "r:d", "range");
    expect(range).toEqual({ keys: ["a", "b", "c", "d"], anchor: "r:a", base: [] });
    expect(clickPick(range, ROWS, "r:b", "range").keys).toEqual(["a", "b"]);
  });
  it("a range after cmd/ctrl-clicks adds to them, like Finder and Explorer", () => {
    const a = clickPick(NO_PICK, ROWS, "r:a", "plain");
    const c = clickPick(a, ROWS, "r:c", "toggle");
    expect(clickPick(c, ROWS, "r:d", "range").keys).toEqual(["a", "c", "d"]);
    // A second range from the same anchor replaces the first one, not the base.
    const back = clickPick(clickPick(c, ROWS, "r:d", "range"), ROWS, "r:c", "range");
    expect(back.keys).toEqual(["a", "c"]);
  });
  it("shift without an anchor starts from the repo shown", () => {
    expect(clickPick(NO_PICK, ROWS, "r:c", "range", "a").keys).toEqual(["a", "b", "c"]);
  });
  it("picks groups like repos and ignores automatic nodes", () => {
    const pick = { keys: ["a", "b"], anchor: "r:a" };
    expect(clickPick(pick, ROWS, "owner:x", "toggle")).toBe(pick);
    expect(clickPick(pick, ROWS, "g:1", "toggle").keys).toEqual(["b", "g:1", "a"]);
    expect(pickedGroup("g:1")).toBe("1");
    expect(pickedGroup("a")).toBeNull();
  });
});

describe("keyboard", () => {
  it("shift+arrow extends from the anchor, or from the row left", () => {
    const first = extendPick(NO_PICK, ROWS, "r:a", "r:b");
    expect(first).toEqual({ keys: ["a", "b"], anchor: "r:a", base: [] });
    const back = extendPick(first, ROWS, "r:b", "g:1");
    expect(back.keys).toEqual(["g:1", "a"]);
  });
  it("cmd/ctrl+A picks every shown repo", () => {
    expect(pickAll(ROWS).keys).toEqual(["b", "g:1", "a", "c", "d"]);
    expect(pickAll([node("owner:x")])).toBe(NO_PICK);
  });
});

describe("selection state", () => {
  it("marks the picked repos in a multi-selection, else the repo shown", () => {
    const pick = { keys: ["a", "c"], anchor: "r:a" };
    expect(rowSelected(pick, "c", "d")).toBe(true);
    expect(rowSelected(pick, "d", "d")).toBe(false);
    expect(rowSelected({ keys: ["a"], anchor: null }, "d", "d")).toBe(true);
  });
  it("drops repos that are gone", () => {
    const pick = { keys: ["a", "x"], anchor: null };
    expect(prunePick(pick, new Set(["a"])).keys).toEqual(["a"]);
    const same = { keys: ["a"], anchor: null };
    expect(prunePick(same, new Set(["a"]))).toBe(same);
  });
});

describe("bulkPlan", () => {
  const states: Record<string, string> = { a: "active", b: "paused", c: "observed", d: "off" };
  it("pauses the working repos and switches on the paused and read ones", () => {
    const plan = bulkPlan(["a", "b", "c", "d"], (k) => states[k], new Set(["a"]));
    expect(plan.pause).toEqual(["a"]);
    expect(plan.activate).toEqual(["b", "c"]);
    expect(plan.star).toEqual(["b", "c", "d"]);
    expect(plan.unstar).toEqual([]);
  });
  it("offers to unstar only when every picked repo is a favourite", () => {
    const plan = bulkPlan(["a", "b"], (k) => states[k], new Set(["a", "b"]));
    expect(plan.star).toEqual([]);
    expect(plan.unstar).toEqual(["a", "b"]);
  });
});

describe("bulk on groups (#337)", () => {
  it("stars only the repos picked themselves", () => {
    const plan = bulkPlan(["a", "b"], () => "active", new Set(), ["a"]);
    expect(plan.pause).toEqual(["a", "b"]);
    expect(plan.star).toEqual(["a"]);
    expect(bulkPlan(["a"], () => "active", new Set(), []).unstar).toEqual([]);
  });
  it("removes every repo of the selection, those inside picked groups included", () => {
    // "a" picked itself, "b" and "c" inside a picked group; any state, starred or not.
    const plan = bulkPlan(["a", "b", "c"], (k) => (k === "a" ? "active" : "off"), new Set(["b"]), [
      "a",
    ]);
    expect(plan.remove).toEqual(["a", "b", "c"]);
    expect(bulkPlan([], () => "active", new Set()).remove).toEqual([]);
  });
  it("moves what does not already travel inside a picked group", () => {
    // outer › inner; repo x in inner, y in outer, z loose.
    const parents: Record<string, string | null> = { outer: null, inner: "outer", other: null };
    const homes: Record<string, string | null> = { x: "inner", y: "outer", z: null };
    const plan = movePlan(
      ["g:outer", "g:inner", "x", "y", "z", "g:other"],
      (g) => parents[g] ?? null,
      (r) => homes[r] ?? null,
    );
    expect(plan).toEqual({ groups: ["outer", "other"], repos: ["z"] });
  });
});
