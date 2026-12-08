// The release view's filter row stays one line: the fit that moves filters into "Filter (n)", the
// repo filter's button text, and the stylesheet that must never let the row wrap.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import {
  COLLAPSE_ORDER,
  collapsedCount,
  collapsedFilters,
  groupWidth,
  repoButtonText,
  resetFocusTarget,
  SHOWN_ORDER,
  type ToolbarSpace,
} from "./releaseToolbar";

/** Widths measured in the German demo (px): repo, state, release, priority, type, sort. */
const DE: ToolbarSpace = {
  space: 0,
  widths: { repo: 98, state: 117, release: 114, priority: 123, type: 97, sort: 183 },
  more: 65,
  reset: 0,
  gap: 8,
};

const at = (space: number, patch: Partial<ToolbarSpace> = {}): ToolbarSpace => ({
  ...DE,
  ...patch,
  space,
});

describe("release filter row on one line", () => {
  it("shows every filter when they fit", () => {
    const all = groupWidth(DE, 0);
    expect(all).toBe(98 + 117 + 114 + 123 + 97 + 183 + 5 * 8);
    expect(collapsedCount(at(all))).toBe(0);
    expect(collapsedCount(at(2000))).toBe(0);
  });

  it("moves the least important filters into Filter (n) first", () => {
    const all = groupWidth(DE, 0);
    expect(collapsedCount(at(all - 1))).toBe(1);
    expect(collapsedFilters(1)).toEqual(["type"]);
    expect(collapsedFilters(3)).toEqual(["release", "priority", "type"]);
    // The repo filter comes last in the list, below the selects.
    expect(collapsedFilters(5)).toEqual(["state", "release", "priority", "type", "repo"]);
  });

  it("counts the overflow button, not the reset link, once something is in it", () => {
    const reset = at(0, { reset: 120 });
    expect(groupWidth(reset, 0)).toBe(groupWidth(DE, 0) + 8 + 120);
    expect(groupWidth(reset, 1)).toBe(98 + 117 + 114 + 123 + 183 + 65 + 5 * 8);
  });

  it("keeps only Filter (n) at the narrowest", () => {
    expect(collapsedCount(at(64))).toBe(COLLAPSE_ORDER.length);
    expect(collapsedCount(at(65))).toBe(COLLAPSE_ORDER.length);
    expect(groupWidth(DE, COLLAPSE_ORDER.length)).toBe(65);
  });

  it("never asks for more room than it has, at any width", () => {
    for (let space = 0; space <= 1200; space += 7) {
      const n = collapsedCount(at(space));
      if (n < COLLAPSE_ORDER.length) expect(groupWidth(DE, n)).toBeLessThanOrEqual(space);
      if (n > 0) expect(groupWidth(DE, n - 1)).toBeGreaterThan(space);
    }
  });

  it("lists every filter once in each order", () => {
    expect([...SHOWN_ORDER].sort()).toEqual([...COLLAPSE_ORDER].sort());
    expect(collapsedFilters(COLLAPSE_ORDER.length).length).toBe(COLLAPSE_ORDER.length);
  });

  it("names the repo filter by what it leaves", () => {
    const texts = { all: "All repos", count: (n: number) => `${String(n)} repos` };
    const label = (key: string) => (key === "forgejo/team/app" ? "team/app" : undefined);
    expect(repoButtonText([], label, texts)).toBe("All repos");
    expect(repoButtonText(["forgejo/team/app"], label, texts)).toBe("team/app");
    expect(repoButtonText(["gone/old"], label, texts)).toBe("gone/old");
    expect(repoButtonText(["forgejo/team/app", "gone/old"], label, texts)).toBe("2 repos");
  });
});

describe("focus after Reset filters in Filter (n)", () => {
  const all = { panel: "first control", more: "Filter", filter: "repo", search: "search" };

  it("stays in the popover while it is open", () => {
    expect(resetFocusTarget(all)).toBe("first control");
  });

  it("goes to the Filter button when the popover closed", () => {
    expect(resetFocusTarget({ ...all, panel: null })).toBe("Filter");
  });

  it("goes to the first filter when every filter fits again and the button is gone", () => {
    expect(resetFocusTarget({ ...all, panel: null, more: null })).toBe("repo");
  });

  it("falls back to the search, never to nothing while the row is there", () => {
    expect(resetFocusTarget({ panel: null, more: null, filter: null, search: "search" })).toBe(
      "search",
    );
    expect(resetFocusTarget({ panel: null, more: null, filter: null, search: null })).toBeNull();
  });
});

describe("release filter row stylesheet", () => {
  const css = readFileSync(fileURLToPath(new URL("./ReleaseView.css", import.meta.url)), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\s+/g, " ");
  const rule = (selector: string): string => {
    const start = css.indexOf(`${selector} {`);
    expect(start, selector).toBeGreaterThanOrEqual(0);
    return css.slice(start, css.indexOf("}", start));
  };

  it("never wraps the row or the filters", () => {
    expect(rule(".release-batch__search-row")).toContain("flex-wrap: nowrap");
    expect(rule(".release-batch__filters")).toContain("flex-wrap: nowrap");
    expect(rule(".release-batch__filters")).toContain("flex: none");
  });

  it("lets the search take the rest, from a minimum the fit reads", () => {
    const search = rule(".release-batch__search");
    expect(search).toContain("flex: 1 1 0");
    expect(search).toMatch(/min-width: \d/);
  });

  it("never shrinks a filter below its text", () => {
    expect(rule(".input.release-batch__select")).toContain("flex: none");
    expect(rule(".release-batch__pop")).toContain("flex: none");
  });
});
