import { describe, expect, it } from "vitest";
import { addFolder, estimate, homeNotice, plan, sizeKey, tight } from "./copiesModel";

const repos = [
  { account: "a", repo: "acme/app" },
  { account: "a", repo: "acme/api" },
  { account: "b", repo: "acme/app" },
];

describe("working copies (#755)", () => {
  it("splits the picked repos into found checkouts and clones, in the order picked", () => {
    const found = [
      { account: "b", repo: "acme/app", path: "~/code/app" },
      { account: "a", repo: "acme/app", path: "~/Developer/app" },
    ];
    const split = plan(repos, found);
    expect(split.found.map((f) => f.path)).toEqual(["~/Developer/app", "~/code/app"]);
    expect(split.toClone).toEqual([{ account: "a", repo: "acme/api" }]);
  });

  it("estimates the clones from the forge sizes and counts repos without one apart", () => {
    const sizes = new Map([
      [sizeKey("a", "acme/app"), 2048],
      [sizeKey("a", "acme/api"), null],
    ]);
    expect(estimate(repos, sizes)).toEqual({ bytes: 2048 * 1024, unknown: 2 });
    expect(estimate([], sizes)).toEqual({ bytes: 0, unknown: 0 });
  });

  it("warns when the clones would nearly fill the drive", () => {
    expect(tight(95, 100)).toBe(true);
    expect(tight(50, 100)).toBe(false);
    expect(tight(50, null)).toBe(false);
    expect(tight(0, 0)).toBe(false);
  });

  it("adds a folder once, without a trailing separator", () => {
    expect(addFolder(["~/code"], "~/code/")).toEqual(["~/code"]);
    expect(addFolder(["~/code"], "C:\\Users\\me\\src\\")).toEqual(["~/code", "C:\\Users\\me\\src"]);
    expect(addFolder([], "  ")).toEqual([]);
  });
});

describe("the home scan never ends in silence (#1114)", () => {
  const guarded = ["~/Desktop", "~/Documents", "~/Downloads"];
  const ready = (suggestions: number, left: readonly string[], denied: readonly string[] = []) =>
    homeNotice({
      state: "ready",
      result: {
        suggestions: Array.from({ length: suggestions }, (_, i) => ({
          folder: `~/c${i}`,
          repos: 1,
        })),
        guarded: left,
        denied,
      },
      searchingGuarded: null,
    });

  it("says that it searches, and that it failed", () => {
    expect(homeNotice({ state: "loading" }).status).toBe("searching");
    expect(homeNotice({ state: "failed" })).toEqual({ status: "failed", offer: [], denied: [] });
  });

  it("says when nothing was found and offers the folders macOS guards", () => {
    expect(ready(0, guarded)).toEqual({ status: "none", offer: guarded, denied: [] });
    expect(ready(2, guarded)).toEqual({ status: null, offer: guarded, denied: [] });
    // Elsewhere nothing is left out, so nothing is offered.
    expect(ready(0, [])).toEqual({ status: "none", offer: [], denied: [] });
  });

  it("shows the guarded search and then what macOS refused, offering it again", () => {
    expect(
      homeNotice({
        state: "ready",
        result: { suggestions: [], guarded, denied: [] },
        searchingGuarded: guarded,
      }),
    ).toEqual({ status: "searchingGuarded", offer: [], denied: [] });
    expect(ready(1, [], ["~/Desktop"])).toEqual({
      status: null,
      offer: ["~/Desktop"],
      denied: ["~/Desktop"],
    });
    expect(ready(0, [], [])).toEqual({ status: "none", offer: [], denied: [] });
  });
});
