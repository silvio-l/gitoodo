// The Sessions page scrolls to its last tile (#1390). An inline-size container (size containment)
// around the live tiles left WebKit's scroll range of the panel short of the page: with 24
// sessions at 900 x 700 the wheel stopped with the last tile below the panel and a tile focused by
// the arrow keys stayed out of view. No element between the panel and the tiles may be one.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

function css(path: string): string {
  return readFileSync(fileURLToPath(new URL(path, import.meta.url)), "utf8").replace(
    /\/\*[\s\S]*?\*\//g,
    "",
  );
}

const SHEETS = [
  "RepoSessions.css",
  "../dashboard/WorkerDashboard.css",
  "../dashboard/BoardPages.css",
  "../dashboard/DashboardView.css",
  "../dashboard/OrchestratorView.css",
];

/** Elements from the panel's content down to a tile, on the board and on the repository page. */
const ANCESTORS = [
  ".dashboard-view",
  ".board-page",
  ".repo-sessions",
  ".repo-sessions__sessions",
  ".wdash",
  ".wdash__grid",
  ".wtile",
];

/** Declarations of every rule whose selector list names one of `classes` on its own. */
function declarations(sheet: string, classes: readonly string[]): string[] {
  const found: string[] = [];
  for (const match of sheet.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = (match[1] ?? "").split(",").map((part) => part.trim());
    if (selectors.some((selector) => classes.includes(selector))) {
      found.push(`${selectors.join(", ")} { ${(match[2] ?? "").trim()} }`);
    }
  }
  return found;
}

describe("sessions page scroll range (#1390)", () => {
  it("has no size container between the panel and the tiles", () => {
    const rules = SHEETS.flatMap((sheet) => declarations(css(sheet), ANCESTORS));
    expect(rules.length).toBeGreaterThan(0);
    const containers = rules.filter((rule) =>
      /container-type:\s*(inline-size|size)|container:[^;]*\/\s*(inline-size|size)|(^|[\s;{])contain:[^;]*(size|strict|content)/.test(
        rule,
      ),
    );
    expect(containers).toEqual([]);
  });
});
