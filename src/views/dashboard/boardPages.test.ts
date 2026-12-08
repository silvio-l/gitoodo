import { describe, expect, it } from "vitest";
import type { IssueModel, Readiness, RepoModel } from "../../core/types";
import {
  BOARD_PAGE_HINT,
  BOARD_PAGE_LABEL,
  BOARD_PAGES,
  boardWorkers,
  shownBoardPage,
} from "./boardPages";
import { workerKey } from "./terminal";

/** The tests' clock: 2026-11-16 11:00 UTC. */
const NOW = Date.parse("2026-11-16T11:00:00Z");
const LEASE = { worker: "w1", host: "mac", expires_at: "2026-11-16T12:00:00Z", active: true };

function issue(number: number, readiness: Readiness, leased = false): IssueModel {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `https://forge.example/x/${String(number)}`,
    labels: [],
    readiness,
    dependencies: [],
    cycle: false,
    score: 0,
    ...(leased ? { lease: LEASE } : {}),
  };
}

function repo(full_name: string, issues: IssueModel[], extra: Partial<RepoModel> = {}): RepoModel {
  return { account_id: "fj", full_name, state: "active", issues, ...extra };
}

describe("board subpages (#729)", () => {
  it("lists the pages of each mode, the sessions of all repos first (#880, #933)", () => {
    // The statistics ("Overview") are the start page, no subpage, in both modes.
    expect(BOARD_PAGES.direct).toEqual(["now", "work", "pulls"]);
    // "In progress", "Activity" and "Control" are gone: Sessions, Issues, Release, Distribution.
    expect(BOARD_PAGES.orchestrator).toEqual(["sessions", "work", "release", "distribution"]);
  });

  it("gives every page a label and a hint", () => {
    for (const page of [...BOARD_PAGES.direct, ...BOARD_PAGES.orchestrator]) {
      expect(BOARD_PAGE_LABEL[page]).toBeTruthy();
      expect(BOARD_PAGE_HINT[page]).toBeTruthy();
    }
  });

  it("falls back to the mode's first page when the remembered one does not exist in it", () => {
    expect(shownBoardPage("pulls", "orchestrator")).toBe("sessions");
    expect(shownBoardPage("release", "direct")).toBe("now");
    expect(shownBoardPage("sessions", "direct")).toBe("now");
    // "In progress" stays a page of direct mode only.
    expect(shownBoardPage("now", "orchestrator")).toBe("sessions");
    expect(shownBoardPage("now", "direct")).toBe("now");
    expect(shownBoardPage("release", "orchestrator")).toBe("release");
    expect(shownBoardPage("distribution", "orchestrator")).toBe("distribution");
    expect(shownBoardPage("distribution", "direct")).toBe("now");
    expect(shownBoardPage("pulls", "direct")).toBe("pulls");
  });
});

describe("board workers", () => {
  const leased = (number: number, lease: NonNullable<IssueModel["lease"]>): IssueModel => ({
    ...issue(number, "in-progress"),
    lease,
  });

  it("takes running issues and leases in force, live first, then by repo and number", () => {
    const repos = [
      repo("me/b", [issue(3, "in-progress", true), issue(1, "ready")]),
      repo("me/a", [issue(9, "in-progress", true), issue(2, "ready")]),
    ];
    const running = new Map([[workerKey("fj", "me/b", 1), "local"]]);
    const { working, orphans } = boardWorkers(repos, running, NOW);
    expect(working.map((w) => `${w.repo.full_name}#${String(w.issue.number)}`)).toEqual([
      "me/b#1",
      "me/a#9",
      "me/b#3",
    ]);
    expect(working.map((w) => w.live)).toEqual([true, false, false]);
    expect(orphans).toEqual([]);
  });

  it("says where each worker runs: here or on a named machine", () => {
    const repos = [
      repo("me/a", [
        issue(1, "in-progress"),
        issue(2, "in-progress"),
        leased(3, { ...LEASE, host: "pc840" }),
        // Another install's own `local`, named by its origin.
        leased(4, { ...LEASE, host: "local", origin: "laptop" }),
      ]),
    ];
    const running = new Map([
      [workerKey("fj", "me/a", 1), "local"],
      [workerKey("fj", "me/a", 2), "studio"],
    ]);
    const { working } = boardWorkers(repos, running, NOW);
    expect(working.map((w) => [w.issue.number, w.live, w.place])).toEqual([
      [1, true, { kind: "here" }],
      [2, true, { kind: "machine", host: "studio" }],
      [3, false, { kind: "machine", host: "pc840" }],
      [4, false, { kind: "machine", host: "laptop" }],
    ]);
  });

  it("counts the label alone never as work: orphans say why (#337)", () => {
    const repos = [
      repo("me/a", [
        // The label without any lease.
        issue(1, "in-progress"),
        // Expired an hour ago.
        leased(2, { ...LEASE, expires_at: "2026-11-16T10:00:00Z" }),
        // This machine's dispatcher took it, then stopped: no worker runs any more.
        leased(3, { ...LEASE, host: "local", ours: true }),
        // A `local` lease of unknown origin proves no worker anywhere.
        leased(4, { ...LEASE, worker: "gitoodo-424242", host: "local" }),
        // From a core that does not send `active` yet: not counted.
        leased(5, { worker: "w9", host: "mac", expires_at: "2026-11-16T12:00:00Z" }),
        // A lease that no longer holds an issue in review is no orphan: its pull request waits.
        { ...leased(6, { ...LEASE, active: false }), readiness: "in-review" },
        // Not in progress at all.
        issue(7, "ready"),
      ]),
    ];
    const { working, orphans } = boardWorkers(repos, new Map(), NOW);
    expect(working).toEqual([]);
    expect(orphans.map((o) => [o.issue.number, o.cause])).toEqual([
      [1, "no_lease"],
      [2, "expired"],
      [3, "ended"],
      [4, "unknown"],
      [5, "expired"],
    ]);
    // The dispatcher runs #3 again: work, no orphan.
    const running = new Map([[workerKey("fj", "me/a", 3), "local"]]);
    const again = boardWorkers(repos, running, NOW);
    expect(again.working.map((w) => w.issue.number)).toEqual([3]);
    expect(again.orphans.map((o) => o.issue.number)).toEqual([1, 2, 4, 5]);
  });

  it("drops a lease of another machine from the work once it runs out", () => {
    const repos = [repo("me/a", [leased(1, { ...LEASE, host: "pc840" })])];
    expect(boardWorkers(repos, new Map(), NOW).working).toHaveLength(1);
    const later = boardWorkers(repos, new Map(), Date.parse("2026-11-16T12:00:00Z"));
    expect(later.working).toEqual([]);
    expect(later.orphans.map((o) => [o.issue.number, o.cause])).toEqual([[1, "expired"]]);
  });

  it("counts a live worker even when its lease has expired", () => {
    const repos = [repo("me/a", [leased(1, { ...LEASE, expires_at: "2026-11-16T10:00:00Z" })])];
    const running = new Map([[workerKey("fj", "me/a", 1), "local"]]);
    const { working, orphans } = boardWorkers(repos, running, NOW);
    expect(working.map((w) => [w.issue.number, w.live])).toEqual([[1, true]]);
    expect(orphans).toEqual([]);
  });
});
