import { describe, expect, it } from "vitest";
import type { QuestionEntry, SnapshotEvent } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import {
  ageStep,
  attentionFirst,
  countQuestions,
  groupQuestions,
  listOrder,
  nextOpenQuestion,
  questionsEmpty,
  regroup,
} from "./model";

function block(deadline: string): QuestionBlock {
  return {
    version: 2,
    origin: "strict",
    id: "b",
    kind: "worker",
    mention: undefined,
    addressee: undefined,
    context: [],
    deadline,
    questions: [],
  };
}

const MIN = 60_000;
const HOUR = 60 * MIN;

function entry(repo: string, number: number, waitingSince: string): QuestionEntry {
  return {
    repo,
    number,
    title: `q${number}`,
    url: `https://forge.example/${repo}/issues/${number}`,
    last_commenter: "agent",
    waiting_since: waitingSince,
    blocks: [],
    kind: "issue",
    body: "",
    comments: [],
  };
}

function snapshot(account: string, questions: QuestionEntry[]): SnapshotEvent {
  return { account, questions, dashboard: [], error: null, repos: null, synced: true };
}

describe("ageStep", () => {
  it("maps the wait to three bar lengths at 1 h and 1 day", () => {
    expect(ageStep(0)).toBe(1);
    expect(ageStep(59 * MIN)).toBe(1);
    expect(ageStep(HOUR)).toBe(2);
    expect(ageStep(24 * HOUR - 1)).toBe(2);
    expect(ageStep(24 * HOUR)).toBe(3);
    expect(ageStep(30 * 24 * HOUR)).toBe(3);
  });
});

describe("groupQuestions", () => {
  it("groups by account and repo, newest question first in each group", () => {
    const groups = groupQuestions([
      snapshot("forgejo", [
        entry("a/app", 1, "2026-11-09T08:00:00Z"),
        entry("b/lib", 7, "2026-11-09T10:00:00Z"),
        entry("a/app", 2, "2026-11-09T09:00:00Z"),
      ]),
      snapshot("github", [entry("a/app", 3, "2026-11-09T07:00:00Z")]),
    ]);
    expect(groups.map((g) => [g.account, g.repo, g.items.map((i) => i.entry.number)])).toEqual([
      ["forgejo", "b/lib", [7]],
      ["forgejo", "a/app", [2, 1]],
      ["github", "a/app", [3]],
    ]);
  });

  it("orders equal times by number and unparsable times last", () => {
    const groups = groupQuestions([
      snapshot("x", [
        entry("r/r", 1, "garbage"),
        entry("r/r", 2, "2026-11-09T08:00:00Z"),
        entry("r/r", 3, "2026-11-09T08:00:00Z"),
      ]),
    ]);
    expect(groups[0]?.items.map((i) => i.entry.number)).toEqual([3, 2, 1]);
  });

  it("orders groups with equal newest time by repo name", () => {
    const t = "2026-11-09T08:00:00Z";
    const groups = groupQuestions([snapshot("x", [entry("z/z", 1, t), entry("m/m", 2, t)])]);
    expect(groups.map((g) => g.repo)).toEqual(["m/m", "z/z"]);
  });

  it("returns no groups and a zero count without questions", () => {
    expect(groupQuestions([snapshot("x", [])])).toEqual([]);
    expect(countQuestions([snapshot("x", [])])).toBe(0);
  });

  it("counts questions over all accounts", () => {
    const t = "2026-11-09T08:00:00Z";
    expect(
      countQuestions([
        snapshot("a", [entry("r", 1, t), entry("r", 2, t)]),
        snapshot("b", [entry("r", 1, t)]),
      ]),
    ).toBe(3);
  });
});

describe("regroup", () => {
  it("orders groups by their first item and keeps the given order inside", () => {
    const items = groupQuestions([
      snapshot("a", [
        entry("o/x", 1, "2026-11-01T10:00:00Z"),
        entry("o/y", 2, "2026-11-02T10:00:00Z"),
      ]),
      snapshot("b", [
        entry("o/x", 3, "2026-11-03T10:00:00Z"),
        entry("o/x", 4, "2026-11-04T10:00:00Z"),
      ]),
    ]).flatMap((g) => g.items);
    const oldestFirst = [...items].sort((p, q) => p.since - q.since);
    expect(
      regroup(oldestFirst).map((g) => [g.account, g.repo, g.items.map((i) => i.entry.number)]),
    ).toEqual([
      ["a", "o/x", [1]],
      ["a", "o/y", [2]],
      ["b", "o/x", [3, 4]],
    ]);
    expect(regroup([])).toEqual([]);
  });
});

