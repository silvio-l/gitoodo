import { describe, expect, it } from "vitest";
import { backTarget, baseView, highlightedTab, INITIAL, initialState, reduce } from "./router";

const ITEM = { account: "fj", repo: "me/app", number: 7 };
const KEY = "fj/me/app";

type Step = Parameters<typeof reduce>[1];
const run = (...steps: readonly Step[]) => steps.reduce(reduce, INITIAL);

describe("router trail (#492)", () => {
  it("starts on the start page", () => {
    expect(INITIAL.view).toBe("home");
    expect(INITIAL.tab).toBe("home");
  });

  it("opens the start page from anywhere, like a tab, and drops trail and repo", () => {
    const deep = run({ type: "repos" }, { type: "repo", key: KEY }, { type: "detail", item: ITEM });
    const home = reduce(deep, { type: "tab", tab: "home" });
    expect(home).toMatchObject({ view: "home", tab: "home", trail: [], repo: null });
    // The board keeps its subpage for the next visit of "All repos".
    const board = run({ type: "board", page: "release" }, { type: "tab", tab: "home" });
    expect(board.board.page).toBe("release");
    expect(reduce(board, { type: "tab", tab: "dashboard" }).board.page).toBe("release");
  });

  it("walks back page by page to the tab it started from", () => {
    const deep = run({ type: "repos" }, { type: "repo", key: KEY }, { type: "detail", item: ITEM });
    expect(deep.view).toBe("detail");
    expect(deep.trail).toEqual(["repos", "repo"]);
    expect(backTarget(deep)).toBe("repo");

    const repo = reduce(deep, { type: "back" });
    expect(repo.view).toBe("repo");
    expect(repo.repo).toBe(KEY);
    const repos = reduce(repo, { type: "back" });
    expect(repos.view).toBe("repos");
    expect(repos.repo).toBeNull();
    const tab = reduce(repos, { type: "back" });
    expect(tab.view).toBe("home");
    expect(tab.trail).toEqual([]);
  });

  it("cuts the trail back when a page opens again, so it never grows", () => {
    const again = run(
      { type: "repo", key: KEY },
      { type: "detail", item: ITEM },
      { type: "repo", key: "fj/me/other" },
      { type: "detail", item: ITEM },
    );
    expect(again.trail).toEqual(["repo"]);
    expect(again.repo).toBe("fj/me/other");
  });

  it("replaces a page opened over itself instead of stacking it", () => {
    const next = run(
      { type: "detail", item: ITEM },
      { type: "detail", item: { ...ITEM, number: 8 } },
    );
    expect(next.trail).toEqual([]);
    expect(reduce(next, { type: "back" }).view).toBe("home");
  });

  it("clears trail and repo selection on a tab switch", () => {
    const tab = run(
      { type: "repo", key: KEY },
      { type: "detail", item: ITEM },
      {
        type: "tab",
        tab: "questions",
      },
    );
    expect(tab).toMatchObject({ view: "questions", tab: "questions", trail: [], repo: null });
    expect(tab.selected).toEqual(ITEM);
  });
});

describe("way back to the overview (#478)", () => {
  it("returns from a repo page to the global overview and drops the repo selection", () => {
    const fromSidebar = run({ type: "repo", key: KEY }, { type: "tab", tab: "dashboard" });
    expect(fromSidebar).toMatchObject({
      view: "dashboard",
      tab: "dashboard",
      trail: [],
      repo: null,
    });

    const deep = run(
      { type: "repos" },
      { type: "repo", key: KEY },
      { type: "detail", item: ITEM },
      { type: "tab", tab: "dashboard" },
    );
    expect(deep).toMatchObject({ view: "dashboard", trail: [], repo: null });
    // The opened question stays highlighted in its list, as on every tab switch.
    expect(deep.selected).toEqual(ITEM);
  });

  it("still walks back page by page on compact and medium", () => {
    const repo = run({ type: "repos" }, { type: "repo", key: KEY });
    const repos = reduce(repo, { type: "back" });
    expect(repos.view).toBe("repos");
    expect(reduce(repos, { type: "back" })).toMatchObject({ view: "home", repo: null });
  });

  it("marks no entry while a repo page is shown, so Overview never stands for one repo", () => {
    const repo = run({ type: "repo", key: KEY });
    expect(highlightedTab(repo, "sidebar")).toBeNull();
    expect(highlightedTab(repo, "rail")).toBeNull();
    expect(highlightedTab(run({ type: "repos" }), "rail")).toBeNull();
    expect(
      highlightedTab(run({ type: "repo", key: KEY }, { type: "detail", item: ITEM }), "sidebar"),
    ).toBeNull();
    expect(highlightedTab(reduce(repo, { type: "tab", tab: "dashboard" }), "sidebar")).toBe(
      "dashboard",
    );
  });

  it("keeps the source tab marked for a question and hides marks where no nav shows", () => {
    const detail = run({ type: "tab", tab: "questions" }, { type: "detail", item: ITEM });
    expect(highlightedTab(detail, "rail")).toBe("questions");
    expect(highlightedTab(detail, "tabs")).toBeNull();
    expect(
      highlightedTab(run({ type: "settings", account: null, page: null }), "sidebar"),
    ).toBeNull();
    // The start page marks itself; the shell shows that on the wordmark, not in the tab list.
    expect(highlightedTab(INITIAL, "tabs")).toBe("home");
    expect(highlightedTab(INITIAL, "sidebar")).toBe("home");
  });
});

