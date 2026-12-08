import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n";
import { WorkingMark } from "./WorkingMark";
import { WorkKindMark, workKindName, type WorkKind } from "./WorkKindMark";

const render = (kind: WorkKind, decorative = false) =>
  renderToStaticMarkup(createElement(WorkKindMark, { kind, decorative }));

afterEach(() => {
  setLanguage("en");
});

describe("work kind marker", () => {
  it("names triage and the resolver with an icon and a word, never by colour alone", () => {
    setLanguage("en");
    for (const kind of ["triage", "resolver"] as const) {
      const html = render(kind);
      expect(html, kind).toContain(`work-kind--${kind}`);
      expect(html, kind).toContain("<svg");
      expect(html, kind).toContain(`>${workKindName(kind) ?? ""}</span>`);
    }
    expect(workKindName("triage")).toBe("Triage");
    expect(workKindName("resolver")).toBe("Resolver");
  });

  it("leaves a worker unmarked", () => {
    expect(render("worker")).toBe("");
    expect(workKindName("worker")).toBeNull();
  });

  it("hides itself from assistive technology where the row names the kind", () => {
    const outer = (html: string) => html.slice(0, html.indexOf(">"));
    expect(outer(render("resolver", true))).toContain('aria-hidden="true"');
    expect(outer(render("resolver"))).not.toContain("aria-hidden");
  });

  it("gives each kind its own hue from the tokens the contrast guard checks", () => {
    const css = readFileSync(new URL("./WorkKindMark.css", import.meta.url), "utf8");
    for (const kind of ["resolver", "triage"]) {
      expect(css).toContain(`[data-kind="${kind}"]`);
      expect(css).toContain(`var(--color-kind-${kind})`);
      expect(css).toContain(`var(--color-kind-${kind}-soft)`);
    }
    expect(css).not.toContain('[data-kind="worker"]');
    // The tinted tile or row: the wash and the leading edge in the kind's hue.
    expect(css).toMatch(/\.kind-tint\[data-kind\] \{[^}]*var\(--kind-soft\)[^}]*var\(--kind-ink\)/);
    expect(render("triage")).toContain('data-kind="triage"');
  });

  // Windows contrast themes drop the shadow edge and the gradient wash (#1404): the tile keeps a
  // border edge and the marker an outline in system colours.
  it("keeps the edge and the marker's outline under forced colours", () => {
    const css = readFileSync(new URL("./WorkKindMark.css", import.meta.url), "utf8");
    const forced = css.slice(css.indexOf("@media (forced-colors: active)"));
    expect(forced).toMatch(
      /\.kind-tint\[data-kind\] \{[^}]*border-inline-start:\s*3px solid CanvasText/,
    );
    expect(forced).toMatch(/\.work-kind \{[^}]*border:\s*1px solid CanvasText/);
  });
});

describe("working mark", () => {
  it("turns, and stands still as a play mark under reduced motion", () => {
    const html = renderToStaticMarkup(createElement(WorkingMark, { testId: "x" }));
    expect(html).toContain("repo-status__spin");
    expect(html).toContain("repo-status__still");
    expect(html).toContain('aria-hidden="true"');
    const css = readFileSync(new URL("./WorkingMark.css", import.meta.url), "utf8");
    expect(css).toMatch(/prefers-reduced-motion: reduce/);
  });

  it("turns as long as the work runs; only reduced motion shows the still mark (#1387)", () => {
    const css = readFileSync(new URL("./WorkingMark.css", import.meta.url), "utf8");
    const spin = /\.repo-status__spin \{[^}]*\}/.exec(css)?.[0] ?? "";
    expect(spin).toContain("repo-status-spin 1.1s linear infinite");
    // No timed swap to the triangle: it would read as "stopped" while the work still runs.
    expect(css).not.toMatch(/repo-status-(rest|wake)/);
  });

  it("shows the still mark from the start under the app setting Reduce motion", () => {
    const css = readFileSync(new URL("./WorkingMark.css", import.meta.url), "utf8");
    expect(css).toMatch(/:root\[data-motion="reduce"\] \.repo-status__spin \{\s*display: none;/);
    expect(css).toMatch(
      /:root\[data-motion="reduce"\] \.repo-status__still \{\s*display: inline-flex;\s*visibility: visible;/,
    );
  });
});

describe("app setting Reduce motion", () => {
  it("stops every animation and transition while <html> carries data-motion=reduce", () => {
    const css = readFileSync(new URL("./tokens.css", import.meta.url), "utf8");
    expect(css).toMatch(
      /:root\[data-motion="reduce"\] \*,\s*:root\[data-motion="reduce"\] \*::before,\s*:root\[data-motion="reduce"\] \*::after \{\s*animation: none !important;\s*transition: none !important;/,
    );
    expect(css).toMatch(/:root\[data-motion="reduce"\] \.shimmer \{\s*background-image: none;/);
  });
});
