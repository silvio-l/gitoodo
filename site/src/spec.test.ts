import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { QUESTION_FORMAT_URL, SITE_URL } from "../../src/question/specUrl";
import { renderSpecPages } from "./pages";
import { renderSpecMarkdown, slug, SPEC_PAGE_PATH } from "./spec";

const SOURCE = readFileSync(new URL("../../docs/question-format.md", import.meta.url), "utf8");
const pages = renderSpecPages(SOURCE);
const page = pages.find((p) => p.path === SPEC_PAGE_PATH)?.html ?? "";

describe("question format page", () => {
  it("lives at the path of the one URL constant", () => {
    expect(SPEC_PAGE_PATH).toBe("spec/questions/v2/index.html");
    expect(`${SITE_URL}${SPEC_PAGE_PATH.replace(/index\.html$/, "")}`).toBe(QUESTION_FORMAT_URL);
    expect(page).toContain(`<link rel="canonical" href="${QUESTION_FORMAT_URL}">`);
  });

  it("is part of the site build, generated from docs/question-format.md", () => {
    const build = readFileSync(new URL("../build.ts", import.meta.url), "utf8");
    expect(build).toContain('join(root, "docs", "question-format.md")');
    expect(build).toContain("module.renderSpecPages(specMd)");
  });

  it("links its source file", () => {
    expect(page).toContain('data-testid="spec-source"');
  });

  it("redirects the unversioned address to version 2", () => {
    const index = pages.find((p) => p.path === "spec/questions/index.html")?.html ?? "";
    expect(index).toContain('content="0; url=v2/"');
  });

  it("renders every heading of the source with a stable anchor", () => {
    const headings = [...SOURCE.replace(/^```[^]*?^```/gm, "").matchAll(/^#{2,3} (.+)$/gm)];
    expect(headings.length).toBeGreaterThan(10);
    for (const [, text] of headings) {
      const id = slug(text ?? "");
      expect(page).toMatch(new RegExp(`<h[23] id="${id}">`));
      expect(page).toContain(`href="#${id}"`);
    }
    for (const id of ["compatibility-promise", "answer-comment", "tolerant-reading"]) {
      expect(page).toContain(`id="${id}"`);
    }
  });

  it("carries the compatibility promise and the examples escaped", () => {
    expect(page).toContain("Compatibility promise");
    expect(page).toContain(
      "&lt;!-- gitoodo:questions v2 id=&quot;db-choice&quot; kind=&quot;worker&quot; --&gt;",
    );
    expect(page).not.toContain("<!-- gitoodo:");
  });

  it("every interactive element and landmark has a unique test id", () => {
    const tags =
      /<(a|button|summary|details|input|select|textarea|header|nav|main|footer|section|aside)\b[^>]*>/g;
    const missing = [...page.matchAll(tags)]
      .map((m) => m[0])
      .filter((tag) => !tag.includes("data-testid="));
    expect(missing).toEqual([]);
    const ids = [...page.matchAll(/data-testid="([^"]+)"/g)].map((m) => m[1]);
    expect(ids.filter((id, i) => ids.indexOf(id) !== i)).toEqual([]);
  });

  it("leaks no internal hosts or secrets", () => {
    expect(page).not.toMatch(/192\.168\.|localhost|:3300|ghp_|github_pat_|glpat-/);
  });
});

describe("spec Markdown renderer", () => {
  it("uses GitHub-style slugs and numbers repeats", () => {
    expect(slug("Answer comment")).toBe("answer-comment");
    expect(slug("Gitoodo question format (version 2)")).toBe("gitoodo-question-format-version-2");
    const { headings } = renderSpecMarkdown("## A `b` c\n\n## A b c\n");
    expect(headings.map((h) => h.id)).toEqual(["a-b-c", "a-b-c-1"]);
  });

  it("renders tables, nested lists and code spans and escapes raw HTML", () => {
    const { html } = renderSpecMarkdown(
      [
        "| K | V |",
        "| - | - |",
        "| `a` | **x** |",
        "",
        "- one",
        "  - nested `<b>`",
        "    wrapped",
        "- two <script>",
        "",
        "Fenced (``` or ~~~) stays text.",
      ].join("\n"),
    );
    expect(html).toContain('<th scope="col">K</th>');
    expect(html).toContain("<td><strong>x</strong></td>");
    expect(html).toContain("<ul><li>one<ul><li>nested <code");
    expect(html).toContain("&lt;b&gt;</code>\nwrapped</li></ul></li>");
    expect(html).toContain("<li>two &lt;script&gt;</li>");
    expect(html).toContain("Fenced (``` or ~~~) stays text.");
    expect(html).not.toContain("<script>");
  });

  it("keeps fenced code literal, including other fence markers inside", () => {
    const { html, headings } = renderSpecMarkdown("```text\n### 1. Not a heading\n~~~\n```\n");
    expect(headings).toEqual([]);
    expect(html).toContain("### 1. Not a heading\n~~~</code></pre>");
  });
});
