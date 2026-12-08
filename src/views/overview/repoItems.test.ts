import { describe, expect, it } from "vitest";
import type { IssueRow, PullStatus, RepoModel, SnapshotEvent } from "../../core/types";
import {
  EMPTY_ITEM_FILTER,
  INITIAL_ROWS,
  MAX_ROW_LABELS,
  MORE_ROWS,
  SORT_KEYS,
  bodySnippet,
  countBuckets,
  filterItems,
  highlight,
  includesDone,
  isItemFiltering,
  lostItem,
  matchedInBodyOnly,
  matchesItem,
  poolTotal,
  queryWords,
  repoItems,
  rowLabels,
  sortItems,
  type RepoItem,
} from "./repoItems";

const NOW = Date.parse("2026-11-16T12:00:00Z");
const HOUR = 3_600_000;
const iso = (msAgo: number): string => new Date(NOW - msAgo).toISOString();

const issue = (
  number: number,
  status: IssueRow["status"]["status"],
  extra: Partial<IssueRow> = {},
): IssueRow => ({
  number,
  title: `Issue ${String(number)}`,
  html_url: `https://f.test/me/app/issues/${String(number)}`,
  status: { status, source: "standard_label" },
  stale: false,
  last_movement: iso(number * HOUR),
  ...extra,
});

const pull = (number: number, extra: Partial<PullStatus> = {}): PullStatus => ({
  number,
  title: `Pull ${String(number)}`,
  html_url: `https://f.test/me/app/pulls/${String(number)}`,
  linked_issues: [],
  checks: "success",
  mergeable: "yes",
  ...extra,
});

function snap(issues: IssueRow[], pulls: PullStatus[] = []): SnapshotEvent[] {
  return [
    {
      account: "a",
      questions: [],
      dashboard: [{ full_name: "me/app", counts: [], pulls, issues }],
      error: null,
      repos: null,
      synced: true,
    },
  ];
}

const lease = (active: boolean, expiresIn: number) => ({
  worker: "w",
  // A known other machine: a `local` lease of no known origin proves no worker (#337).
  host: "pc840",
  expires_at: new Date(NOW + expiresIn).toISOString(),
  active,
});

function model(state: RepoModel["state"], leases: Record<number, boolean>): RepoModel[] {
  return [
    {
      account_id: "a",
      full_name: "me/app",
      state,
      issues: Object.entries(leases).map(([n, active]) => ({
        number: Number(n),
        title: "",
        html_url: "",
        labels: [],
        readiness: "ready",
        dependencies: [],
        cycle: false,
        score: Number(n),
        lease: lease(active, HOUR),
      })),
    },
  ];
}

const base = { account: "a", repo: "me/app", now: NOW, running: new Set<string>() };

describe("repoItems", () => {
  it("counts by label where the orchestrator does not work", () => {
    const items = repoItems({
      ...base,
      snapshots: snap(
        [
          issue(1, "in_progress"),
          issue(2, "in_review"),
          issue(3, "blocked"),
          issue(4, "open"),
          issue(5, "needs_user"),
        ],
        [pull(9)],
      ),
      readModel: [],
    });
    expect(countBuckets(items)).toEqual({
      inProgress: 1,
      review: 1,
      blocked: 1,
      open: 2,
      leftBehind: 0,
      pulls: 1,
      closed: 0,
    });
  });

  it("counts only held leases and running workers as in progress (#783)", () => {
    const items = repoItems({
      ...base,
      snapshots: snap([
        issue(1, "in_progress"),
        issue(2, "in_progress"),
        issue(3, "in_progress"),
        issue(4, "open"),
      ]),
      // 1 holds its lease on a known machine, 2 has one left behind, 3 has none, 4 runs a worker.
      readModel: model("active", { 1: true, 2: false }),
      running: new Set(["a/me/app#4"]),
    });
    const by = Object.fromEntries(items.map((i) => [i.number, i.bucket]));
    expect(by).toEqual({ 1: "inProgress", 2: "leftBehind", 3: "leftBehind", 4: "inProgress" });
  });

  it("does not count an active lease that has run out since the poll", () => {
    const readModel = model("active", { 1: true });
    const expired = readModel.map((r) => ({
      ...r,
      issues: r.issues.map((i) => ({ ...i, lease: lease(true, -1) })),
    }));
    const items = repoItems({
      ...base,
      snapshots: snap([issue(1, "in_progress")]),
      readModel: expired,
    });
    expect(items[0]?.bucket).toBe("leftBehind");
  });

  it("marks a person's pull outside Gitoodo's care where the orchestrator works", () => {
    const pulls = [
      pull(7, { outside_care: true, author: "ghost", author_gone: true }),
      pull(8, { labels: ["gitoodo:care"] }),
      pull(9, { by_orchestrator: true }),
    ];
    const care = (readModel: RepoModel[]) =>
      repoItems({ ...base, snapshots: snap([], pulls), readModel }).map(
        (i) => i.outsideCare === true,
      );
    expect(care(model("active", {}))).toEqual([true, false, false]);
    expect(care(model("paused", {}))).toEqual([true, false, false]);
    // Without the orchestrator nothing is in anybody's care: no offer.
    expect(care(model("observed", {}))).toEqual([false, false, false]);
    expect(care([])).toEqual([false, false, false]);
  });

  it("carries what the dispatcher did with an orphaned pull request (#2604)", () => {
    const pulls = [
      pull(7, {
        orphan: "adopted",
        author: "Ghost",
        author_gone: true,
        labels: ["gitoodo:care-merge"],
      }),
      pull(8, { orphan: "asked", outside_care: true }),
      pull(9, { orphan: "left", outside_care: true }),
      pull(10, { outside_care: true }),
    ];
    const items = repoItems({
      ...base,
      snapshots: snap([], pulls),
      readModel: model("active", {}),
    });
    expect(items.map((i) => i.orphan)).toEqual(["adopted", "asked", "left", undefined]);
  });

  it("is empty for a repo the sync has no row for", () => {
    expect(repoItems({ ...base, repo: "me/other", snapshots: snap([]), readModel: [] })).toEqual(
      [],
    );
  });
});

