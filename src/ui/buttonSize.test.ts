// Text actions of one level look alike (#1107): every text action is the app's `Button`
// (`.button` in tokens.css: 28px, `--text-md`, medium), and no view gives a `Button` its own height
// or type. Before, the steering buttons, the terminal entry and the header's stop drew their own
// raw <button> at 32px/12px or as a 12px pill, and the release cut and the filter toggles shrank
// the Button's type to 12px, so actions side by side differed in height and type.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));
const files = readdirSync(src, { recursive: true, encoding: "utf8" });
const read = (file: string): string => readFileSync(join(src, file), "utf8");

/** The declarations that set a button's height or type. */
const SIZE = /(?:^|;)\s*(font-size|font-weight|min-height|height|line-height)\s*:/g;

/**
 * Buttons that keep a size of their own on purpose, each in an area without other text actions:
 * the reset sits in the row of 24px filter chips and matches them; the send button matches the
 * height of the composer's field beside it.
 */
const OWN_SIZE = new Set(["filter-chips__reset", "detail-send"]);

/** The class names views put on a `Button` (static parts of `className`). */
function buttonClasses(): Set<string> {
  const classes = new Set<string>();
  for (const file of files.filter((f) => f.endsWith(".tsx") && !f.includes(".test."))) {
    const text = read(file);
    for (const match of text.matchAll(/<Button\b/g)) {
      const rest = text.slice(match.index, match.index + 2000);
      const tag = rest.slice(0, rest.search(/\/>|>\s*[\n{<A-Za-z]/));
      const name = /className=(?:"([^"]+)"|\{`([^`]+)`\}|\{"([^"]+)"\})/.exec(tag);
      const value = name?.[1] ?? name?.[2] ?? name?.[3] ?? "";
      for (const cls of value.match(/[a-z][\w-]*/g) ?? []) classes.add(cls);
    }
  }
  return classes;
}

/** Rules outside tokens.css whose subject is a `Button` class and that size the button. */
function sizedButtonRules(classes: Set<string>): string[] {
  const found: string[] = [];
  for (const file of files.filter((f) => f.endsWith(".css") && !f.endsWith("tokens.css"))) {
    const css = read(file).replace(/\/\*[\s\S]*?\*\//g, "");
    for (const [, selector = "", body = ""] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const subject = selector
        .split(",")
        .flatMap(
          (part) =>
            (
              part
                .trim()
                .split(/[\s>+~]+/)
                .at(-1) ?? ""
            ).match(/\.[\w-]+/g) ?? [],
        )
        .map((cls) => cls.slice(1))
        .filter((cls) => classes.has(cls) && !OWN_SIZE.has(cls));
      const props = [...body.matchAll(SIZE)].map((m) => m[1]);
      if (subject.length > 0 && props.length > 0) {
        found.push(`${file}: ${selector.trim().replace(/\s+/g, " ")} { ${props.join(", ")} }`);
      }
    }
  }
  return found;
}

describe("one size for the app's text actions (#1107)", () => {
  const classes = buttonClasses();

  it("finds the classes views put on a Button", () => {
    for (const cls of [
      "orch-steer__button",
      "board-terminal",
      "header__stop",
      "release-row__cut",
      "filter-bar__toggle",
    ]) {
      expect(classes).toContain(cls);
    }
  });

  it("gives the Button its own type size instead of the surrounding text's", () => {
    const rule = /\n\.button \{([^}]*)\}/.exec(read("ui/tokens.css"))?.[1] ?? "";
    expect(rule).toMatch(/font-size:\s*var\(--text-md\)/);
    expect(rule).toMatch(/min-height:\s*28px/);
  });

  it("leaves height and type of a Button to tokens.css", () => {
    expect(sizedButtonRules(classes)).toEqual([]);
  });

  it("draws the board's and the header's text actions with the Button, not a raw <button>", () => {
    for (const [file, cls] of [
      ["views/dashboard/SteeringControls.tsx", "orch-steer__button"],
      ["views/dashboard/OrchestratorView.tsx", "orch-steer__button"],
      ["views/dashboard/OrchestratorView.tsx", "board-terminal"],
      ["ui/Header.tsx", "header__stop"],
      ["ui/FilterBar.tsx", "filter-bar__toggle"],
    ] as const) {
      // A raw <button> whose class attribute names the class, before its tag ends.
      const raw = new RegExp(
        `<button\\b(?:(?!<\\/?[bB]utton\\b)[^])*?className=[^\\n]*\\b${cls}\\b`,
      );
      expect(raw.test(read(file)), `${file}: ${cls}`).toBe(false);
    }
  });
});
