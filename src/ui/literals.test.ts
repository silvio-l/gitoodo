// Colours, shadows and type sizes come from src/ui/tokens.css (#337): a literal in a component
// stylesheet would skip dark mode, high contrast and the documented type scale.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));
const TOKENS = "ui/tokens.css";
/** Payment brand colours, fixed by their guidelines (see the comment in the file). */
const BRAND_COLOURS = "views/support/Support.css";

function stylesheets(): string[] {
  return readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".css"))
    .map((file) => relative(src, join(src, file)).split("\\").join("/"));
}

/** Declarations only: comments name issues such as "#337", which look like hex colours. */
function code(file: string): string[] {
  const text = readFileSync(join(src, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  return text.split("\n");
}

describe("component stylesheets use tokens", () => {
  it("finds the stylesheets", () => {
    expect(stylesheets()).toContain(TOKENS);
  });

  it("have no colour literals outside the token file", () => {
    const hits = stylesheets()
      .filter((file) => file !== TOKENS && file !== BRAND_COLOURS)
      .flatMap((file) =>
        code(file)
          .filter((line) => /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?)\(/i.test(line))
          .map((line) => `${file}: ${line.trim()}`),
      );
    expect(hits).toEqual([]);
  });

  it("have no absolute font sizes outside the token file", () => {
    const hits = stylesheets()
      .filter((file) => file !== TOKENS)
      .flatMap((file) =>
        code(file)
          .filter((line) => /font-size:\s*[\d.]+(?:px|pt|rem)\b/i.test(line))
          .map((line) => `${file}: ${line.trim()}`),
      );
    expect(hits).toEqual([]);
  });

  // One focus indicator everywhere (#337): a ring in a signal or text colour reads as a state, and
  // in the text colour it matched the selected border of the agent session choices.
  it("draw focus outlines only with the shared focus ring", () => {
    const found = stylesheets()
      .filter((file) => file !== TOKENS)
      .flatMap((file) =>
        code(file)
          .map((line, i) => ({ line: line.trim(), at: `${file}:${String(i + 1)}` }))
          .filter(({ line }) => line.startsWith("outline:"))
          .filter(
            ({ line }) =>
              !/^outline:\s*(var\(--focus-ring\)|none|0|2px solid transparent);/.test(line),
          )
          .map(({ at, line }) => `${at} ${line}`),
      );
    expect(found).toEqual([]);
  });
});

// Fields are recognisable as fields (#1046, WCAG 1.4.11 and 1.4.3): an input, select or text
// area draws its edge with --color-field-border (3:1 in every theme), never with the decorative
// --color-border or --color-border-strong, and a text field that styles its own edge also sets
// its placeholder in --color-text-muted (the engine's default grey is 2.35:1 on white).
describe("fields keep their contrast", () => {
  const views = readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".tsx") && !file.includes(".test."))
    .map((file) => readFileSync(join(src, file), "utf8"));

  /** Class names on fields in the markup, and which of them show a placeholder. */
  const fieldClasses = new Set<string>();
  const textClasses = new Set<string>();
  /** The attributes of the tag that starts at `from`, braces and arrows inside them skipped. */
  const attributes = (view: string, from: number) => {
    let depth = 0;
    let i = from;
    for (; i < view.length; i++) {
      const ch = view[i];
      if (ch === "{") depth++;
      else if (ch === "}") depth--;
      else if (ch === ">" && depth === 0) break;
    }
    return view.slice(from, i);
  };
  for (const view of views) {
    for (const m of view.matchAll(/<(input|select|textarea|SearchField)\b/g)) {
      const tag = m[1] ?? "";
      const attrs = attributes(view, m.index + m[0].length);
      const name = /className="([^"]+)"/.exec(attrs)?.[1];
      if (name === undefined) continue;
      const classes = name.split(/\s+/).filter((c) => c !== "");
      // The shared .input look brings its own placeholder colour.
      const typed = /\bplaceholder=/.test(attrs) && !classes.includes("input");
      for (const c of classes) {
        if (c === "input") continue;
        fieldClasses.add(c);
        if (typed && tag !== "select") textClasses.add(c);
      }
    }
  }

  const rules = stylesheets()
    .filter((file) => file !== TOKENS)
    .flatMap((file) =>
      [
        ...readFileSync(join(src, file), "utf8")
          .replace(/\/\*[\s\S]*?\*\//g, "")
          .matchAll(/([^{}]+)\{([^{}]*)\}/g),
      ].map((m) => ({ file, selectors: (m[1] ?? "").trim().split(/\s*,\s*/), body: m[2] ?? "" })),
    );

  /** The class or element a selector styles, its pseudo parts dropped. */
  const subject = (selector: string) => selector.split(/[\s>+~]+/).pop() ?? "";
  const names = (part: string) =>
    [...part.matchAll(/\.([\w-]+)/g)].map((m) => m[1] ?? "").filter((c) => c !== "");
  const isField = (selector: string) => {
    // Cells of a table draw their own grid (#1046 leaves them be).
    if (/\b(td|th)\b|__cell\b/.test(selector)) return false;
    const part = subject(selector);
    if (part.includes("::")) return false;
    return /^(input|select|textarea)\b/.test(part) || names(part).some((c) => fieldClasses.has(c));
  };

  it("finds fields in the markup", () => {
    expect(fieldClasses).toContain("guide__input");
    expect(textClasses).toContain("dash-search__input");
  });

  it("draw their edge with the field border token", () => {
    const hits = rules.flatMap(({ file, selectors, body }) =>
      /\bborder(?:-[\w-]+)?:[^;]*var\(--color-border(?:-strong)?\)/.test(body)
        ? selectors.filter(isField).map((s) => `${file}: ${s}`)
        : [],
    );
    expect(hits).toEqual([]);
  });

  it("colour the placeholder of text fields that style their own edge", () => {
    const placeholders = new Set(
      rules.flatMap(({ selectors }) =>
        selectors.filter((s) => s.endsWith("::placeholder")).flatMap((s) => names(subject(s))),
      ),
    );
    const missing = new Set(
      rules.flatMap(({ file, selectors, body }) =>
        /\bborder:/.test(body)
          ? selectors
              .filter((s) => !s.includes(":"))
              .flatMap((s) => names(subject(s)))
              .filter((c) => textClasses.has(c) && !placeholders.has(c))
              .map((c) => `${file}: .${c}`)
          : [],
      ),
    );
    expect([...missing]).toEqual([]);
  });
});
