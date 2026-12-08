import { describe, expect, it } from "vitest";
import type { QuestionEntry, SnapshotEvent } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import { questionSignal } from "./asks";

const workerBlock: QuestionBlock = {
  version: 2,
  origin: "strict",
  id: "q-1",
  kind: "worker",
  mention: "me",
  addressee: "me",
  context: [],
  deadline: undefined,
  questions: [{ number: 1, kind: "yesno", text: "Go on?", recommended: [] }],
};

function question(repo: string, number: number): QuestionEntry {
  return {
    repo,
    number,
    title: `Q ${String(number)}`,
    url: `https://forge.example/${repo}/issues/${String(number)}`,
    last_commenter: "someone",
    waiting_since: "2026-11-10T10:00:00Z",
    blocks: [workerBlock],
    kind: "issue",
    body: "",
    comments: [],
  };
}

function snapshot(account: string, questions: QuestionEntry[]): SnapshotEvent {
  return { account, questions, dashboard: [], error: null, repos: null, synced: true };
}

const none = () => false;

describe("questionSignal", () => {
  // 47 in tray and tab, 45 in the Leitstand (#237): the Leitstand once narrowed the count.
  it("shows the core count of tray and tab, not a narrowed one", () => {
    const snaps = [
      snapshot("nas", [question("o/a", 1), question("o/b", 2), question("o/plain", 3)]),
    ];
    const signal = questionSignal({ questions: 3, total: 3, unseen: 0 }, snaps, none);
    expect(signal.count).toBe(3);
  });

  it("counts like the core before the first counts: all accounts minus answered in the app", () => {
    const snaps = [
      snapshot("nas", [question("o/a", 1), question("o/a", 2)]),
      snapshot("hub", [question("o/a", 1)]),
    ];
    const answered = (account: string, entry: QuestionEntry) =>
      account === "nas" && entry.number === 2;
    expect(questionSignal(null, snaps, answered).count).toBe(2);
  });

  it("marks every repo with an open question, never one whose questions are all answered", () => {
    const snaps = [
      snapshot("nas", [question("o/a", 1), question("o/done", 2)]),
      snapshot("hub", [question("o/plain", 3)]),
    ];
    const answered = (_: string, entry: QuestionEntry) => entry.repo === "o/done";
    const { repos } = questionSignal({ questions: 2, total: 2, unseen: 0 }, snaps, answered);
    expect([...repos].sort()).toEqual(["hub\u0000o/plain", "nas\u0000o/a"]);
  });

  it("counts approvals of foreign contributions apart, never as questions (#705)", () => {
    const approval: QuestionEntry = {
      ...question("o/a", 7),
      blocks: [
        {
          version: 2,
          origin: "strict",
          id: "intake-approval-1",
          kind: "approval",
          mention: "me",
          addressee: "me",
          context: [],
          deadline: undefined,
          questions: [
            { number: 1, kind: "yesno", text: "Should Gitoodo work on it?", recommended: [] },
          ],
        },
      ],
    };
    const snaps = [snapshot("nas", [question("o/b", 1), approval, { ...approval, number: 8 }])];
    const before = questionSignal(null, snaps, none);
    expect([before.count, before.approvals, [...before.repos]]).toEqual([1, 2, ["nas\u0000o/b"]]);
    const core = questionSignal({ questions: 1, approvals: 2, total: 3, unseen: 0 }, snaps, none);
    expect([core.count, core.approvals]).toEqual([1, 2]);
    // An older core without the field: no approvals named, questions as it counts them.
    expect(questionSignal({ questions: 3, total: 3, unseen: 0 }, snaps, none).approvals).toBe(0);
  });

  it("counts tasks (no question block) apart from questions and approvals", () => {
    const task: QuestionEntry = { ...question("o/t", 9), blocks: [] };
    const snaps = [snapshot("nas", [question("o/b", 1), task, { ...task, number: 10 }])];
    const before = questionSignal(null, snaps, none);
    expect([before.count, before.tasks, [...before.repos].sort()]).toEqual([
      1,
      2,
      ["nas\u0000o/b", "nas\u0000o/t"],
    ]);
    const core = questionSignal({ questions: 1, tasks: 2, total: 3, unseen: 0 }, snaps, none);
    expect([core.count, core.tasks]).toEqual([1, 2]);
  });
});
