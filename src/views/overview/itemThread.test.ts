import { describe, expect, it } from "vitest";
import type { ClosedIssue, Comment, PullStatus } from "../../core/types";
import {
  appendPage,
  canSend,
  closedItem,
  itemLinks,
  itemStub,
  prependPage,
  threadEntries,
} from "./itemThread";
import { freshClosed, takePage } from "./useClosedItems";

const comment = (id: number, body: string): Comment => ({
  id,
  author: "x",
  body,
  created_at: "2026-11-10T10:00:00Z",
  html_url: "",
});

const question = (id: string) =>
  [
    `<!-- gitoodo:questions v2 id="${id}" kind="worker" -->`,
    "1. Which one?",
    "   a) One",
    "   b) Two",
    "<!-- /gitoodo:questions -->",
  ].join("\n");

const answer = (id: string) => `<!-- gitoodo:answer v2 id="${id}" -->\n1b\nTwo, please.`;

describe("threadEntries", () => {
  it("recognises question cards, answers and which questions stay open", () => {
    const entries = threadEntries([
      comment(1, question("q1")),
      comment(2, question("q2")),
      comment(3, answer("q1")),
      comment(4, "Plain **text**"),
    ]);
    expect(entries.map((e) => e.questions.map((q) => q.id))).toEqual([["q1"], ["q2"], [], []]);
    expect(entries.map((e) => e.unanswered)).toEqual([[], ["q2"], [], []]);
    expect(entries[2]?.answer?.blockId).toBe("q1");
    expect(entries[2]?.answer?.freeText).toBe("Two, please.");
    expect(entries[3]?.answer).toBeUndefined();
  });

  it("does not count an answer written before the question", () => {
    const entries = threadEntries([comment(1, answer("q")), comment(2, question("q"))]);
    expect(entries[1]?.unanswered).toEqual(["q"]);
  });
});

const pull = (number: number, linked: number[]): PullStatus => ({
  number,
  title: `Pull ${String(number)}`,
  html_url: `https://f/p/${String(number)}`,
  linked_issues: linked,
  checks: "failure",
  mergeable: "yes",
});

describe("itemLinks", () => {
  const pulls = [pull(10, [1, 2]), pull(11, [3])];

  it("lists the pulls that close an issue, with their checks", () => {
    expect(itemLinks({ kind: "issue", number: 2 }, pulls, [])).toEqual([
      { kind: "pull", number: 10, title: "Pull 10", url: "https://f/p/10", checks: "failure" },
    ]);
    expect(itemLinks({ kind: "issue", number: 9 }, pulls, [])).toEqual([]);
  });

  it("lists the issues a pull closes, titled where known", () => {
    const issue = closedItem("a", forge({ number: 1, title: "Known" }));
    expect(itemLinks({ kind: "pull", number: 10 }, pulls, [issue])).toEqual([
      { kind: "issue", number: 1, title: "Known", url: "https://f/i/1", checks: null },
      { kind: "issue", number: 2, title: "", url: "", checks: null },
    ]);
  });
});

function forge(over: Partial<ClosedIssue>): ClosedIssue {
  const number = over.number ?? 1;
  return {
    repo: "me/app",
    number,
    kind: "issue",
    title: "t",
    body: "",
    labels: [],
    assignees: [],
    author: "x",
    last_commenter: null,
    comments: 0,
    open: false,
    updated_at: "2026-11-01T00:00:00Z",
    closed_at: null,
    merged: false,
    html_url: `https://f/i/${String(number)}`,
    ...over,
  };
}

describe("closed pages", () => {
  it("turns forge items into closed rows and keeps each once across pages", () => {
    const a = closedItem("acc", forge({ number: 1 }));
    const b = closedItem("acc", forge({ number: 1, kind: "pull" }));
    expect(a).toMatchObject({ id: "i:1", bucket: "closed", account: "acc", status: null });
    expect(a.updated).toBe(Date.parse("2026-11-01T00:00:00Z"));
    expect(b.id).toBe("p:1");
    expect(appendPage([a], [a, b]).map((i) => i.id)).toEqual(["i:1", "p:1"]);
  });

  it("keeps when an item was closed and whether a pull was merged", () => {
    const issue = closedItem("acc", forge({ number: 1, closed_at: "2026-11-03T08:00:00Z" }));
    const merged = closedItem("acc", forge({ number: 2, kind: "pull", merged: true }));
    const dropped = closedItem("acc", forge({ number: 3, kind: "pull" }));
    expect(issue.closedAt).toBe(Date.parse("2026-11-03T08:00:00Z"));
    expect(issue.merged).toBe(false);
    // Without a closing time the last movement stands in.
    expect(merged.closedAt).toBe(Date.parse("2026-11-01T00:00:00Z"));
    expect(merged.merged).toBe(true);
    expect(dropped.merged).toBe(false);
  });

  it("puts what a first page read again has new on top, each item once", () => {
    const [a, b, c] = [1, 2, 3].map((n) => closedItem("acc", forge({ number: n })));
    if (a === undefined || b === undefined || c === undefined) throw new Error("rows");
    expect(prependPage([a, b], [c, a]).map((i) => i.id)).toEqual(["i:3", "i:1", "i:2"]);
  });
});

describe("takePage", () => {
  const page = (numbers: number[], more: boolean, total: number | null) => ({
    items: numbers.map((number) => forge({ number })),
    more,
    total,
  });

  it("pages forward: items, the further page and the forge's count", () => {
    let state = takePage(freshClosed("k"), 1, page([1, 2], true, 138), "acc");
    expect(state).toMatchObject({ pages: 1, more: true, total: 138, loading: false });
    // A later page has no count of its own; the first one's stays.
    state = takePage(state, 2, page([3, 2], false, null), "acc");
    expect(state.items.map((i) => i.id)).toEqual(["i:1", "i:2", "i:3"]);
    expect(state).toMatchObject({ pages: 2, more: false, total: 138 });
  });

  it("reads the first page again without losing the later ones", () => {
    let state = takePage(freshClosed("k"), 1, page([2, 3], true, 50), "acc");
    state = takePage(state, 2, page([4], true, null), "acc");
    state = takePage(state, 1, page([1, 2], true, 51), "acc");
    expect(state.items.map((i) => i.id)).toEqual(["i:1", "i:2", "i:3", "i:4"]);
    expect(state).toMatchObject({ pages: 2, more: true, total: 51 });
  });

  it("leaves the count open where the forge gives none", () => {
    const state = takePage(freshClosed("k"), 1, page([1], true, null), "acc");
    expect(state.total).toBeNull();
  });
});

describe("canSend", () => {
  it("needs text and no comment on its way", () => {
    expect(canSend("  ", false)).toBe(false);
    expect(canSend("hi", true)).toBe(false);
    expect(canSend("hi", false)).toBe(true);
  });
});

describe("itemStub", () => {
  it("opens an issue the list does not hold by its number; the sheet reads the rest", () => {
    const item = itemStub("fj", "me/app", 13);
    expect(item).toMatchObject({
      id: "i:13",
      kind: "issue",
      account: "fj",
      repo: "me/app",
      number: 13,
      title: "#13",
      url: "",
      bucket: "open",
    });
  });
});
