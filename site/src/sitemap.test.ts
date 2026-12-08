import { describe, expect, it } from "vitest";

import { renderNotFoundPages, renderPages, renderSpecPages } from "./pages";
import { crawlProblems, robotsTxt, sitemapEntries, sitemapXml } from "./sitemap";

const spec = "# Gitoodo question format\n\n## Intro\n\nText.\n";
const built = new Map(
  [...renderPages(() => null), ...renderSpecPages(spec), ...renderNotFoundPages()].map((p) => [
    p.path,
    p.html,
  ]),
);
built.set("docs/dev/x/index.html", '<link rel="canonical" href="https://gitoodo.com/docs/dev/x/">');
built.set("moved/index.html", '<link rel="canonical" href="https://gitoodo.com/">');
const entries = sitemapEntries(built);
const locs = entries.map((e) => e.loc);

describe("robots.txt", () => {
  it("allows everything and names the sitemap", () => {
    expect(robotsTxt()).toBe(
      "User-agent: *\nAllow: /\n\nSitemap: https://gitoodo.com/sitemap.xml\n",
    );
  });
});

describe("sitemap", () => {
  it("lists landing and privacy per language, the spec and docs pages, root first", () => {
    expect(locs[0]).toBe("https://gitoodo.com/");
    for (const folder of ["", "de/", "zh-Hans/", "hi/", "es/", "ar/"]) {
      expect(locs).toContain(`https://gitoodo.com/${folder}`);
      expect(locs).toContain(`https://gitoodo.com/${folder}privacy/`);
    }
    expect(locs).toContain("https://gitoodo.com/spec/questions/v2/");
    expect(locs).toContain("https://gitoodo.com/docs/dev/x/");
    expect(locs).toHaveLength(14);
  });

  it("leaves out redirects, the 404 page and pages canonical elsewhere", () => {
    expect(locs).not.toContain("https://gitoodo.com/en/");
    expect(locs).not.toContain("https://gitoodo.com/spec/questions/");
    expect(locs).not.toContain("https://gitoodo.com/moved/");
    expect(locs.some((l) => l.includes("404"))).toBe(false);
  });

  it("names every language version with x-default, absolute https addresses", () => {
    const de = entries.find((e) => e.loc === "https://gitoodo.com/de/");
    expect(de?.alternates.map((a) => a.hreflang).sort()).toEqual(
      ["ar", "de", "en", "es", "hi", "x-default", "zh-Hans"].sort(),
    );
    expect(de?.alternates).toContainEqual({ hreflang: "en", href: "https://gitoodo.com/" });
    const xml = sitemapXml(entries);
    expect(xml).toContain('xmlns:xhtml="http://www.w3.org/1999/xhtml"');
    expect(xml).toContain(
      '<xhtml:link rel="alternate" hreflang="x-default" href="https://gitoodo.com/privacy/"/>',
    );
    expect(
      [...xml.matchAll(/(?:href="|<loc>)([^"<]+)/g)].every((m) =>
        m[1]?.startsWith("https://gitoodo.com/"),
      ),
    ).toBe(true);
    // The spec exists in English only.
    expect(entries.find((e) => e.loc.endsWith("/spec/questions/v2/"))?.alternates).toEqual([]);
  });

  it("passes its own check, and the check finds what is missing", () => {
    const files = new Map(built);
    files.set("robots.txt", robotsTxt());
    files.set("sitemap.xml", sitemapXml(entries));
    expect(crawlProblems(files)).toEqual([]);
    files.set("robots.txt", "User-agent: *\n");
    files.delete("sitemap.xml");
    expect(crawlProblems(files)).toEqual([
      "  robots.txt: does not name https://gitoodo.com/sitemap.xml",
      "  sitemap.xml: missing",
    ]);
  });
});
