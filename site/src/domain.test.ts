import { describe, expect, it } from "vitest";

import { SITE_URL } from "../../src/question/specUrl";
import { cnameFile, domainProblems, isTextFile, SITE_HOST } from "./domain";

describe("custom domain", () => {
  it("is the apex gitoodo.com at the root, not a project path", () => {
    expect(SITE_URL).toBe("https://gitoodo.com/");
    expect(SITE_HOST).toBe("gitoodo.com");
    expect(cnameFile()).toBe("gitoodo.com\n");
  });

  it("accepts a build with the CNAME and no former address", () => {
    const files = new Map([
      ["CNAME", cnameFile()],
      ["index.html", `<link rel="canonical" href="${SITE_URL}">`],
      ["assets/client.js", "fetch('releases.json')"],
    ]);
    expect(domainProblems(files)).toEqual([]);
  });

  it("fails without a CNAME or with another domain in it", () => {
    expect(domainProblems(new Map([["index.html", ""]]))).toEqual([
      "  CNAME: missing, GitHub Pages would drop the custom domain gitoodo.com",
    ]);
    expect(domainProblems(new Map([["CNAME", "silvio-l.example\n"]]))).toEqual([
      '  CNAME: names "silvio-l.example", not gitoodo.com',
    ]);
  });

  it("fails on any trace of the former Pages address", () => {
    const files = new Map([
      ["CNAME", cnameFile()],
      ["de/index.html", '<a href="https://silvio-l.github.io/gitoodo/#faq">'],
      ["install.sh", "curl -fsSL https://silvio-l.github.io/gitoodo/install.sh | bash"],
    ]);
    expect(domainProblems(files)).toEqual([
      "  de/index.html: names the former address silvio-l.github.io/gitoodo",
      "  install.sh: names the former address silvio-l.github.io/gitoodo",
    ]);
    expect(
      domainProblems(
        new Map([
          ["CNAME", cnameFile()],
          ["a.html", '<a href="https://silvio-l.github.io/">'],
        ]),
      ),
    ).toEqual(["  a.html: names the former address //silvio-l.github.io"]);
  });

  it("allows the bare Pages host, the target of the www record", () => {
    const files = new Map([
      ["CNAME", cnameFile()],
      ["docs/releasing/index.html", "<code>silvio-l.github.io</code>"],
    ]);
    expect(domainProblems(files)).toEqual([]);
  });

  it("reads the text files of a build, not its images and videos", () => {
    for (const path of ["CNAME", "index.html", "assets/site.css", "releases.json", "install.ps1"]) {
      expect(isTextFile(path)).toBe(true);
    }
    for (const path of ["og.png", "video/gitoodo-flow.mp4", ".nojekyll"]) {
      expect(isTextFile(path)).toBe(false);
    }
  });
});
