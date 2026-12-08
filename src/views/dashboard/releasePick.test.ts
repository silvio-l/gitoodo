import { describe, expect, it } from "vitest";

import type { IssueModel, Readiness, ReleaseItem, RepoModel } from "../../core/types";
import { assignOffer, workerRef } from "./ReleaseAssign";
import {
  addedVia,
  ageUnit,
  allState,
  narrowed,
  needsElsewhere,
  NO_FILTER,
  openMembers,
  openNeeds,
  pickFacts,
  pickList,
  pickOptions,
  pickRange,
  pickState,
  plainExcerpt,
  sizeOfLabel,
  sizeSum,
  suggestion,
  selectable,
  toggleAll,
  typeOfLabel,
  withNeeds,
} from "./releasePick";

const REPO = "o/app";

function issue(
  number: number,
  labels: readonly string[] = [],
  extra: Partial<IssueModel> = {},
): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    labels,
    readiness: "ready",
    dependencies: [],
    cycle: false,
    score: 0,
    ...extra,
  };
}

const none = new Set<number>();

describe("labels", () => {
  it.each([
    ["bug", "bug"],
    ["type:Bug", "bug"],
    ["kind/enhancement", "feature"],
    ["typ:aufgabe", "chore"],
    ["documentation", "docs"],
    ["frage", "question"],
    ["type:report", "report"],
    ["typ:bericht", "report"],
    ["priority:p1", null],
    ["ui", null],
  ])("type of %j is %j", (label, type) => {
    expect(typeOfLabel(label)).toBe(type);
  });

  it.each([
    ["size:s", "s"],
    ["size/M", "m"],
    ["Size:XL", "xl"],
    ["size:huge", null],
    ["sizes", null],
  ])("size of %j is %j", (label, size) => {
    expect(sizeOfLabel(label)).toBe(size);
  });

  it("splits labels into priority, type, size and topics, leaving out the autopilot's own", () => {
    const facts = pickFacts(
      [
        issue(1, [
          "ready",
          "priority:p3",
          "prio:1",
          "type:bug",
          "enhancement",
          "size:m",
          "ui",
          "host:mac",
          "os:linux",
          "gitoodo",
          "release:next",
          "status/blocked",
          "Status:Ready",
        ]),
      ],
      REPO,
    ).get(1);
    expect(facts).toMatchObject({
      priority: 1,
      type: "bug",
      size: "m",
      topics: ["ui"],
      state: "ready",
    });
  });

  it("leaves priority, type and size empty without such labels", () => {
    expect(pickFacts([issue(1, ["ui"])], REPO).get(1)).toMatchObject({
      priority: null,
      type: null,
      size: null,
      openedAt: null,
    });
  });
});

describe("state", () => {
  it.each<[Readiness, string]>([
    ["ready", "ready"],
    ["blocked", "blocked"],
    ["in-progress", "running"],
    ["in-review", "running"],
    ["needs-human", "you"],
    ["needs-approval", "you"],
    ["needs-clarification", "you"],
    ["stalled", "you"],
    // Kept back by extern: nothing the user has to do (#1816).
    ["held", "held"],
  ])("%s is %s", (readiness, state) => {
    expect(pickState(readiness)).toBe(state);
  });

  it("never shows a held issue as waiting for you, but keeps it a candidate (#1816)", () => {
    const facts = pickFacts([issue(4, ["extern"], { readiness: "held" })], REPO);
    expect(facts.get(4)?.state).toBe("held");
  });

  it("shows an umbrella like a blocked issue that needs its children, the mark no topic (#1816)", () => {
    const umbrella = issue(4, ["prd", "ui"], {
      readiness: "blocked",
      dependencies: [`${REPO}#5`, `${REPO}#6`],
    });
    const facts = pickFacts([umbrella, issue(5), issue(6, [], { readiness: "in-progress" })], REPO);
    expect(facts.get(4)?.state).toBe("blocked");
    expect(facts.get(4)?.needs).toEqual([5, 6]);
    expect(facts.get(4)?.topics).toEqual(["ui"]);
  });
});

