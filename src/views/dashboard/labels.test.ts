import { describe, expect, it } from "vitest";
import type { LabelInfo } from "../../core/api";
import { labelDiff, pickable } from "./labels";

const available: readonly LabelInfo[] = [
  { name: "bug", color: "ff0000", status: null },
  { name: "UI", color: "00ff00", status: null },
  { name: "status/blocked", color: "b60205", status: "blocked" },
  { name: "warten", color: "eeeeee", status: "needs_user" },
];

describe("labelDiff", () => {
  it("adds newly chosen and removes unchosen labels", () => {
    expect(labelDiff(["bug"], new Set(["UI"]), available)).toEqual({
      add: ["UI"],
      remove: ["bug"],
    });
  });

  it("never touches status labels, mapped or standard", () => {
    expect(labelDiff(["status/blocked", "warten"], new Set(), available)).toEqual({
      add: [],
      remove: [],
    });
  });

  it("keeps labels the repo list does not know and compares case-insensitively", () => {
    expect(labelDiff(["ui", "legacy"], new Set(["UI"]), available)).toEqual({
      add: [],
      remove: [],
    });
  });

  it("offers only labels without a status", () => {
    expect(pickable(available).map((l) => l.name)).toEqual(["bug", "UI"]);
  });
});
