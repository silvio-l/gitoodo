import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

describe("sort select in the narrowest sidebar (#1357)", () => {
  it("shrinks with an ellipsis instead of running under the divider", () => {
    const css = readFileSync(new URL("./RepoSidebar.css", import.meta.url), "utf8");
    const rule = /\.repo-sidebar__select \{[^}]*\}/.exec(css)?.[0] ?? "";
    expect(rule).toContain("max-width: 100%");
    expect(rule).toContain("min-width: 0");
    expect(rule).toContain("text-overflow: ellipsis");
  });
});