describe("dependencies", () => {
  const issues = [
    issue(1, [], { dependencies: [`${REPO}#2`, `${REPO}#9`, "o/lib#4", `${REPO}#1`] }),
    issue(2, [], { dependencies: [`${REPO}#3`] }),
    issue(3),
    issue(5, [], { dependencies: [`${REPO}#2`] }),
  ];
  const facts = pickFacts(issues, REPO);

  it("lists open needs of the same repo, foreign ones apart, and who waits", () => {
    expect(facts.get(1)?.needs).toEqual([2]);
    expect(facts.get(1)?.needsElsewhere).toEqual(["o/lib#4"]);
    expect(facts.get(2)?.waiting).toEqual([1, 5]);
    expect(facts.get(3)?.waiting).toEqual([2]);
  });

  it("takes along what the picked issues need, through each other", () => {
    expect([...openNeeds(facts, none, [1])]).toEqual([
      [2, 1],
      [3, 1],
    ]);
    expect([...withNeeds(facts, none, [1])].sort()).toEqual([1, 2, 3]);
    expect([...openNeeds(facts, none, [1, 2])]).toEqual([[3, 2]]);
  });

  it("does not take along what is in the release already, but what it needs", () => {
    // #2 is a member: it stays out, but #3, which #2 needs, still comes along for #1.
    expect([...openNeeds(facts, new Set([2]), [1])]).toEqual([[3, 1]]);
    expect([...openNeeds(facts, new Set([2, 3]), [1])]).toEqual([]);
  });

  it("goes on through an issue of another release without taking it", () => {
    const later = pickFacts(
      [
        issue(1, [], { dependencies: [`${REPO}#2`] }),
        issue(2, [], { dependencies: [`${REPO}#3`], milestone: "v2.0.0" }),
        issue(3),
      ],
      REPO,
    );
    expect([...openNeeds(later, none, [1])]).toEqual([[3, 1]]);
  });

  it("ends in a cycle and skips closed or unknown issues", () => {
    const loop = pickFacts(
      [
        issue(1, [], { dependencies: [`${REPO}#2`] }),
        issue(2, [], { dependencies: [`${REPO}#3`, `${REPO}#40`] }),
        issue(3, [], { dependencies: [`${REPO}#1`, `${REPO}#2`] }),
      ],
      REPO,
    );
    // #40 is closed (not among the open issues): nothing to take along.
    expect([...openNeeds(loop, none, [1])]).toEqual([
      [2, 1],
      [3, 1],
    ]);
    expect([...suggestion(loop, none, [])].sort()).toEqual([1, 2, 3]);
  });

  it("names the needs in other repositories of the selection and what comes along", () => {
    expect(needsElsewhere(facts, none, [5])).toEqual([]);
    const chain = pickFacts(
      [
        issue(1, [], { dependencies: [`${REPO}#2`, "o/lib#10"] }),
        issue(2, [], { dependencies: ["o/lib#4", "o/lib#10"] }),
      ],
      REPO,
    );
    expect(needsElsewhere(chain, none, [1])).toEqual(["o/lib#4", "o/lib#10"]);
    expect(needsElsewhere(chain, none, [])).toEqual([]);
  });

  it("places added issues below the top that needs them, as the core lists them (#1824)", () => {
    // #1 needs #2, which needs #3: both below #1, also when #2 was picked itself.
    expect([...addedVia(facts, withNeeds(facts, none, [1]))].sort()).toEqual([
      [2, 1],
      [3, 1],
    ]);
    expect([...addedVia(facts, [1, 2, 3])].sort()).toEqual([
      [2, 1],
      [3, 1],
    ]);
    // Two tops share #2: the lower one gets it.
    expect([...addedVia(facts, [5, 1, 2, 3])].sort()).toEqual([
      [2, 1],
      [3, 1],
    ]);
    // Alone, #2 is a top with #3 below it; an issue nobody needs has no place below another.
    expect([...addedVia(facts, [2, 3])]).toEqual([[3, 2]]);
    expect([...addedVia(facts, [3])]).toEqual([]);
  });

  it("puts a cycle without a top below its lowest number", () => {
    const loop = pickFacts(
      [
        issue(7, [], { dependencies: [`${REPO}#8`] }),
        issue(8, [], { dependencies: [`${REPO}#7`] }),
      ],
      REPO,
    );
    expect([...addedVia(loop, [8, 7])]).toEqual([[8, 7]]);
  });
});

