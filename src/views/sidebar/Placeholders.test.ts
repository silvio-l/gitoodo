import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { Bar } from "../../ui/Bar";
import { CounterPill } from "../../ui/CounterPill";
import { t } from "../../i18n";
import { Placeholders } from "./Placeholders";

describe("placeholders while data is on its way (#940)", () => {
  it("render shimmering rows, hidden from screen readers, under the load line", () => {
    const html = renderToStaticMarkup(
      createElement(Placeholders, { count: 3, testId: "ph", pending: true }),
    );
    expect(html).toContain('data-testid="ph"');
    expect(html).toContain('aria-busy="true"');
    expect(html.match(/repo-sidebar__ghost-row/g)).toHaveLength(3);
    expect(html.match(/ shimmer"/g)?.length).toBe(6);
    expect(html.match(/aria-hidden="true"/g)).toHaveLength(3);
    expect(html).toContain('role="progressbar"');
    expect(html).toContain(t("startDialog.lineRepos"));
    // A placeholder is never a number or an "empty" text.
    expect(html).not.toMatch(/>\s*0\s*</);
  });

  it("an unknown count is a shimmering empty pill, a known 0 stays a 0", () => {
    const unknown = renderToStaticMarkup(createElement(CounterPill, { count: null }));
    expect(unknown).toContain("counter__pill--empty shimmer");
    expect(unknown).not.toContain(">0<");
    const zero = renderToStaticMarkup(createElement(CounterPill, { count: 0 }));
    expect(zero).toContain(">0<");
    expect(zero).not.toContain("shimmer");
  });

  it("the skeleton bar shimmers, the meaning bars do not", () => {
    expect(renderToStaticMarkup(createElement(Bar, { tone: "skeleton", step: 1 }))).toContain(
      "shimmer",
    );
    expect(renderToStaticMarkup(createElement(Bar, { tone: "waiting", step: 1 }))).not.toContain(
      "shimmer",
    );
  });

  it("the shimmer uses tokens only and calms down to a fade with reduced motion", () => {
    const css = readFileSync(new URL("../../ui/tokens.css", import.meta.url), "utf8");
    const rule = /\.shimmer \{[^}]*\}/.exec(css)?.[0] ?? "";
    expect(rule).toContain("var(--color-skeleton)");
    expect(rule).toContain("var(--color-skeleton-shine)");
    expect(rule).not.toMatch(/#[0-9a-f]{3,8}\b|rgb/i);
    const reduced = /@media \(prefers-reduced-motion: reduce\) \{\s*\.shimmer \{[^}]*\}/.exec(css);
    expect(reduced?.[0]).toContain("shimmer-fade");
    expect(reduced?.[0]).toContain("background-image: none");
  });
});
