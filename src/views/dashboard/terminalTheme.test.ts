// The worker's host answers the agents' colour questions itself (crates/cli/src/terminal_queries.rs):
// its colours must be the ones the terminal draws, or agents blend their panels against a
// background that is not there.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const read = (path: string) => readFileSync(join(root, path), "utf8");

/** `(0xf0, 0xf0, 0xf0)` → `#f0f0f0`. */
function hex(tuple: string): string {
  return `#${[...tuple.matchAll(/0x([0-9a-f]{2})/g)].map((m) => m[1]).join("")}`;
}

function rustColour(source: string, name: string): string {
  const match = new RegExp(`const ${name}: \\(u8, u8, u8\\) = (\\([^)]*\\))`).exec(source);
  if (match?.[1] === undefined) throw new Error(`no ${name}`);
  return hex(match[1]);
}

describe("terminal colours of the worker's host", () => {
  const rust = read("crates/cli/src/terminal_queries.rs");
  const theme = read("src/views/dashboard/terminalTheme.ts");
  const tokens = read("src/ui/tokens.css");

  it("match the surface, text and cursor of the app's terminal", () => {
    const token = (name: string) => new RegExp(`${name}:\\s*(#[0-9a-f]{6})`).exec(tokens)?.[1];
    expect(rustColour(rust, "BACKGROUND")).toBe(token("--color-terminal-bg"));
    expect(rustColour(rust, "FOREGROUND")).toBe(token("--color-terminal-text"));
    expect(rustColour(rust, "CURSOR")).toBe(/cursor: "(#[0-9a-f]{6})"/.exec(theme)?.[1]);
  });

  it("match the 16 ANSI colours of the theme, in order", () => {
    const ansiBlock = /const ANSI: ITheme = \{([^}]*)\}/.exec(theme)?.[1] ?? "";
    const app = [...ansiBlock.matchAll(/"(#[0-9a-f]{6})"/g)].map((m) => m[1]);
    const rustBlock =
      /pub const ANSI: \[\(u8, u8, u8\); 16\] = \[([\s\S]*?)\];/.exec(rust)?.[1] ?? "";
    const host = [...rustBlock.matchAll(/\([^)]*\)/g)].map((m) => hex(m[0]));
    expect(app).toHaveLength(16);
    expect(host).toEqual(app);
  });
});
