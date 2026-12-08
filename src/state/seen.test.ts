import { describe, expect, it } from "vitest";
import {
  batchByAccount,
  isWindowActive,
  itemId,
  questionKey,
  release,
  showsDot,
  withoutUnseen,
} from "./seen";

describe("seen keys", () => {
  it("match the keys of the core", () => {
    expect(questionKey("o/r", 12)).toBe("q:o/r#12");
  });
});

describe("showsDot", () => {
  const unseen = { a: ["q:o/r#1"] };

  it("follows the core and keeps items seen in this session", () => {
    expect(showsDot(unseen, new Set(), "a", "q:o/r#1")).toBe(true);
    expect(showsDot(unseen, new Set(), "b", "q:o/r#1")).toBe(false);
    expect(showsDot({}, new Set([itemId("a", "n:7")]), "a", "n:7")).toBe(true);
    expect(showsDot({}, new Set(), "a", "n:7")).toBe(false);
  });
});

describe("release", () => {
  it("drops the dot of one item at once, leaving the others", () => {
    const held = new Set([itemId("a", "q:o/r#1"), itemId("a", "q:o/r#2")]);
    const unseen = withoutUnseen({ a: ["q:o/r#1", "q:o/r#2"] }, "a", "q:o/r#1");
    const next = release(held, itemId("a", "q:o/r#1"));
    expect(showsDot(unseen, next, "a", "q:o/r#1")).toBe(false);
    expect(showsDot(unseen, next, "a", "q:o/r#2")).toBe(true);
    expect(held.size).toBe(2);
  });
});

describe("batchByAccount", () => {
  it("groups per account, skips sent items and duplicates", () => {
    const batches = batchByAccount(
      [
        { account: "a", key: "q:o/r#1" },
        { account: "b", key: "n:1" },
        { account: "a", key: "n:2" },
        { account: "a", key: "q:o/r#1" },
        { account: "a", key: "n:3" },
      ],
      new Set([itemId("a", "n:3")]),
    );
    expect([...batches]).toEqual([
      ["a", ["q:o/r#1", "n:2"]],
      ["b", ["n:1"]],
    ]);
  });
});

describe("isWindowActive", () => {
  it("counts a freshly opened window, never a hidden one", () => {
    expect(isWindowActive("visible", false, true)).toBe(true);
    expect(isWindowActive("visible", true, false)).toBe(true);
    expect(isWindowActive("visible", false, false)).toBe(false);
    expect(isWindowActive("hidden", true, true)).toBe(false);
  });
});
