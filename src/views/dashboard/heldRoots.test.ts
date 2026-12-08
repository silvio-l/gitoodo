import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { ReleaseFocus, ReleaseItem, RepoModel } from "../../core/types";
import { setLanguage } from "../../i18n";
import { FocusHeldCard } from "../overview/FocusHeldCard";
import { FocusOverflow, overflowShown } from "../settings/FocusOverflow";
import { heldRoots } from "./heldRoots";
import { blockedText, focusHeld, focusNote } from "./releaseFocus";

function item(
  number: number,
  blockers: number[] = [],
  extra: Partial<ReleaseItem> = {},
): ReleaseItem {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `https://forge.test/o/r/issues/${String(number)}`,
    state: "open",
    reason: "milestone",
    ...(blockers.length === 0 ? {} : { blockers }),
    ...extra,
  };
}

const roots = (items: ReleaseItem[]) =>
  heldRoots(items).map((r) => [r.item.number, r.holds, [...r.outside], [...r.cycle]]);

describe("the issues that hold a release up", () => {
  it("follows a chain to its end and counts everyone it holds up", () => {
    // 1 → 2 → 3 → 4: only #4 holds the release up, and all three wait on it.
    expect(roots([item(1, [2]), item(2, [3]), item(3, [4]), item(4)])).toEqual([[4, 3, [], []]]);
  });

  it("counts a diamond once", () => {
    // 1 waits on 2 and 3, both wait on 4.
    expect(roots([item(1, [2, 3]), item(2, [4]), item(3, [4]), item(4)])).toEqual([[4, 3, [], []]]);
  });

  it("names a circle once, by its lowest number, with the others in it", () => {
    // 2 and 3 wait on each other, 1 waits on 2.
    expect(roots([item(1, [2]), item(2, [3]), item(3, [2])])).toEqual([[2, 2, [], [3]]]);
    // A circle that waits on a root outside it is no root itself.
    expect(roots([item(1, [2]), item(2, [1, 5]), item(5)])).toEqual([[5, 2, [], []]]);
  });

  it("names what a root waits for outside the release, alone or not", () => {
    expect(roots([item(1, [2]), item(2, [99]), item(3, [98])])).toEqual([
      [2, 1, [99], []],
      [3, 0, [98], []],
    ]);
  });

  it("leaves out done issues, issues of another repository and ones nobody waits on", () => {
    expect(
      roots([
        item(1, [2]),
        item(2, [], { state: "merged" }),
        item(3),
        item(4, [5]),
        item(5, [], { repo: "o/other" }),
      ]),
    ).toEqual([
      // #2 is done: what #1 waited on is no longer open, it waits on nothing in the release.
      // #5 is in another repository: outside the release for #4.
      [4, 0, [5], []],
    ]);
  });

  it("orders by how many wait, then by number", () => {
    const list = [item(1, [10]), item(2, [10]), item(3, [11]), item(10), item(11), item(12, [97])];
    expect(heldRoots(list).map((r) => r.item.number)).toEqual([10, 11, 12]);
  });
});

const held: ReleaseFocus = {
  choice: { kind: "next" },
  active: true,
  release_id: 1,
  title: "0.1.0",
  held: true,
};

function heldRepo(focus: ReleaseFocus, items: ReleaseItem[]): RepoModel {
  return {
    account_id: "acc",
    full_name: "o/r",
    issues: [
      { number: 19, title: "", readiness: "needs-clarification", score: 0 },
      { number: 31, title: "", readiness: "held", score: 0 },
    ],
    release: {
      enabled: true,
      focus,
      items: [],
      releases: [{ id: 1, title: "0.1.0", next: true, items }],
    },
  } as unknown as RepoModel;
}