describe("list", () => {
  const day = 86_400_000;
  const issues = [
    issue(3, ["priority:p3", "bug", "ui"], {
      score: 10,
      created_at: new Date(5 * day).toISOString(),
    }),
    issue(7, ["priority:p1", "enhancement", "ui"], {
      score: 40,
      created_at: new Date(9 * day).toISOString(),
    }),
    issue(12, ["bug"], { score: 30, release: "label" }),
    issue(15, ["api"], { score: 20, created_at: new Date(1 * day).toISOString() }),
    issue(18, [], { score: 25, release_title: "v2.0.0" }),
    // Assigned to a milestone that is no open release (closed or another one): not offered either.
    issue(21, [], { score: 35, milestone: "Backlog" }),
  ];
  const facts = pickFacts(issues, REPO);
  const numbers = (list: ReturnType<typeof pickList>) => list.shown.map((f) => f.issue.number);

  it("leaves out what is in a release or any milestone, most important first", () => {
    const list = pickList(facts, none, NO_FILTER, "score", 50);
    expect(numbers(list)).toEqual([7, 15, 3]);
    expect(list.total).toBe(3);
  });

  it.each([
    ["priority", [7, 15, 3]],
    ["oldest", [15, 3, 7]],
    ["newest", [7, 3, 15]],
  ] as const)("sorts by %s", (sort, order) => {
    expect(numbers(pickList(facts, none, NO_FILTER, sort, 50))).toEqual(order);
  });

  it("filters by priority, type, label and words", () => {
    const by = (filter: Partial<typeof NO_FILTER>) =>
      numbers(pickList(facts, none, { ...NO_FILTER, ...filter }, "score", 50));
    expect(by({ priority: 1 })).toEqual([7]);
    expect(by({ priority: "none" })).toEqual([15]);
    expect(by({ type: "bug" })).toEqual([3]);
    expect(by({ type: "none" })).toEqual([15]);
    expect(by({ topic: "ui" })).toEqual([7, 3]);
    expect(by({ topic: "ui", query: "#3" })).toEqual([3]);
  });

  it("counts what the limit cuts off", () => {
    const list = pickList(facts, none, NO_FILTER, "score", 2);
    expect(list.more).toBe(1);
  });

  it("offers only the filter values some candidate has", () => {
    expect(pickOptions(facts, none)).toEqual({
      priorities: [1, 3, "none"],
      types: ["bug", "feature", "none"],
      topics: ["ui", "api"],
    });
  });
});

describe("suggestion", () => {
  it("takes the p1 issues with their needs", () => {
    const facts = pickFacts(
      [
        issue(1, ["priority:p1"], { dependencies: [`${REPO}#2`] }),
        issue(2),
        issue(3, [], { score: 99 }),
      ],
      REPO,
    );
    expect([...suggestion(facts, none)].sort()).toEqual([1, 2]);
  });

  it("without p1 takes the most important ready ones", () => {
    const facts = pickFacts(
      [1, 2, 3, 4, 5, 6, 7].map((n) =>
        issue(n, [], { score: n, readiness: n === 7 ? "blocked" : "ready" }),
      ),
      REPO,
    );
    expect([...suggestion(facts, none)].sort()).toEqual([2, 3, 4, 5, 6]);
  });

  describe("with the release's own issues", () => {
    // #10 and #11 are in the release; #10 needs #20 (which needs #21 and o/lib#52), #11 needs
    // #10 (a member) and the closed #30. #1 is p1 and needs #2; #2 needs #20 too.
    const issues = [
      issue(10, [], { dependencies: [`${REPO}#20`], release: "milestone", milestone: "v1.0.0" }),
      issue(11, [], {
        dependencies: [`${REPO}#10`, `${REPO}#30`],
        release: "milestone",
        milestone: "v1.0.0",
      }),
      issue(20, [], { dependencies: [`${REPO}#21`, "o/lib#52"], readiness: "blocked" }),
      issue(21, [], { readiness: "blocked" }),
      issue(1, ["priority:p1"], { dependencies: [`${REPO}#2`] }),
      issue(2, [], { dependencies: [`${REPO}#20`], readiness: "blocked" }),
      issue(9, [], { readiness: "blocked" }),
    ];
    const facts = pickFacts(issues, REPO);
    const members = new Set([10, 11]);

    it("takes along what the release's issues need, transitively", () => {
      expect([...suggestion(facts, members, [10, 11])].sort((a, b) => a - b)).toEqual([
        1, 2, 20, 21,
      ]);
    });

    it("suggests the dependencies alone when nothing is urgent or ready", () => {
      const quiet = pickFacts(
        issues.filter((i) => i.number !== 1 && i.number !== 2),
        REPO,
      );
      expect([...suggestion(quiet, members, [10, 11])].sort((a, b) => a - b)).toEqual([20, 21]);
      expect(suggestion(quiet, members, []).size).toBe(0);
    });

    it("never suggests a member, a closed issue or one of another repository", () => {
      const got = suggestion(facts, members, [10, 11]);
      for (const n of [10, 11, 30, 52, 9]) expect(got.has(n)).toBe(false);
      expect(needsElsewhere(facts, members, got)).toEqual(["o/lib#52"]);
    });

    it("lists the release's open issues of its own repository", () => {
      const item = (number: number, extra: Partial<ReleaseItem> = {}): ReleaseItem => ({
        number,
        title: "",
        html_url: "",
        state: "open",
        reason: "milestone",
        ...extra,
      });
      expect(
        openMembers([
          item(10),
          item(11, { state: "in-progress" }),
          item(12, { state: "closed" }),
          item(13, { state: "merged" }),
          item(52, { repo: "o/lib", reason: "dependency" }),
        ]),
      ).toEqual([10, 11]);
    });
  });
});

