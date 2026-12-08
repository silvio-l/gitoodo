import { describe, expect, it } from "vitest";

import { LANGS, pluralForm, tables, tIn, type MessageKey } from "./index";
import type { Plural } from "./define";

/**
 * One word for "needs you" (#919): the header, the sidebar's "?" mark, the repo and status views
 * and the overview name the state the same way in every language.
 */
const LABELS: readonly MessageKey[] = [
  "overview.issueWaiting",
  "overview.needsYou",
  "dashboard.statusNeedsUser",
  "dashboard.groupBySignal",
  "health.stateNeedsYou",
  "health.attentionTitle",
];

/** The words of the state as the header's count says it, per language. */
const TERM: Readonly<Record<string, string>> = {
  de: "braucht dich",
  en: "needs you",
  es: "te necesita",
  ar: "يحتاجك",
  hi: "आपकी ज़रूरत है",
  "zh-Hans": "需要你",
};

describe("needs you (#919)", () => {
  it.each(LANGS)("names the state with one label in %s", (lang) => {
    const labels = LABELS.map((key) => tIn(lang, key).toLocaleLowerCase(lang));
    expect(new Set(labels).size, labels.join(" | ")).toBe(1);
    expect(labels[0]).toBe(TERM[lang]);
  });

  it.each(LANGS)("the header's count and the sidebar's count use the same words in %s", (lang) => {
    const table = tables[lang] as unknown as Record<string, Record<string, unknown>>;
    for (const [ns, key] of [
      ["shell", "overallNeeds"],
      ["overview", "workWaiting"],
      ["overview", "needsMark"],
      ["board", "workWaiting"],
    ] as const) {
      const plural = table[ns]?.[key] as Plural;
      const one = pluralForm(lang, plural, 1);
      const many = pluralForm(lang, plural, 5);
      // Arabic and Hindi bend the verb with the number; the stem stays.
      const stem = lang === "ar" ? "تاج" : lang === "hi" ? "ज़रूरत" : lang === "de" ? "dich" : "";
      if (stem !== "") {
        expect(one, `${ns}.${key}`).toContain(stem);
        expect(many, `${ns}.${key}`).toContain(stem);
      } else {
        const word = lang === "en" ? "need" : lang === "es" ? "necesit" : "需要你";
        expect(one, `${ns}.${key}`).toContain(word);
        expect(many, `${ns}.${key}`).toContain(word);
      }
    }
  });

  it("no state text says 'waiting for you' any more", () => {
    for (const lang of ["de", "en"] as const) {
      const table = tables[lang] as unknown as Record<string, Record<string, unknown>>;
      const all = JSON.stringify(
        LABELS.map((key) => {
          const [ns, name] = key.split(".") as [string, string];
          return table[ns]?.[name];
        }),
      );
      expect(all).not.toMatch(/wartet auf dich|waiting for you|waits for you/i);
    }
  });
});
