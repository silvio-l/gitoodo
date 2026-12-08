import { describe, expect, it } from "vitest";
import { CrashGuard } from "./CrashGuard";

describe("a view that fails while drawing", () => {
  it("is replaced by the note instead of an empty window", () => {
    expect(CrashGuard.getDerivedStateFromError()).toEqual({ failed: true });
  });

  it("gets a fresh try when the user goes to another view, not before", () => {
    const failed = { failed: true, resetKey: "settings" };
    expect(
      CrashGuard.getDerivedStateFromProps({ children: null, resetKey: "settings" }, failed),
    ).toBeNull();
    expect(
      CrashGuard.getDerivedStateFromProps({ children: null, resetKey: "overview" }, failed),
    ).toEqual({
      failed: false,
      resetKey: "overview",
    });
  });
});
