import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// #1327: the no-match note of the Repos filter sits in a live region that stays mounted.
describe("Repos filter no-match note", () => {
  it("is wrapped in an always-present role=status region", () => {
    const src = readFileSync(new URL("./RepoStates.tsx", import.meta.url), "utf8");
    const at = src.indexOf("-match-status");
    expect(at).toBeGreaterThan(0);
    expect(src.slice(src.lastIndexOf("<div", at), at)).toContain('role="status"');
    expect(src.slice(at, at + 400)).toContain("-no-match");
  });
});
