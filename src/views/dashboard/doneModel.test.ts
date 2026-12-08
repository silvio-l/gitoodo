import { describe, expect, it } from "vitest";
import type { DoneIssue, DoneList, IssueModel, Readiness, RepoModel } from "../../core/types";
import {
  activeQuick,
  buildBoard,
  doneSearched,
  doneWants,
  emptyBoardFilters,
  groupNode,
  nodeOpen,
  quickFilters,
  type BoardFilters,
} from "./boardModel";
import {
  closedOn,
  DONE_TTL_MS,
  doneFailed,
  doneItems,
  doneLoaded,
  doneLoading,
  doneRetried,
  doneSatisfied,
  weekStartOf,
  type DoneState,
  type DoneWant,
} from "./doneModel";

const NOW = Date.parse("2026-11-20T12:00:00Z");
const DAY = 86_400_000;

const open = (number: number, title: string, readiness: Readiness = "ready"): IssueModel => ({
  number,
  title,
  html_url: `https://f.test/${String(number)}`,
  labels: [],
  readiness,
  dependencies: [],
  cycle: false,
  score: 0,
});

const done = (number: number, title: string, daysAgo: number | null, extra = {}): DoneIssue => ({
  number,
  title,
  html_url: `https://f.test/${String(number)}`,
  labels: ["kind/bug"],
  closed_at: daysAgo === null ? null : new Date(NOW - daysAgo * DAY).toISOString(),
  ...extra,
});

const list = (items: DoneIssue[], more = false, pages = 1): DoneList => ({
  items,
  pages,
  more,
  stale: false,
});

const ready = (l: DoneList, since: number | null = null): DoneState =>
  doneLoaded(undefined, l, since, NOW);

const repo = (full: string, issues: IssueModel[]): RepoModel => ({
  account_id: "a",
  full_name: full,
  state: "active",
  issues,
});

const app = repo("me/app", [open(1, "Open work"), open(5, "Reopened one")]);
const site = repo("me/site", [open(9, "Site work")]);
const filters = (f: Partial<BoardFilters>): BoardFilters => ({ ...emptyBoardFilters, ...f });
const want = (pages = 1, since: number | null = null): DoneWant => ({
  key: "a/me/app",
  account: "a",
  repo: "me/app",
  pages,
  since,
});

describe("done lists (#1458)", () => {
  it("drops issues the read model lists as open again (reopened) and keeps the core's order", () => {
    const state = ready(
      list([done(5, "Reopened one", 0.5), done(4, "Fixed", 1), done(3, "Old", 9)]),
    );
    expect(doneItems(state, new Set([1, 5])).map((i) => i.number)).toEqual([4, 3]);
    expect(doneItems(undefined, new Set())).toEqual([]);
  });

  it("keeps with `since` only what was closed since then, never an undated one", () => {
    const state = ready(list([done(4, "Fixed", 1), done(3, "Old", 9), done(2, "Undated", null)]));
    expect(doneItems(state, new Set(), NOW - 3 * DAY).map((i) => i.number)).toEqual([4]);
  });

  it("asks again only for missing pages, an older `since`, after the TTL or a retry", () => {
    const one = ready(list([done(4, "Fixed", 1)], true));
    expect(doneSatisfied(undefined, want(), NOW)).toBe(false);
    expect(doneSatisfied(one, want(), NOW)).toBe(true);
    expect(doneSatisfied(one, want(2), NOW)).toBe(false);
    expect(doneSatisfied(one, want(1, NOW - DAY), NOW)).toBe(false);
    expect(doneSatisfied(ready(list([], true), NOW - 2 * DAY), want(1, NOW - DAY), NOW)).toBe(true);
    expect(doneSatisfied(one, want(), NOW + DONE_TTL_MS)).toBe(false);
    // The forge has no more: every want is answered, also an empty repo.
    expect(doneSatisfied(ready(list([])), want(5, 0), NOW)).toBe(true);
    // A failure waits for "Try again" instead of asking in a loop; the last answer stays.
    const failed = doneFailed(one, new Error("offline"));
    expect(doneSatisfied(failed, want(2), NOW)).toBe(true);
    expect(failed.list).toBe(one.list);
    expect(doneSatisfied(doneRetried(failed), want(2), NOW)).toBe(false);
    expect(doneLoading(failed)).toMatchObject({ loading: true, error: null, list: one.list });
  });

  it("remembers the earliest week read until a fresh read starts over", () => {
    const first = doneLoaded(undefined, list([]), NOW - DAY, NOW);
    const wider = doneLoaded(first, list([]), NOW - 3 * DAY, NOW + 1);
    expect(wider.since).toBe(NOW - 3 * DAY);
    expect(doneLoaded(wider, list([]), null, NOW + 2).since).toBe(NOW - 3 * DAY);
    expect(doneLoaded(wider, list([]), null, NOW + DONE_TTL_MS + 2).since).toBeNull();
  });

  it("takes the week start from the activity's days and dates rows within the year", () => {
    const days = Array.from({ length: 10 }, (_, i) => new Date(NOW - (9 - i) * DAY));
    expect(weekStartOf(days)).toBe(days[7]?.getTime());
    expect(weekStartOf([])).toBeNull();
    expect(closedOn(done(1, "x", 1), NOW)?.thisYear).toBe(true);
    expect(closedOn(done(1, "x", 400), NOW)?.thisYear).toBe(false);
    expect(closedOn(done(1, "x", null), NOW)).toBeNull();
  });
});

