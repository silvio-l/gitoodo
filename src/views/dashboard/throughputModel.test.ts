import { describe, expect, it } from "vitest";

import { barHeights, firstWeekday, scopeOf, weekStarts } from "./throughputModel";

describe("throughput", () => {
  it("starts weeks at local midnight of the locale's first weekday", () => {
    // Wednesday 11 Nov 2026, 15:00 local.
    const now = new Date(2026, 10, 11, 15, 0);
    const monday = weekStarts(now, 1, 3);
    expect(monday.map((d) => [d.getMonth(), d.getDate(), d.getHours()])).toEqual([
      [9, 26, 0],
      [10, 2, 0],
      [10, 9, 0],
    ]);
    const sunday = weekStarts(now, 7, 1)[0];
    expect([sunday?.getDate(), sunday?.getDay()]).toEqual([8, 0]);
    const saturday = weekStarts(now, 6, 1)[0];
    expect([saturday?.getDate(), saturday?.getDay()]).toEqual([7, 6]);
    // On the first weekday itself the running week begins that midnight.
    expect(weekStarts(new Date(2026, 10, 9, 0, 0), 1, 1)[0]?.getDate()).toBe(9);
    expect(firstWeekday("not a locale !")).toBe(1);
  });

  it("reduces rows to distinct repositories and scales bars to the busiest week", () => {
    expect(
      scopeOf([
        { account: "b", repo: "x/y" },
        { account: "a", repo: "x/y" },
        { account: "b", repo: "x/y" },
      ]),
    ).toEqual([
      { account: "a", repo: "x/y" },
      { account: "b", repo: "x/y" },
    ]);
    expect(barHeights([0, 1, 4, 100])).toEqual([0, 8, 8, 100]);
    expect(barHeights([0, 0])).toEqual([0, 0]);
  });
});
