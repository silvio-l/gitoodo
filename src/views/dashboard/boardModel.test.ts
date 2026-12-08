import { describe, expect, it } from "vitest";
import type { AgentList } from "../../core/agent";
import type {
  ControlState,
  IssueModel,
  PullStatus,
  Readiness,
  RepoModel,
  SnapshotEvent,
} from "../../core/types";
import {
  activeQuick,
  boardChosenCount,
  gatedIssues,
  quickCounts,
  quickFilters,
  boardFilterOptions,
  buildBoard,
  emptyBoardFilters,
  boardFailing,
  snapshotIssueRepos,
  groupNode,
  nodeOpen,
  parseBoardFilters,
  passesFailing,
  RELEASE_NODE,
  repoNode,
  sessionAvailability,
  toggleBoardFilter,
  toggleNode,
  workFilters,
  type BoardFilters,
} from "./boardModel";
import { checksRate } from "../overview/dashboardModel";
import { issueItems } from "./groups";
import { buildDashboard } from "./model";
import { withSignal } from "./signals";

const issue = (
  number: number,
  title: string,
  readiness: Readiness,
  labels: string[] = [],
): IssueModel => ({
  number,
  title,
  html_url: `https://f.test/${String(number)}`,
  labels,
  readiness,
  dependencies: [],
  cycle: false,
  score: 0,
});

const repo = (account: string, full: string, issues: IssueModel[]): RepoModel => ({
  account_id: account,
  full_name: full,
  state: "active",
  issues,
});

const REPOS: RepoModel[] = [
  repo("a", "me/app", [
    issue(1, "Fix login crash", "ready", ["kind/bug"]),
    issue(2, "Dark mode", "in-progress", ["kind/feature"]),
    issue(3, "Pick a licence", "needs-human"),
  ]),
  repo("a", "me/site", [issue(7, "Landing copy", "ready", ["kind/feature"])]),
  repo("b", "org/idle", []),
];

const filters = (patch: Partial<BoardFilters>): BoardFilters => ({
  ...emptyBoardFilters,
  ...patch,
});