describe("size sum", () => {
  it("counts the selection per size, smallest first, and those without", () => {
    const facts = pickFacts(
      [issue(1, ["size:l"]), issue(2, ["size:s"]), issue(3, ["size:s"]), issue(4)],
      REPO,
    );
    const sum = sizeSum(facts, [1, 2, 3, 4]);
    expect([...sum.bySize]).toEqual([
      ["s", 2],
      ["l", 1],
    ]);
    expect(sum.unsized).toBe(1);
  });
});

describe("age and text", () => {
  it.each([
    [0, { value: 0, unit: "day" }],
    [3, { value: 3, unit: "day" }],
    [59, { value: 59, unit: "day" }],
    [90, { value: 3, unit: "month" }],
    [800, { value: 2, unit: "year" }],
  ])("%d days", (days, age) => {
    expect(ageUnit(days * 86_400_000)).toEqual(age);
  });

  it("makes a plain one-line excerpt of markdown", () => {
    expect(
      plainExcerpt(
        "## Ziel\n\n- [ ] **Login** via [SSO](https://x.y)\n<!-- intern -->\n```sh\nrm -rf\n```\n`code` <b>x</b>",
      ),
    ).toBe("Ziel Login via SSO code x");
    expect(plainExcerpt("word ".repeat(100), 20)).toBe("word word word word …");
  });
});

describe("release choice from anywhere", () => {
  const repo = (extra: Partial<RepoModel> = {}): RepoModel => ({
    account_id: "acc",
    full_name: REPO,
    state: "active",
    issues: [issue(1), issue(2, ["priority:p0"], { release: "priority" })],
    release: { enabled: true, items: [] },
    ...extra,
  });
  const ref = (number: number) => ({ account: "acc", repo: REPO, number });

  it("offers the choice, a fixed release for p0, nothing elsewhere", () => {
    expect(assignOffer([repo()], ref(1))).toBe("choose");
    expect(assignOffer([repo()], ref(2))).toBe("fixed");
    expect(assignOffer([repo()], ref(3))).toBe("none");
    expect(assignOffer([repo()], { ...ref(1), account: "other" })).toBe("none");
    expect(assignOffer([repo({ release: { enabled: false, items: [] } })], ref(1))).toBe("none");
  });

  it("reads the issue of a worker key", () => {
    expect(workerRef(`acc/${REPO}#12`, REPO, 12)).toEqual({
      account: "acc",
      repo: REPO,
      number: 12,
    });
    expect(workerRef(`me@x.org/${REPO}#12`, REPO, 12)?.account).toBe("me@x.org");
    expect(workerRef(`acc/${REPO}#12`, REPO, 13)).toBeNull();
    expect(workerRef(`/${REPO}#12`, REPO, 12)).toBeNull();
  });
});