const item = (over: Partial<RepoItem>): RepoItem => ({
  id: "i:1",
  kind: "issue",
  account: "a",
  repo: "me/app",
  number: 1,
  title: "Login button",
  url: "",
  labels: [],
  body: "",
  assignees: [],
  bucket: "open",
  status: "open",
  updated: 0,
  checks: null,
  score: 0,
  ...over,
});

describe("search", () => {
  const items = [
    item({ id: "i:12", number: 12, title: "Login fails on start", labels: ["bug"] }),
    item({ id: "i:3", number: 3, title: "Docs", body: "Explain the Dark Mode toggle" }),
    item({ id: "p:40", kind: "pull", number: 40, title: "Theme", bucket: "pulls" }),
  ];
  const numbers = (list: readonly RepoItem[]) => list.map((i) => i.number);

  it("matches title, labels, body and number; every word must match", () => {
    expect(numbers(items.filter((i) => matchesItem(i, queryWords("LOGIN start"))))).toEqual([12]);
    expect(numbers(items.filter((i) => matchesItem(i, queryWords("bug"))))).toEqual([12]);
    expect(numbers(items.filter((i) => matchesItem(i, queryWords("dark mode"))))).toEqual([3]);
    expect(numbers(items.filter((i) => matchesItem(i, queryWords("#40"))))).toEqual([40]);
    expect(numbers(items.filter((i) => matchesItem(i, queryWords("#4"))))).toEqual([]);
    expect(items.every((i) => matchesItem(i, queryWords("  ")))).toBe(true);
  });

  it("combines chips with OR and the search with AND", () => {
    const filter = { query: "", buckets: ["pulls", "open"] as const };
    expect(numbers(filterItems(items, { ...filter, buckets: [...filter.buckets] }))).toEqual([
      12, 3, 40,
    ]);
    expect(numbers(filterItems(items, { query: "theme", buckets: ["pulls"] }))).toEqual([40]);
    expect(numbers(filterItems(items, { query: "theme", buckets: ["open"] }))).toEqual([]);
    expect(isItemFiltering(EMPTY_ITEM_FILTER)).toBe(false);
    expect(isItemFiltering({ query: " x ", buckets: [] })).toBe(true);
  });

  it("marks every match, case-insensitive", () => {
    expect(highlight("Login and LOGout", ["log"])).toEqual([
      { text: "Log", hit: true, start: 0 },
      { text: "in and ", hit: false, start: 3 },
      { text: "LOG", hit: true, start: 10 },
      { text: "out", hit: false, start: 13 },
    ]);
    expect(highlight("#12 fix", ["#12"])).toEqual([
      { text: "#", hit: false, start: 0 },
      { text: "12", hit: true, start: 1 },
      { text: " fix", hit: false, start: 3 },
    ]);
    expect(highlight("plain", [])).toEqual([{ text: "plain", hit: false, start: 0 }]);
  });

  it("shows a piece of the body when the match is only there", () => {
    const docs = items[1];
    if (docs === undefined) throw new Error("fixture");
    expect(matchedInBodyOnly(docs, queryWords("dark"))).toBe(true);
    expect(matchedInBodyOnly(docs, queryWords("docs"))).toBe(false);
    expect(bodySnippet(docs.body, ["dark"])).toBe("Explain the Dark Mode toggle");
    const long = `${"a ".repeat(100)}needle${" b".repeat(100)}`;
    const cut = bodySnippet(long, ["needle"]);
    expect(cut?.startsWith("… ")).toBe(true);
    expect(cut?.endsWith(" …")).toBe(true);
    expect(cut).toContain("needle");
    expect(bodySnippet("nothing here", ["dark"])).toBeNull();
  });
});

