// The chat's shortcut list (#1304): a description in the suggestion popup uses the free room and
// wraps instead of being cut at half the row, and the "shortcuts in the chat" dialog lines up all
// descriptions in one shared column instead of one grid per row.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const css = readFileSync(fileURLToPath(new URL("./ChatView.css", import.meta.url)), "utf8");

/** Every declaration block whose selector list is exactly `selector`, merged in source order. */
function rules(selector: string): Record<string, string> {
  const out: Record<string, string> = {};
  const re = /([^{}]+)\{([^{}]*)\}/g;
  for (const m of css.matchAll(re)) {
    const sel = (m[1] ?? "").replace(/\/\*[\s\S]*?\*\//g, "").trim();
    if (
      !sel
        .split(",")
        .map((s) => s.trim())
        .includes(selector)
    )
      continue;
    for (const decl of (m[2] ?? "").split(";")) {
      const i = decl.indexOf(":");
      if (i > 0) out[decl.slice(0, i).trim()] = decl.slice(i + 1).trim();
    }
  }
  return out;
}

describe("chat shortcut layout", () => {
  it("lets a suggestion's description wrap to two lines instead of cutting it at half the row", () => {
    const desc = rules(".chat-trigger__desc");
    expect(desc["white-space"]).toBe("normal");
    expect(desc["-webkit-line-clamp"]).toBe("2");
    expect(desc["max-width"]).not.toBe("50%");
  });

  it("aligns every description in the dialog in one shared column", () => {
    expect(rules(".chat-trigger__keys")["grid-template-columns"]).toBe("max-content 1fr");
    const row = rules(".chat-trigger__key-row");
    expect(row["grid-template-columns"]).toBe("subgrid");
    expect(row["grid-column"]).toBe("1 / -1");
  });
});
