import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PriorityMoved } from "../core/api";
import { DEFAULT_PRIORITY_NAMES } from "../core/priority";
import type { IssueModel, RepoModel } from "../core/types";
import { repoQueue } from "../views/dashboard/workerGrid";
import {
  PENDING_MS,
  issueWithPending,
  labelsWithPending,
  pendingPriorities,
  priorityKey,
  stepPriority,
  withPendingPriorities,
  type PendingPriority,
} from "./priority";

const answer = vi.hoisted(() => ({
  next: null as null | (() => Promise<PriorityMoved>),
}));
vi.mock("../core/api", () => ({
  priorityLabels: vi.fn(() => Promise.resolve([])),
  setIssuePriority: vi.fn(() => answer.next?.() ?? Promise.reject(new Error("no answer"))),
}));

const names = DEFAULT_PRIORITY_NAMES;
const target = { account: "acc", repo: "o/a", number: 7, kind: "issue" as const };
const key = priorityKey("acc", "o/a", 7);
const timer = vi.fn();

beforeEach(() => {
  vi.stubGlobal("window", { setTimeout: timer, dispatchEvent: vi.fn() });
});
afterEach(() => {
  vi.unstubAllGlobals();
  answer.next = null;
});

function issue(number: number, labels: string[], score: number): IssueModel {
  return {
    number,
    title: `#${String(number)}`,
    html_url: "",
    labels,
    score,
    readiness: "ready",
    lease: null,
  } as unknown as IssueModel;
}

function model(issues: IssueModel[]): RepoModel[] {
  return [{ account_id: "acc", full_name: "o/a", state: "active", issues } as unknown as RepoModel];
}

const step = (over: Partial<PendingPriority>): ReadonlyMap<string, PendingPriority> =>
  new Map([
    [
      key,
      {
        labels: ["priority:p1"],
        to: 1,
        weights: [1000, 300, 100, 30],
        at: 1_000,
        sending: true,
        ...over,
      },
    ],
  ]);

describe("a priority step on its way", () => {
  it("re-sorts the queue at once with the step's labels and score", () => {
    const repos = model([issue(5, [], 200), issue(7, ["priority:p2"], 150)]);
    expect(repoQueue(repos, null).map((e) => e.number)).toEqual([5, 7]);
    const shown = withPendingPriorities(repos, step({}), names, 1_500);
    expect(shown[0]?.issues[1]?.labels).toEqual(["priority:p1"]);
    expect(shown[0]?.issues[1]?.score).toBe(350);
    expect(repoQueue(shown, null).map((e) => e.number)).toEqual([7, 5]);
  });

  it("stands back once the read model shows it, and after a while in any case", () => {
    const confirmed = model([issue(7, ["priority:p1"], 350)]);
    expect(withPendingPriorities(confirmed, step({ sending: false }), names, 1_500)).toBe(
      confirmed,
    );
    const stale = model([issue(7, ["priority:p2"], 150)]);
    expect(withPendingPriorities(stale, step({}), names, 1_000 + PENDING_MS + 1)).toBe(stale);
    expect(labelsWithPending(key, ["priority:p2"], step({}), names, 1_500)).toEqual([
      "priority:p1",
    ]);
    expect(labelsWithPending(key, ["priority:p1"], step({ sending: false }), names, 1_500)).toEqual(
      ["priority:p1"],
    );
  });
});

describe("stepPriority", () => {
  it("keeps the forge's labels and asks the views to read again", async () => {
    answer.next = () =>
      Promise.resolve({
        from: 2,
        to: 1,
        label: "priority:p1",
        change: { add: ["priority:p1"], remove: ["priority:p2"] },
        weights: [1000, 400, 100, 30],
      });
    const labels = await stepPriority(target, ["bug", "priority:p2"], "up", names);
    expect(labels).toEqual(["bug", "priority:p1"]);
    expect(pendingPriorities().get(key)).toMatchObject({
      labels: ["bug", "priority:p1"],
      to: 1,
      weights: [1000, 400, 100, 30],
      sending: false,
    });
    expect(timer).toHaveBeenCalled();
  });

  it("takes the step back when the forge refuses it", async () => {
    answer.next = () => Promise.reject(new Error("forbidden"));
    await expect(stepPriority(target, ["priority:p2"], "down", names)).rejects.toThrow("forbidden");
    // The step before stays, this one is gone: the views show p1 from the first test again.
    expect(pendingPriorities().get(key)?.to).toBe(1);
    const other = { ...target, number: 8 };
    await expect(stepPriority(other, [], "up", names)).rejects.toThrow("forbidden");
    expect(pendingPriorities().has(priorityKey("acc", "o/a", 8))).toBe(false);
  });

  it("sends nothing at p0", async () => {
    expect(await stepPriority(target, ["priority:p0"], "up", names)).toBeNull();
  });
});

describe("issueWithPending (#1818)", () => {
  it("gives one issue its pending step's labels and score, until the issue shows it", () => {
    const step: PendingPriority = {
      labels: ["priority:p1"],
      to: 1,
      weights: [1000, 100, 10, 1],
      at: 1_000,
      sending: false,
    };
    const steps = new Map([[key, step]]);
    const before = issue(7, ["priority:p2"], 10);
    const shown = issueWithPending(key, before, steps, names, 1_500);
    expect(shown.labels).toEqual(["priority:p1"]);
    expect(shown.score).toBeGreaterThan(before.score);
    const confirmed = issue(7, ["priority:p1"], 100);
    expect(issueWithPending(key, confirmed, steps, names, 1_500)).toBe(confirmed);
    expect(issueWithPending(key, before, steps, names, 1_000 + PENDING_MS + 1)).toBe(before);
  });
});
