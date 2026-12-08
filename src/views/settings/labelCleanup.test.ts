import { describe, expect, it } from "vitest";
import { applyDeletions, cleanupErrorKey, targetNames } from "./labelCleanup";

describe("label cleanup (#386)", () => {
  const leftovers = ["wontfix", "duplicate", "old"];

  it("covers one shown label or all shown labels", () => {
    expect(targetNames({ kind: "one", name: "old" }, leftovers)).toEqual(["old"]);
    expect(targetNames({ kind: "one", name: "gone" }, leftovers)).toEqual([]);
    expect(targetNames({ kind: "all" }, leftovers)).toEqual(leftovers);
  });

  it("drops deleted labels and keeps failed ones with their error text", () => {
    const out = applyDeletions(leftovers, [
      { name: "wontfix", error: "forbidden" },
      { name: "duplicate", error: null },
      { name: "old", error: "catalog" },
    ]);
    expect(out.remaining).toEqual(["wontfix", "old"]);
    expect(out.errors).toEqual([
      { name: "wontfix", key: "settings.errTokenForbidden" },
      { name: "old", key: "settings.cleanupErrCatalog" },
    ]);
  });

  it("maps unknown error codes to the generic text", () => {
    expect(cleanupErrorKey("decode")).toBe("settings.cleanupErrFailed");
  });
});
