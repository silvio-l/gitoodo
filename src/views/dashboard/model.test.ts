import { describe, expect, it } from "vitest";
import type {
  AccountConfig,
  IssueRow,
  PullStatus,
  RepoCounts,
  SnapshotEvent,
} from "../../core/types";
import {
  buildDashboard,
  headline,
  labelTone,
  pullItems,
  pullVerdict,
  rowOpen,
  splitQuiet,
  stackHeight,
  withRows,
} from "./model";

const LABELS = ["ready", "in-progress", "in-review", "blocked", "needs-human"];

function repo(
  full_name: string,
  open: readonly number[],
  pulls: readonly PullStatus[] = [],
): RepoCounts {
  return {
    full_name,
    pulls,
    counts: open.map((n, i) => {
      const label = LABELS[i] ?? "x";
      return { label, open: n, url: `https://forge.example/${full_name}?labels=${label}` };
    }),
  };
}

function snapshot(account: string, dashboard: RepoCounts[], error: string | null = null) {
  return {
    account,
    questions: [],
    dashboard,
    error,
    repos: null,
    synced: true,
  } satisfies SnapshotEvent;
}

function account(id: string): AccountConfig {
  return { id, kind: "gitea", label: id, base_url: "https://forge.example", login: "me" };
}

function issue(number: number): IssueRow {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `https://forge.example/issues/${String(number)}`,
    status: { status: "open", source: "derived" },
    stale: false,
    last_movement: "2026-11-01T10:00:00Z",
  };
}

describe("labelTone", () => {
  it("is magenta only for needs-human, ink for blocked, grey otherwise", () => {
    expect(labelTone("needs-human")).toBe("mine");
    expect(labelTone("blocked")).toBe("blocked");
    expect(labelTone("in-progress")).toBe("neutral");
    expect(labelTone("ready")).toBe("neutral");
  });

  it("does not recognise legacy label names (#467)", () => {
    expect(labelTone("an:mensch")).toBe("neutral");
    expect(labelTone("status:blockiert")).toBe("neutral");
    expect(labelTone("status:blocked")).toBe("neutral");
  });
});

describe("stackHeight", () => {
  it("draws one bar per issue, at most three", () => {
    expect([0, 1, 2, 3, 4, 40].map(stackHeight)).toEqual([0, 1, 2, 3, 3, 3]);
    expect(stackHeight(-1)).toBe(0);
  });
});

describe("buildDashboard", () => {
  it("orders rows by account, sums columns, marks repos with open needs-human", () => {
    const dashboard = buildDashboard(
      [
        snapshot("gl", [repo("g/x", [1, 0, 0, 2, 0])], "unreachable"),
        snapshot("fj", [repo("o/a", [2, 2, 1, 1, 2]), repo("o/b", [3, 0, 0, 0, 0])]),
      ],
      [account("fj"), account("gl")],
    );
    expect(dashboard.labels).toEqual(LABELS);
    expect(dashboard.rows.map((r) => [r.repo, r.mine, r.stale])).toEqual([
      ["o/a", 2, false],
      ["o/b", 0, false],
      ["g/x", 0, true],
    ]);
    expect(dashboard.totals).toEqual([6, 2, 1, 3, 2]);
  });

  it("leaves a cell empty when a repo lacks a label", () => {
    const dashboard = buildDashboard(
      [snapshot("a", [repo("o/a", [1, 1]), repo("o/b", [1, 1, 1])])],
      [account("a")],
    );
    expect(dashboard.rows[0]?.cells[2]).toBeNull();
    expect(dashboard.totals).toEqual([2, 2, 1]);
  });
});

