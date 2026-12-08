import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CLOSING_MS, closeFromApp, isClosing, resetClosing, useClosing } from "./closing";
import { priorityKey } from "./priority";

const answer = vi.hoisted(() => ({ next: null as null | (() => Promise<null>) }));
vi.mock("../core/api", () => ({
  closeIssue: vi.fn(() => answer.next?.() ?? Promise.reject(new Error("no answer"))),
}));
vi.mock("react", () => ({ useSyncExternalStore: (_: unknown, get: () => unknown) => get() }));

const target = { account: "acc", repo: "o/a", number: 7, kind: "issue" as const };
const key = priorityKey("acc", "o/a", 7);
const timer = vi.fn();

beforeEach(() => {
  vi.stubGlobal("window", { setTimeout: timer, dispatchEvent: vi.fn() });
  resetClosing();
});
afterEach(() => {
  vi.unstubAllGlobals();
  answer.next = null;
});

describe("closing an issue from the app (#1818)", () => {
  it("hides the issue at once and keeps it hidden after the forge confirmed", async () => {
    let done: (() => void) | undefined;
    answer.next = () =>
      new Promise<null>((resolve) => {
        done = () => {
          resolve(null);
        };
      });
    const closing = closeFromApp(target);
    const now = Date.now();
    expect(isClosing(key, useClosing(), now)).toBe(true);
    done?.();
    await closing;
    expect(isClosing(key, useClosing(), now)).toBe(true);
    // The read model is asked again.
    expect(timer).toHaveBeenCalled();
    // At most `CLOSING_MS`: then the read model alone counts.
    expect(isClosing(key, useClosing(), now + CLOSING_MS + 1_000)).toBe(false);
  });

  it("takes the issue back when the forge refuses", async () => {
    answer.next = () => Promise.reject(new Error("forbidden"));
    await expect(closeFromApp(target)).rejects.toThrow("forbidden");
    expect(isClosing(key, useClosing(), Date.now())).toBe(false);
  });
});
