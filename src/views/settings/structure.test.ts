import { describe, expect, it } from "vitest";
import { tIn } from "../../i18n";
import {
  DETAIL_PAGES,
  LAYOUT,
  SEARCH_TERMS,
  SETTINGS_GROUPS,
  entryShown,
  groupOf,
  isAdvanced,
  matchesQuery,
  searchSettings,
  searchSection,
  searchTerms,
  settingsTarget,
  type SearchItem,
} from "./structure";

describe("settings layout", () => {
  it("places permissions in General on macOS, including the App Store build", () => {
    expect(LAYOUT.general.common).toContain("permissions");
    expect(settingsTarget("permissions")).toEqual({ kind: "detail", page: "permissions" });
    expect(entryShown("permissions", "direct", "macos")).toBe(true);
    expect(entryShown("permissions", "orchestrator", "windows")).toBe(false);
    expect(entryShown("permissions", "direct", "other")).toBe(false);
    expect(entryShown("permissions", "direct")).toBe(false);
  });

  it("places every detail page in exactly one group", () => {
    const placed = SETTINGS_GROUPS.flatMap((g) => [...LAYOUT[g].common, ...LAYOUT[g].advanced]);
    expect(new Set(placed).size).toBe(placed.length);
    for (const page of DETAIL_PAGES) expect(placed).toContain(page);
    expect(groupOf("hosts")).toBe("automation");
    expect(groupOf("chat")).toBe("notifications");
    expect(groupOf("about")).toBe("general");
    expect(groupOf("mode")).toBe("automation");
    expect(groupOf("skill")).toBe("agents");
    expect(isAdvanced("skill")).toBe(false);
    expect(isAdvanced("leitstand")).toBe(true);
    expect(isAdvanced("repos")).toBe(false);
  });
});

describe("settingsTarget", () => {
  it("maps detail ids, group ids, old sections and unknown ids", () => {
    expect(settingsTarget(null)).toEqual({ kind: "main" });
    expect(settingsTarget("dispatcher")).toEqual({ kind: "detail", page: "dispatcher" });
    expect(settingsTarget("agents")).toEqual({ kind: "group", group: "agents" });
    expect(settingsTarget("automation")).toEqual({ kind: "group", group: "automation" });
    expect(settingsTarget("mode")).toEqual({ kind: "detail", page: "mode" });
    expect(settingsTarget("skill")).toEqual({ kind: "detail", page: "skill" });
    expect(settingsTarget("sections")).toEqual({ kind: "group", group: "agents" });
    expect(settingsTarget("system")).toEqual({ kind: "group", group: "general" });
    expect(settingsTarget("backup")).toEqual({ kind: "group", group: "general", focus: "backup" });
    expect(settingsTarget("nope")).toEqual({ kind: "main" });
  });

  it("opens the page that took over a merged page", () => {
    expect(settingsTarget("aiLanguage")).toEqual({ kind: "detail", page: "language" });
    expect(settingsTarget("interval")).toEqual({ kind: "detail", page: "views" });
    expect(settingsTarget("setup")).toEqual({ kind: "detail", page: "mode" });
    expect(settingsTarget("help")).toEqual({ kind: "detail", page: "help" });
    expect(settingsTarget("about")).toEqual({ kind: "detail", page: "about" });
    expect(settingsTarget("rating")).toEqual({
      kind: "group",
      group: "notifications",
      focus: "rating",
    });
  });
});

