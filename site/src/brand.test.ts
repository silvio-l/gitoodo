// The Gitoodo wordmark (mark plus "Git" in teal and "oodo" in magenta) is the only logo on the site
// (DESIGN.md, Brand). These checks fail when a page shows the mark alone, the mark beside the name
// as live text, or a copy of the brand paths outside site/src/wordmark.ts.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { BARS, CHECK, TRAY, WORD_GIT, WORD_OODO } from "../../src/ui/logoPaths";
import { renderPages } from "./pages";

const root = fileURLToPath(new URL("../..", import.meta.url));
const pages = renderPages(() => null);

/** First characters of each path: enough to recognise a copy. */
const print = (d: string): string => d.slice(0, 40);
const MARK = [TRAY, BARS, CHECK].map(print);
const WORD = [WORD_GIT, WORD_OODO].map(print);

/** Every `<svg>` of a page that draws any part of the mark. */
function markPictures(html: string): string[] {
  return [...html.matchAll(/<svg\b[^>]*>[\s\S]*?<\/svg>/g)]
    .map((m) => m[0])
    .filter((svg) => MARK.some((p) => svg.includes(p)));
}

function siteSources(): string[] {
  return readdirSync(join(root, "site"), { recursive: true, encoding: "utf8" })
    .map((name) => `site/${name.replaceAll("\\", "/")}`)
    .filter(
      (name) =>
        /\.(ts|mjs|css|html)$/.test(name) &&
        !name.includes(".test.") &&
        !/\/(dist|node_modules|video-src\/fixtures)\//.test(name),
    );
}

describe("site brand", () => {
  it.each(pages)("$path: the mark only ever appears inside the full wordmark", ({ html }) => {
    const pictures = markPictures(html);
    expect(pictures.length).toBeGreaterThan(0);
    const partial = pictures.filter(
      (svg) =>
        !svg.includes('data-brand="wordmark"') ||
        [...MARK, ...WORD].some((p) => !svg.includes(p)) ||
        !svg.includes('class="word__git"') ||
        !svg.includes('class="word__oodo"'),
    );
    expect(partial).toEqual([]);
  });

  it.each(pages)("$path: no wordmark stands beside the name as live text", ({ html }) => {
    // The wordmark already says "Gitoodo"; the name right after or before it is the old icon-plus-
    // text label (as on the system graphic's app chip before #790's follow-up).
    const doubled =
      /data-brand="wordmark"[\s\S]*?<\/svg>\s*(?:<[^>]+>\s*)*Gitoodo\b/.test(html) ||
      /Gitoodo\s*(?:<\/[^>]+>\s*)*<svg\b[^>]*data-brand="wordmark"/.test(html);
    expect(doubled).toBe(false);
  });

  it.each(pages)("$path: every standalone wordmark is named Gitoodo", ({ html }) => {
    for (const m of html.matchAll(
      /<(a|button)\b([^>]*)>(?:(?!<\/\1>)[\s\S])*?data-brand="wordmark"/g,
    )) {
      expect(m[2]).toMatch(/aria-label="Gitoodo\b/);
    }
  });

  it("only site/src/wordmark.ts reads the brand paths", () => {
    const readers = siteSources().filter((name) =>
      /from\s+["'][./]*src\/ui\/logoPaths["']/.test(readFileSync(join(root, name), "utf8")),
    );
    expect(readers).toEqual(["site/src/wordmark.ts"]);
  });

  it("no site source carries a copy of the brand paths", () => {
    const copies = siteSources().filter((name) =>
      [...MARK, ...WORD].some((p) => readFileSync(join(root, name), "utf8").includes(p)),
    );
    expect(copies).toEqual([]);
  });

  it("the old working title and wrong spellings stay out of the site", () => {
    const wrong = siteSources().filter((name) =>
      /Git-to-do|GitooDo|GiToodo|GITOODO\b/.test(readFileSync(join(root, name), "utf8")),
    );
    expect(wrong).toEqual([]);
  });
});
