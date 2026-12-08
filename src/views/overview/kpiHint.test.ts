import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(new URL("./OverviewView.css", import.meta.url), "utf8");

/** Every rule whose selector list names `selector` exactly (at the top level or in a query). */
function rulesOf(selector: string): string[] {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\-]/g, "\\$&");
  const pattern = new RegExp(`(?:^|[},]\\s*)${escaped}\\s*(?:,[^{]*)?\\{([^}]*)\\}`, "gm");
  return [...css.matchAll(pattern)].map((m) => m[1] ?? "");
}

describe("the second line of an overview tile (#1060)", () => {
  // The slots tile's line ("+8 on other machines") once ended in an ellipsis without a tooltip;
  // it wraps instead, so its whole text stays readable in every width and language.
  it.each([".kpi__hint", ".kpi__hint--lead", ".kpi__rest", ".kpi__part"])(
    "%s wraps and never cuts its text",
    (selector) => {
      const rules = rulesOf(selector);
      expect(rules.length).toBeGreaterThan(0);
      for (const rule of rules) {
        expect(rule).not.toMatch(/white-space:\s*nowrap/);
        expect(rule).not.toMatch(/text-overflow/);
        expect(rule).not.toMatch(/overflow:\s*(hidden|clip)/);
        expect(rule).not.toMatch(/line-clamp/);
      }
    },
  );

  it("the plain line breaks even inside a word longer than the cell", () => {
    expect(rulesOf(".kpi__hint").join("\n")).toMatch(/overflow-wrap:\s*anywhere/);
  });
});