describe("searchSettings", () => {
  const items: SearchItem[] = [
    { id: "notifications", label: "Benachrichtigungen", group: "Benachrichtigungen & Feedback" },
    { id: "theme", label: "Erscheinungsbild", group: "Allgemein", value: "Dunkel" },
    { id: "shortcut", label: "Globales Tastenkürzel", group: "Allgemein" },
    { id: "views", label: "Wartende Ansichten", group: "Konten & Repos" },
    { id: "language", label: "Idioma de la interfaz", group: "General" },
  ];
  const ids = (query: string) => searchSettings(query, items).map((i) => i.id);

  it("finds by label, value and group, ignoring case and diacritics", () => {
    expect(ids("")).toEqual([]);
    expect(ids("  ")).toEqual([]);
    expect(ids("TASTENKURZEL")).toEqual(["shortcut"]);
    expect(ids("dunkel")).toEqual(["theme"]);
    expect(ids("allgemein kürzel")).toEqual(["shortcut"]);
    expect(ids("xyz")).toEqual([]);
  });

  it("finds an entry by the keywords of a page merged into it", () => {
    const merged: SearchItem[] = [
      { id: "language", label: "Sprache", group: "Allgemein", keywords: "KI-Sprache" },
    ];
    expect(searchSettings("ki-sprache", merged).map((i) => i.id)).toEqual(["language"]);
  });

  it("ranks label prefix before word prefix before substring", () => {
    const ranked: SearchItem[] = [
      { id: "log", label: "Protokoll und Abgleich", group: "G" },
      { id: "repos", label: "Repos & Abgleich", group: "G" },
      { id: "skill", label: "Abgleich", group: "G" },
      { id: "views", label: "Ansichten", group: "Abgleich" },
    ];
    expect(searchSettings("abgl", ranked).map((i) => i.id)).toEqual([
      "skill",
      "log",
      "repos",
      "views",
    ]);
  });

  it("ranks an own-text hit before a hit through the shared group name (#1127)", () => {
    const group = "Accounts & repositories";
    const siblings: SearchItem[] = [
      { id: "accounts", label: "Accounts", group, keywords: "account login" },
      { id: "repos", label: "Repos", group, keywords: "repository repositories repo" },
    ];
    expect(searchSettings("repositories", siblings).map((i) => i.id)).toEqual([
      "repos",
      "accounts",
    ]);
  });
});

describe("search terms", () => {
  it("finds the clone folder by the onboarding's working-copies words (#1133)", () => {
    const en = (key: string): string =>
      ({
        "copies.title": "Where should Gitoodo keep its working copies?",
        "copies.cloneRoot": "Folder for new copies",
      })[key] ?? "";
    const words = searchTerms("dispatcher", en, en);
    expect(words).toContain("working copies");
    expect(words).toContain("copies");
  });

  // Fake catalogues: the shown language and English differ, so both sources are visible.
  const shown = (key: string): string =>
    ({
      "settings.themeDark": "Oscuro",
      "settings.themeLight": "Claro",
      "settingsNav.synTheme": "aspecto apariencia",
      "settingsNav.synLanguage": "idioma",
    })[key] ?? "";
  const english = (key: string): string =>
    ({
      "settings.themeDark": "Dark",
      "settings.themeLight": "Light",
      "settingsNav.synTheme": "theme appearance dark Design",
      "settingsNav.synLanguage": "language locale",
    })[key] ?? "";
  const items: SearchItem[] = (["theme", "language", "log"] as const).map((id) => ({
    id,
    label: id === "theme" ? "Apariencia" : id === "language" ? "Idioma" : "Registro",
    group: "General",
    value: "Auto",
    keywords: searchTerms(id, shown, english),
  }));
  const find = (query: string) => searchSettings(query, items).map((hit) => hit.id);

  it("finds entries by option names, synonyms and English words in any language", () => {
    expect(find("dark")).toEqual(["theme"]);
    expect(find("oscuro")).toEqual(["theme"]);
    expect(find("Design")).toEqual(["theme"]);
    expect(find("locale")).toEqual(["language"]);
    expect(find("idioma")).toEqual(["language"]);
    expect(find("aspecto")).toEqual(["theme"]);
  });

  it("drops repeated words and has terms only for known keys", () => {
    expect(searchTerms("theme", english, english).split(" ")).toEqual([
      "Light",
      "Dark",
      "theme",
      "appearance",
      "dark",
      "Design",
    ]);
    expect(searchTerms("help", shown, english)).toBe("");
    for (const keys of Object.values(SEARCH_TERMS)) expect(keys.length).toBeGreaterThan(0);
  });
});

