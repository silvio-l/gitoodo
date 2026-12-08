import { describe, expect, it } from "vitest";
import { scrollKey, scrollTarget } from "./panelScroll";

describe("scrollKey", () => {
  it("tells repository pages apart by their repository", () => {
    expect(scrollKey("repo", "gh/a/b")).not.toBe(scrollKey("repo", "gh/a/c"));
    expect(scrollKey("repos", "gh/a/b")).toBe(scrollKey("repos", null));
  });
});

describe("scrollTarget (#1108)", () => {
  const list = { view: "repos", trail: [] } as const;
  const repo = { view: "repo", trail: ["repos"] } as const;

  it("opens a pushed page at its top", () => {
    expect(scrollTarget(list, repo, 350)).toBe(0);
    expect(scrollTarget({ view: "home", trail: [] }, list, 120)).toBe(0);
  });

  it("returns to where the list was left on Back", () => {
    expect(scrollTarget(repo, list, 350)).toBe(350);
    expect(scrollTarget(repo, list, undefined)).toBe(0);
  });

  it("returns to the tab's position when the last page closes", () => {
    expect(scrollTarget(list, { view: "home", trail: [] }, 80)).toBe(80);
  });

  it("starts a page reached by cutting the trail back at its top unless it was the last", () => {
    const settings = { view: "repoSettings", trail: ["repos", "repo"] } as const;
    expect(scrollTarget(settings, repo, 40)).toBe(40);
    expect(scrollTarget(settings, list, 40)).toBe(0);
  });

  it("leaves a switch between tabs alone", () => {
    expect(scrollTarget({ view: "home", trail: [] }, { view: "dashboard", trail: [] }, 5)).toBe(
      null,
    );
  });
});
