import { describe, expect, it } from "vitest";

import { LANGS, tFor } from "./index";

/** WCAG 2.5.3 (#1092): the footer button's accessible name starts with its visible "Limits: …". */
describe("limits button label (#1092)", () => {
  it.each(LANGS)("the accessible name starts with the visible text in %s", (lang) => {
    const summary = "5 18 %";
    const visible = tFor(lang, "limits.bar", { summary });
    const name = tFor(lang, "limits.open", { summary });
    expect(name.startsWith(visible)).toBe(true);
  });
});