describe("headline", () => {
  it("names blocked and in-progress totals", () => {
    const dashboard = buildDashboard(
      [snapshot("a", [repo("o/a", [1, 4, 0, 2, 0]), repo("o/b", [0, 2, 0, 3, 1])])],
      [account("a")],
    );
    expect(headline(dashboard)).toEqual([
      { kind: "blocked", count: 5 },
      { kind: "inProgress", count: 6 },
    ]);
  });

  it("counts three open issues once even when one has two labels", () => {
    // #1 has both labels, #2 only ready, #3 only in-review.
    const open = buildDashboard(
      [
        snapshot("a", [
          { ...repo("o/a", [2, 0, 2, 0, 0]), issues: [issue(1), issue(2), issue(3)] },
        ]),
      ],
      [account("a")],
    );
    expect(headline(open)).toEqual([{ kind: "open", count: 3 }]);
  });

  it("counts unlabeled issues across accounts and repos, following the shown rows", () => {
    const dashboard = buildDashboard(
      [
        snapshot("a", [
          { ...repo("o/a", [0]), issues: [issue(1)] },
          { ...repo("o/b", [0]), issues: [issue(1)] },
        ]),
        snapshot("b", [{ ...repo("o/a", [0]), issues: [issue(1)] }]),
      ],
      [account("a"), account("b")],
    );
    expect(headline(dashboard)).toEqual([{ kind: "open", count: 3 }]);
    expect(headline(withRows(dashboard, dashboard.rows.slice(1)))).toEqual([
      { kind: "open", count: 2 },
    ]);
    expect(headline(withRows(dashboard, []))).toEqual([{ kind: "quiet" }]);
  });

  it("falls back to quiet when there are no open issues", () => {
    const quiet = buildDashboard([snapshot("a", [repo("o/a", [0, 0, 0, 0, 0])])], [account("a")]);
    expect(headline(quiet)).toEqual([{ kind: "quiet" }]);
  });
});

describe("withRows", () => {
  it("recomputes the totals for the kept rows", () => {
    const dashboard = buildDashboard(
      [snapshot("a", [repo("o/x", [1, 2, 0, 1, 0]), repo("o/y", [3, 0, 0, 0, 2])])],
      [account("a")],
    );
    const kept = withRows(
      dashboard,
      dashboard.rows.filter((r) => r.repo === "o/y"),
    );
    expect(kept.rows.map((r) => r.repo)).toEqual(["o/y"]);
    expect(kept.totals).toEqual([3, 0, 0, 0, 2]);
    expect(withRows(dashboard, []).totals).toEqual([0, 0, 0, 0, 0]);
  });
});

describe("splitQuiet", () => {
  it("folds rows without any open issue away, keeping the order of both parts", () => {
    const dashboard = buildDashboard(
      [
        snapshot("a", [
          repo("o/quiet", [0, 0, 0, 0, 0]),
          repo("o/mine", [0, 0, 0, 0, 1]),
          repo("o/short", [0, 0]),
          repo("o/busy", [2, 0, 1, 0, 0]),
        ]),
      ],
      [account("a")],
    );
    expect(dashboard.rows.map(rowOpen)).toEqual([0, 1, 0, 3]);
    const { active, quiet } = splitQuiet(dashboard.rows);
    expect(active.map((r) => r.repo)).toEqual(["o/mine", "o/busy"]);
    expect(quiet.map((r) => r.repo)).toEqual(["o/quiet", "o/short"]);
    expect(splitQuiet([])).toEqual({ active: [], quiet: [] });
  });
});

function pull(number: number, checks: PullStatus["checks"], mergeable: PullStatus["mergeable"]) {
  return {
    number,
    title: `PR ${String(number)}`,
    html_url: `https://forge.example/pulls/${String(number)}`,
    linked_issues: [number * 10],
    checks,
    mergeable,
  } satisfies PullStatus;
}

describe("pullVerdict", () => {
  it("puts a red gate before a conflict, a running gate before merge rules", () => {
    expect(pullVerdict(pull(1, "failure", "conflict"))).toBe("failing");
    expect(pullVerdict(pull(1, "success", "conflict"))).toBe("conflict");
    expect(pullVerdict(pull(1, "pending", "blocked"))).toBe("running");
    expect(pullVerdict(pull(1, "success", "blocked"))).toBe("blocked");
    expect(pullVerdict(pull(1, "success", "yes"))).toBe("ready");
    expect(pullVerdict(pull(1, "none", "yes"))).toBe("ready");
    expect(pullVerdict(pull(1, "none", "unknown"))).toBe("open");
  });
});

describe("pullItems", () => {
  it("lists the pulls of the shown rows, attention first, stable within a verdict", () => {
    const dashboard = buildDashboard(
      [
        snapshot("fj", [
          repo("o/a", [0], [pull(1, "success", "yes"), pull(2, "pending", "unknown")]),
          repo("o/b", [0], [pull(7, "failure", "yes"), pull(8, "success", "yes")]),
        ]),
      ],
      [account("fj")],
    );
    const items = pullItems(dashboard.rows);
    expect(items.map((i) => [i.repo, i.pull.number, i.verdict])).toEqual([
      ["o/b", 7, "failing"],
      ["o/a", 2, "running"],
      ["o/a", 1, "ready"],
      ["o/b", 8, "ready"],
    ]);
    expect(new Set(items.map((i) => i.key)).size).toBe(4);
    expect(pullItems(dashboard.rows.filter((r) => r.repo === "o/a"))).toHaveLength(2);
  });
});
