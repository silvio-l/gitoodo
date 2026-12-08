import { createHash } from "node:crypto";

import { describe, expect, it } from "vitest";

import { renderPages } from "./pages";
import { THEME_SCRIPT, THEME_SCRIPT_HASH, themeCss } from "./themeHead";

describe("theme head script", () => {
  it("is allowed by exactly its sha256 hash", () => {
    const digest = createHash("sha256").update(THEME_SCRIPT).digest("base64");
    expect(THEME_SCRIPT_HASH).toBe(`'sha256-${digest}'`);
  });

  it("only sets data-theme for a stored light or dark choice", () => {
    expect(THEME_SCRIPT).toContain('localStorage.getItem("gitoodo-theme")');
    expect(THEME_SCRIPT).toContain('t==="light"||t==="dark"');
  });
});

describe("themeCss", () => {
  const css = `:root { --a: 1; }
@media (prefers-color-scheme: dark) {
  :root {
    --a: 2;
  }
  .hero, .x .y { color: red; }
}
.after { color: blue; }`;
  const out = themeCss(css);

  it("keeps the system rules unless the visitor chose light", () => {
    expect(out).toContain(':root:where(:not([data-theme="light"])) {');
    expect(out).toContain(':where(:root:not([data-theme="light"])) .hero,');
    expect(out).toContain(':where(:root:not([data-theme="light"])) .x .y {');
    expect(out.indexOf("@media (prefers-color-scheme: dark) {")).toBeGreaterThan(-1);
  });

  it("applies the same rules whenever the visitor chose dark", () => {
    expect(out).toContain(':root:where([data-theme="dark"]) {');
    expect(out).toContain(':where(:root[data-theme="dark"]) .hero,');
    expect(out).toContain(".after { color: blue; }");
  });

  it("refuses nested blocks it cannot rewrite", () => {
    expect(() =>
      themeCss("@media (prefers-color-scheme: dark) { @supports (x: y) { a { b: c; } } }"),
    ).toThrow(/nested/);
  });
});

describe("theme switch in the header", () => {
  const pages = renderPages(() => null);
  const byPath = (path: string): string => pages.find((p) => p.path === path)?.html ?? "";

  it("sits next to the language switcher on home and privacy pages, hidden without JS", () => {
    for (const [path, id] of [
      ["de/index.html", "landing"],
      ["privacy/index.html", "privacy"],
    ] as const) {
      const html = byPath(path);
      expect(html, path).toMatch(
        new RegExp(
          `<div class="header__prefs"><details class="langs"[\\s\\S]*?</details><button class="theme" type="button" hidden data-theme-toggle`,
        ),
      );
      expect(html, path).toContain(`data-testid="${id}-theme"`);
    }
  });

  it("names the current and the next choice in the page's language", () => {
    expect(byPath("de/index.html")).toContain('aria-label="Darstellung: System, wechseln zu Hell"');
    expect(byPath("index.html")).toContain('aria-label="Theme: System, switch to Light"');
  });

  it("is listed on the privacy page in every language", () => {
    for (const page of pages.filter((p) => p.path.endsWith("privacy/index.html"))) {
      expect(page.html, page.path).toContain("gitoodo-theme");
    }
  });
});
