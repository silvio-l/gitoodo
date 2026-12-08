import { describe, expect, it } from "vitest";
import type { Settings } from "../../core/types";
import {
  DEFAULT_SIDEBAR_PREFS,
  placeFavorite,
  renameInSidebarPrefs,
  putFavorite,
  showAgain,
  sidebarPrefsFromSettings,
  sidebarPrefsOf,
  startExpanded,
  toggleFavorite,
  toggleHidden,
  withSidebarPrefs,
} from "./sidebarPrefs";

const PREFS = {
  favorites: ["a/me/one", "a/me/two", "b/org/three"],
  hidden: ["a/me/four"],
  startup: "remember" as const,
  expanded: ["g1", "repo:a/me/one"],
};

describe("sidebar prefs (#758)", () => {
  it("reads back what it wrote and drops what it does not know", () => {
    expect(sidebarPrefsOf(JSON.parse(JSON.stringify(PREFS)))).toEqual(PREFS);
    expect(sidebarPrefsOf(null)).toEqual(DEFAULT_SIDEBAR_PREFS);
    expect(sidebarPrefsOf(["a"])).toEqual(DEFAULT_SIDEBAR_PREFS);
    expect(
      sidebarPrefsOf({ favorites: ["x", "x", 3, ""], startup: "open", expanded: "g1" }),
    ).toEqual({ ...DEFAULT_SIDEBAR_PREFS, favorites: ["x"] });
  });

  it("lives in the settings' list prefs and leaves the other slots alone", () => {
    const settings = { list_prefs: { questions: { sort: "age" } } } as unknown as Settings;
    expect(sidebarPrefsFromSettings(settings)).toBeNull();
    const next = withSidebarPrefs(settings, PREFS);
    expect(next.list_prefs).toEqual({ questions: { sort: "age" }, sidebar: PREFS });
    expect(sidebarPrefsFromSettings(next)).toEqual(PREFS);
  });

  it("starts fully folded unless the last state is to be remembered", () => {
    expect([...startExpanded(PREFS)]).toEqual(["g1", "repo:a/me/one"]);
    expect(startExpanded({ ...PREFS, startup: "collapsed" }).size).toBe(0);
  });

  it("toggles favourites (new ones at the end) and hidden repos", () => {
    expect(toggleFavorite(PREFS, "a/me/two").favorites).toEqual(["a/me/one", "b/org/three"]);
    expect(toggleFavorite(PREFS, "c/x/y").favorites.at(-1)).toBe("c/x/y");
    expect(toggleHidden(PREFS, "a/me/four").hidden).toEqual([]);
    expect(toggleHidden(PREFS, "a/me/one").hidden).toEqual(["a/me/four", "a/me/one"]);
  });

  it("moves a favourite before or after another", () => {
    expect(placeFavorite(PREFS, "b/org/three", "a/me/one", false).favorites).toEqual([
      "b/org/three",
      "a/me/one",
      "a/me/two",
    ]);
    expect(placeFavorite(PREFS, "a/me/one", "a/me/two", true).favorites).toEqual([
      "a/me/two",
      "a/me/one",
      "b/org/three",
    ]);
    expect(placeFavorite(PREFS, "c/x/y", "a/me/one", true)).toBe(PREFS);
    expect(placeFavorite(PREFS, "a/me/one", "c/x/y", true)).toBe(PREFS);
  });
});

describe("putFavorite (dragging into the favourites)", () => {
  it("adds a new favourite next to the target, or at the end", () => {
    expect(putFavorite(PREFS, "a/me/four", "a/me/two", false).favorites).toEqual([
      "a/me/one",
      "a/me/four",
      "a/me/two",
      "b/org/three",
    ]);
    expect(putFavorite(PREFS, "a/me/four", null, true).favorites).toEqual([
      ...PREFS.favorites,
      "a/me/four",
    ]);
  });

  it("moves an existing favourite and keeps every key once", () => {
    expect(putFavorite(PREFS, "b/org/three", "a/me/one", false).favorites).toEqual([
      "b/org/three",
      "a/me/one",
      "a/me/two",
    ]);
    expect(putFavorite(PREFS, "a/me/one", "a/me/one", true)).toBe(PREFS);
  });
});

describe("showAgain (#1356)", () => {
  it("takes a hidden repo back into the list", () => {
    const hidden = toggleHidden(PREFS, "a/me/one");
    expect(showAgain(hidden, "a/me/one").hidden).toEqual(PREFS.hidden);
  });

  it("leaves a repo that is shown already as it is", () => {
    expect(showAgain(PREFS, "a/me/one")).toBe(PREFS);
  });
});

describe("renameInSidebarPrefs (#2524)", () => {
  it("moves favourite and hidden to the new key once", () => {
    const prefs = {
      ...DEFAULT_SIDEBAR_PREFS,
      favorites: ["a/o/x", "a/o/old", "a/o/new"],
      hidden: ["a/o/old"],
    };
    const next = renameInSidebarPrefs(prefs, "a/o/old", "a/o/new");
    expect(next.favorites).toEqual(["a/o/x", "a/o/new"]);
    expect(next.hidden).toEqual(["a/o/new"]);
    expect(renameInSidebarPrefs(next, "a/o/old", "a/o/new")).toBe(next);
  });
});
