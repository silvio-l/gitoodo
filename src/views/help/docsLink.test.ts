import { describe, expect, it } from "vitest";

import { docsPagePath, docsUrl, TOPIC_PAGES } from "./docsLink";
import { TOPICS } from "./topics";

describe("docs links of the help center", () => {
  it("has a distinct page for every topic", () => {
    const slugs = TOPICS.map((topic) => TOPIC_PAGES[topic.id]);
    expect(new Set(slugs).size).toBe(TOPICS.length);
    for (const slug of slugs) expect(slug).toMatch(/^[a-z][a-z-]*$/);
  });

  it("puts English at the docs root and other languages below their code", () => {
    expect(docsPagePath("en", "board")).toBe("board/");
    expect(docsPagePath("zh-Hans", "board")).toBe("zh-Hans/board/");
  });

  it("builds the address with the section as anchor", () => {
    const base = "https://gitoodo.com/docs/";
    expect(docsUrl(base, "de", { topic: "board", section: "now" })).toBe(`${base}de/board/#now`);
    expect(docsUrl(base.slice(0, -1), "en", { topic: "intro" })).toBe(`${base}introduction/`);
  });

  it("offers no link when the build has no docs address", () => {
    expect(docsUrl("", "en", { topic: "intro" })).toBe("");
  });
});
