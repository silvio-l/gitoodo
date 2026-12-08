import { describe, expect, it } from "vitest";
import { repoOptions, setRepoWeight, type RepoOptions } from "../../core/api";
import { LANGS, setLanguage, t, tFor, tIn, type MessageKey } from "../../i18n";
import { setPlatform } from "../../platform/platform";
import { tauriPlatform } from "../../platform/tauri";
import { browserPlatform, handlers } from "../../platform/browser";
import { INITIAL, backTarget, highlightedTab, reduce } from "../../state/router";
import { repoOverride, setRepoDays } from "../settings/leitstand";
import { weightRange, weightValue, wholeNumber } from "../settings/RepoPolicy";
import { incompleteRow, rowsOf, updateRow } from "../settings/routesModel";
import {
  MAX_REPO_HITS,
  REPO_ADVANCED,
  REPO_SECTIONS,
  REPO_SECTION_HINTS,
  REPO_SECTION_OPTIONS,
  REPO_SECTION_TITLES,
  isRepoSection,
  repoSearchItems,
  searchRepoSettings,
} from "../settings/structure";

const call = (command: string, args: Record<string, unknown>) => {
  const handler = handlers[command];
  if (handler === undefined) throw new Error(`no demo handler for ${command}`);
  return handler(args) as RepoOptions;
};

const en = (key: MessageKey) => tIn("en", key);

describe("repository settings route (#926)", () => {
  const target = { account: "fj", repo: "me/app", section: "merging" };

  it("opens a repository's settings and marks the repository in the sidebar", () => {
    const opened = reduce(reduce(INITIAL, { type: "repo", key: "fj/me/app" }), {
      type: "repoSettings",
      target,
    });
    expect(opened.view).toBe("repoSettings");
    expect(opened.repoSettings).toEqual(target);
    expect(opened.repo).toBe("fj/me/app");
    expect(backTarget(opened)).toBe("repo");
    // The sidebar marks the repository, no tab.
    expect(highlightedTab(opened, "sidebar")).toBeNull();
  });

  it("goes back to the repository, keeping it marked", () => {
    const opened = reduce(reduce(INITIAL, { type: "repo", key: "fj/me/app" }), {
      type: "repoSettings",
      target,
    });
    const back = reduce(opened, { type: "back" });
    expect(back.view).toBe("repo");
    expect(back.repo).toBe("fj/me/app");
  });

  it("goes back to the app settings from a search hit, marking no repository there", () => {
    const fromSettings = reduce(reduce(INITIAL, { type: "settings", account: null, page: null }), {
      type: "repoSettings",
      target,
    });
    expect(backTarget(fromSettings)).toBe("settings");
    const back = reduce(fromSettings, { type: "back" });
    expect(back.view).toBe("settings");
    expect(back.repo).toBeNull();
  });

  it("counts each open, so a repeated jump to the same section focuses it again", () => {
    const once = reduce(INITIAL, { type: "repoSettings", target });
    const twice = reduce(once, { type: "repoSettings", target });
    expect(twice.navRequest).toBe(once.navRequest + 1);
    // The trail does not grow with the same page opened again.
    expect(twice.trail).toEqual(once.trail);
  });
});

describe("repository settings sections (#926)", () => {
  it("has a title, a hint and options for every section, in every language", () => {
    for (const language of LANGS) {
      const titles = new Set<string>();
      for (const section of REPO_SECTIONS) {
        const title = tIn(language, REPO_SECTION_TITLES[section]);
        expect(title).not.toBe(REPO_SECTION_TITLES[section]);
        expect(tIn(language, REPO_SECTION_HINTS[section]).length).toBeGreaterThan(title.length);
        for (const key of REPO_SECTION_OPTIONS[section]) expect(tIn(language, key)).not.toBe(key);
        titles.add(title);
      }
      expect(titles.size, language).toBe(REPO_SECTIONS.length);
    }
  });

  it("keeps the rare sections behind Advanced and knows its section ids", () => {
    for (const section of REPO_ADVANCED) expect(REPO_SECTIONS).toContain(section);
    expect(REPO_SECTIONS.at(-1)).toBe(REPO_ADVANCED.at(-1));
    expect(isRepoSection("merging")).toBe(true);
    expect(isRepoSection("releases")).toBe(true);
    expect(isRepoSection("repos")).toBe(false);
    expect(isRepoSection(null)).toBe(false);
  });
});

