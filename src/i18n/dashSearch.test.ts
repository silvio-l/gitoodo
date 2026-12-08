import { describe, expect, it } from "vitest";

import { LANGS, tables } from "./index";

const OVERVIEW = /Überblick|overview|总览|resumen|अवलोकन|النظرة العامة/i;
// The glossary term for "issue" (docs/localisation.md, #1091): Hindi writes it in Devanagari,
// Chinese without a plural.
const ISSUES = /issue|इश्यू/i;

describe("dashSearch", () => {
  it.each(LANGS)(
    "%s: search name and empty text name the Issues page, not the overview (#1102)",
    (lang) => {
      const table = tables[lang].dashSearch as Record<string, string>;
      for (const key of ["label", "emptyText"]) {
        expect(table[key], `${lang}.${key}`).not.toMatch(OVERVIEW);
      }
      expect(table["label"]).toMatch(ISSUES);
    },
  );
});
