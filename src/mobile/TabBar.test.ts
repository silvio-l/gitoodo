import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { mobile, mobileAr, mobileEs, mobileHi, mobileZhHans } from "../i18n/mobile";
import { navPages, PAGE_LABEL, type Page } from "./pages";
import { TabBar, badgeText, showTabBar } from "./TabBar";
import { m } from "./texts";

const ALL = navPages({ repos: "r", status: "s", releases: "l", overview: "o" });

function render(pages: readonly Page[], current: Page, waiting: number): string {
  return renderToStaticMarkup(
    createElement(TabBar, { pages, current, waiting, onSelect: () => undefined }),
  );
}

describe("tab bar", () => {
  it("lists the offered pages in order, the questions first, under the old test ids", () => {
    const html = render(ALL, "questions", 0);
    const ids = [...html.matchAll(/data-testid="mobile-nav-(\w+)"/g)].map((hit) => hit[1]);
    expect(ids).toEqual(["questions", "overview", "releases", "repositories", "status"]);
    expect(html).toContain('data-testid="mobile-navigation"');
    expect(html).toMatch(/^<nav [^>]*aria-label="[^"]+"/);
  });

  it("marks the page shown, and only that one, as the current page", () => {
    const html = render(ALL, "releases", 0);
    expect(html.match(/aria-current="page"/g)).toHaveLength(1);
    expect(html).toMatch(/data-testid="mobile-nav-releases"[^>]*aria-current="page"/);
  });

  it("labels every tab in text, never by its icon alone", () => {
    const html = render(ALL, "questions", 0);
    for (const page of ALL) expect(html).toContain(`>${m(PAGE_LABEL[page])}<`);
    expect(html.match(/class="m-tab-label"/g)).toHaveLength(ALL.length);
  });

  it("shows what waits on the questions and says it to a screen reader", () => {
    const html = render(ALL, "overview", 3);
    expect(html).toMatch(/data-testid="mobile-nav-badge" aria-hidden="true">3</);
    expect(html).toContain(`, ${m("overviewQuestionsCount", { count: 3 })}`);
    expect(html.match(/mobile-nav-badge/g)).toHaveLength(1);
  });

  it("has no badge while nothing waits", () => {
    expect(render(ALL, "questions", 0)).not.toContain("mobile-nav-badge");
  });

  it("caps the badge, the announcement keeps the number", () => {
    expect(badgeText(7)).toBe("7");
    expect(badgeText(99)).toBe("99");
    expect(badgeText(150)).toBe("99+");
    expect(render(ALL, "questions", 150)).toContain(m("overviewQuestionsCount", { count: 150 }));
  });

  it("offers only the pages the desktop offers", () => {
    const pages = navPages({ repos: "r", status: null, releases: null, overview: null });
    const html = render(pages, "questions", 0);
    expect(html).toContain("mobile-nav-repositories");
    expect(html).not.toContain("mobile-nav-status");
    expect(html).not.toContain("mobile-nav-overview");
  });
});

describe("when the tab bar shows", () => {
  it("shows on the pages of a paired phone with more than the questions", () => {
    expect(showTabBar({ paired: true, covered: false, pages: ALL })).toBe(true);
    expect(showTabBar({ paired: true, covered: false, pages: ["questions", "repos"] })).toBe(true);
  });

  it("stays away with only the questions: there is nothing to switch to", () => {
    expect(showTabBar({ paired: true, covered: false, pages: ["questions"] })).toBe(false);
  });

  it("hides under an item, a sheet, the welcome or a version screen, and before pairing", () => {
    expect(showTabBar({ paired: true, covered: true, pages: ALL })).toBe(false);
    expect(showTabBar({ paired: false, covered: false, pages: ALL })).toBe(false);
  });
});

describe("tab labels", () => {
  it.each([
    ["de", mobile.de],
    ["en", mobile.en],
    ["zh-Hans", mobileZhHans],
    ["hi", mobileHi],
    ["es", mobileEs],
    ["ar", mobileAr],
  ] as const)("in %s are short enough for five side by side", (_, table) => {
    for (const page of ALL) expect(table[PAGE_LABEL[page]].length).toBeLessThanOrEqual(11);
  });
});
