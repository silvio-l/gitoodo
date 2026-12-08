// Forge lists must agree between onboarding, empty states, landing page and README (#714):
// Forgejo, Gitea and GitHub everywhere; GitLab wherever accounts are connected and in the landing
// page summaries, because the orchestrator runs on GitLab too (`crates/core/src/forge/gitlab.rs`).

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { LANGS, tables } from "../../src/i18n/index";
import { ar } from "./copy/ar";
import { de } from "./copy/de";
import { en } from "./copy/en";
import { es } from "./copy/es";
import { hi } from "./copy/hi";
import { zhHans } from "./copy/zh-Hans";

const SITE = { de, en, es, hi, ar, "zh-Hans": zhHans } as const;
const CORE = ["Forgejo", "Gitea", "GitHub"] as const;
const ALL = [...CORE, "GitLab"] as const;

function mentionsAll(text: string, forges: readonly string[]): string[] {
  return forges.filter((forge) => !text.includes(forge));
}

describe("forge lists (#714)", () => {
  for (const lang of LANGS) {
    it(`agree in ${lang}`, () => {
      const t = tables[lang];
      const site = SITE[lang];
      const faq = site.faq.items.find((item) => item.a.includes("Forgejo"));
      expect(faq).toBeDefined();
      // Where accounts are connected: every forge, GitLab included.
      expect(mentionsAll(t.onboarding.accountText, ALL)).toEqual([]);
      expect(mentionsAll(t.questions.noAccountText, ALL)).toEqual([]);
      expect(mentionsAll(t.dashboard.noAccountText, ALL)).toEqual([]);
      expect(mentionsAll(faq?.a ?? "", ALL)).toEqual([]);
      // Orchestrator-first summary: every forge the orchestrator runs on. The hero eyebrow names
      // the product type instead (site/TASTE.md, 2026-11-19); the forges stay in the works-with
      // strip under the hero.
      expect(mentionsAll(site.meta.description, ALL)).toEqual([]);
    });
  }

  it("agree in the README", () => {
    const intro = readFileSync(new URL("../../README.md", import.meta.url), "utf8").slice(0, 600);
    expect(mentionsAll(intro, ALL)).toEqual([]);
  });
});
