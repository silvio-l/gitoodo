// The repo filter of the release view (#1844): which repos it leaves, how it names repos that share
// a name, that reset and storage keep it right, and that the count and the summary follow it.

import { describe, expect, it } from "vitest";

import { DEFAULT_PRIORITY_NAMES } from "../../core/priority";
import type { ReleaseItem } from "../../core/types";
import { filterOptions } from "../../ui/pickerModel";
import { releaseProgress, type ReleaseRepoView } from "./release";
import {
  allItems,
  filtered,
  inRepos,
  matchesItem,
  narrows,
  NO_RELEASE_FILTER,
  readRepoFilter,
  repoChoices,
  scoped,
  selectedItems,
  shownItems,
  writeRepoFilter,
  type ReleaseFilter,
} from "./releaseBatch";
import { formatReleaseSummary } from "./releaseSummary";

function item(number: number, title: string): ReleaseItem {
  return { number, title, html_url: "", state: "open", reason: "milestone", labels: [] };
}

function repo(account: string, name: string, items: readonly ReleaseItem[]): ReleaseRepoView {
  return {
    key: `${account}/${name}`,
    accountId: account,
    fullName: name,
    items,
    progress: releaseProgress(items),
  };
}

const APP = repo("forgejo", "team/app", [item(1, "Login"), item(2, "Logout")]);
const API = repo("forgejo", "team/api", [item(7, "Rate limit")]);
const MIRROR = repo("github", "team/app", [item(3, "Mirror sync")]);
const IDLE = repo("forgejo", "team/docs", []);
const REPOS = [APP, API, MIRROR, IDLE];

const keys = (repos: readonly ReleaseRepoView[]) => repos.map((r) => r.key);

/** The count "N Issues gefunden" shows: every item of the shown repos the filter leaves. */
const found = (repos: readonly ReleaseRepoView[], filter: ReleaseFilter) =>
  repos.reduce(
    (n, r) =>
      n + allItems(r).filter((i) => matchesItem(i, [], filter, DEFAULT_PRIORITY_NAMES)).length,
    0,
  );

function memory(): Storage {
  const data = new Map<string, string>();
  return {
    get length() {
      return data.size;
    },
    clear: () => {
      data.clear();
    },
    key: (i) => [...data.keys()][i] ?? null,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => {
      data.set(k, v);
    },
    removeItem: (k) => {
      data.delete(k);
    },
  };
}

describe("release repo filter (#1844)", () => {
  it("leaves every repo while none is chosen", () => {
    expect(inRepos(REPOS, [])).toBe(REPOS);
    expect(scoped(NO_RELEASE_FILTER)).toBe(false);
    expect(filtered(NO_RELEASE_FILTER)).toBe(false);
  });

  it("leaves one chosen repo, a planless one included", () => {
    expect(keys(inRepos(REPOS, [API.key]))).toEqual([API.key]);
    expect(keys(inRepos(REPOS, [IDLE.key]))).toEqual([IDLE.key]);
  });

  it("leaves several chosen repos in the view's order", () => {
    expect(keys(inRepos(REPOS, [MIRROR.key, APP.key]))).toEqual([APP.key, MIRROR.key]);
  });

  it("leaves nothing when no chosen repo exists any more", () => {
    expect(inRepos(REPOS, ["gone/team/old"])).toEqual([]);
    const filter = { ...NO_RELEASE_FILTER, repos: ["gone/team/old"] };
    expect(scoped(filter)).toBe(true);
    expect(found(inRepos(REPOS, filter.repos), filter)).toBe(0);
  });

  it("counts as a filter for reset, but does not narrow the issues", () => {
    const filter = { ...NO_RELEASE_FILTER, repos: [APP.key] };
    expect(filtered(filter)).toBe(true);
    expect(narrows(filter)).toBe(false);
    // "Filter zurücksetzen" goes back to the defaults: every repo again.
    expect(scoped(NO_RELEASE_FILTER)).toBe(false);
    expect(inRepos(REPOS, NO_RELEASE_FILTER.repos)).toBe(REPOS);
  });

  it("names repos by owner and name, with the account where a name repeats", () => {
    const label = (account: string) => (account === "github" ? "GitHub" : "Forgejo");
    expect(repoChoices(REPOS, label)).toEqual([
      { key: API.key, label: "team/api" },
      { key: APP.key, label: "team/app (Forgejo)" },
      { key: MIRROR.key, label: "team/app (GitHub)" },
      { key: IDLE.key, label: "team/docs" },
    ]);
  });

  it("is searchable by the shown name, not the key", () => {
    const options = repoChoices(REPOS, (a) => a).map((c) => ({
      value: c.key,
      label: c.label,
      group: "repos" as const,
    }));
    expect(filterOptions(options, "api", []).map((o) => o.value)).toEqual([API.key]);
    expect(filterOptions(options, "docs", [IDLE.key])).toEqual([]);
  });

  it("is kept across visits and forgotten on reset", () => {
    const storage = memory();
    expect(readRepoFilter(storage)).toEqual([]);
    writeRepoFilter(storage, [APP.key, API.key]);
    expect(readRepoFilter(storage)).toEqual([APP.key, API.key]);
    writeRepoFilter(storage, []);
    expect(storage.length).toBe(0);
    expect(readRepoFilter(storage)).toEqual([]);
  });

  it("reads anything broken as every repo", () => {
    const storage = memory();
    for (const raw of ["{", '"forgejo/team/app"', "[1, null]", "{}"]) {
      storage.setItem("gitoodo.release.repoFilter", raw);
      expect(readRepoFilter(storage)).toEqual([]);
    }
    storage.setItem("gitoodo.release.repoFilter", '["a/b", "a/b", 3]');
    expect(readRepoFilter(storage)).toEqual(["a/b"]);
    const failing = {
      getItem: () => {
        throw new Error("denied");
      },
    };
    expect(readRepoFilter(failing)).toEqual([]);
  });

  it("drives the count, the summary and the selection", () => {
    const filter = { ...NO_RELEASE_FILTER, repos: [APP.key] };
    const scope = inRepos(REPOS, filter.repos);
    expect(found(scope, filter)).toBe(2);

    const summary = formatReleaseSummary(
      scope,
      {
        title: "Release",
        state: { open: "open", "in-progress": "in progress", merged: "merged", closed: "closed" },
        progress: (done, total) => `${String(done)}/${String(total)}`,
        via: "via",
      },
      null,
    );
    expect(summary).toContain("Login");
    expect(summary).not.toContain("Rate limit");
    expect(summary).not.toContain("Mirror sync");

    // A selection made across repos keeps only the shown repos' issues in the batch.
    const all = new Set(shownItems(REPOS, () => true).map((s) => s.key));
    expect(selectedItems(scope, all).map((s) => s.key)).toEqual([
      "forgejo/team/app#1",
      "forgejo/team/app#2",
    ]);
  });
});