describe("sortItems", () => {
  const list = [
    item({ id: "i:1", number: 1, updated: 10, status: "open" }),
    item({ id: "i:2", number: 2, updated: 30, status: "needs_user" }),
    item({ id: "p:3", kind: "pull", number: 3, updated: 20, bucket: "pulls", checks: "failure" }),
    item({ id: "i:4", number: 4, updated: 5, bucket: "blocked", status: "blocked" }),
  ];
  const order = (by: Parameters<typeof sortItems>[1]) => sortItems(list, by).map((i) => i.number);

  it("sorts by queue, update, creation, number and priority", () => {
    expect(SORT_KEYS[0]).toBe("queue");
    expect(order("updated")).toEqual([2, 3, 1, 4]);
    expect(order("created")).toEqual([4, 3, 2, 1]);
    expect(order("number")).toEqual([1, 2, 3, 4]);
    expect(order("priority")).toEqual([2, 3, 4, 1]);
  });

  it("orders queue sort by dispatch work order: next queue, outside focus, machine wait, running, rest, done (#2410)", () => {
    const readModel: RepoModel[] = [
      {
        account_id: "a",
        full_name: "me/app",
        state: "active",
        issues: [
          {
            number: 10,
            title: "In progress",
            html_url: "",
            labels: ["in-progress"],
            readiness: "in-progress",
            dependencies: [],
            cycle: false,
            score: 900,
          },
          {
            number: 11,
            title: "Ready low score",
            html_url: "",
            labels: ["ready"],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 100,
          },
          {
            number: 12,
            title: "Ready high score",
            html_url: "",
            labels: ["ready"],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 500,
          },
          {
            number: 13,
            title: "Boosted ready",
            html_url: "",
            labels: ["ready"],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 50,
            boosted: true,
          },
          {
            number: 14,
            title: "Triage waiting",
            html_url: "",
            labels: [],
            readiness: "needs-clarification",
            dependencies: [],
            cycle: false,
            score: 0,
            triage_waiting: 10,
          },
          {
            number: 15,
            title: "Resolver queued",
            html_url: "",
            labels: ["stalled"],
            readiness: "stalled",
            dependencies: [],
            cycle: false,
            score: 0,
            resolver: { state: "queued", since: 20, backlog: false },
          },
          {
            number: 16,
            title: "Outside release focus",
            html_url: "",
            labels: ["ready"],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 400,
            outside_focus: true,
          },
          {
            number: 17,
            title: "Host offline",
            html_url: "",
            labels: ["ready"],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 300,
            host_wait: { reason: "offline", host: "hpbox", since: 0 },
          },
          {
            number: 18,
            title: "Blocked",
            html_url: "",
            labels: ["blocked"],
            readiness: "blocked",
            dependencies: ["me/app#12"],
            cycle: false,
            score: 200,
          },
        ],
      },
    ];
    const built = repoItems({
      ...base,
      snapshots: snap(
        [
          issue(10, "in_progress"),
          issue(11, "open"),
          issue(12, "open"),
          issue(13, "open"),
          issue(14, "open"),
          issue(15, "open"),
          issue(16, "open"),
          issue(17, "open"),
          issue(18, "blocked"),
        ],
        [pull(20, { checks: "success" })],
      ),
      readModel,
      running: new Set(["a/me/app#10"]),
    });
    const sorted = sortItems(built, "queue");
    expect(sorted.map((i) => i.number)).toEqual([14, 15, 13, 12, 11, 16, 17, 10, 20, 18]);
    expect(sorted.slice(0, 5).map((i) => i.queuePlace)).toEqual([1, 2, 3, 4, 5]);
    expect(sorted[0]?.queueKind).toBe("triage");
    expect(sorted[1]?.queueKind).toBe("resolver");
    expect(sorted[2]?.boosted).toBe(true);
    expect(sorted[5]?.outsideFocus).toBe(true);
    expect(sorted[6]?.machinePlace).toBe(1);
  });
});

