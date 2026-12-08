import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountConfig, PullStatus } from "../../core/types";
import { groupItems, type IssueItem } from "./groups";
import type { PullVerdict } from "./model";
import {
  EMPTY_QUICK_FILTER,
  activeQuickFilters,
  applyQuickFilter,
  isFiltering,
  loadQuickFilter,
  parseQuickFilter,
  QUICK_FILTER_KEY,
  saveQuickFilter,
  matchesQuery,
  pruneRepos,
  removeQuickFilter,
  toggleValue,
  type QuickFilter,
} from "./search";

const accounts: AccountConfig[] = [
  { id: "nas", kind: "gitea", label: "NAS", base_url: "https://nas", login: "Silvio" },
  { id: "gh", kind: "github", label: "GitHub", base_url: "https://github.com", login: "sl" },
];

function item(over: Partial<IssueItem> & { number: number }): IssueItem {
  const account = over.account ?? "nas";
  const repo = over.repo ?? "team/app";
  return {
    key: `${account}\u0000${repo}\u0000${String(over.number)}`,
    account,
    repo,
    title: `Issue ${String(over.number)}`,
    url: "https://nas/x",
    status: "open",
    stale: false,
    pull: null,
    question: false,
    answered: false,
    assignees: [],
    ...over,
  };
}

function withPull(verdict: PullVerdict): IssueItem["pull"] {
  return { pull: {} as PullStatus, verdict };
}

const items: IssueItem[] = [
  item({ number: 12, title: "Login crashes on start", status: "blocked" }),
  item({ number: 7, title: "Dark mode", repo: "team/web", question: true, status: "needs_user" }),
  item({ number: 120, title: "Refactor sync", pull: withPull("failing"), assignees: ["silvio"] }),
  item({
    number: 3,
    title: "Docs",
    account: "gh",
    repo: "me/docs",
    stale: true,
    assignees: ["SL"],
  }),
  item({ number: 5, title: "Merge it", status: "in_review", pull: withPull("conflict") }),
];

const numbers = (list: readonly IssueItem[]) => list.map((i) => i.number);
const filter = (over: Partial<QuickFilter>) => ({ ...EMPTY_QUICK_FILTER, ...over });

describe("matchesQuery", () => {
  it("matches title words case-insensitively and needs every word", () => {
    expect(numbers(items.filter((i) => matchesQuery(i, "login START")))).toEqual([12]);
    expect(numbers(items.filter((i) => matchesQuery(i, "login dark")))).toEqual([]);
  });

  it("matches the repo name", () => {
    expect(numbers(items.filter((i) => matchesQuery(i, "team/web")))).toEqual([7]);
    expect(numbers(items.filter((i) => matchesQuery(i, "docs")))).toEqual([3]);
  });

  it("matches the exact number with or without #, but not a prefix", () => {
    expect(numbers(items.filter((i) => matchesQuery(i, "#12")))).toEqual([12]);
    expect(numbers(items.filter((i) => matchesQuery(i, "12")))).toEqual([12]);
    expect(numbers(items.filter((i) => matchesQuery(i, "#1")))).toEqual([]);
  });

  it("matches labels and the description", () => {
    const tagged = {
      ...item({ number: 99 }),
      title: "x",
      labels: ["ui-polish"],
      body: "Dark mode",
    };
    expect(matchesQuery(tagged, "polish")).toBe(true);
    expect(matchesQuery(tagged, "dark MODE")).toBe(true);
    expect(matchesQuery(tagged, "light")).toBe(false);
  });

  it("lets an empty or blank query through", () => {
    expect(items.every((i) => matchesQuery(i, "   "))).toBe(true);
  });
});

