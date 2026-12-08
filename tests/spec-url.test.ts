import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { QUESTION_FORMAT_URL, SITE_URL } from "../src/question/specUrl.ts";

// Drift guard for the public address of the question format (#703): one constant, and every text
// that agents or people read carries exactly that address (optionally with a section anchor).

function read(file: string): string {
  return readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
}

/** Files that must link the public specification. */
const LINKING = [
  "skill/agents-section.md",
  "skill/gitoodo-questions/SKILL.md",
  "docs/question-format.md",
  "crates/core/src/agent_session/primer.rs",
  "README.md",
] as const;

/** Further files that may mention the address and must not drift either. */
const MENTIONING = [
  ...LINKING,
  "crates/core/src/question.rs",
  "site/src/render.ts",
  "site/src/spec.ts",
] as const;

/** Every link to a question format page, e.g. `https://gitoodo.com/spec/…`. */
const SPEC_LINK = /https?:\/\/[^\s"'`<>()]*\/spec\/questions\/[^\s"'`<>(),;]*[^\s"'`<>(),;.:]/g;

describe("question format URL", () => {
  it("is one versioned address below the site root", () => {
    expect(QUESTION_FORMAT_URL.startsWith(SITE_URL)).toBe(true);
    expect(QUESTION_FORMAT_URL).toMatch(/\/spec\/questions\/v2\/$/);
  });

  it("is the same text as the Rust constant", () => {
    const rust = /pub const QUESTION_FORMAT_URL: &str = "([^"]+)";/.exec(
      read("crates/core/src/question.rs"),
    );
    expect(rust?.[1]).toBe(QUESTION_FORMAT_URL);
  });

  it.each(LINKING)("%s links the public specification", (file) => {
    expect(read(file)).toContain(QUESTION_FORMAT_URL);
  });

  it.each(MENTIONING)("%s mentions no other address of the specification", (file) => {
    for (const [link] of read(file).matchAll(SPEC_LINK)) {
      expect(link.replace(/#[\w-]+$/, "")).toBe(QUESTION_FORMAT_URL);
    }
  });

  it.each(["skill/agents-section.md", "skill/gitoodo-questions/SKILL.md"])(
    "%s no longer points into the repository for the specification",
    (file) => {
      expect(read(file)).not.toContain("`docs/question-format.md` in the Gitoodo repo");
    },
  );

  it("section anchors used by the skill exist in the specification", async () => {
    const { renderSpecMarkdown } = await import("../site/src/spec.ts");
    const ids = new Set(
      renderSpecMarkdown(read("docs/question-format.md")).headings.map((h) => h.id),
    );
    for (const file of MENTIONING) {
      for (const [link] of read(file).matchAll(SPEC_LINK)) {
        const anchor = /#([\w-]+)$/.exec(link)?.[1];
        if (anchor !== undefined) expect(ids, `${file}: #${anchor}`).toContain(anchor);
      }
    }
  });
});