describe("repository settings in the search (#926)", () => {
  const repos = [
    { account: "fj", repo: "me/app" },
    { account: "gh", repo: "team/site" },
  ];
  setLanguage("de");
  const items = repoSearchItems(repos, t, en);

  it("finds a repository option and opens that repository's section", () => {
    const hits = searchRepoSettings("Zusammenführen me/app", items);
    expect(hits).toEqual([
      expect.objectContaining({ account: "fj", repo: "me/app", section: "merging" }),
    ]);
    expect(hits[0]?.group).toBe("Repository · me/app");
  });

  it("finds the approval policy under the repository's merging section (#2135)", () => {
    for (const query of ["Freigabe-Richtlinie", "approval policy"]) {
      const hits = searchRepoSettings(query, items);
      expect(hits.map((h) => h.section)).toEqual(["merging", "merging"]);
    }
  });

  it("finds sections by their English words in any language", () => {
    const hits = searchRepoSettings("squash", items);
    expect(hits.map((h) => h.section)).toEqual(["merging", "merging"]);
    expect(hits.map((h) => h.repo)).toEqual(["me/app", "team/site"]);
  });

  it("finds the repository's language on the forge under its questions", () => {
    const hits = searchRepoSettings("Sprache Forge", items);
    expect(hits.map((h) => h.section)).toEqual(["questions", "questions"]);
  });

  it("finds the follow-up approval under the workers", () => {
    for (const query of ["Folgevorschlag freigeben", "approve each follow-up", "follow-ups"]) {
      const hits = searchRepoSettings(query, items);
      expect(hits.map((h) => h.section)).toEqual(["workers", "workers"]);
    }
  });

  it("finds the release options under the repository's releases (#1148)", () => {
    for (const query of [
      "Release-Einstellungen",
      "Versionierung",
      "Autopilot arbeitet an",
      "versioning",
    ]) {
      const hits = searchRepoSettings(query, items);
      expect(hits.map((h) => h.section)).toContain("releases");
    }
  });

  it("does not list every section for the repository's name alone", () => {
    expect(searchRepoSettings("team/site", items)).toEqual([]);
    expect(searchRepoSettings("", items)).toEqual([]);
  });

  it("lists at most a handful of hits over many repositories", () => {
    const many = Array.from({ length: 30 }, (_, i) => ({
      account: "fj",
      repo: `me/r${String(i)}`,
    }));
    const hits = searchRepoSettings("Worker", repoSearchItems(many, t, en));
    expect(hits.length).toBe(MAX_REPO_HITS);
  });
});

describe("own value or the default (#926)", () => {
  it("reads each repository weight back alongside the other options", async () => {
    const repo = { account: "acc", repo: "o/weight" };
    const before = call("set_repo_merge_method", { ...repo, method: "rebase" });
    expect(before.weight).toBe("normal");
    setPlatform(browserPlatform);
    try {
      for (const weight of ["high", "low", "normal"] as const) {
        const expected = { ...before, weight };
        expect(await setRepoWeight(repo.account, repo.repo, weight)).toEqual(expected);
        expect(await repoOptions(repo.account, repo.repo)).toEqual(expected);
      }
    } finally {
      setPlatform(tauriPlatform);
    }
  });

  it("stores a repository's own merge style and goes back to the default", () => {
    const repo = { account: "acc", repo: "o/merge-style" };
    expect(call("repo_options", repo).merge_method ?? null).toBeNull();
    expect(call("set_repo_merge_method", { ...repo, method: "squash" }).merge_method).toBe(
      "squash",
    );
    expect(call("repo_options", repo).merge_method).toBe("squash");
    // Another repository keeps following the default.
    expect(
      call("repo_options", { account: "acc", repo: "o/other" }).merge_method ?? null,
    ).toBeNull();
    expect(call("set_repo_merge_method", { ...repo, method: null }).merge_method).toBeNull();
  });

  it("keeps the other options when the merge style is stored", () => {
    const repo = { account: "acc", repo: "o/merge-keeps" };
    call("set_repo_worker_follow_ups", { ...repo, allowed: false });
    const stored = call("set_repo_merge_method", { ...repo, method: "rebase" });
    expect(stored.worker_follow_ups).toBe(false);
  });

  it("keeps the merge style and the language on the forge apart", () => {
    const repo = { account: "acc", repo: "o/language-and-merge" };
    call("set_repo_merge_method", { ...repo, method: "squash" });
    const stored = call("set_repo_forge_language", { ...repo, language: "en" });
    expect(stored.merge_method).toBe("squash");
    expect(stored.forge_language).toBe("en");
    const back = call("set_repo_merge_method", { ...repo, method: null });
    expect(back.forge_language).toBe("en");
    expect(call("set_repo_forge_language", { ...repo, language: null }).forge_language).toBeNull();
  });

  it("sets and drops a repository's own stale days", () => {
    const stale = { days: 14, repos: {} };
    const own = setRepoDays(stale, "fj", "me/app", 3);
    expect(repoOverride(own, "fj", "me/app")).toBe(3);
    expect(repoOverride(own, "fj", "me/other")).toBeNull();
    const back = setRepoDays(own, "fj", "me/app", null);
    expect(repoOverride(back, "fj", "me/app")).toBeNull();
    expect(back.repos).toEqual({});
  });
});

