import { describe, expect, it } from "vitest";
import { isRetriedCause } from "../core/errors";
import { milestoneFailure, milestoneRetried } from "../views/dashboard/MilestoneLine";
import { retriedAtStart } from "../views/dashboard/orchestrator";
import { releaseNotice } from "../views/dashboard/release";
import { RETRY_GRACE_MS, stillRetrying } from "./startRetry";
import { retriedKeys } from "./useRetryGrace";

describe("failures retried during the start (#1692)", () => {
  it("count as retried only while the start runs and within the grace", () => {
    expect(stillRetrying(1_000, 1_000 + RETRY_GRACE_MS - 1, true)).toBe(true);
    expect(stillRetrying(1_000, 1_000 + RETRY_GRACE_MS, true)).toBe(false);
    expect(stillRetrying(1_000, 1_001, false)).toBe(false);
    expect(stillRetrying(null, 1_001, true)).toBe(false);
  });

  it("holds a key that failed just now, and lets one go once its grace is over", () => {
    const since = new Map([["old", 0]]);
    const now = RETRY_GRACE_MS + 5;
    expect([...retriedKeys(["old", "new"], since, now, true)]).toEqual(["new"]);
    expect(retriedKeys(["new"], since, now, false).size).toBe(0);
    expect(retriedKeys([], since, now, true).size).toBe(0);
  });

  it("holds only causes a new try can get over", () => {
    expect(isRetriedCause({ code: "unreachable" })).toBe(true);
    expect(isRetriedCause({ code: "rate_limited" })).toBe(true);
    expect(isRetriedCause({ code: "failed" })).toBe(true);
    expect(isRetriedCause({ code: "token_rejected" })).toBe(false);
    expect(isRetriedCause({ code: "tls" })).toBe(false);
    expect(retriedAtStart("unreachable")).toBe(true);
    expect(retriedAtStart("start_failed")).toBe(true);
    expect(retriedAtStart("services_off")).toBe(true);
    expect(retriedAtStart("cli_missing")).toBe(false);
    expect(retriedAtStart("protocol")).toBe(false);
    expect(retriedAtStart(null)).toBe(false);
  });

  it("lets the release plan say 'loading', not 'not reachable', while it is retried", () => {
    const loading = { kind: "loading" } as const;
    expect(releaseNotice(loading, "unreachable", null)).toBe("error");
    expect(releaseNotice(loading, "unreachable", null, true)).toBe("loading");
    expect(releaseNotice(loading, "unreachable", "unreachable", true)).toBe("loading");
    // With a plan on screen it stays, without an error bar.
    expect(releaseNotice({ kind: "empty", polledAt: null }, "unreachable", null, true)).toBeNull();
    // A busy classifier keeps its own line.
    expect(releaseNotice(loading, "busy", null, true)).toBe("busy");
  });

  it("retries a milestone read the forge did not answer, not one it refused", () => {
    const read = (kind: string) =>
      ({ state: "failed", cause: milestoneFailure({ kind, message: "" }) }) as const;
    expect(milestoneRetried(read("forge_unreachable"))).toBe(true);
    expect(milestoneRetried(read("server_error"))).toBe(true);
    expect(milestoneRetried(read("rate_limited"))).toBe(true);
    expect(milestoneRetried(read("token_rejected"))).toBe(false);
    expect(milestoneRetried(read("not_found"))).toBe(false);
    expect(milestoneRetried({ state: "loading" })).toBe(false);
  });
});
