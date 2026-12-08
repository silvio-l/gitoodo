import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { type CommunityLink, parseCommunity } from "./community";
import { renderPages } from "./pages";

const repo = "https://github.com/silvio-l/gitoodo";

describe("parseCommunity", () => {
  it("reads the checked-in file: only the repository and its issues, nothing invented", () => {
    const json = JSON.parse(
      readFileSync(new URL("../community.json", import.meta.url), "utf8"),
    ) as unknown;
    expect(parseCommunity(json)).toEqual([
      { platform: "github", url: repo },
      { platform: "issues", url: `${repo}/issues` },
    ]);
  });

  it("leaves out entries without a URL and keeps the platform order", () => {
    expect(
      parseCommunity({ x: "https://x.com/gitoodo", discord: null, github: repo, bluesky: "" }),
    ).toEqual([
      { platform: "github", url: repo },
      { platform: "x", url: "https://x.com/gitoodo" },
    ]);
  });

  it("fails the build on unknown platforms, non-https URLs and foreign repository links", () => {
    expect(() => parseCommunity({ myspace: "https://myspace.com/x" })).toThrow(/unknown platform/);
    expect(() => parseCommunity({ discord: "http://discord.gg/x" })).toThrow(/https/);
    expect(() => parseCommunity({ discord: "javascript:alert(1)" })).toThrow(/https/);
    expect(() => parseCommunity({ mastodon: "https://u:p@mastodon.social/@x" })).toThrow(/https/);
    expect(() => parseCommunity({ issues: "https://example.com/issues" })).toThrow(/github\.com/);
    expect(() => parseCommunity({ discord: 42 })).toThrow(/URL or null/);
    expect(() => parseCommunity({ discord: "not a url" })).toThrow(/not a URL/);
    expect(() => parseCommunity([])).toThrow(/object/);
  });
});

describe("footer columns", () => {
  const page = (community?: readonly CommunityLink[]) =>
    renderPages(() => null, {
      video: null,
      ogImage: false,
      ...(community ? { community } : {}),
    }).find((p) => p.path === "de/index.html")?.html ?? "";

  it("has product, docs, community and legal columns, with the docs link relative to the root", () => {
    const de = page();
    for (const id of ["product", "docs", "community", "legal"]) {
      expect(de).toContain(`<h2 id="footer-${id}">`);
    }
    expect(de).toContain('href="../docs/de/" data-testid="landing-footer-docs">Dokumentation</a>');
  });

  it("renders only configured community places, brand names untranslated", () => {
    const de = page([
      { platform: "github", url: repo },
      { platform: "discord", url: "https://discord.gg/gitoodo" },
    ]);
    expect(de).toContain(`href="${repo}" data-testid="landing-footer-github">GitHub</a>`);
    expect(de).toContain('data-testid="landing-footer-discord">Discord</a>');
    expect(de).not.toContain('data-testid="landing-footer-x"');
    expect(page()).not.toContain('data-testid="landing-footer-discord"');
  });
});
