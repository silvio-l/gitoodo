import { describe, expect, it } from "vitest";

import { prelaunchProblems } from "./prelaunch";
import { robotsTxt, sitemapEntries, sitemapXml } from "./sitemap";

const REPO = "https://github.com/silvio-l/gitoodo";
const landing = (body: string): string =>
  `<html><body data-lang="en" data-page="home" data-release="soon">${body}<div id="faq"></div></body></html>`;

function site(extra: Record<string, string> = {}): Map<string, string> {
  return new Map([
    ["CNAME", "gitoodo.com\n"],
    [
      "index.html",
      landing(
        `<a href="${REPO}">GitHub</a><a href="${REPO}/blob/main/LICENSE">MIT</a><a href="${REPO}/issues">Issues</a><a href="#faq">FAQ</a><a href="docs/">Docs</a>`,
      ),
    ],
    ["docs/index.html", `<a href="../#faq">FAQ</a><a href="${REPO}/edit/main/README.md">Edit</a>`],
    ["robots.txt", robotsTxt()],
    [
      "sitemap.xml",
      sitemapXml(
        sitemapEntries(
          new Map([["index.html", '<link rel="canonical" href="https://gitoodo.com/">']]),
        ),
      ),
    ],
    ...Object.entries(extra),
  ]);
}

describe("pre-launch check", () => {
  it("passes a pre-launch site that links the repository, deep links included", () => {
    expect(prelaunchProblems(site())).toEqual({ pages: 2, broken: 0, domain: 0, errors: [] });
  });

  it("still fails on a broken internal link or anchor", () => {
    const report = prelaunchProblems(
      site({ "about.html": `<a href="missing/">x</a><a href="index.html#nowhere">y</a>` }),
    );
    expect(report.broken).toBe(2);
    expect(report.errors.join("\n")).toContain("about.html: missing/");
  });

  it("still fails on a landing page that is not a pre-launch build, and on installers", () => {
    const files = site({ "install.sh": "" });
    files.set("index.html", landing("").replace('data-release="soon"', 'data-release="no"'));
    expect(prelaunchProblems(files).errors).toEqual([
      "  index.html: not a pre-launch page (build with --prelaunch)",
      "  install.sh: installers are not served before the release",
    ]);
    expect(prelaunchProblems(new Map([["CNAME", "gitoodo.com"]])).errors).toEqual([
      "  no landing page found",
      "  robots.txt: missing",
      "  sitemap.xml: missing",
    ]);
  });

  it("still fails on a missing CNAME and on the former Pages address", () => {
    const files = site({ "a.html": `<a href="https://silvio-l.github.io/gitoodo/">old</a>` });
    files.delete("CNAME");
    const report = prelaunchProblems(files);
    expect(report.domain).toBe(2);
    expect(report.errors.some((e) => e.includes("CNAME: missing"))).toBe(true);
    expect(report.errors.some((e) => e.includes("a.html: names the former address"))).toBe(true);
  });

  it("fails on a sitemap that lists a page the build does not have", () => {
    const files = site();
    files.set("sitemap.xml", `<loc>https://gitoodo.com/</loc><loc>https://gitoodo.com/gone/</loc>`);
    expect(prelaunchProblems(files).errors).toEqual([
      "  sitemap.xml: https://gitoodo.com/gone/ is not a page of the build",
    ]);
  });
});
