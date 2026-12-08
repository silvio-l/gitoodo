import { describe, expect, it } from "vitest";
import type { OrphanResult } from "../../core/api";
import type { IssueModel, RepoModel } from "../../core/types";
import type { Orphan, OrphanCause } from "./boardPages";
import {
  orphanGroups,
  orphanRefs,
  orphansNeedingYou,
  resetTally,
  settledKeys,
  unknownCount,
} from "./orphans";
import { workerKey } from "./terminal";

function orphan(account: string, repo: string, number: number, cause: OrphanCause): Orphan {
  const issue: IssueModel = {
    number,
    title: `Issue ${String(number)}`,
    html_url: "",
    labels: ["in-progress"],
    readiness: "in-progress",
    dependencies: [],
    cycle: false,
    score: 0,
  };
  const model: RepoModel = { account_id: account, full_name: repo, state: "active", issues: [] };
  return { key: workerKey(account, repo, number), repo: model, issue, cause };
}

const ended = orphan("fj", "me/a", 1, "ended");
const unknown = orphan("fj", "me/a", 2, "unknown");
const expired = orphan("fj", "me/b", 4, "expired");
const list = [ended, unknown, orphan("gh", "me/a", 3, "no_lease"), expired];

describe("orphan list (#337)", () => {
  it("lists only what the dispatcher does not reset by itself", () => {
    const observed: Orphan = { ...expired, repo: { ...expired.repo, state: "observed" } };
    const paused: Orphan = { ...ended, repo: { ...ended.repo, state: "paused" } };
    const all = [...list, observed, paused];
    // A running dispatcher requeues orphans of the repos it writes to within minutes.
    expect(orphansNeedingYou(all, true)).toEqual([unknown, observed]);
    // Without one, nothing does it.
    expect(orphansNeedingYou(all, false)).toEqual(all);
  });

  it("groups by repo and account, in the board's order", () => {
    expect(orphanGroups(list).map((g) => [g.key, g.items.map((o) => o.issue.number)])).toEqual([
      ["fj/me/a", [1, 2]],
      ["gh/me/a", [3]],
      ["fj/me/b", [4]],
    ]);
  });

  it("sends only the picked issues still listed and counts the unknown leases", () => {
    const picked = new Set([unknown.key, expired.key, "fj/me/gone#9"]);
    expect(orphanRefs(list, picked)).toEqual([
      { account: "fj", repo: "me/a", number: 2 },
      { account: "fj", repo: "me/b", number: 4 },
    ]);
    expect(unknownCount(list, picked)).toBe(1);
    expect(unknownCount(list, new Set([ended.key]))).toBe(0);
  });

  it("tallies the outcomes and hides only what moved on", () => {
    const results: OrphanResult[] = [
      { account: "fj", repo: "me/a", number: 1, outcome: "reset" },
      { account: "fj", repo: "me/a", number: 2, outcome: "running" },
      { account: "gh", repo: "me/a", number: 3, outcome: "unchanged" },
      { account: "fj", repo: "me/b", number: 4, outcome: "failed" },
      { account: "fj", repo: "me/b", number: 5, outcome: "reset" },
    ];
    expect(resetTally(results)).toEqual([
      { outcome: "reset", count: 2 },
      { outcome: "unchanged", count: 1 },
      { outcome: "running", count: 1 },
      { outcome: "failed", count: 1 },
    ]);
    expect(resetTally([])).toEqual([]);
    expect(settledKeys(results, (r) => workerKey(r.account, r.repo, r.number))).toEqual([
      "fj/me/a#1",
      "gh/me/a#3",
      "fj/me/b#5",
    ]);
  });
});
