import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import { SearchBar } from "./SearchBar";
import { EMPTY_QUICK_FILTER } from "./search";

describe("dashboard search status (#1101)", () => {
  const render = (status: string | null) => {
    setLanguage("de");
    return renderToStaticMarkup(
      createElement(SearchBar, {
        filter: { ...EMPTY_QUICK_FILTER, query: "dom" },
        onChange: () => undefined,
        repos: [],
        status,
      }),
    );
  };

  it("announces the count in a polite status region", () => {
    const html = render("2 von 5 Einträgen");
    expect(html).toMatch(/role="status"[^>]*aria-live="polite"[^>]*>2 von 5 Einträgen</);
  });

  it("keeps an empty status region while no filter is active", () => {
    expect(render(null)).toMatch(/role="status"[^>]*><\/span>/);
  });
});