describe("instant save of repository fields (#935)", () => {
  it("accepts whole numbers only, so a typo is not saved", () => {
    expect(wholeNumber(" 12 ")).toBe(12);
    expect(wholeNumber("-3")).toBe(-3);
    expect(wholeNumber("")).toBeNull();
    expect(wholeNumber("1.5")).toBeNull();
    expect(wholeNumber("12a")).toBeNull();
    expect(wholeNumber("9999999999")).toBeNull();
  });

  it("keeps a weight within its range, so letters or huge negatives are refused (#1349)", () => {
    expect(weightValue("p2", "abc")).toBeNull();
    expect(weightValue("p2", "-9999999")).toBeNull();
    expect(weightValue("p2", "-1")).toBeNull();
    expect(weightValue("p2", "0")).toBe(0);
    expect(weightValue("p0", "10000")).toBe(10_000);
    expect(weightValue("p0", "10001")).toBeNull();
    expect(weightValue("age_per_hour", "1000")).toBe(1000);
    expect(weightValue("age_per_hour", "1001")).toBeNull();
    expect(weightRange("boost")).toEqual({ min: 0, max: 10_000 });
  });

  it("keeps the due-date curve within its range, as the core does (#1850)", () => {
    expect(weightRange("release_due_days")).toEqual({ min: 1, max: 365 });
    expect(weightValue("release_due_days", "0")).toBeNull();
    expect(weightValue("release_due_days", "14")).toBe(14);
    expect(weightValue("release_due_days", "366")).toBeNull();
    expect(weightRange("release_far_percent")).toEqual({ min: 0, max: 100 });
    expect(weightValue("release_far_percent", "0")).toBe(0);
    expect(weightValue("release_far_percent", "101")).toBeNull();
  });

  it("explains every weight and names its range in every language (#1349)", () => {
    for (const lang of LANGS) {
      for (const key of [
        "p0",
        "p1",
        "p2",
        "p3",
        "age_per_hour",
        "boost",
        "release_bonus",
        "release_due_days",
        "release_far_percent",
      ] as const) {
        expect(tIn(lang, `repoSettings.weightHint_${key}`)).not.toBe(
          `repoSettings.weightHint_${key}`,
        );
      }
      expect(tFor(lang, "repoSettings.weightInvalid", { min: "0", max: "10000" })).toContain(
        "10000",
      );
    }
  });

  it("waits with a routing rule until label and login are both set", () => {
    let rows = rowsOf([{ label: "design", to: "eva" }]);
    expect(incompleteRow(rows)).toBeNull();
    rows = [...rows, { key: 5, label: "backend", to: "" }];
    expect(incompleteRow(rows)).toBe(5);
    rows = updateRow(rows, 5, { to: "maik" });
    expect(incompleteRow(rows)).toBeNull();
    // A fully blank row is dropped on save, not incomplete.
    rows = [...rows, { key: 6, label: " ", to: "" }];
    expect(incompleteRow(rows)).toBeNull();
  });
});