describe("board tree", () => {
  it("groups items by readiness in fixed order and keeps idle repos without filters", () => {
    const board = buildBoard(REPOS, emptyBoardFilters);
    expect(board.repos.map((r) => r.repo.full_name)).toEqual(["me/app", "me/site", "org/idle"]);
    expect(board.repos[0]?.groups.map((g) => g.readiness)).toEqual([
      "ready",
      "needs-human",
      "in-progress",
    ]);
    expect(board.repos[0]?.groups[0]?.id).toBe(groupNode("a/me/app", "ready"));
    expect(board.repos[0]?.id).toBe(repoNode("a/me/app"));
    expect(board).toMatchObject({ shown: 4, total: 4, filtersActive: false, empty: false });
  });

  it("filters by repo, state, label and every search word, and drops repos without matches", () => {
    const cases: [Partial<BoardFilters>, string[]][] = [
      [{ repos: ["a/me/site"] }, ["a/me/site#7"]],
      [{ states: ["ready"] }, ["a/me/app#1", "a/me/site#7"]],
      [{ labels: ["kind/feature"] }, ["a/me/app#2", "a/me/site#7"]],
      [{ search: "  LOGIN crash " }, ["a/me/app#1"]],
      [{ search: "#3" }, ["a/me/app#3"]],
      [{ search: "site copy" }, ["a/me/site#7"]],
      [{ search: "kind/bug" }, ["a/me/app#1"]],
      [{ search: "app", states: ["in-progress"] }, ["a/me/app#2"]],
      [{ search: "nothing here" }, []],
    ];
    for (const [patch, expected] of cases) {
      const board = buildBoard(REPOS, filters(patch));
      const found = board.repos.flatMap((r) =>
        r.groups.flatMap((g) => g.issues.map((i) => `${r.key}#${String(i.number)}`)),
      );
      expect(found.sort(), JSON.stringify(patch)).toEqual(expected);
      expect(board.shown).toBe(expected.length);
      expect(board.total).toBe(4);
      expect(board.filtersActive).toBe(true);
      expect(board.empty).toBe(expected.length === 0);
    }
    // A repo filter alone still shows a chosen idle repo.
    expect(buildBoard(REPOS, filters({ repos: ["b/org/idle"] })).repos).toHaveLength(1);
  });

  it("offers only values that occur, plus the chosen ones", () => {
    const options = boardFilterOptions(REPOS, filters({ labels: ["gone"], states: ["held"] }));
    expect(options.repos.map((r) => r.key)).toEqual(["a/me/app", "a/me/site", "b/org/idle"]);
    expect(options.states).toEqual(["ready", "needs-human", "in-progress", "held"]);
    expect(options.labels).toEqual(["gone", "kind/bug", "kind/feature"]);
  });

  it("parses stored filters defensively and counts chosen values", () => {
    expect(parseBoardFilters(null)).toEqual(emptyBoardFilters);
    expect(parseBoardFilters("{broken")).toEqual(emptyBoardFilters);
    expect(parseBoardFilters("[1]")).toEqual(emptyBoardFilters);
    const parsed = parseBoardFilters(
      JSON.stringify({ repos: ["a/me/app", 3], states: ["ready", "bogus"], search: "x" }),
    );
    expect(parsed).toEqual({
      repos: ["a/me/app"],
      states: ["ready"],
      labels: [],
      failing: false,
      gated: false,
      search: "x",
      done: false,
      doneWeek: false,
    });
    expect(parseBoardFilters(JSON.stringify({ done: true, doneWeek: 1 }))).toMatchObject({
      done: true,
      doneWeek: false,
    });
    expect(parseBoardFilters(JSON.stringify({ gated: true })).gated).toBe(true);
    expect(parseBoardFilters(JSON.stringify({ failing: true })).failing).toBe(true);
    expect(parseBoardFilters(JSON.stringify({ failing: "yes" })).failing).toBe(false);
    const toggled = toggleBoardFilter(
      toggleBoardFilter(parsed, "labels", "l"),
      "repos",
      "a/me/app",
    );
    expect(toggled).toEqual({
      repos: [],
      states: ["ready"],
      labels: ["l"],
      failing: false,
      gated: false,
      search: "x",
      done: false,
      doneWeek: false,
    });
    expect(boardChosenCount(toggled)).toBe(2);
    // "Include done" widens the search, it is no filter of its own; the quick filter is one.
    expect(boardChosenCount({ ...toggled, done: true })).toBe(2);
    expect(boardChosenCount({ ...toggled, doneWeek: true })).toBe(3);
    expect(boardChosenCount({ ...toggled, failing: true })).toBe(3);
    expect(boardChosenCount({ ...toggled, failing: true, gated: true })).toBe(4);
  });

  it("opens repos and groups by default, the release section only when toggled", () => {
    const none = new Set<string>();
    expect(nodeOpen(repoNode("a/me/app"), none)).toBe(true);
    expect(nodeOpen(RELEASE_NODE, none)).toBe(false);
    const toggled = toggleNode(toggleNode(none, RELEASE_NODE), repoNode("a/me/app"));
    expect(nodeOpen(RELEASE_NODE, toggled)).toBe(true);
    expect(nodeOpen(repoNode("a/me/app"), toggled)).toBe(false);
    expect(nodeOpen(RELEASE_NODE, toggleNode(toggled, RELEASE_NODE))).toBe(false);
  });
});