describe("the board's Done group (#1458)", () => {
  const lists = new Map([
    [
      "a/me/app",
      ready(
        list([
          done(5, "Reopened one", 0.5),
          done(4, "Fixed login", 1, { reason: "completed", pull: { number: 8, html_url: "p" } }),
          done(3, "Export as CSV", 9, { reason: "not_planned" }),
        ]),
      ),
    ],
  ]);
  const input = { lists, weekStart: NOW - 2 * DAY };

  it("closes every Done group by default and opens them for a done search", () => {
    const id = groupNode("a/me/app", "done");
    expect(nodeOpen(id, new Set())).toBe(false);
    expect(nodeOpen(id, new Set([id]))).toBe(true);
    expect(nodeOpen(id, new Set(), true)).toBe(true);
    expect(nodeOpen(groupNode("a/me/app", "ready"), new Set(), true)).toBe(true);
  });

  it("ends each repo with its Done group, known or not, without counting it", () => {
    const board = buildBoard([app, site], emptyBoardFilters, undefined, undefined, input);
    const [first, second] = board.repos;
    expect(first?.done?.items.map((i) => i.number)).toEqual([4, 3]);
    expect(first?.shown).toBe(2);
    // Not read yet: the group shows, its content waits for the first open.
    expect(second?.done).toMatchObject({ items: [], state: undefined });
  });

  it("leaves done issues out of a search unless asked, and out of open-only filters", () => {
    const search = buildBoard([app, site], filters({ search: "csv" }), undefined, undefined, input);
    expect(search.empty).toBe(true);
    const withDone = buildBoard(
      [app, site],
      filters({ search: "csv", done: true }),
      undefined,
      undefined,
      input,
    );
    expect(withDone.repos.map((r) => r.key)).toEqual(["a/me/app"]);
    expect(withDone.repos[0]?.done?.items.map((i) => i.number)).toEqual([3]);
    expect(withDone.repos[0]?.shown).toBe(1);
    expect(withDone.shown).toBe(1);
    // Readiness concerns open issues only.
    const states = buildBoard(
      [app],
      filters({ states: ["ready"], done: true }),
      undefined,
      undefined,
      input,
    );
    expect(states.repos[0]?.done).toBeNull();
    expect(doneSearched(filters({ search: "csv", done: true }))).toBe(true);
    expect(doneSearched(filters({ search: "csv" }))).toBe(false);
    expect(doneSearched(filters({ done: true }))).toBe(false);
  });

  it("the Done quick filter shows only this week's done issues", () => {
    const week = quickFilters(emptyBoardFilters, "done");
    expect(activeQuick(week)).toBe("done");
    const board = buildBoard([app, site], week, undefined, undefined, input);
    expect(board.repos.map((r) => r.key)).toEqual(["a/me/app"]);
    expect(board.repos[0]?.groups).toEqual([]);
    expect(board.repos[0]?.done?.items.map((i) => i.number)).toEqual([4]);
    // "n of total" counts the done issues read, so the shown never exceed the total.
    expect(board.shown).toBe(1);
    expect(board.total).toBe(4);
    expect(board.repos[0]?.done?.more).toBe(false);
    // Another quick filter keeps "include done" but leaves the week.
    expect(quickFilters({ ...week, done: true }, "next")).toMatchObject({
      done: true,
      doneWeek: false,
    });
  });

  it("asks for open groups only, and for every repo in scope while a filter looks for done", () => {
    const none = () => false;
    const all = () => true;
    const pages = new Map([["a/me/site", 3]]);
    expect(doneWants([app, site], emptyBoardFilters, none, pages, null)).toEqual([]);
    expect(doneWants([app, site], emptyBoardFilters, all, pages, null)).toEqual([
      { key: "a/me/app", account: "a", repo: "me/app", pages: 1, since: null },
      { key: "a/me/site", account: "a", repo: "me/site", pages: 3, since: null },
    ]);
    // A search without "include done" reads nothing, even with the group open.
    expect(doneWants([app], filters({ search: "x" }), all, pages, null)).toEqual([]);
    expect(
      doneWants(
        [app, site],
        filters({ search: "x", done: true, repos: ["a/me/app"] }),
        none,
        pages,
        null,
      ),
    ).toHaveLength(1);
    // The quick filter waits for the week, then reads back to it.
    const week = quickFilters(emptyBoardFilters, "done");
    expect(doneWants([app], week, none, pages, null)).toEqual([]);
    expect(doneWants([app], week, none, pages, NOW - DAY)[0]?.since).toBe(NOW - DAY);
  });
});
