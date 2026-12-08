import { describe, expect, it } from "vitest";

import { firstFew } from "./showMoreModel";

const list = (n: number) => Array.from({ length: n }, (_, i) => i + 1);

describe("firstFew", () => {
  it.each<[number, boolean, number, number, boolean]>([
    // length, expanded, shown, hidden, long
    [0, false, 0, 0, false],
    [5, false, 5, 0, false],
    // One more than the limit shows whole: no toggle for a single row.
    [6, false, 6, 0, false],
    [7, false, 5, 2, true],
    [7, true, 7, 0, true],
    [200, false, 5, 195, true],
  ])("%i entries, expanded %s", (length, expanded, shown, hidden, long) => {
    const result = firstFew(list(length), 5, expanded);
    expect([result.shown.length, result.hidden, result.long]).toEqual([shown, hidden, long]);
  });

  it("keeps the order and starts at the top", () => {
    expect(firstFew(list(9), 3, false).shown).toEqual([1, 2, 3]);
  });
});
