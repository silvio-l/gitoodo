import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";

import { setLanguage, t, tIn, LANGS, type Lang } from "../../i18n";
import { ENTRY_LABELS, searchSettings, searchTerms } from "./structure";
import { UsageRow } from "./UsageRow";

/** The switch's own label: the first text of its row, before the hint. */
function switchLabel(html: string): string | undefined {
  return /class="list-row__label">([^<]*)</u.exec(html)?.[1];
}

describe("usage statistics row (#1328)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it.each(LANGS)("names its switch with the label a search hit shows (%s)", (lang: Lang) => {
    setLanguage(lang);
    const html = renderToStaticMarkup(createElement(UsageRow));
    expect(switchLabel(html)).toBe(t(ENTRY_LABELS.usage));
    // The invitation to help stays on the page, leading the hint.
    expect(html).toContain(t("usage.switchLabel"));
  });

  const find = (lang: "de" | "en", query: string) =>
    searchSettings(
      query,
      (["usage", "about", "log"] as const).map((id) => ({
        id,
        label: tIn(lang, ENTRY_LABELS[id]),
        group: "",
        keywords: searchTerms(
          id,
          (key) => tIn(lang, key),
          (key) => tIn("en", key),
        ),
      })),
    ).map((hit) => hit.id);

  it.each([
    ["de", "Nutzung"],
    ["de", "Nutzungsstatistik"],
    ["de", "Telemetrie"],
    ["de", "Nutzungsdaten"],
    ["de", "Datenschutz"],
    ["en", "telemetry"],
    ["en", "usage data"],
    ["en", "privacy"],
    ["en", "analytics"],
  ] as const)("%s: %s finds the usage statistics", (lang, query) => {
    expect(find(lang, query)).toContain("usage");
  });
});
