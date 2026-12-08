import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { errorCategory, setUsageConsent, track, usageConsent } = await import("./usage");

describe("usage statistics bridge", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue(undefined);
  });

  it("hands closed events to the Rust tracker, which decides whether anything is sent", () => {
    track({ type: "onboarding_step", step: "usage", move: "view", replay: false });
    expect(invoke).toHaveBeenCalledWith("track_usage", {
      event: { type: "onboarding_step", step: "usage", move: "view", replay: false },
    });
  });

  it("never throws when tracking is unavailable or refused", async () => {
    invoke.mockRejectedValue(new Error("unknown command"));
    expect(() => {
      track({ type: "view_opened", view: "board" });
    }).not.toThrow();
    await Promise.resolve();
  });

  it("reads and stores the consent through the commands", async () => {
    invoke.mockResolvedValueOnce(null);
    await expect(usageConsent()).resolves.toBeNull();
    await setUsageConsent(true);
    expect(invoke).toHaveBeenLastCalledWith("set_usage_consent", { on: true });
  });

  it("reduces an error to its kind and never passes its message", () => {
    expect(errorCategory({ kind: "unauthorized", message: "token abc for git.example" })).toBe(
      "unauthorized",
    );
    expect(errorCategory(new Error("secret host"))).toBeNull();
    expect(errorCategory("text")).toBeNull();
  });
});
