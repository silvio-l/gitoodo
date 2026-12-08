/// <reference types="node" />
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// Chosen states stay visible under forced colours (#1097): forced colours drop backgrounds and
// box-shadows, which carried the selected tab's stroke, the chosen answer's ring and the pressed
// chips' and segments' tint and ink ring. The settings segments are checked in
// src/views/settings/switchContrast.test.ts (#1052).

const SRC = fileURLToPath(new URL("..", import.meta.url));
const read = (path: string) =>
  readFileSync(join(SRC, path), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

// Every forced-colours block of a file, joined.
function forced(css: string): string {
  const blocks: string[] = [];
  let at = css.indexOf("@media (forced-colors: active)");
  expect(at).toBeGreaterThan(-1);
  while (at > -1) {
    let depth = 0;
    let end = css.length;
    for (let i = css.indexOf("{", at); i < css.length; i++) {
      if (css[i] === "{") depth++;
      else if (css[i] === "}" && --depth === 0) {
        end = i;
        break;
      }
    }
    blocks.push(css.slice(at, end));
    at = css.indexOf("@media (forced-colors: active)", end);
  }
  return blocks.join("\n");
}

function rule(css: string, selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThan(-1);
  const open = css.indexOf("{", at);
  return css.slice(open + 1, css.indexOf("}", open));
}

describe("chosen states under forced colours (#1097)", () => {
  it("outlines every pressed toggle in the selection colour", () => {
    const body = rule(forced(read("ui/tokens.css")), '[aria-pressed="true"]:not(:focus-visible)');
    expect(body).toMatch(/outline:\s*2px solid Highlight/);
  });

  it("keeps the selected tab's stroke in the selection colour", () => {
    const body = rule(forced(read("ui/Tabs.css")), ".tabs__tab--selected::after");
    expect(body).toMatch(/background:\s*Highlight/);
    expect(body).toMatch(/forced-color-adjust:\s*none/);
  });

  it("outlines the current row of a list or page nav (#1397)", () => {
    const body = rule(
      forced(read("ui/tokens.css")),
      '[aria-current]:not([aria-current="false"]):not(:focus-visible)',
    );
    expect(body).toMatch(/outline:\s*2px solid Highlight/);
  });

  it("keeps the vertical tab's stroke at full height (#1397)", () => {
    const body = rule(read("ui/Tabs.css"), ".tabs--vertical .tabs__tab--selected::after");
    expect(body).toMatch(/inset-block:/);
    expect(body).not.toMatch(/bottom:\s*auto/);
  });

  it("keeps status bars and activity charts in system colours (#1397)", () => {
    const bar = forced(read("ui/Bar.css"));
    expect(rule(bar, ".bar")).toMatch(/forced-color-adjust:\s*none/);
    expect(rule(bar, ".bar--waiting")).toMatch(/background:\s*Highlight/);
    expect(rule(bar, ".bar--handled")).toMatch(/background:\s*CanvasText/);
    const overview = forced(read("views/overview/OverviewView.css"));
    expect(rule(overview, ".activity__cell")).toMatch(/forced-color-adjust:\s*none/);
    expect(overview).toMatch(
      /\.activity__stack > span\[data-series\][^{]*\{[^}]*forced-color-adjust:\s*none/,
    );
    expect(rule(overview, '[data-series="merged"]')).toMatch(/--series:\s*CanvasText/);
  });

  it("marks the question's answer options as pressed toggles", () => {
    const tsx = readFileSync(join(SRC, "views/detail/DetailView.tsx"), "utf8");
    for (const cls of ["detail-option", "detail-segment"]) {
      const at = tsx.indexOf(`className={\`${cls}\${`);
      expect(at, cls).toBeGreaterThan(-1);
      expect(tsx.slice(at, at + 200)).toMatch(/aria-pressed=\{chosen\}/);
    }
  });
});
