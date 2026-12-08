// Pane dividers stay visible in Windows high contrast (#1162): forced colours would paint the
// hairline in Canvas and drop the focus shadow, so the splitter draws itself in system colours.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../..", import.meta.url));
const css = readFileSync(join(root, "src/ui/PaneSplitter.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);

function forced(): string {
  const at = css.indexOf("@media (forced-colors: active)");
  expect(at).toBeGreaterThan(-1);
  let depth = 0;
  for (let i = css.indexOf("{", at); i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return css.slice(at, i);
  }
  return css.slice(at);
}

describe("pane splitter in forced colours (#1162)", () => {
  const block = forced();

  it("keeps the hairline out of the forced Canvas background", () => {
    expect(block).toMatch(/\.pane-splitter::before\s*\{[^}]*forced-color-adjust:\s*none/);
  });

  it("draws the line in CanvasText and hover, drag and focus in Highlight", () => {
    expect(block).toMatch(/\.pane-splitter\s*\{[^}]*--pane-splitter-line:\s*CanvasText/);
    expect(block).toMatch(
      /\.pane-splitter:focus-visible\s*\{[^}]*--pane-splitter-line:\s*Highlight/,
    );
  });

  it("widens the focused line instead of relying on a shadow", () => {
    expect(block).toMatch(/\.pane-splitter:focus-visible::before\s*\{[^}]*width:\s*3px/);
  });
});
