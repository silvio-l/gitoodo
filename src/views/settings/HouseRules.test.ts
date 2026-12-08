import { describe, expect, it } from "vitest";
import type { HouseRulesView } from "../../core/api";
import { demoParseHouseRules } from "../../platform/demo/houseRules";
import { canPropose, startText } from "./HouseRules";

const rules = demoParseHouseRules("");

function view(found: string | null): HouseRulesView {
  return {
    branch: "main",
    found:
      found === null
        ? null
        : { branch: "main", path: ".gitoodo/pr-care.md", text: found, sha: "s" },
    rules,
    checks: ["ci / test"],
    suggestion: "# PR care\n## Checks that count\n- ci / test\n",
  };
}

describe("house rules (#2137)", () => {
  it("start from the rules in force, else from the suggestion", () => {
    expect(startText(view(null))).toContain("- ci / test");
    expect(startText(view("# PR care\n## Flaky checks\n- e2e\n"))).toContain("- e2e");
  });

  it("propose only what is new and not empty", () => {
    expect(canPropose(view(null), "# PR care")).toBe(true);
    expect(canPropose(view(null), "  ")).toBe(false);
    expect(canPropose(view("a\n"), "a")).toBe(false);
    expect(canPropose(view("a\n"), "b")).toBe(true);
  });

  it("the demo preview reads what the core reads", () => {
    const read = demoParseHouseRules(
      "# PR care\n## Checks that count\n- `ci / test`\n## Flaky checks\n- e2e / *\n" +
        "## Generated files\n- `package-lock.json`: `npm install`\n" +
        "## Human review comments\nleave to author\n## Base branch updates\nnever\n## Release\nTag on main.\n",
    );
    expect(read.counted).toEqual(["ci / test"]);
    expect(read.flaky).toEqual(["e2e / *"]);
    expect(read.generated).toEqual([{ path: "package-lock.json", command: "npm install" }]);
    expect(read.comments).toBe("leave_to_author");
    expect(read.base_update).toBe("never");
    expect(read.notes).toContain("Tag on main.");
  });
});
