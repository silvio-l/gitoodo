import { afterEach, describe, expect, it } from "vitest";
import { discardDrafts, draftOf, keepDraft, unsavedDrafts } from "./drafts";

describe("settings drafts (#1386)", () => {
  afterEach(() => {
    discardDrafts();
  });

  const named = (name: string) => (value: string) => (value === "" ? null : name);

  it("keeps a draft until it is dropped", () => {
    keepDraft("a", "typed", named("A"));
    expect(draftOf("a")).toBe("typed");
    keepDraft<string>("a", null, named("A"));
    expect(draftOf("a")).toBeNull();
  });

  it("names only the drafts with changes", () => {
    keepDraft("a", "typed", named("A"));
    keepDraft("b", "", named("B"));
    expect(unsavedDrafts()).toEqual(["A"]);
  });

  it("drops every draft once they are discarded", () => {
    keepDraft("a", "typed", named("A"));
    discardDrafts();
    expect(draftOf("a")).toBeNull();
    expect(unsavedDrafts()).toEqual([]);
  });

  it("a draft that fails to name itself does not hold the quit", () => {
    keepDraft("a", "typed", () => {
      throw new Error("gone");
    });
    expect(unsavedDrafts()).toEqual([]);
  });
});