describe("detail sheet base (#478)", () => {
  it("keeps the view the question was opened from under the sheet, with its navigation", () => {
    const fromTab = run({ type: "tab", tab: "questions" }, { type: "detail", item: ITEM });
    expect(baseView(fromTab)).toEqual({ view: "questions", tab: "questions", trail: [] });
    // Under the sheet the compact tab row stays and marks the tab the question came from.
    expect(highlightedTab(baseView(fromTab), "tabs")).toBe("questions");

    const fromRepo = run(
      { type: "repos" },
      { type: "repo", key: KEY },
      { type: "detail", item: ITEM },
    );
    expect(baseView(fromRepo)).toEqual({ view: "repo", tab: "home", trail: ["repos"] });
    expect(highlightedTab(baseView(fromRepo), "sidebar")).toBeNull();
  });

  it("switching to another question keeps the same base; closing returns to it", () => {
    const open = run({ type: "tab", tab: "questions" }, { type: "detail", item: ITEM });
    const other = reduce(open, { type: "detail", item: { ...ITEM, number: 8 } });
    expect(other.selected).toEqual({ ...ITEM, number: 8 });
    expect(baseView(other)).toEqual(baseView(open));
    const closed = reduce(other, { type: "back" });
    expect(closed.view).toBe(baseView(other).view);
    expect(closed.selected).toEqual({ ...ITEM, number: 8 });
  });

  it("is the state itself for every view but the detail", () => {
    const settings = run({ type: "settings", account: null, page: null });
    expect(baseView(settings)).toEqual({ view: "settings", tab: "home", trail: [] });
    expect(baseView(INITIAL)).toEqual({ view: "home", tab: "home", trail: [] });
  });
});

describe("start after the onboarding (#569)", () => {
  it("opens the setup assistant above the start page, so Back leads to the start page", () => {
    const start = initialState("setup");
    expect(start).toMatchObject({ view: "settings", settingsPage: "setup", tab: "home" });
    expect(reduce(start, { type: "back" })).toMatchObject({
      view: "home",
      settingsPage: null,
    });
    expect(initialState(null)).toBe(INITIAL);
  });
});

describe("About page", () => {
  const about: Step = { type: "settings", account: null, page: "about" };

  it("opens as a settings page above the current view, so Back returns there", () => {
    const opened = run({ type: "tab", tab: "questions" }, about);
    expect(opened).toMatchObject({ view: "settings", settingsPage: "about", tab: "questions" });
    expect(reduce(opened, { type: "back" })).toMatchObject({
      view: "questions",
      settingsPage: null,
    });
  });

  it("counts every request, so asking again while settings show another page navigates", () => {
    const first = run(about);
    const again = reduce(first, about);
    expect(again.settingsPage).toBe("about");
    expect(again.settingsRequest).toBe(first.settingsRequest + 1);
    expect(again.trail).toEqual(first.trail);
  });
});

