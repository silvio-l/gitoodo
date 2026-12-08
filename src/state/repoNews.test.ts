import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n";
import { repoNewsText, withListing } from "./repoNews";

const listing = (added: string[], removed: string[] = []) => ({
  account: "a",
  repos: added,
  added,
  removed,
});

describe("repo news", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("counts the repos a sync found and lost, over all accounts", () => {
    let news = withListing(null, listing([]));
    expect(news).toBeNull();
    news = withListing(news, listing(["o/new"]));
    news = withListing(news, { ...listing(["p/also"], ["o/gone"]), account: "b" });
    expect(news).toEqual({ added: 2, removed: 1 });
  });

  it("names the result once the sync is through", () => {
    setLanguage("de");
    expect(repoNewsText({ added: 1, removed: 0 })).toBe("1 neues Repo");
    expect(repoNewsText({ added: 3, removed: 1 })).toBe(
      "3 neue Repos · 1 Repo nicht mehr auf der Forge",
    );
    setLanguage("en");
    expect(repoNewsText({ added: 0, removed: 2 })).toBe("2 repos no longer on the forge");
    expect(repoNewsText(null)).toBeNull();
  });
});
