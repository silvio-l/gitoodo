import { describe, expect, it } from "vitest";
import type { PromisesView } from "../../core/api";
import { promisesHandlers } from "../../platform/demo/promises";
import { changedText, staleCount } from "./Promises";

describe("promises panel (#2349)", () => {
  it("counts what is stale or never checked", () => {
    const view = promisesHandlers["repo_promises"]?.({}) as PromisesView;
    expect(staleCount(view)).toBe(1);
    const none: PromisesView = { ...view, promises: [] };
    expect(staleCount(none)).toBe(0);
  });

  it("names a few changed paths and cuts the rest", () => {
    expect(changedText(["a", "b"])).toBe("a, b");
    expect(changedText(["1", "2", "3", "4", "5", "6"])).toBe("1, 2, 3, 4, 5, …");
  });
});