describe("applyQuickFilter", () => {
  it("keeps everything without a filter", () => {
    expect(applyQuickFilter(items, EMPTY_QUICK_FILTER, accounts)).toEqual(items);
  });

  it("ORs values inside a group", () => {
    const f = filter({ statuses: ["blocked", "needs_user"] });
    expect(numbers(applyQuickFilter(items, f, accounts))).toEqual([12, 7]);
    const s = filter({ signals: ["question", "stale"] });
    expect(numbers(applyQuickFilter(items, s, accounts))).toEqual([7, 3]);
  });

  it("ANDs groups and the search", () => {
    const f = filter({ repos: ["nas\u0000team/app"], signals: ["failing", "conflict"] });
    expect(numbers(applyQuickFilter(items, f, accounts))).toEqual([120, 5]);
    expect(numbers(applyQuickFilter(items, { ...f, statuses: ["in_review"] }, accounts))).toEqual([
      5,
    ]);
    expect(numbers(applyQuickFilter(items, { ...f, query: "sync" }, accounts))).toEqual([120]);
  });

  it("assigned to me compares with the login of the item's own account, ignoring case", () => {
    expect(numbers(applyQuickFilter(items, filter({ mine: true }), accounts))).toEqual([120, 3]);
    // "sl" is the GitHub login only; on the NAS account it is someone else.
    const other = [item({ number: 9, assignees: ["sl"] })];
    expect(applyQuickFilter(other, filter({ mine: true }), accounts)).toEqual([]);
  });

  it("can end up empty", () => {
    const f = filter({ query: "nothing like this" });
    expect(applyQuickFilter(items, f, accounts)).toEqual([]);
  });

  it("works with every grouping: groups only hold the filtered items", () => {
    const shown = applyQuickFilter(items, filter({ statuses: ["open", "in_review"] }), accounts);
    const byRepo = groupItems(shown, "repo", accounts);
    expect(byRepo.map((g) => [g.value, numbers(g.items)])).toEqual([
      ["team/app", [5, 120]],
      ["me/docs", [3]],
    ]);
    const byStatus = groupItems(shown, "status", accounts);
    expect(byStatus.map((g) => g.value)).toEqual(["in_review", "open"]);
  });
});

describe("active filters", () => {
  const f = filter({
    query: "  login ",
    repos: ["nas\u0000team/app"],
    statuses: ["blocked"],
    signals: ["stale"],
    mine: true,
  });

  it("lists one chip per value in bar order", () => {
    expect(activeQuickFilters(f)).toEqual([
      { kind: "query", value: "login" },
      { kind: "repo", value: "nas\u0000team/app" },
      { kind: "status", value: "blocked" },
      { kind: "signal", value: "stale" },
      { kind: "mine", value: "mine" },
    ]);
    expect(isFiltering(f)).toBe(true);
    expect(isFiltering(filter({ query: "  " }))).toBe(false);
  });

  it("removes a single chip and keeps the rest", () => {
    const rest = removeQuickFilter(f, { kind: "status", value: "blocked" });
    expect(rest).toEqual({ ...f, statuses: [] });
    expect(removeQuickFilter(f, { kind: "query", value: "login" }).query).toBe("");
    expect(removeQuickFilter(f, { kind: "mine", value: "mine" }).mine).toBe(false);
    const all = activeQuickFilters(f).reduce(removeQuickFilter, f);
    expect(isFiltering(all)).toBe(false);
  });

  it("toggles values in and out", () => {
    expect(toggleValue(["a"], "b")).toEqual(["a", "b"]);
    expect(toggleValue(["a", "b"], "a")).toEqual(["b"]);
  });

  it("drops repos that are gone", () => {
    const pruned = pruneRepos(f, new Set(["gh\u0000me/docs"]));
    expect(pruned.repos).toEqual([]);
    expect(pruneRepos(f, new Set(["nas\u0000team/app"]))).toBe(f);
  });
});

describe("stored quick filter (#1393)", () => {
  let store: Map<string, string>;
  beforeEach(() => {
    store = new Map();
    vi.stubGlobal("window", {
      localStorage: {
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, value: string) => store.set(key, value),
      },
    });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("keeps search and quick filters for the next mount of the view", () => {
    const filter: QuickFilter = {
      ...EMPTY_QUICK_FILTER,
      query: "Kamera",
      statuses: ["blocked"],
      signals: ["failing"],
      repos: ["nas\u0000team/app"],
      mine: true,
    };
    saveQuickFilter(filter);
    expect(loadQuickFilter()).toEqual(filter);
  });

  it("starts empty without a stored filter or with broken storage", () => {
    expect(loadQuickFilter()).toEqual(EMPTY_QUICK_FILTER);
    store.set(QUICK_FILTER_KEY, "{not json");
    expect(loadQuickFilter()).toEqual(EMPTY_QUICK_FILTER);
    vi.stubGlobal("window", {});
    expect(loadQuickFilter()).toEqual(EMPTY_QUICK_FILTER);
    expect(() => {
      saveQuickFilter(EMPTY_QUICK_FILTER);
    }).not.toThrow();
  });

  it("drops unknown values from a stored filter", () => {
    const raw = JSON.stringify({
      query: 3,
      repos: ["a", 1],
      statuses: ["blocked", "gone"],
      signals: ["stale", "nope"],
      mine: "yes",
    });
    expect(parseQuickFilter(raw)).toEqual({
      query: "",
      repos: ["a"],
      statuses: ["blocked"],
      signals: ["stale"],
      mine: false,
    });
    expect(parseQuickFilter("[]")).toEqual(EMPTY_QUICK_FILTER);
  });
});
