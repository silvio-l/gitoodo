// Switches stay visible (#1052): the off track draws the field edge (3:1 on every ground and
// contrast, checked in src/ui/contrast.test.ts) instead of a faint fill, and forced colours give
// track, knob, on state and the chosen segment system colours.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const read = (path: string) =>
  readFileSync(join(root, path), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** Body of the first top-level rule whose selector list is exactly `selector`. */
function rule(css: string, selector: string, from = 0): string {
  const at = css.indexOf(`${selector} {`, from);
  expect(at, selector).toBeGreaterThan(-1);
  const open = css.indexOf("{", at);
  return css.slice(open + 1, css.indexOf("}", open));
}

function forced(css: string): string {
  const at = css.indexOf("@media (forced-colors: active)");
  expect(at).toBeGreaterThan(-1);
  let depth = 0;
  for (let i = css.indexOf("{", at); i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return css.slice(at, i);
  }
  return css.slice(at);
}

describe("settings switch (#1052)", () => {
  const css = read("src/views/settings/Settings.css");

  it("outlines the off track and knob in the field edge colour", () => {
    const track = rule(css, ".settings-switch__track");
    expect(track).toMatch(/border:\s*1px solid var\(--color-field-border\)/);
    expect(track).not.toMatch(/--color-skeleton/);
    expect(rule(css, ".settings-switch__track::after")).toMatch(
      /background:\s*var\(--color-field-border\)/,
    );
  });

  it("draws track, knob, on state and chosen segment under forced colours", () => {
    const block = forced(css);
    expect(rule(block, ".settings-switch__track")).toMatch(/border-color:\s*CanvasText/);
    expect(rule(block, ".settings-switch__track::after")).toMatch(/background:\s*CanvasText/);
    expect(rule(block, ".settings-switch input:checked + .settings-switch__track")).toMatch(
      /background:\s*Highlight/,
    );
    expect(rule(block, ".settings-segment:has(input:checked)")).toMatch(
      /border-color:\s*Highlight/,
    );
  });
});

describe("sidebar autopilot switch (#1052)", () => {
  it("draws track and knob under forced colours", () => {
    const block = forced(read("src/views/sidebar/RepoSidebar.css"));
    expect(rule(block, ".repo-row__switch")).toMatch(/border-color:\s*CanvasText/);
    expect(rule(block, ".repo-row__switch-thumb")).toMatch(/background:\s*CanvasText/);
    expect(rule(block, '.repo-row__switch[aria-checked="true"]')).toMatch(
      /background:\s*Highlight/,
    );
  });
});