describe("searchSettings with the shipped catalogues", () => {
  const rows = (lang: "en" | "de") =>
    (["theme", "language"] as const).map((id) => ({
      id,
      label: id === "theme" ? (lang === "en" ? "Appearance" : "Darstellung") : "Language",
      group: "General",
      value: lang === "en" ? "System" : "System",
      keywords: searchTerms(
        id,
        (key) => tIn(lang, key),
        (key) => tIn("en", key),
      ),
    }));
  const find = (lang: "en" | "de", query: string) =>
    searchSettings(query, rows(lang)).map((hit) => hit.id);

  it("finds the appearance row by dark, light and design while the theme is System", () => {
    for (const word of ["dark", "light", "design"]) expect(find("en", word)).toEqual(["theme"]);
  });

  it("finds the appearance row by its visible option labels and British spelling", () => {
    for (const query of ["high contrast", "accent colour", "colour"])
      expect(find("en", query)).toEqual(["theme"]);
    expect(find("de", "Hoher Kontrast")).toEqual(["theme"]);
  });

  it("finds the appearance row by the German word Dunkel", () => {
    expect(find("de", "Dunkel")).toEqual(["theme"]);
  });
});

describe("everyday words find their settings (#337)", () => {
  const ids = ["accounts", "worker", "language", "notifications", "dispatcher", "about"] as const;
  const find = (query: string) =>
    searchSettings(
      query,
      ids.map((id) => ({
        id,
        label: id,
        group: "",
        keywords: searchTerms(
          id,
          (key) => tIn("de", key),
          (key) => tIn("en", key),
        ),
      })),
    ).map((hit) => hit.id);

  it.each([
    ["Englisch", "language"],
    ["Konto löschen", "accounts"],
    ["abmelden", "accounts"],
    ["Frist", "notifications"],
    ["Squash", "dispatcher"],
    ["trusted authors", "dispatcher"],
    ["Vertrauenswürdige Autoren", "dispatcher"],
    ["Update", "about"],
    ["Fehler melden", "about"],
    ["Datenschutz", "about"],
    ["worker account", "worker"],
    ["orchestrator account", "worker"],
    ["separate account", "worker"],
    ["renew token", "accounts"],
    ["replace token", "accounts"],
    ["github", "accounts"],
    ["Orchestrator-Konto", "worker"],
    ["Worker-Konto", "worker"],
    ["bot", "worker"],
    ["remove account", "accounts"],
    ["Folgevorschläge freigeben", "dispatcher"],
    ["approve worker follow-ups", "dispatcher"],
    ["Wochenbeginn", "language"],
    ["Erster Wochentag", "language"],
    ["first day of the week", "language"],
    ["Sonntag", "language"],
  ])("%s → %s", (query, id) => {
    expect(find(query)).toEqual([id]);
  });
});

describe("search subsection routing", () => {
  it("routes interval synonyms to the control, preserving ordinary views searches", () => {
    for (const [lang, word, ordinary] of [
      ["de", "Intervall", "Zähler"],
      ["en", "interval", "counter"],
      ["es", "intervalo", "contador"],
      ["ar", "فاصل", "عداد"],
      ["hi", "अंतराल", "काउंटर"],
      ["zh-Hans", "间隔", "计数"],
    ] as const) {
      const shown = (key: Parameters<typeof tIn>[1]) => tIn(lang, key);
      const english = (key: Parameters<typeof tIn>[1]) => tIn("en", key);
      const rows: SearchItem[] = [
        {
          id: "views",
          label: shown("settings.views"),
          group: "",
          keywords: searchTerms("views", shown, english),
        },
      ];
      expect(searchSettings(word, rows).map((hit) => hit.id)).toEqual(["views"]);
      expect(searchSection("views", word, "600", shown, english)).toBe("interval");
      expect(searchSection("views", ordinary, "600", shown, english)).toBeUndefined();
      expect(searchSection("theme", word, "600", shown, english)).toBeUndefined();
      expect(searchSection("views", "", "600", shown, english)).toBeUndefined();
    }
  });
});

describe("matchesQuery", () => {
  it("needs every word, ignores case and accents, and nothing for an empty query", () => {
    expect(matchesQuery("spenden", "Unterstützen Spenden")).toBe(true);
    expect(matchesQuery("unterstutzen", "Unterstützen Spenden")).toBe(true);
    expect(matchesQuery("spenden konto", "Unterstützen Spenden")).toBe(false);
    expect(matchesQuery("  ", "Unterstützen Spenden")).toBe(false);
  });
});