describe("nextOpenQuestion", () => {
  const item = (account: string, repo: string, number: number) => ({
    account,
    entry: entry(repo, number, "2026-11-10T10:00:00Z"),
    since: 0,
  });
  const a1 = item("acc", "o/a", 1);
  const a2 = item("acc", "o/a", 2);
  const b3 = item("acc", "o/b", 3);
  const b4 = item("acc", "o/b", 4);
  // Shown order after sort and filter: groups interleaved in `shown`, regrouped for the list.
  const ordered = listOrder([a2, b3, a1, b4]);
  const ref = (i: typeof a1) => ({
    account: i.account,
    repo: i.entry.repo,
    number: i.entry.number,
  });
  const allOpen = () => true;

  it("follows the visible list order (grouped by repo)", () => {
    expect(ordered.map((i) => i.entry.number)).toEqual([2, 1, 3, 4]);
    expect(nextOpenQuestion(ordered, ref(a1), allOpen)).toEqual(ref(b3));
  });

  it("skips answered questions and wraps round to the top", () => {
    const open = (i: typeof a1) => i !== b3 && i !== a1;
    expect(nextOpenQuestion(ordered, ref(b4), open)).toEqual(ref(a2));
    expect(nextOpenQuestion(ordered, ref(a2), open)).toEqual(ref(b4));
  });

  it("never returns the question just answered, even while it still reads as open", () => {
    expect(nextOpenQuestion([a1], ref(a1), allOpen)).toBeNull();
  });

  it("starts at the top when the answered question is filtered out", () => {
    expect(nextOpenQuestion([b3, b4], ref(a1), allOpen)).toEqual(ref(b3));
  });

  it("returns null when nothing open is left", () => {
    expect(nextOpenQuestion(ordered, ref(a1), () => false)).toBeNull();
    expect(nextOpenQuestion([], ref(a1), allOpen)).toBeNull();
  });
});

describe("attentionFirst", () => {
  const NOW = Date.parse("2026-11-13T12:00:00Z");
  const item = (number: number, since: string, deadline?: string) => {
    const e = entry("o/r", number, since);
    return {
      account: "acc",
      entry: deadline === undefined ? e : { ...e, blocks: [block(deadline)] },
      since: Date.parse(since),
    };
  };
  const answered = new Set([2, 5]);
  const isOpen = (i: { entry: QuestionEntry }) => !answered.has(i.entry.number);

  it("puts overdue open, then open, then answered first, keeping the sort inside each tier", () => {
    // Already sorted newest first, as the default sort hands them over.
    const sorted = [
      item(1, "2026-11-13T10:00:00Z"),
      item(2, "2026-11-13T09:00:00Z", "2026-11-01"), // overdue but answered: rest
      item(3, "2026-11-12T10:00:00Z", "2026-11-10"), // overdue and open
      item(4, "2026-11-11T10:00:00Z", "2026-11-30"), // deadline ahead: plain open
      item(5, "2026-11-10T10:00:00Z"),
      item(6, "2026-11-09T10:00:00Z", "2026-11-12"), // overdue and open, older
    ];
    expect(attentionFirst(sorted, isOpen, NOW).map((i) => i.entry.number)).toEqual([
      3, 6, 1, 4, 2, 5,
    ]);
    expect(attentionFirst([], isOpen, NOW)).toEqual([]);
  });
});

describe("questionsEmpty: the empty list in direct mode (#714)", () => {
  it("offers the skill and the format while no agent knows the question format", () => {
    expect(questionsEmpty([false, false])).toBe("teach");
    // Unreadable folders cannot prove the format is known either.
    expect(questionsEmpty([null, null])).toBe("teach");
    expect(questionsEmpty([])).toBe("teach");
  });

  it("says all done once one agent folder has the skill", () => {
    expect(questionsEmpty([false, true])).toBe("done");
    expect(questionsEmpty([true, null])).toBe("done");
  });

  it("keeps the plain empty state while the folders are read", () => {
    expect(questionsEmpty(null)).toBe("checking");
  });
});