describe("failing checks filter", () => {
  const pull = (number: number, checks: PullStatus["checks"], closes: number[]): PullStatus => ({
    number,
    title: `PR ${String(number)}`,
    html_url: `https://f.test/pulls/${String(number)}`,
    linked_issues: closes,
    checks,
    mergeable: "yes",
  });
  const snapshot = (account: string, full: string, pulls: PullStatus[]): SnapshotEvent => ({
    account,
    questions: [],
    dashboard: [{ full_name: full, counts: [], pulls }],
    error: null,
    repos: [full],
    synced: true,
  });
  const withPull: RepoModel[] = [
    repo("a", "me/app", [
      issue(1, "Fix login crash", "in-review"),
      {
        ...issue(2, "Dark mode", "in-review"),
        pull: { number: 40, html_url: "", auto_merge: false },
      },
      issue(3, "Pick a licence", "ready"),
    ]),
    repo("a", "me/site", [issue(7, "Landing copy", "in-review")]),
  ];
  const snapshots = [
    // #1 is closed by a failing pull, #2 linked to failing #40; #3's pull passes.
    snapshot("a", "me/app", [
      pull(30, "failure", [1]),
      pull(40, "failure", []),
      pull(41, "success", [3]),
    ]),
    // Same repo name under another account: does not count for account "a".
    snapshot("b", "me/site", [pull(5, "failure", [7])]),
  ];

  it("finds issues by the pull that closes them and by the linked pull", () => {
    const { issues, unlinkedPulls } = boardFailing(withPull, snapshots);
    expect([...issues].sort()).toEqual(["a/me/app#1", "a/me/app#2"]);
    // Account b's pull closes #7, but b/me/site is no repo on this board.
    expect([...unlinkedPulls]).toEqual(["b/me/site#5"]);
    expect(boardFailing(withPull, []).issues).toEqual(new Set());
  });

  const openIssue = (number: number) => ({
    number,
    title: `Issue ${String(number)}`,
    html_url: "",
    status: { status: "in_review" as const, source: "derived" as const },
    stale: false,
    last_movement: "2026-11-16T10:00:00Z",
  });
  // Direct mode: the issues come with the snapshot.
  const synced = (account: string, full: string, pulls: PullStatus[], issues: number[]) => ({
    ...snapshot(account, full, pulls),
    dashboard: [{ full_name: full, counts: [], pulls, issues: issues.map(openIssue) }],
  });

  it("counts a failing pull without an open issue as unlinked, from the snapshots alone", () => {
    const own = [synced("a", "me/app", [pull(30, "failure", [1]), pull(31, "failure", [99])], [1])];
    const result = boardFailing(snapshotIssueRepos(own), own);
    expect([...result.issues]).toEqual(["a/me/app#1"]);
    expect([...result.unlinkedPulls]).toEqual(["a/me/app#31"]);
  });

  it("rates the failing pulls of the repos in view on the overview tile (#933)", () => {
    const failing = boardFailing(withPull, snapshots);
    expect(buildBoard(withPull, filters({ failing: true }), failing.issues).shown).toBe(2);
    // Two of a/me/app's three finished checks fail; account b's repo is out of view.
    expect(checksRate(snapshots, new Set(["a/me/app"]))).toEqual({
      judged: 3,
      failing: 2,
      percent: 67,
      tone: "neutral",
    });
    expect(checksRate(snapshots, null)).toMatchObject({ judged: 4, failing: 3, percent: 75 });
    expect(checksRate([], null)).toEqual({ judged: 0, failing: 0, percent: null, tone: "ok" });
  });

  it("counts the same failing issues as the Work filter in direct mode", () => {
    const own = [
      synced(
        "a",
        "me/app",
        [pull(30, "failure", [1]), pull(31, "failure", [2, 3]), pull(32, "success", [4])],
        [1, 2, 3, 4, 5],
      ),
      synced("b", "me/site", [pull(8, "failure", [])], [7]),
    ];
    const failing = boardFailing(snapshotIssueRepos(own), own);
    const items = issueItems(buildDashboard(own, []).rows, own);
    expect(failing.issues.size).toBe(withSignal(items, "ci").length);
    expect(failing.issues.size).toBe(3);
    expect(failing.unlinkedPulls.size).toBe(1);
    // Pending or missing checks are no verdict: 3 of 4 finished checks fail here.
    expect(checksRate(own, null).percent).toBe(75);
  });

  it("passes everything while off and only failing issues while on", () => {
    const keys = boardFailing(withPull, snapshots).issues;
    const app = withPull[0];
    if (app === undefined) throw new Error("fixture");
    const [one, , three] = app.issues;
    if (one === undefined || three === undefined) throw new Error("fixture");
    expect(passesFailing(app, three, { failing: false }, keys)).toBe(true);
    expect(passesFailing(app, one, { failing: true }, keys)).toBe(true);
    expect(passesFailing(app, three, { failing: true }, keys)).toBe(false);
  });

  it("narrows the tree, combines with search and counts in the options", () => {
    const keys = boardFailing(withPull, snapshots).issues;
    const board = buildBoard(withPull, filters({ failing: true }), keys);
    expect(board.repos.map((r) => r.key)).toEqual(["a/me/app"]);
    expect(board).toMatchObject({ shown: 2, total: 4, filtersActive: true, empty: false });
    const searched = buildBoard(withPull, filters({ failing: true, search: "dark" }), keys);
    expect(searched.shown).toBe(1);
    // Without the synced pulls nothing fails, so the filter empties the board.
    expect(buildBoard(withPull, filters({ failing: true })).empty).toBe(true);
    expect(boardFilterOptions(withPull, emptyBoardFilters, keys).failing).toBe(2);
    expect(boardFilterOptions(withPull).failing).toBe(0);
  });
});

describe("deep link filters", () => {
  it("starts Work on failing checks or the given states, clearing the rest", () => {
    expect(workFilters("failing")).toEqual({ ...emptyBoardFilters, failing: true });
    expect(workFilters({ states: ["blocked", "held"] })).toEqual({
      ...emptyBoardFilters,
      states: ["blocked", "held"],
    });
    expect(workFilters("failing-unlinked")).toBeNull();
    expect(workFilters("held")).toEqual({ ...emptyBoardFilters, gated: true });
    expect(workFilters({ repo: { account: "a", fullName: "me/app" } })).toEqual({
      ...emptyBoardFilters,
      repos: ["a/me/app"],
    });
  });
});

