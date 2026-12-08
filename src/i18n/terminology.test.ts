// #1499: for the person a release is one thing, the "Release". That the forge keeps it as a
// milestone is said only where the forge itself matters (where a release is stored, a GitLab
// group, a forge field or step); "Meilenstein" in the sense of an achievement is another word.
// A new text that says "Meilenstein" or "milestone" elsewhere fails here.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { tables } from "./index";

/** Keys allowed to name the forge's milestone, each with why. */
const FORGE_TERM = new Set([
  // The tooltip of the release element: where a release is kept.
  "releaseMenu.storedAs",
  // GitLab group milestones are edited, closed and removed in the group.
  "releaseMenu.group",
  "releaseRemove.group",
  // The issue sheet's and the picker's forge field, which may hold sprints too.
  "board.sheetMilestone",
  "picker.groupMilestones",
  // A release step that closes the milestone on the forge, and the templates that list it.
  "releaseRun.kindCloseMilestone",
  "releaseSetup.setupTagOnlyHint",
  "releaseSetup.setupTagAndReleaseHint",
  "releaseSetup.setupReleaseSessionHint",
  // The guide explains once what a release is on the forge.
  "guide.releaseLead",
]);

/** Keys where the word means an achievement, not a release. */
const ACHIEVEMENT = new Set(["usage.measuredMilestones", "guide.overviewAchievements"]);

describe("one word for a release (#1499)", () => {
  it.each(["de", "en"] as const)("%s says milestone only where the forge matters", (language) => {
    const misses: string[] = [];
    for (const [ns, table] of Object.entries(tables[language])) {
      for (const [key, value] of Object.entries(table as Record<string, unknown>)) {
        const id = `${ns}.${key}`;
        if (FORGE_TERM.has(id) || ACHIEVEMENT.has(id)) continue;
        if (/meilenstein|milestone/i.test(JSON.stringify(value))) misses.push(id);
      }
    }
    expect(misses).toEqual([]);
  });
});

// #1091: one glossary term per concept and language for worker, repo and issue, as listed in
// docs/localisation.md → "Glossary". Spanish, Hindi and Chinese keep the loanword; a translation
// or a second spelling next to it showed two names for the same thing on one screen.

/** Search synonyms list other words on purpose, so the settings search finds them too. */
const isSynonym = (id: string) => id.startsWith("settingsNav.syn");

/** A Latin word as prose, not inside a placeholder, a path, a command or code. */
const latin = (word: string) => new RegExp(`(?<![{/\\w.@#\`<-])(?:${word})(?![}\\w/.\`>-])`);

/** Words that must not stand for the concept, per language. */
const NOT_THE_TERM: Partial<Record<keyof typeof tables, Record<string, RegExp[]>>> = {
  es: {
    // Word-start boundary so unrelated words like "coincidencia" ("agreement") do not match (#2404).
    worker: [/(?<!\p{L})trabajador/iu],
    issue: [/(?<!\p{L})incidencia/iu],
  },
  hi: {
    worker: [latin("[Ww]orkers?"), /कार्यकर्ता/],
    repo: [latin("[Rr]epos?"), /रेपो/],
    issue: [latin("[Ii]ssues?")],
  },
  "zh-Hans": {
    worker: [/工作进程|工作器|工作者/, latin("workers?|Workers")],
    repo: [/仓库|存储库/, latin("repos?|Repos")],
    issue: [/议题/, latin("issues?|Issues")],
  },
};

function strings(value: unknown): string[] {
  return typeof value === "string" ? [value] : Object.values(value as Record<string, string>);
}

describe("one word each for worker, repo and issue (#1091)", () => {
  it.each(Object.keys(NOT_THE_TERM) as (keyof typeof tables)[])(
    "%s keeps the glossary term",
    (language) => {
      const misses: string[] = [];
      for (const [ns, table] of Object.entries(tables[language])) {
        for (const [key, value] of Object.entries(table as Record<string, unknown>)) {
          const id = `${ns}.${key}`;
          if (isSynonym(id)) continue;
          for (const [concept, words] of Object.entries(NOT_THE_TERM[language] ?? {})) {
            for (const text of strings(value)) {
              const hit = words.find((word) => word.test(text));
              if (hit) misses.push(`${id} (${concept}): ${text.match(hit)?.[0]}`);
            }
          }
        }
      }
      expect([...new Set(misses)]).toEqual([]);
    },
  );

  it("flags Spanish incidencia without matching coincidencia (#2404)", () => {
    const issuePatterns = NOT_THE_TERM.es?.["issue"] ?? [];
    const matches = (text: string) => issuePatterns.some((word) => word.test(text));
    expect(matches("Nueva incidencia abierta")).toBe(true);
    expect(matches("Sin incidencias")).toBe(true);
    expect(matches("95 % de coincidencia con lo que ocurrió")).toBe(false);
    expect(matches("Sin coincidencias")).toBe(false);
  });
});

