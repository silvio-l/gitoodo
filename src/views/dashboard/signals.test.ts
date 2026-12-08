import { describe, expect, it } from "vitest";
import type { IssueState, PullStatus, QuestionEntry, SnapshotEvent } from "../../core/types";
import { issueItems, type IssueItem } from "./groups";
import type { DashboardRow } from "./model";
import { countSignals, groupBySignal, itemSignals, withSignal } from "./signals";

function pull(checks: PullStatus["checks"], mergeable: PullStatus["mergeable"] = "yes") {
  const status: PullStatus = {
    number: 90,
    title: "PR",
    html_url: "https://forge.example/p/90",
    linked_issues: [1],
    checks,
    mergeable,
  };
  return status;
}

function item(
  number: number,
  status: IssueState,
  extra: Partial<Pick<IssueItem, "stale" | "pull" | "question" | "answered">> = {},
): IssueItem {
  return {
    key: `a\u0000o/r\u0000${String(number)}`,
    account: "a",
    repo: "o/r",
    number,
    title: `Issue ${String(number)}`,
    url: `https://forge.example/i/${String(number)}`,
    status,
    stale: false,
    pull: null,
    question: false,
    answered: false,
    assignees: [],
    ...extra,
  };
}

const failing = { pull: pull("failure"), verdict: "failing" as const };

describe("itemSignals", () => {
  it("has no signal for calm work", () => {
    expect(itemSignals(item(1, "open"))).toEqual([]);
    expect(itemSignals(item(2, "in_progress"))).toEqual([]);
    expect(itemSignals(item(3, "in_review"))).toEqual([]);
  });

  it("flags a waiting-for-you status without a question as a question", () => {
    expect(itemSignals(item(1, "needs_user"))).toEqual(["question"]);
  });

  it("flags an open question until it is answered in the app", () => {
    expect(itemSignals(item(1, "open", { question: true }))).toEqual(["question"]);
    expect(itemSignals(item(2, "needs_user", { question: true, answered: true }))).toEqual([]);
  });

  it("flags blocked status", () => {
    expect(itemSignals(item(1, "blocked"))).toEqual(["blocked"]);
  });

  it("flags failing CI on the linked pull request, not conflicts or running checks", () => {
    expect(itemSignals(item(1, "in_review", { pull: failing }))).toEqual(["ci"]);
    const conflict = { pull: pull("success", "conflict"), verdict: "conflict" as const };
    const running = { pull: pull("pending"), verdict: "running" as const };
    expect(itemSignals(item(2, "in_review", { pull: conflict }))).toEqual([]);
    expect(itemSignals(item(3, "in_review", { pull: running }))).toEqual([]);
  });

  it("flags stale work", () => {
    expect(itemSignals(item(1, "in_progress", { stale: true }))).toEqual(["stale"]);
  });

  it("combines signals in order of urgency", () => {
    expect(itemSignals(item(1, "blocked", { stale: true, pull: failing }))).toEqual([
      "blocked",
      "ci",
      "stale",
    ]);
    expect(
      itemSignals(item(2, "needs_user", { question: true, stale: true, pull: failing })),
    ).toEqual(["question", "ci", "stale"]);
  });
});

const ITEMS = [
  item(1, "open"),
  item(2, "blocked", { stale: true }),
  item(3, "needs_user"),
  item(4, "in_review", { pull: failing }),
  item(5, "in_progress", { stale: true }),
  item(6, "open", { question: true, answered: true }),
  item(7, "blocked", { pull: failing }),
];

describe("countSignals", () => {
  it("counts an item once per signal it carries", () => {
    expect(countSignals(ITEMS)).toEqual({ question: 1, blocked: 2, ci: 2, stale: 2 });
  });

  it("is all zero without items", () => {
    expect(countSignals([])).toEqual({ question: 0, blocked: 0, ci: 0, stale: 0 });
  });
});

describe("withSignal", () => {
  it("keeps every item without a filter", () => {
    expect(withSignal(ITEMS, null)).toEqual(ITEMS);
  });

  it("keeps the items carrying the signal, in order", () => {
    expect(withSignal(ITEMS, "stale").map((i) => i.number)).toEqual([2, 5]);
    expect(withSignal(ITEMS, "ci").map((i) => i.number)).toEqual([4, 7]);
    expect(withSignal(ITEMS, "question").map((i) => i.number)).toEqual([3]);
  });
});

describe("groupBySignal", () => {
  it("lists each item with a signal once, under its most urgent signal", () => {
    const groups = groupBySignal(ITEMS);
    expect(groups.map((g) => [g.key, g.kind, g.items.map((i) => i.number)])).toEqual([
      ["question", "signal", [3]],
      ["blocked", "signal", [2, 7]],
      ["ci", "signal", [4]],
      ["stale", "signal", [5]],
    ]);
  });

  it("is empty when nothing needs the user", () => {
    expect(groupBySignal([item(1, "open"), item(2, "in_review")])).toEqual([]);
  });
});

describe("issueItems answered flag", () => {
  const row: DashboardRow = {
    key: "a\u0000o/r",
    account: "a",
    repo: "o/r",
    cells: [],
    mine: 0,
    stale: false,
    pulls: [],
    issues: [1, 2].map((number) => ({
      number,
      title: `Issue ${String(number)}`,
      html_url: `https://forge.example/i/${String(number)}`,
      status: { status: "needs_user" as const, source: "standard_label" as const },
      stale: false,
      last_movement: "2026-11-01T10:00:00Z",
    })),
  };
  const snapshot: SnapshotEvent = {
    account: "a",
    questions: [
      { repo: "o/r", number: 1 },
      { repo: "o/r", number: 2 },
    ] as unknown as QuestionEntry[],
    dashboard: [],
    error: null,
    repos: null,
    synced: true,
  };

  it("drops the question signal of questions answered in the app", () => {
    const items = issueItems([row], [snapshot], (_account, entry) => entry.number === 2);
    expect(items.map((i) => [i.number, itemSignals(i)])).toEqual([
      [1, ["question"]],
      [2, []],
    ]);
  });
});
