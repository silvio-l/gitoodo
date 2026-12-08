// Every native control, interactive role and screen landmark carries a stable data-testid (#337):
// UI automation and the audit's check matrix address elements by test id, never by text, so a new
// control or landmark without one is a gap.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));
const CONTROLS = new Set(["button", "input", "select", "textarea", "summary", "a"]);
/** Sectioning elements that are landmarks wherever they stand, or as soon as they carry a name. */
const LANDMARKS = new Set(["main", "nav", "header", "footer", "aside", "dialog"]);
const NAMED_LANDMARKS = new Set(["section", "form"]);
/** Roles a person operates or navigates by, on any element. */
const ROLES =
  /\brole="(button|link|tab|tabpanel|tablist|menu|menuitem|menuitemradio|menuitemcheckbox|dialog|alertdialog|switch|checkbox|radio|radiogroup|listbox|option|combobox|slider|spinbutton|textbox|searchbox|treeitem|navigation|main|region|complementary|banner|contentinfo|search)"/;
/** The app's own components that render a native control from their props. */
const COMPONENTS = new Set(["Button"]);

/** Source without comments, line numbers kept, so a tag named in a comment is not counted. */
function code(text: string): string {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\n]/g, " "))
    .replace(/^\s*\/\/.*$/gm, (comment) => comment.replace(/./g, " "));
}

function components(): string[] {
  return readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".tsx") && !file.includes(".test."))
    .map((file) => relative(src, join(src, file)).split("\\").join("/"));
}

/** Opening tags of controls, interactive roles and landmarks with their attribute text, braces respected. */
function controls(text: string): { tag: string; attrs: string; line: number }[] {
  const found: { tag: string; attrs: string; line: number }[] = [];
  for (const match of text.matchAll(/<([A-Za-z]+)\b/g)) {
    const tag = match[1] ?? "";
    const native = /^[a-z]/.test(tag);
    if (!native && !COMPONENTS.has(tag)) continue;
    let depth = 0;
    let end = match.index + match[0].length;
    for (; end < text.length; end++) {
      const char = text[end];
      if (char === "{") depth++;
      else if (char === "}") depth--;
      else if (char === ">" && depth === 0) break;
    }
    const attrs = text.slice(match.index + match[0].length, end);
    const named = attrs.includes("aria-label");
    const counted =
      !native ||
      CONTROLS.has(tag) ||
      LANDMARKS.has(tag) ||
      (NAMED_LANDMARKS.has(tag) && named) ||
      ROLES.test(attrs);
    if (!counted) continue;
    found.push({ tag, attrs, line: text.slice(0, match.index).split("\n").length });
  }
  return found;
}

describe("controls and landmarks have a test id", () => {
  it("finds the components", () => {
    expect(components()).toContain("views/shell/Shell.tsx");
  });

  it("gives every control, interactive role and landmark a data-testid", () => {
    const missing = components().flatMap((file) =>
      controls(code(readFileSync(join(src, file), "utf8")))
        // A spread passes the caller's data-testid through (Button, Input).
        .filter(({ attrs }) => !attrs.includes("data-testid") && !attrs.includes("{..."))
        .map(({ tag, line }) => `${file}:${String(line)} <${tag}>`),
    );
    expect(missing).toEqual([]);
  });
});

describe("the test id guard", () => {
  it("counts landmarks, named sections, roles and the Button component", () => {
    const text = [
      '<header className="a">',
      "<section aria-labelledby={id}>",
      '<section className="plain">',
      '<div role="alertdialog" aria-labelledby={id}>',
      '<div className="plain">',
      '<Button variant="secondary" onClick={close}>',
      "<Button {...rest}>",
      "{/* <main> in a comment */}",
    ].join("\n");
    expect(controls(code(text)).map(({ tag, line }) => `${tag}:${String(line)}`)).toEqual([
      "header:1",
      "section:2",
      "div:4",
      "Button:6",
      "Button:7",
    ]);
  });
});
