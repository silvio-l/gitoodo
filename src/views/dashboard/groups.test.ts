import { describe, expect, it } from "vitest";
import type {
  AccountConfig,
  IssueRow,
  IssueState,
  PullStatus,
  QuestionEntry,
  Settings,
  SnapshotEvent,
} from "../../core/types";
import {
  DEFAULT_GROUP_PREFS,
  groupItems,
  groupPrefsFromSettings,
  groupPulls,
  issueItems,
  itemHeadline,
  parseGroupPrefs,
  toggleGroup,
  togglePulls,
  treeStep,
  withGroupPrefs,
  type TreeNode,
} from "./groups";
import { pullItems, type DashboardRow } from "./model";

function issue(number: number, status: IssueState): IssueRow {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `https://forge.example/i/${String(number)}`,
    status: { status, source: "standard_label" },
    stale: false,
    last_movement: "2026-11-01T10:00:00Z",
  };
}

function pull(number: number, linked: number[], checks: PullStatus["checks"]): PullStatus {
  return {
    number,
    title: `PR ${String(number)}`,
    html_url: `https://forge.example/p/${String(number)}`,
    linked_issues: linked,
    checks,
    mergeable: "yes",
  };
}

function row(
  account: string,
  repo: string,
  issues: IssueRow[],
  pulls: PullStatus[] = [],
): DashboardRow {
  return {
    key: `${account}\u0000${repo}`,
    account,
    repo,
    cells: [],
    mine: 0,
    stale: false,
    pulls,
    issues,
  };
}

function account(id: string): AccountConfig {
  return { id, kind: "gitea", label: id, base_url: "https://forge.example", login: "me" };
}

function snapshot(accountId: string, questions: { repo: string; number: number }[]): SnapshotEvent {
  return {
    account: accountId,
    questions: questions as unknown as QuestionEntry[],
    dashboard: [],
    error: null,
    repos: null,
    synced: true,
  };
}

const ROWS = [
  row(
    "a",
    "o/one",
    [issue(1, "open"), issue(2, "blocked"), issue(3, "needs_user")],
    [pull(10, [1], "success"), pull(11, [1], "failure")],
  ),
  row("b", "o/two", [issue(4, "open"), issue(5, "in_review")]),
];

describe("issueItems", () => {
  it("takes the worst linked pull request and flags open questions", () => {
    const items = issueItems(ROWS, [snapshot("a", [{ repo: "o/one", number: 3 }])]);
    expect(items.map((i) => i.number)).toEqual([1, 2, 3, 4, 5]);
    expect(items[0]?.pull?.pull.number).toBe(11);
    expect(items[0]?.pull?.verdict).toBe("failing");
    expect(items[1]?.pull).toBeNull();
    expect(items.map((i) => i.question)).toEqual([false, false, true, false, false]);
  });
});

describe("groupItems", () => {
  const items = issueItems(ROWS, []);

  it("orders status groups by urgency and leaves empty ones out", () => {
    const groups = groupItems(items, "status", []);
    expect(groups.map((g) => g.key)).toEqual(["needs_user", "blocked", "in_review", "open"]);
    expect(groups.at(-1)?.items.map((i) => i.number)).toEqual([1, 4]);
  });

  it("keeps repo order and puts the most urgent issue first inside a repo", () => {
    const groups = groupItems(items, "repo", []);
    expect(groups.map((g) => g.value)).toEqual(["o/one", "o/two"]);
    expect(groups[0]?.items.map((i) => i.number)).toEqual([3, 2, 1]);
    expect(groups[0]?.key).toBe("a\u0000o/one");
  });

  it("follows the account order", () => {
    const groups = groupItems(items, "account", [account("b"), account("a")]);
    expect(groups.map((g) => g.key)).toEqual(["b", "a"]);
    expect(groups[0]?.items.map((i) => i.number)).toEqual([5, 4]);
  });
});

describe("itemHeadline", () => {
  it("counts by the derived status, like the groups and counters", () => {
    expect(itemHeadline(issueItems(ROWS, []))).toEqual([{ kind: "blocked", count: 1 }]);
    const waiting = issueItems([row("a", "o/one", [issue(1, "needs_user"), issue(2, "open")])], []);
    expect(itemHeadline(waiting)).toEqual([{ kind: "open", count: 2 }]);
    expect(
      itemHeadline(
        issueItems([row("a", "o/one", [issue(1, "in_progress"), issue(2, "blocked")])], []),
      ),
    ).toEqual([
      { kind: "blocked", count: 1 },
      { kind: "inProgress", count: 1 },
    ]);
    expect(itemHeadline([])).toEqual([{ kind: "quiet" }]);
  });
});

