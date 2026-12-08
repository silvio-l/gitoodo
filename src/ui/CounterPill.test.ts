import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { CounterPill, counterLabel } from "./CounterPill";

describe("counter pill cap (#1389)", () => {
  it("shows up to 999 in full and caps above", () => {
    expect(counterLabel(999)).toBe("999");
    expect(counterLabel(1500)).toBe("999+");
  });
  it("keeps the full number in the title when capped", () => {
    const html = renderToStaticMarkup(createElement(CounterPill, { count: 1500 }));
    expect(html).toContain("999+");
    expect(html).toContain('title="1500"');
  });
});