describe("quick filters (#933)", () => {
  const withPull = (number: number, readiness: Readiness, pull?: number): IssueModel => ({
    ...issue(number, `Issue ${String(number)}`, readiness),
    ...(pull === undefined
      ? {}
      : {
          pull: { number: pull, html_url: "", auto_merge: false },
        }),
  });
  const repos = [
    repo("a", "me/app", [
      withPull(1, "in-review", 10),
      withPull(2, "in-review", 11),
      withPull(3, "blocked"),
      withPull(4, "ready"),
      withPull(5, "ready"),
    ]),
    repo("a", "me/site", [withPull(7, "stalled"), withPull(8, "in-review", 20)]),
  ];
  const control: ControlState = {
    paused: false,
    held: ["a/me/app#10", "a/me/app#99"],
    vetoed: ["a/me/site#20"],
  };

  it("finds the issues whose pull request is held or vetoed", () => {
    expect([...gatedIssues(repos, control)].sort()).toEqual(["a/me/app#1", "a/me/site#8"]);
    expect(gatedIssues(repos, null).size).toBe(0);
    const board = buildBoard(
      repos,
      filters({ gated: true }),
      new Set(),
      gatedIssues(repos, control),
    );
    expect(board.shown).toBe(2);
    expect(board.filtersActive).toBe(true);
  });

  it("sets one condition, keeps the repositories and the text, and knows which is on", () => {
    const start = filters({ repos: ["a/me/app"], labels: ["x"], failing: true, search: "q" });
    expect(quickFilters(start, "held")).toEqual({
      ...emptyBoardFilters,
      repos: ["a/me/app"],
      search: "q",
      gated: true,
    });
    expect(quickFilters(start, "next").states).toEqual(["ready"]);
    expect(quickFilters(start, "blocked").states).toEqual(["blocked"]);
    expect(quickFilters(start, "stalled").states).toEqual(["stalled"]);
    expect(quickFilters(start, "failing")).toMatchObject({ failing: true, states: [] });
    for (const view of ["held", "failing", "blocked", "stalled", "next", "done"] as const) {
      expect(activeQuick(quickFilters(start, view))).toBe(view);
    }
    expect(activeQuick(emptyBoardFilters)).toBeNull();
    // Chosen by hand beyond one condition: no quick filter is on.
    expect(activeQuick(start)).toBeNull();
    expect(activeQuick(filters({ states: ["ready", "blocked"] }))).toBeNull();
  });

  it("counts what each one finds in the chosen repositories", () => {
    const failing = new Set(["a/me/app#2"]);
    expect(quickCounts(repos, emptyBoardFilters, failing, 3, 4)).toEqual({
      held: 3,
      failing: 1,
      blocked: 1,
      stalled: 1,
      next: 2,
      done: 4,
    });
    expect(quickCounts(repos, filters({ repos: ["a/me/site"] }), failing, 1)).toEqual({
      held: 1,
      failing: 0,
      blocked: 0,
      stalled: 1,
      next: 0,
      done: 0,
    });
  });
});

describe("agent session availability", () => {
  const list = (patch: Partial<AgentList>): AgentList => ({
    store_build: false,
    agents: [],
    workers: [],
    ...patch,
  });

  it("blocks with the reason of the configured agent and allows unknown states", () => {
    const workers: AgentList["workers"] = [
      { kind: "claude_code", state: "ready", version: "1", fix: null },
      { kind: "gemini", state: "not_installed", version: null, fix: "npm i -g gemini" },
      { kind: "codex", state: "not_logged_in", version: "2", fix: "codex login" },
    ];
    expect(sessionAvailability(null, "codex")).toEqual({ ok: true });
    expect(sessionAvailability(list({}), "codex")).toEqual({ ok: true });
    expect(sessionAvailability(list({ workers }), "claude_code")).toEqual({ ok: true });
    expect(sessionAvailability(list({ workers }), "gemini")).toEqual({
      ok: false,
      reason: "not_installed",
      fix: "npm i -g gemini",
    });
    expect(sessionAvailability(list({ workers }), "codex")).toEqual({
      ok: false,
      reason: "not_logged_in",
      fix: "codex login",
    });
    expect(sessionAvailability(list({ store_build: true, workers }), "claude_code")).toEqual({
      ok: false,
      reason: "store_build",
      fix: null,
    });
  });
});
