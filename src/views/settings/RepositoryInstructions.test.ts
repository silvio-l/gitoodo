import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LANGS, setLanguage } from "../../i18n";
import { RepositoryInstructionsText } from "./RepositoryInstructions";

const titles = {
  de: "Teststrategie",
  en: "Test strategy",
  "zh-Hans": "测试策略",
  hi: "परीक्षण रणनीति",
  es: "Estrategia de pruebas",
  ar: "استراتيجية الاختبار",
};

describe("repository instructions", () => {
  for (const lang of LANGS) {
    it(`shows ${lang} defaults with and without repository instructions`, () => {
      setLanguage(lang);
      try {
        const source = {
          path: "AGENTS.md",
          text: "Run the contract suite before merging.",
          local: false,
        };
        const withRules = renderToStaticMarkup(
          createElement(RepositoryInstructionsText, { sources: [source] }),
        );
        const withoutRules = renderToStaticMarkup(
          createElement(RepositoryInstructionsText, { sources: [] }),
        );
        for (const html of [withRules, withoutRules]) {
          expect(html).toContain(titles[lang]);
          expect(html).toContain(">CI</p>");
        }
        expect(withRules).toContain("AGENTS.md");
        expect(withRules).toContain(source.text);
        expect(withoutRules).not.toContain(source.text);
      } finally {
        setLanguage("en");
      }
    });
  }
});