describe("group prefs", () => {
  it("falls back to the defaults on missing or broken data", () => {
    expect(parseGroupPrefs(null)).toEqual(DEFAULT_GROUP_PREFS);
    expect(parseGroupPrefs("{")).toEqual(DEFAULT_GROUP_PREFS);
    expect(parseGroupPrefs('{"by":"nope","collapsed":{"repo":[1,"x"]}}')).toEqual({
      by: "status",
      collapsed: { signal: [], status: [], repo: ["x"], account: [] },
      pulls: { folded: false, collapsed: [] },
    });
  });

  it("round-trips a toggled group per grouping", () => {
    const repo = toggleGroup({ ...DEFAULT_GROUP_PREFS, by: "repo" }, "a\u0000o/one", false);
    expect(repo.collapsed.repo).toEqual(["a\u0000o/one"]);
    expect(parseGroupPrefs(JSON.stringify(repo))).toEqual(repo);
    expect(toggleGroup(repo, "a\u0000o/one", true).collapsed.repo).toEqual([]);
  });
});

describe("pull groups", () => {
  it("groups pull requests by repo, the repo with the most urgent one first", () => {
    const rows = [
      row("a", "o/one", [], [pull(10, [], "success"), pull(12, [], "pending")]),
      row("b", "o/two", [], [pull(20, [], "failure")]),
    ];
    const groups = groupPulls(pullItems(rows));
    expect(groups.map((g) => g.key)).toEqual(["b\u0000o/two", "a\u0000o/one"]);
    expect(groups[1]?.items.map((i) => i.pull.number)).toEqual([12, 10]);
    expect(groupPulls([])).toEqual([]);
  });

  it("folds the section and single repos and round-trips both", () => {
    const folded = togglePulls(DEFAULT_GROUP_PREFS, null, false);
    const prefs = togglePulls(folded, "a\u0000o/one", false);
    expect(prefs.pulls).toEqual({ folded: true, collapsed: ["a\u0000o/one"] });
    expect(prefs.collapsed).toEqual(DEFAULT_GROUP_PREFS.collapsed);
    expect(parseGroupPrefs(JSON.stringify(prefs))).toEqual(prefs);
    const open = togglePulls(togglePulls(prefs, null, true), "a\u0000o/one", true);
    expect(open.pulls).toEqual({ folded: false, collapsed: [] });
    expect(parseGroupPrefs('{"pulls":{"folded":"yes","collapsed":[3]}}').pulls).toEqual(
      DEFAULT_GROUP_PREFS.pulls,
    );
  });

  it("keeps the fold state in the settings file across a restart (#337)", () => {
    const settings = { list_prefs: { dashboard: { sort: "project" } } } as unknown as Settings;
    expect(groupPrefsFromSettings(settings)).toBeNull();
    const prefs = togglePulls(DEFAULT_GROUP_PREFS, "a\u0000o/demo", false);
    const saved = withGroupPrefs(settings, prefs);
    expect(saved.list_prefs?.["dashboard"]).toEqual({ sort: "project" });
    // The core stores the settings as JSON; a restart reads them back.
    const restarted = JSON.parse(JSON.stringify(saved)) as Settings;
    expect(groupPrefsFromSettings(restarted)).toEqual(prefs);
    const broken = { list_prefs: { dashboard_groups: { by: 3 } } } as unknown as Settings;
    expect(groupPrefsFromSettings(broken)).toEqual(DEFAULT_GROUP_PREFS);
  });
});

describe("treeStep", () => {
  const nodes: TreeNode[] = [
    { kind: "group", group: "g1", expanded: true },
    { kind: "item", group: "g1", expanded: false },
    { kind: "item", group: "g1", expanded: false },
    { kind: "group", group: "g2", expanded: false },
  ];

  it("steps and jumps", () => {
    expect(treeStep("ArrowDown", nodes, 0)).toEqual({ focus: 1 });
    expect(treeStep("k", nodes, 0)).toEqual({ focus: 0 });
    expect(treeStep("End", nodes, 1)).toEqual({ focus: 3 });
    expect(treeStep("PageDown", nodes, 1)).toEqual({ focus: 3 });
    expect(treeStep("PageUp", nodes, 3)).toEqual({ focus: 0 });
  });

  it("folds, unfolds and enters groups along the reading direction", () => {
    expect(treeStep("ArrowRight", nodes, 3)).toEqual({ toggle: "g2", expand: true });
    expect(treeStep("ArrowRight", nodes, 0)).toEqual({ focus: 1 });
    expect(treeStep("ArrowLeft", nodes, 0)).toEqual({ toggle: "g1", expand: false });
    expect(treeStep("ArrowLeft", nodes, 2)).toEqual({ focus: 0 });
    expect(treeStep("ArrowLeft", nodes, 3, true)).toEqual({ toggle: "g2", expand: true });
    expect(treeStep("x", nodes, 0)).toBeNull();
  });
});
