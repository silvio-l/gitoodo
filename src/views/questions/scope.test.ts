import { describe, expect, it } from "vitest";
import type { QuestionEntry, SnapshotEvent } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import type { QuestionItem } from "./model";
import { autopilotScope, inScope, repoGroups, splitByScope } from "./scope";

const BLOCK = { id: "b" } as QuestionBlock;

function item(account: string, repo: string, number: number, task = false): QuestionItem {
  const entry = {
    repo,
    number,
    title: `q${number}`,
    blocks: task ? [] : [BLOCK],
  } as unknown as QuestionEntry;
  return { account, entry, since: 0 };
}

function snapshot(account: string, autopilot?: string[] | null): SnapshotEvent {
  const base = { account, questions: [], dashboard: [], error: null, repos: null, synced: true };
  return autopilot === undefined ? base : { ...base, autopilot };
}

describe("autopilot scope (#897)", () => {
  it("keeps every repo of an account the core names no autopilot list for", () => {
    const scope = autopilotScope([snapshot("a", null), snapshot("b")]);
    expect(inScope(item("a", "o/x", 1), scope)).toBe(true);
    expect(inScope(item("b", "o/x", 1), scope)).toBe(true);
    expect(inScope(item("unknown", "o/x", 1), scope)).toBe(true);
  });

  it("splits what waits into repos with the autopilot on and the rest", () => {
    const scope = autopilotScope([snapshot("a", ["o/on"]), snapshot("b", [])]);
    const items = [item("a", "o/on", 1), item("a", "o/off", 2), item("b", "o/on", 3)];
    const { inside, outside } = splitByScope(items, scope);
    expect(inside.map((i) => i.entry.number)).toEqual([1]);
    expect(outside.map((i) => i.entry.number)).toEqual([2, 3]);
  });

  it("groups by repo with the questions before the tasks", () => {
    const groups = repoGroups([
      item("a", "o/one", 1, true),
      item("a", "o/two", 2),
      item("a", "o/one", 3),
      item("a", "o/one", 4, true),
    ]);
    expect(groups.map((g) => g.repo)).toEqual(["o/one", "o/two"]);
    expect(groups[0]?.items.map((i) => i.entry.number)).toEqual([3, 1, 4]);
  });
});
