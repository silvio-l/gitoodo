import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { ListDetail } from "./ListDetail";

function render(listHidden: boolean): string {
  return renderToStaticMarkup(
    createElement(ListDetail, {
      list: createElement("p", null, "sections"),
      detail: createElement("p", null, "page"),
      testId: "split",
      widthId: "split-test",
      narrow: true,
      listHidden,
    }),
  );
}

describe("list and detail", () => {
  it("shows list, divider and detail side by side", () => {
    const html = render(false);
    expect(html).toContain('data-testid="listdetail-splitter"');
    expect(html).not.toMatch(/data-testid="split-list"[^>]*hidden/);
    expect(html).toMatch(/grid-template-columns:\d+px 1px minmax\(0, 1fr\)/);
  });

  // A long page (token wizard, setup assistant) takes the whole width (#1343).
  it("folds the list away and gives the detail the whole width", () => {
    const html = render(true);
    expect(html).not.toContain("listdetail-splitter");
    expect(html).toMatch(/data-testid="split-list"[^>]*hidden/);
    expect(html).toContain("grid-template-columns:minmax(0, 1fr)");
    expect(html).toContain("page");
  });
});