describe("rowLabels and compact defaults (#2410)", () => {
  it("shows the first 15 rows initially and expands in steps of 50", () => {
    expect(INITIAL_ROWS).toBe(15);
    expect(MORE_ROWS).toBe(50);
    expect(MAX_ROW_LABELS).toBe(3);
  });

  it("caps compact row labels, prefers non-state labels and keeps search hits visible", () => {
    expect(rowLabels(["a", "b", "c"], [])).toEqual({ shown: ["a", "b", "c"], hidden: [] });
    expect(rowLabels(["ready", "priority:p1", "typ:bug", "size:s", "in-progress"], [])).toEqual({
      shown: ["priority:p1", "typ:bug", "size:s"],
      hidden: ["ready", "in-progress"],
    });
    expect(
      rowLabels(["gitoodo", "priority:p1", "ready", "size:s", "typ:bug"], queryWords("bug ready")),
    ).toEqual({
      shown: ["ready", "typ:bug", "gitoodo"],
      hidden: ["priority:p1", "size:s"],
    });
  });
});

describe("done items", () => {
  const open = [
    item({ id: "i:1", number: 1, title: "Login fails", updated: 50 }),
    item({ id: "p:2", kind: "pull", number: 2, title: "Theme", bucket: "pulls", updated: 40 }),
  ];
  const doneItem = (over: Partial<RepoItem>) => item({ bucket: "closed", status: null, ...over });
  const done = [
    doneItem({ id: "i:7", number: 7, title: "Login slow", updated: 5, closedAt: 90 }),
    doneItem({ id: "p:8", kind: "pull", number: 8, title: "Docs", updated: 99, closedAt: 20 }),
  ];
  const all = [...open, ...done];
  const numbers = (list: readonly RepoItem[]) => list.map((i) => i.number);

  it("stay out of the default view", () => {
    expect(numbers(filterItems(all, EMPTY_ITEM_FILTER))).toEqual([1, 2]);
    expect(includesDone(EMPTY_ITEM_FILTER)).toBe(false);
  });

  it("show on their chip, alone or with other chips", () => {
    expect(numbers(filterItems(all, { query: "", buckets: ["closed"] }))).toEqual([7, 8]);
    expect(numbers(filterItems(all, { query: "", buckets: ["pulls", "closed"] }))).toEqual([
      2, 7, 8,
    ]);
    expect(includesDone({ query: "", buckets: ["closed"] })).toBe(true);
    expect(includesDone({ query: "x", buckets: ["open"] })).toBe(false);
  });

  it("are found by a search across both states", () => {
    expect(numbers(filterItems(all, { query: "login", buckets: [] }))).toEqual([1, 7]);
    expect(numbers(filterItems(all, { query: "#8", buckets: [] }))).toEqual([8]);
    expect(includesDone({ query: " login ", buckets: [] })).toBe(true);
    // A chip of open work keeps the search on it.
    expect(numbers(filterItems(all, { query: "login", buckets: ["open"] }))).toEqual([1]);
  });

  it("follow the open work in every sort, the latest closed first", () => {
    expect(numbers(sortItems(all, "queue"))).toEqual([2, 1, 7, 8]);
    expect(numbers(sortItems(all, "updated"))).toEqual([1, 2, 7, 8]);
    expect(numbers(sortItems([...done, ...open], "number"))).toEqual([1, 2, 7, 8]);
    expect(numbers(sortItems(all, "created"))).toEqual([2, 1, 8, 7]);
    expect(numbers(sortItems(all, "priority"))).toEqual([2, 1, 7, 8]);
  });

  it("count in the header's total with the forge's count while they are in the list", () => {
    const counts = countBuckets(open);
    expect(poolTotal(counts, 138, EMPTY_ITEM_FILTER)).toBe(2);
    expect(poolTotal(counts, 138, { query: "login", buckets: [] })).toBe(140);
    expect(poolTotal(counts, 138, { query: "", buckets: ["closed"] })).toBe(138);
    expect(poolTotal(counts, 138, { query: "", buckets: ["pulls", "closed"] })).toBe(139);
    expect(poolTotal(counts, 138, { query: "", buckets: ["open"] })).toBe(1);
  });

  it("are read again when an item leaves the open list", () => {
    expect(lostItem(open, open)).toBe(false);
    expect(lostItem(open, all)).toBe(false);
    expect(lostItem(open, open.slice(1))).toBe(true);
  });
});