describe("the queue's card for a held release", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  // The callamingo case: many issues on a few roots, more roots than the card lists.
  const items = [
    item(19, [66, 67]),
    item(21, [19]),
    item(22, [19]),
    item(23, [22]),
    item(66),
    item(67, [], { state: "in-progress" }),
    item(31, [32]),
    item(32, [33]),
    item(33),
    item(40),
    item(41, [40]),
    item(50, [96]),
  ];

  it("lists at most three roots with what they wait for and counts the rest", () => {
    const [card] = focusHeld([heldRepo(held, items)]);
    expect(card?.title).toBe("0.1.0: nothing can start");
    expect(card?.sentence).toBe("The autopilot stops until an issue of the release is ready.");
    expect(card?.roots.map((r) => [r.number, r.state, r.holds])).toEqual([
      [66, null, "holds up 4 more"],
      [67, "In progress", "holds up 4 more"],
      [33, null, "holds up 2 more"],
    ]);
    expect(card?.more).toBe("+2 more");
    expect(blockedText(items)).toBe("held up by #66, #67, #33 +2 more");
  });

  it("says when the autopilot takes the issues in no release meanwhile", () => {
    const allowed = { ...held, overflow_allowed: true, overflow: true };
    const [card] = focusHeld([heldRepo(allowed, items)]);
    expect(card?.overflow).toBe(true);
    expect(card?.sentence).toBe(
      "Meanwhile the autopilot takes ready issues in no release (allowed in the release settings).",
    );
    expect(focusNote(allowed)).toBe(
      "Nothing in 0.1.0 can start right now – meanwhile the autopilot takes ready issues in no release, never one of another release.",
    );
    // Allowed, but nothing in no release is ready: the focus holds as without the option.
    expect(focusNote({ ...held, overflow_allowed: true })).toContain("starts nothing outside");
  });

  it("renders the rows with the full title on hover and no edge list", () => {
    const view = focusHeld([heldRepo(held, items)])[0];
    if (view === undefined) throw new Error("no card");
    const html = renderToStaticMarkup(createElement(FocusHeldCard, { view }));
    expect(html).toContain("What holds it up");
    expect(html).toContain('title="#66 Issue 66"');
    expect(html).toContain("In progress · holds up 4 more");
    expect(html).toContain("+2 more");
    expect(html).not.toContain(" on #");
    // A root that waits for a person says so in the readiness words of the board.
    const asks = renderToStaticMarkup(
      createElement(FocusHeldCard, {
        view: focusHeld([heldRepo(held, [item(19), item(21, [19])])])[0] ?? view,
      }),
    );
    expect(asks).toContain("Needs clarification · holds up 1 more");
  });

  it("speaks German too", () => {
    setLanguage("de");
    const [card] = focusHeld([heldRepo(held, items)]);
    expect(card?.title).toBe("0.1.0: nichts startbar");
    expect(card?.sentence).toMatch(/^Der Autopilot hält an, bis .+ Release bereit/);
    expect(card?.roots[0]?.holds).toBe("hält 4 weitere auf");
    expect(card?.more).toBe("+2 weitere");
  });
});

describe("the overflow option", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("is a switch with one sentence, off by default, hidden for all issues", () => {
    const html = renderToStaticMarkup(
      createElement(FocusOverflow, {
        account: "acc",
        repo: "o/r",
        focus: { choice: { kind: "next" }, active: true },
        testId: "x",
        onSaved: () => undefined,
        onFailed: () => undefined,
      }),
    );
    expect(html).toContain('role="switch"');
    expect(html).not.toContain("checked");
    expect(html).toContain("mit bereiten Issues ohne Release weitermachen");
    expect(html).toContain("Issues eines anderen Release nimmt er nie.");
    const on = renderToStaticMarkup(
      createElement(FocusOverflow, {
        account: "acc",
        repo: "o/r",
        focus: { choice: { kind: "next" }, active: true, overflow_allowed: true },
        testId: "x",
        onSaved: () => undefined,
        onFailed: () => undefined,
      }),
    );
    expect(on).toContain("checked");
    expect(overflowShown({ choice: { kind: "all" }, active: false })).toBe(false);
    expect(overflowShown(undefined)).toBe(true);
  });
});
