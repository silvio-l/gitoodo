// #1132: the onboarding names old labels as an example. Only the German texts may show a
// German label such as status:bereit; every other language shows the English alias
// (status:ready), which the alias table reads just the same.
import { describe, expect, it } from "vitest";

import { tables } from "./index";
import type { Lang } from "./define";

const OTHER = Object.keys(tables).filter((l) => l !== "de") as Lang[];

describe("label examples in the reader's language (#1132)", () => {
  it.each(OTHER)("%s names no German label", (language) => {
    const misses: string[] = [];
    for (const [ns, table] of Object.entries(tables[language])) {
      for (const [key, value] of Object.entries(table as Record<string, unknown>)) {
        if (/status:(bereit|blockiert|in-arbeit)/.test(JSON.stringify(value)))
          misses.push(`${ns}.${key}`);
      }
    }
    expect(misses).toEqual([]);
  });

  it.each(OTHER)("%s keeps an old label example in the onboarding", (language) => {
    expect(tables[language].onboarding.setupLabelsIntro).toContain("status:ready");
  });
});
