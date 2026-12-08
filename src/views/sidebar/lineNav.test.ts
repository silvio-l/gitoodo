import { describe, expect, it } from "vitest";
import { focusBack, lineId, lineIdsOf, lineKey, lineRow, shownLines, stepFrom } from "./lineNav";
import type { WorkLine } from "./repoActivity";

const line = (number: number): WorkLine => ({
  number,
  title: `Issue ${String(number)}`,
  agent: null,
  at: null,
  state: "blocked",
  reason: "",
});

const NONE = { altKey: false, metaKey: false, ctrlKey: false, shiftKey: false };
const ROW = "r:fj/me/app";

// A repo with two lines, then the next repo: the order the arrows walk.
const NAV = ["g:1", ROW, lineId(ROW, 4), lineId(ROW, 9), "r:fj/me/next"];

describe("line ids", () => {
  it("name the row they stand under", () => {
    expect(lineId(ROW, 4)).toBe("l:r:fj/me/app#4");
    expect(lineId(ROW, null)).toBe("l:r:fj/me/app#more");
    expect(lineRow(lineId(ROW, 4))).toBe(ROW);
    expect(lineRow(lineId("fav:fj/me/app", null))).toBe("fav:fj/me/app");
    expect(lineRow(ROW)).toBeNull();
  });

  it('show three lines, then "+n more"; a single one left over shows itself', () => {
    expect(lineIdsOf(ROW, [1, 2, 3].map(line))).toEqual([1, 2, 3].map((n) => lineId(ROW, n)));
    expect(lineIdsOf(ROW, [1, 2, 3, 4].map(line))).toEqual([1, 2, 3, 4].map((n) => lineId(ROW, n)));
    expect(lineIdsOf(ROW, [1, 2, 3, 4, 5].map(line))).toEqual([
      ...[1, 2, 3].map((n) => lineId(ROW, n)),
      lineId(ROW, null),
    ]);
    expect(shownLines([1, 2, 3, 4, 5])).toEqual([1, 2, 3]);
    expect(lineIdsOf(ROW, [])).toEqual([]);
  });
});

describe("keys on the rows and lines of the tree", () => {
  it("Down from a repo goes into its first line, and on to the next repo after the last", () => {
    expect(stepFrom(NAV, ROW, "list.next")).toBe(lineId(ROW, 4));
    expect(stepFrom(NAV, lineId(ROW, 9), "list.next")).toBe("r:fj/me/next");
    expect(stepFrom(NAV, "r:fj/me/next", "list.prev")).toBe(lineId(ROW, 9));
    expect(stepFrom(NAV, "nowhere", "list.next")).toBeNull();
  });

  const at = (id: string) => ({ id, rowId: ROW, navIds: NAV });

  it("Up and Down walk rows and lines together, Home and End jump to the ends", () => {
    expect(lineKey("ArrowDown", NONE, false, at(lineId(ROW, 4)))).toEqual({
      kind: "focus",
      id: lineId(ROW, 9),
    });
    expect(lineKey("ArrowUp", NONE, false, at(lineId(ROW, 4)))).toEqual({
      kind: "focus",
      id: ROW,
    });
    expect(lineKey("Home", NONE, false, at(lineId(ROW, 4)))).toEqual({ kind: "focus", id: "g:1" });
    expect(lineKey("End", NONE, false, at(lineId(ROW, 4)))).toEqual({
      kind: "focus",
      id: "r:fj/me/next",
    });
  });

  it("Left goes to the repo, Right has nothing to enter; mirrored right to left", () => {
    expect(lineKey("ArrowLeft", NONE, false, at(lineId(ROW, 9)))).toEqual({
      kind: "focus",
      id: ROW,
    });
    expect(lineKey("ArrowRight", NONE, false, at(lineId(ROW, 9)))).toEqual({ kind: "stay" });
    expect(lineKey("ArrowRight", NONE, true, at(lineId(ROW, 9)))).toEqual({
      kind: "focus",
      id: ROW,
    });
    expect(lineKey("ArrowLeft", NONE, true, at(lineId(ROW, 9)))).toEqual({ kind: "stay" });
  });

  it("Enter and Space open the line", () => {
    expect(lineKey("Enter", NONE, false, at(lineId(ROW, 4)))).toEqual({ kind: "open" });
    expect(lineKey(" ", NONE, false, at(lineId(ROW, 4)))).toEqual({ kind: "open" });
  });

  it("leaves modified and other keys alone", () => {
    expect(lineKey("Enter", { ...NONE, metaKey: true }, false, at(lineId(ROW, 4)))).toBeNull();
    expect(lineKey("ArrowDown", { ...NONE, shiftKey: true }, false, at(lineId(ROW, 4)))).toBeNull();
    expect(lineKey("ArrowUp", { ...NONE, altKey: true }, false, at(lineId(ROW, 4)))).toBeNull();
    expect(lineKey("f", NONE, false, at(lineId(ROW, 4)))).toBeNull();
  });
});

describe("focusBack: the narrow layout's Back returns to the line opened from it", () => {
  const shows = (ids: readonly string[]) => (id: string) => ids.includes(id);

  it("goes to the line while it shows", () => {
    expect(focusBack(lineId(ROW, 4), shows(NAV))).toBe(lineId(ROW, 4));
    expect(focusBack(lineId(ROW, null), shows([ROW, lineId(ROW, null)]))).toBe(lineId(ROW, null));
  });

  it("goes to its repo when the line went meanwhile, and nowhere when neither shows", () => {
    expect(focusBack(lineId(ROW, 7), shows(NAV))).toBe(ROW);
    expect(focusBack(lineId(ROW, 7), shows([]))).toBeNull();
    expect(focusBack(ROW, shows(NAV))).toBe(ROW);
  });
});
