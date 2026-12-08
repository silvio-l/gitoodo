import { describe, expect, it } from "vitest";
import { overview, overviewAr, overviewEs, overviewHi, overviewZhHans } from "./overview";

// The Alt key is ⌥ on macOS, so the sidebar key hints take it as a placeholder (#1358).
describe("sidebar key hints", () => {
  const catalogues = [overview.de, overview.en, overviewZhHans, overviewHi, overviewEs, overviewAr];
  it("name Alt only through {alt}, and list the context menu key", () => {
    for (const c of catalogues) {
      for (const key of ["keyHint", "keyHintNest"] as const) {
        const text = c[key];
        expect(text).toContain("{alt}");
        expect(text.replace(/\{alt\}/g, "")).not.toMatch(/Alt/);
      }
      expect(c.hintContextMenu).toContain("F10");
    }
  });
});
