// Settings rows in a narrow page column (#1162): the shared `.chip` rule comes later in the
// bundle than Settings.css, so an override with a single class loses to it (nowrap, shrink,
// 45 % cap). The machine suggestion chips keep their text only with the more specific selector.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const css = readFileSync(join(root, "src/views/settings/Settings.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);

function block(selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThan(-1);
  return css.slice(at, css.indexOf("}", at));
}

describe("settings rows in a narrow column", () => {
  it("suggestion chips outrank the shared chip rule and wrap instead of an ellipsis", () => {
    expect(css).not.toMatch(/^\.machine-suggest__chip \{/m);
    const chip = block(".machine-suggest__chips > .machine-suggest__chip");
    expect(chip).toContain("white-space: normal");
    expect(chip).toContain("flex-shrink: 0");
    expect(chip).toContain("max-width: 100%");
    expect(block(".machine-suggest__chips")).toContain("flex: 0 0 auto");
  });

  it("per-machine selects keep to their row", () => {
    expect(block(".host-max-workers__select")).toContain("max-width: 100%");
    expect(block(".host-fields")).toContain(
      "grid-template-columns: minmax(0, max-content) minmax(0, max-content)",
    );
  });

  it("dispatcher login rows wrap", () => {
    expect(block(".dispatcher-quiet__entry")).toContain("flex-wrap: wrap");
  });
});

describe("the add-machine assistant card", () => {
  it("outranks the shared card rule so its padding applies", () => {
    expect(css).not.toMatch(/^\.remote-assistant \{/m);
    expect(block(".card.remote-assistant")).toContain("padding: var(--space-4)");
    expect(block(".card.remote-assistant > * + *")).toContain("border-block-start: 0");
  });
});
