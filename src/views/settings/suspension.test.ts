import { describe, expect, it } from "vitest";

import { shortcutSuspension } from "./suspension";

function fakeRegistry(resumeFails = false) {
  const calls: string[] = [];
  return {
    calls,
    registry: {
      suspend: () => {
        calls.push("suspend");
        return Promise.resolve();
      },
      resume: () => {
        calls.push("resume");
        return resumeFails ? Promise.reject(new Error("taken")) : Promise.resolve();
      },
    },
  };
}

describe("shortcutSuspension", () => {
  it("suspends once per recording and resumes once when it ends", () => {
    const { calls, registry } = fakeRegistry();
    const suspension = shortcutSuspension(registry, () => undefined);

    suspension.hold();
    suspension.hold();
    suspension.release();
    // Blur and unmount after the key press end the same recording again.
    suspension.release();
    suspension.release();

    expect(calls).toEqual(["suspend", "resume"]);
  });

  it("does not resume what it never suspended", () => {
    const { calls, registry } = fakeRegistry();
    shortcutSuspension(registry, () => undefined).release();

    expect(calls).toEqual([]);
  });

  it("suspends again for the next recording", () => {
    const { calls, registry } = fakeRegistry();
    const suspension = shortcutSuspension(registry, () => undefined);

    suspension.hold();
    suspension.release();
    suspension.hold();
    suspension.release();

    expect(calls).toEqual(["suspend", "resume", "suspend", "resume"]);
  });

  it("reports a failed resume", async () => {
    const { registry } = fakeRegistry(true);
    const failures: unknown[] = [];
    const suspension = shortcutSuspension(registry, (err) => failures.push(err));

    suspension.hold();
    suspension.release();
    await Promise.resolve();
    await Promise.resolve();

    expect(failures).toHaveLength(1);
  });
});
