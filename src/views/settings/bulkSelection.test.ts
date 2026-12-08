import { describe, expect, it } from "vitest";
import {
  filterRepos,
  ownerOf,
  ownerSelected,
  owners,
  toggleOwner,
  toggleRepo,
} from "./bulkSelection";

const REPOS = ["acme/app", "acme/api", "me/notes", "acme/docs"];

describe("bulk adopt selection (#590)", () => {
  it("groups by owner and filters by name", () => {
    expect(ownerOf("acme/app")).toBe("acme");
    expect(owners(REPOS)).toEqual(["acme", "me"]);
    expect(filterRepos(REPOS, " AP ")).toEqual(["acme/app", "acme/api"]);
    expect(filterRepos(REPOS, "")).toEqual(REPOS);
  });
  it("selects all of an owner and deselects single repos", () => {
    const all = toggleOwner(new Set(), REPOS, "acme");
    expect([...all].sort()).toEqual(["acme/api", "acme/app", "acme/docs"]);
    expect(ownerSelected(all, REPOS, "acme")).toBe(true);
    const fewer = toggleRepo(all, "acme/docs");
    expect(ownerSelected(fewer, REPOS, "acme")).toBe(false);
    expect(fewer.has("acme/docs")).toBe(false);
    expect(toggleOwner(all, REPOS, "acme").size).toBe(0);
  });
  it("an owner toggle only touches the visible repos", () => {
    const visible = filterRepos(REPOS, "app");
    expect([...toggleOwner(new Set(["acme/docs"]), visible, "acme")].sort()).toEqual([
      "acme/app",
      "acme/docs",
    ]);
  });
});