describe("select all (#1546)", () => {
  // 60 candidates, more than the list shows at once; every third one a bug.
  const issues = Array.from({ length: 60 }, (_, i) =>
    issue(i + 1, i % 3 === 0 ? ["bug"] : ["enhancement"], { score: 100 - i }),
  );
  const facts = pickFacts(issues, REPO);
  const bugs = (n: number) => (n - 1) % 3 === 0;

  it("takes every matching candidate, also those beyond the limit", () => {
    const list = pickList(facts, none, NO_FILTER, "score", 50);
    expect(list.shown).toHaveLength(50);
    expect(list.hits).toHaveLength(60);
    const all = toggleAll(none, none, list.hits);
    expect(all.size).toBe(60);
    expect(allState(list.hits, all)).toBe("all");
  });

  it("with a filter takes only what it found, and keeps what was picked before", () => {
    const list = pickList(facts, none, { ...NO_FILTER, type: "bug" }, "score", 50);
    expect(list.hits).toHaveLength(20);
    expect(list.hits.every(bugs)).toBe(true);
    const before = new Set([2]);
    const after = toggleAll(before, before, list.hits);
    expect(after.size).toBe(21);
    expect(after.has(2)).toBe(true);
    // A second click empties only the found ones.
    expect([...toggleAll(after, after, list.hits)]).toEqual([2]);
  });

  it("with a search names the found ones", () => {
    expect(narrowed(NO_FILTER)).toBe(false);
    expect(narrowed({ ...NO_FILTER, query: "  " })).toBe(false);
    expect(narrowed({ ...NO_FILTER, query: "login" })).toBe(true);
    expect(narrowed({ ...NO_FILTER, topic: "ui" })).toBe(true);
    const list = pickList(facts, none, { ...NO_FILTER, query: "#5" }, "score", 50);
    expect(list.hits).toEqual([5]);
  });

  it("is mixed while some are picked, also when they only come along", () => {
    const hits = [1, 2, 3];
    expect(allState(hits, new Set())).toBe("none");
    expect(allState(hits, new Set([2]))).toBe("some");
    expect(allState(hits, new Set([1, 2, 3, 9]))).toBe("all");
    expect(allState([], new Set())).toBe("none");
    // All picked, one of them only along: the click drops the chosen ones.
    expect([...toggleAll(new Set([1, 2]), new Set([1, 2, 3]), hits)]).toEqual([]);
    // Some picked: the click adds the rest.
    expect([...toggleAll(new Set([1]), new Set([1]), hits)].sort()).toEqual([1, 2, 3]);
  });

  it("counts neither assigned nor locked issues (#1541)", () => {
    // #1 needs #3; #4 is in a release already, #5 in a milestone.
    const own = pickFacts(
      [
        issue(1, ["bug"], { dependencies: [`${REPO}#3`] }),
        issue(2, ["bug"]),
        issue(3, ["bug"]),
        issue(4, ["bug"], { release_title: "v1.2" }),
        issue(5, ["bug"], { milestone: "v1.3" }),
        issue(6, ["enhancement"]),
      ],
      REPO,
    );
    const list = pickList(own, none, { ...NO_FILTER, type: "bug" }, "score", 50);
    expect([...list.hits].sort()).toEqual([1, 2, 3]);
    // Nothing picked: all three found ones count.
    expect(selectable(list.hits, openNeeds(own, none, none))).toEqual(list.hits);
    // #1 picked: #3 comes along and is locked, so "select all" is about #1 and #2.
    const chosen = new Set([1]);
    const along = openNeeds(own, none, chosen);
    const picked = withNeeds(own, none, chosen);
    const pickable = selectable(list.hits, along);
    expect([...pickable].sort()).toEqual([1, 2]);
    expect(allState(pickable, picked)).toBe("some");
    // The click adds #2 only; #3 still comes along, not chosen by itself.
    const after = toggleAll(chosen, picked, pickable);
    expect([...after].sort()).toEqual([1, 2]);
    const pickedAfter = withNeeds(own, none, after);
    expect(allState(selectable(list.hits, openNeeds(own, none, after)), pickedAfter)).toBe("all");
    // A second click drops them, and with them the locked one.
    const empty = toggleAll(after, pickedAfter, selectable(list.hits, openNeeds(own, none, after)));
    expect(empty.size).toBe(0);
    expect(withNeeds(own, none, empty).size).toBe(0);
  });

  it("shift-click picks the rows between the last one and this one", () => {
    const order = [5, 9, 2, 7, 4];
    expect([...pickRange(new Set([5]), order, 5, 7, true)].sort()).toEqual([2, 5, 7, 9]);
    // Backwards, and unpicking.
    expect([...pickRange(new Set([5, 9, 2, 7]), order, 7, 9, false)]).toEqual([5]);
    // No anchor in view: only the clicked row.
    expect([...pickRange(none, order, null, 2, true)]).toEqual([2]);
    expect([...pickRange(none, order, 99, 2, true)]).toEqual([2]);
  });
});
