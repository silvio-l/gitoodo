import { describe, expect, it } from "vitest";
import { accountCauses, isKeychainCause, syncCause } from "./errors";

describe("syncCause", () => {
  it("takes the cause the core sent", () => {
    expect(syncCause({ code: "token_rejected" })).toEqual({ code: "token_rejected" });
    expect(syncCause({ code: "missing_scope", scope: "read:issue" })).toEqual({
      code: "missing_scope",
      scope: "read:issue",
    });
    expect(syncCause({ code: "unreachable" })).toEqual({ code: "unreachable" });
    expect(syncCause({ code: "tls" })).toEqual({ code: "tls" });
    expect(syncCause({ code: "rate_limited" })).toEqual({ code: "rate_limited" });
  });

  it("separates keychain approval and denial from sync failures", () => {
    const access = syncCause({ code: "keychain_access" });
    const denied = syncCause({ code: "keychain_denied" });
    expect(isKeychainCause(access)).toBe(true);
    expect(isKeychainCause(denied)).toBe(true);
    expect(isKeychainCause(syncCause({ code: "failed" }))).toBe(false);
    expect(isKeychainCause(syncCause({ code: "unreachable" }))).toBe(false);
  });

  it("never reads the English text and falls back to a generic cause", () => {
    expect(syncCause("the server is unreachable")).toEqual({ code: "failed" });
    expect(syncCause(undefined)).toEqual({ code: "failed" });
    expect(syncCause({ code: "missing_scope" })).toEqual({ code: "failed" });
    expect(syncCause({ code: "something_new" })).toEqual({ code: "failed" });
  });
});

describe("accountCauses", () => {
  it("prefers the snapshot's cause and skips accounts without an error", () => {
    const causes = accountCauses(
      [
        { account: "a", lastError: "x", lastCause: { code: "tls" } },
        { account: "b", lastError: "y", lastCause: { code: "unreachable" } },
        { account: "c", lastError: null, lastCause: null },
      ],
      [{ account: "a", error: "z", cause: { code: "token_rejected" } }],
    );
    expect([...causes]).toEqual([
      ["a", { code: "token_rejected" }],
      ["b", { code: "unreachable" }],
    ]);
  });
});
