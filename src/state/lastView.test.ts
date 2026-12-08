import { describe, expect, it } from "vitest";
import { legacyBoardPage, parseSavedView, restoreView, savedViewOf } from "./lastView";
import { INITIAL, initialState, reduce } from "./router";

const KEY = "fj/acme/atlas";

describe("last view (#881)", () => {
  it("keeps the page of All repositories, whatever tab shows", () => {
    const state = reduce(INITIAL, { type: "board", page: "work" });
    expect(savedViewOf(state)).toEqual({ page: "work", repo: null });
    const questions = reduce(state, { type: "tab", tab: "questions" });
    expect(savedViewOf(questions)).toEqual({ page: "work", repo: null });
  });

  it("keeps a repository view, also under a question opened from it", () => {
    const repo = reduce(INITIAL, { type: "repo", key: KEY });
    expect(savedViewOf(repo).repo).toBe(KEY);
    const detail = reduce(repo, {
      type: "detail",
      item: { account: "fj", repo: "acme/atlas", number: 4 },
    });
    expect(savedViewOf(detail).repo).toBe(KEY);
    // Back on the start page, the repository is no longer the place.
    expect(savedViewOf(reduce(repo, { type: "back" })).repo).toBeNull();
  });

  it("does not reopen settings or a question: their place underneath is kept", () => {
    const settings = reduce(INITIAL, { type: "settings", account: null, page: null });
    expect(savedViewOf(settings)).toEqual({ page: "sessions", repo: null });
  });

  it("opens on the start page, with the repository on top if the user was in one", () => {
    // A tab of earlier is not reopened: the start page is where every start begins.
    const tab = restoreView(INITIAL, { page: "release", repo: null });
    expect(tab).toMatchObject({ view: "home", tab: "home", repo: null, trail: [] });
    // "All repositories" keeps the subpage used last.
    expect(tab.board.page).toBe("release");
    const repo = restoreView(INITIAL, { page: "now", repo: KEY });
    expect(repo).toMatchObject({ view: "repo", tab: "home", repo: KEY, trail: [] });
    // Back from it leads to the start page.
    expect(reduce(repo, { type: "back" })).toMatchObject({ view: "home", repo: null });
    expect(restoreView(INITIAL, null)).toBe(INITIAL);
  });

  it("opens a cold start on the start page", () => {
    // No window in the test environment: nothing kept, so the start page.
    expect(initialState(null)).toMatchObject({ view: "home", tab: "home" });
  });

  it("leads a page of earlier versions to its new place (#933)", () => {
    // Control held the merge gates, now the "Held merges" quick filter of Issues.
    expect(parseSavedView('{"tab":"dashboard","page":"control","repo":null}')).toEqual({
      page: "work",
      repo: null,
    });
    // The forge log of Activity is on the status page; the default page takes its place.
    expect(parseSavedView('{"tab":"dashboard","page":"activity","repo":null}')?.page).toBe(
      "sessions",
    );
    // The statistics ("Overview") are the start page now: the board opens on its default.
    const overview = parseSavedView('{"tab":"dashboard","page":"overview","repo":null}');
    expect(overview).toEqual({ page: "sessions", repo: null });
    expect(restoreView(INITIAL, overview)).toMatchObject({ view: "home", tab: "home" });
    expect(legacyBoardPage("overview")).toBe("sessions");
    expect(legacyBoardPage("release")).toBe("release");
    expect(legacyBoardPage("distribution")).toBe("distribution");
    expect(legacyBoardPage("toString")).toBe("sessions");
    expect(legacyBoardPage(7)).toBe("sessions");
  });

  it("reads only what it can trust", () => {
    expect(parseSavedView(null)).toBeNull();
    expect(parseSavedView("{")).toBeNull();
    expect(parseSavedView('"dashboard"')).toBeNull();
    expect(parseSavedView("[]")).toBeNull();
    // A tab of earlier versions (the former overview tab too) no longer decides the start.
    expect(parseSavedView('{"tab":"overview","page":"now","repo":null}')).toEqual({
      page: "now",
      repo: null,
    });
    expect(parseSavedView('{"tab":"questions","page":"workers","repo":""}')).toEqual({
      page: "sessions",
      repo: null,
    });
    expect(parseSavedView(JSON.stringify({ tab: "dashboard", page: "now", repo: KEY }))).toEqual({
      page: "now",
      repo: KEY,
    });
  });
});
