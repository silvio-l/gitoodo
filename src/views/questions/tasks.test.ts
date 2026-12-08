import { describe, expect, it } from "vitest";
import type { ChecklistItem, QuestionEntry } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import { filteredHeadParts, headParts, isTask, progress, waitKind, withChecked } from "./tasks";

function block(kind: QuestionBlock["kind"], id = "q-1"): QuestionBlock {
  return {
    version: 2,
    origin: "strict",
    id,
    kind,
    mention: "me",
    addressee: "me",
    context: [],
    deadline: undefined,
    questions: [{ number: 1, kind: "yesno", text: "Go on?", recommended: [] }],
  };
}

function entry(blocks: QuestionBlock[]): QuestionEntry {
  return {
    repo: "o/r",
    number: 838,
    title: "Delete the old App IDs",
    url: "https://forge.example/o/r/issues/838",
    last_commenter: "worker",
    waiting_since: "2026-11-10T10:00:00Z",
    blocks,
    kind: "issue",
    body: "- [ ] one",
    comments: [],
  };
}

const items: ChecklistItem[] = [
  { index: 0, text: "one", checked: true },
  { index: 1, text: "two", checked: false },
  { index: 2, text: "three", checked: false },
];

describe("waitKind", () => {
  it("calls an item without a question block a task, never a question", () => {
    expect(isTask(entry([]))).toBe(true);
    expect(waitKind(entry([]))).toBe("task");
  });

  it("keeps a valid question block a question and an intake card an approval", () => {
    expect(waitKind(entry([block("worker")]))).toBe("question");
    expect(isTask(entry([block("worker")]))).toBe(false);
    expect(waitKind(entry([block("approval", "intake-approval-1")]))).toBe("approval");
  });
});

describe("headParts", () => {
  it("lists questions, tasks and approvals in that order, only those waiting", () => {
    expect(headParts({ questions: 6, tasks: 3, approvals: 161, total: 170, unseen: 0 })).toEqual([
      { kind: "question", count: 6 },
      { kind: "task", count: 3 },
      { kind: "approval", count: 161 },
    ]);
    expect(headParts({ questions: 0, tasks: 2, approvals: 0, total: 2, unseen: 0 })).toEqual([
      { kind: "task", count: 2 },
    ]);
  });

  it("reads an older core without tasks as zero tasks, and nothing before the first counts", () => {
    expect(headParts({ questions: 4, total: 4, unseen: 0 })).toEqual([
      { kind: "question", count: 4 },
    ]);
    expect(headParts(null)).toEqual([]);
  });
});

describe("checklist", () => {
  it("counts ticked items", () => {
    expect(progress(items)).toEqual({ done: 1, total: 3 });
    expect(progress([])).toEqual({ done: 0, total: 0 });
  });

  it("ticks one item by index and leaves the others and the input alone", () => {
    const next = withChecked(items, 1, true);
    expect(next.map((i) => i.checked)).toEqual([true, true, false]);
    expect(items[1]?.checked).toBe(false);
    expect(withChecked(items, 0, false).map((i) => i.checked)).toEqual([false, false, false]);
    expect(withChecked(items, 9, true)).toEqual(items);
  });
});

describe("filteredHeadParts", () => {
  it("counts questions and tasks apart as shown of open", () => {
    const q = { blocks: [{}] } as never;
    const t = { blocks: [] } as never;
    expect(filteredHeadParts([q, q, q, q, t], [q, q, t])).toEqual([
      { kind: "question", shown: 2, total: 4 },
      { kind: "task", shown: 1, total: 1 },
    ]);
    expect(filteredHeadParts([q], [q])).toEqual([{ kind: "question", shown: 1, total: 1 }]);
  });
});
