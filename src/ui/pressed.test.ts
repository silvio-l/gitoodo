/// <reference types="node" />
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// Pressed toggles show their state by an edge, not only a tint (#1096, WCAG 1.4.11): the soft
// ground is about 1.1:1 against the page. Every `[aria-pressed="true"]` rule in the app's CSS
// draws the shared ink edge (`--color-pressed-edge` as border colour or `--pressed-ring`), whose
// 3:1 against bg, surface and its own tint contrast.test.ts checks in every theme. The few
// toggles listed below show their state otherwise.

const SRC = fileURLToPath(new URL("..", import.meta.url));

/** Pressed rules that carry the state without the shared edge, with the reason. */
const OTHER_MARK: Record<string, string> = {
  // A filled chip: the primary ground itself is >= 3:1.
  ".feedback__chip": "filled primary ground",
  // A signal's own colour as edge; each signal colour is checked as text (4.5:1).
  ".dash-signal": "signal-coloured edge",
  // The accent edge; --color-accent keeps 3:1 on the grounds.
  ".release-setup__chip": "accent edge",
  // Star buttons: the pressed star is filled in the favourite colour (an icon, 3:1).
  ".repo-row__star": "filled favourite icon",
  ".repo-pickbar__button": "filled favourite icon",
};

function cssFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name);
    if (e.isDirectory()) return cssFiles(path);
    return e.name.endsWith(".css") ? [path] : [];
  });
}

interface PressedRule {
  file: string;
  selector: string;
  body: string;
}

function pressedRules(): PressedRule[] {
  const out: PressedRule[] = [];
  for (const file of cssFiles(SRC)) {
    const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const head = m[1]?.trim() ?? "";
      const body = m[2] ?? "";
      for (const selector of head.split(",").map((s) => s.trim())) {
        // Only the pressed element itself, not its children (`… [aria-pressed] svg path`) or
        // rules for the unpressed state.
        if (!selector.endsWith(`[aria-pressed="true"]`)) continue;
        out.push({ file: file.slice(SRC.length), selector, body });
      }
    }
  }
  return out;
}

describe("pressed toggles (#1096)", () => {
  const rules = pressedRules();

  it("finds the pressed rules of the views", () => {
    const names = rules.map((r) => r.selector);
    for (const s of [
      ".repo-filter__chip",
      ".board-filter__chip",
      ".repo-view__chip",
      ".activity__switch button",
      ".dash-search__toggle",
    ]) {
      expect(names).toContain(`${s}[aria-pressed="true"]`);
    }
  });

  it("draw the shared ink edge or a listed other mark", () => {
    const missing: string[] = [];
    const edges = new Map<string, boolean>();
    for (const r of rules) {
      const base = r.selector.replace(/\[aria-pressed="true"\]$/, "");
      const edge =
        /border-color:\s*var\(--color-pressed-edge\)/.test(r.body) ||
        /box-shadow:\s*var\(--pressed-ring\)/.test(r.body);
      const transparent = /border-color:\s*transparent/.test(r.body);
      if (transparent) missing.push(`${r.file}: ${r.selector} hides its border`);
      edges.set(base, (edges.get(base) ?? false) || edge);
    }
    for (const [base, edge] of edges) {
      if (!edge && !(base in OTHER_MARK)) missing.push(`${base}[aria-pressed="true"] has no edge`);
    }
    expect(missing).toEqual([]);
  });
});