describe("board subpages (#729)", () => {
  it("starts on 'Sessions' without history", () => {
    expect(INITIAL.board).toEqual({
      page: "sessions",
      back: [],
      forward: [],
      request: 0,
      filter: null,
    });
  });

  it("opens a subpage from anywhere as a deep link", () => {
    const at = run(
      { type: "repos" },
      { type: "repo", key: KEY },
      { type: "board", page: "release" },
    );
    expect(at.view).toBe("dashboard");
    expect(at.tab).toBe("dashboard");
    expect(at.trail).toEqual([]);
    expect(at.repo).toBeNull();
    expect(at.board.page).toBe("release");
    expect(at.board.back).toEqual(["sessions"]);
  });

  it("walks back and forward like a browser", () => {
    const at = run({ type: "board", page: "work" }, { type: "board", page: "release" });
    const back = reduce(at, { type: "boardHistory", direction: "back" });
    expect(back.board.page).toBe("work");
    expect(back.board.forward).toEqual(["release"]);
    const forward = reduce(back, { type: "boardHistory", direction: "forward" });
    expect(forward.board.page).toBe("release");
    expect(forward.board.back).toEqual(["sessions", "work"]);
    // A new choice cuts the forward steps.
    const fresh = reduce(back, { type: "board", page: "sessions" });
    expect(fresh.board.forward).toEqual([]);
  });

  it("leaves the state alone at either end of the history", () => {
    expect(reduce(INITIAL, { type: "boardHistory", direction: "back" })).toBe(INITIAL);
    expect(reduce(INITIAL, { type: "boardHistory", direction: "forward" })).toBe(INITIAL);
  });

  it("adds no history step for the page already shown, but still asks for focus", () => {
    const again = run({ type: "board", page: "sessions" });
    expect(again.board.back).toEqual([]);
    expect(again.board.request).toBe(1);
  });

  it("remembers at most 20 steps back", () => {
    const steps = Array.from({ length: 30 }, (_, i): Step => ({
      type: "board",
      page: i % 2 === 0 ? "work" : "release",
    }));
    expect(run(...steps).board.back).toHaveLength(20);
  });

  it("keeps the subpage while other tabs are visited", () => {
    const at = run({ type: "board", page: "release" }, { type: "tab", tab: "chat" });
    expect(at.board.page).toBe("release");
    expect(reduce(at, { type: "tab", tab: "dashboard" }).board.page).toBe("release");
  });

  it("carries a Work filter in a deep link as one history step", () => {
    const at = run(
      { type: "tab", tab: "dashboard" },
      { type: "board", page: "work", filter: "failing" },
    );
    expect(at.view).toBe("dashboard");
    expect(at.board.page).toBe("work");
    expect(at.board.filter).toBe("failing");
    expect(at.board.back).toEqual(["sessions"]);
    expect(at.board.request).toBe(1);
  });

  it("carries the held merges for the Issues quick filter (#933)", () => {
    const at = run({ type: "board", page: "work", filter: "held" });
    expect(at.board.filter).toBe("held");
  });

  it("carries readiness states for the 'Stuck' counters", () => {
    const at = run({ type: "board", page: "work", filter: { states: ["blocked"] } });
    expect(at.board.filter).toEqual({ states: ["blocked"] });
  });

  it("drops the filter once the board took it, and a plain link sets none", () => {
    const at = run({ type: "board", page: "work", filter: "failing" });
    const taken = reduce(at, { type: "boardFilterTaken" });
    expect(taken.board.filter).toBeNull();
    expect(taken.board.page).toBe("work");
    expect(reduce(taken, { type: "boardFilterTaken" })).toBe(taken);
    const plain = reduce(at, { type: "board", page: "release" });
    expect(plain.board.filter).toBeNull();
  });

  it("keeps Back and Forward to pages: the filter is no history step", () => {
    const at = run(
      { type: "board", page: "release" },
      { type: "board", page: "work", filter: "failing" },
    );
    const taken = reduce(at, { type: "boardFilterTaken" });
    const back = reduce(taken, { type: "boardHistory", direction: "back" });
    expect(back.board.page).toBe("release");
    expect(back.board.filter).toBeNull();
    const forward = reduce(back, { type: "boardHistory", direction: "forward" });
    expect(forward.board.page).toBe("work");
    expect(forward.board.back).toEqual(["sessions", "release"]);
  });

  it("re-applies the same filter when the link is followed again on the same page", () => {
    const at = run(
      { type: "board", page: "work", filter: "failing" },
      { type: "boardFilterTaken" },
      { type: "board", page: "work", filter: "failing" },
    );
    expect(at.board.filter).toBe("failing");
    expect(at.board.back).toEqual(["sessions"]);
  });
});

describe("opening the shown page again (#947)", () => {
  it("counts every repo and navigation request, also for the page already shown", () => {
    const repo = reduce(INITIAL, { type: "repo", key: "a/o/r" });
    const again = reduce(repo, { type: "repo", key: "a/o/r" });
    expect(again.view).toBe("repo");
    expect(again.repo).toBe("a/o/r");
    expect(again.trail).toEqual(repo.trail);
    expect(again.navRequest).toBe(repo.navRequest + 1);
    const tab = reduce(again, { type: "tab", tab: "questions" });
    expect(reduce(tab, { type: "tab", tab: "questions" }).navRequest).toBe(tab.navRequest + 1);
    expect(reduce(tab, { type: "board", page: "sessions" }).navRequest).toBe(tab.navRequest + 1);
  });

  it("leaves the count alone for pages opened from within a page", () => {
    const repo = reduce(INITIAL, { type: "repo", key: "a/o/r" });
    const settings = reduce(repo, { type: "settings", account: null, page: null });
    expect(settings.navRequest).toBe(repo.navRequest);
    expect(reduce(settings, { type: "back" }).navRequest).toBe(repo.navRequest);
  });
});