// #1409: Arabic says "طلب سحب" (plural "طلبات سحب", dual "طلبا/طلبَي سحب") for a pull
// request, the term Arabic developer tools use; "طلب دمج" is GitLab's merge request and
// mixed the two up. Compact badges keep the Latin abbreviation "PR", as English does.
// The glossary is in docs/localisation.md → "Glossary".
/** Keys whose Arabic text is the bare abbreviation "PR", like their English one. */
const PR_BADGE = new Set([
  "control.rowPull",
  "dashboard.itemPull",
  "repoItems.kindPull",
  "chatTriggers.kindPull",
]);

/** A pull request in Arabic: any form of طلب (with a prefix) before (ال)سحب. */
const AR_PULL = /طلب\S*\s+(ال)?سحب/;
/** Words for it that must not come back: "طلب دمج", a transliteration, Latin words. */
const AR_PULL_WRONG = /طلب\S*\s+(ال)?دمج|بول\s*ري?كو?ي?ست|pull\s*-?requests?|\bPRs?\b/i;

describe("one Arabic word for a pull request (#1409)", () => {
  const ar = tables.ar as unknown as Record<string, Record<string, unknown>>;
  const en = tables.en as unknown as Record<string, Record<string, unknown>>;
  const entries = Object.entries(ar).flatMap(([ns, table]) =>
    Object.entries(table).map(([key, value]) => ({
      id: `${ns}.${key}`,
      arText: JSON.stringify(value),
      enText: JSON.stringify(en[ns]?.[key] ?? ""),
    })),
  );

  it("never uses another word", () => {
    const misses = entries
      .filter(({ id, arText }) => !PR_BADGE.has(id) && AR_PULL_WRONG.test(arText))
      .map(({ id }) => id);
    expect(misses).toEqual([]);
  });

  it("says طلب سحب wherever English names a pull request", () => {
    const misses = entries
      .filter(({ id, enText }) => !PR_BADGE.has(id) && /pull[ -]requests?|\bPRs?\b/i.test(enText))
      .filter(({ arText }) => !AR_PULL.test(arText))
      .map(({ id }) => id);
    expect(misses).toEqual([]);
  });

  it("keeps the badges at the abbreviation", () => {
    for (const id of PR_BADGE) {
      const hit = entries.find((entry) => entry.id === id);
      expect(hit?.arText, id).toMatch(/\bPR\b/);
    }
  });
});

// #2718: German names the device "Smartphone", not the colloquial "Handy", in the app, the phone
// app, its store listings, the landing page and the docs. Internal names (paths, identifiers)
// keep their wording; the settings search lists "Handy" as a synonym so it still finds the page.

/** Keys that list "Handy" on purpose: search synonyms. */
const HANDY_SYNONYM = new Set(["mobile.synonyms"]);

const HANDY = /handy/i;

const root = fileURLToPath(new URL("../../", import.meta.url));

/** Every file below `dir` whose slash-separated repository path matches `keep`. */
function files(dir: string, keep: RegExp): string[] {
  return readdirSync(join(root, dir), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(root, join(entry.parentPath, entry.name)).split(sep).join("/"))
    .filter((path) => keep.test(path));
}

/** German texts outside the app's tables: landing page, docs, store listings, phone app. */
const GERMAN_FILES = [
  "site/src/copy/de.ts",
  ...files("site/docs/pages/de", /\.md$/),
  ...files("fastlane/metadata", /\/de-DE\/[^/]+\.txt$/),
  ...files("src-mobile/gen/apple", /\/de\.lproj\/[^/]+\.strings$/),
];

describe("German says Smartphone, not Handy (#2718)", () => {
  it("in the app's texts", () => {
    const misses: string[] = [];
    for (const [ns, table] of Object.entries(tables.de)) {
      for (const [key, value] of Object.entries(table as Record<string, unknown>)) {
        const id = `${ns}.${key}`;
        if (HANDY_SYNONYM.has(id)) continue;
        if (HANDY.test(JSON.stringify(value))) misses.push(id);
      }
    }
    expect(misses).toEqual([]);
  });

  it("in the landing page, docs, store listings and phone app", () => {
    expect(GERMAN_FILES).toContain(
      "src-mobile/gen/apple/gitoodo-mobile_iOS/de.lproj/InfoPlist.strings",
    );
    expect(GERMAN_FILES.some((path) => path.startsWith("fastlane/"))).toBe(true);
    expect(GERMAN_FILES.some((path) => path.startsWith("site/docs/"))).toBe(true);
    const misses = GERMAN_FILES.flatMap((path) =>
      readFileSync(join(root, path), "utf8")
        .split("\n")
        .flatMap((line, index) => (HANDY.test(line) ? [`${path}:${index + 1}`] : [])),
    );
    expect(misses).toEqual([]);
  });
});
