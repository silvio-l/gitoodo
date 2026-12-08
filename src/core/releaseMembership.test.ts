import { beforeEach, describe, expect, it, vi } from "vitest";
import { assignRelease, RELEASE_MEMBERSHIP_BATCH, setReleaseMembership } from "./api";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

// Contract with src-tauri/src/release_plan.rs and `release::MAX_MEMBERSHIP`.
describe("setReleaseMembership", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockImplementation((_cmd: string, args: { numbers: number[] }) =>
      Promise.resolve(args.numbers),
    );
  });

  it("sends a large selection in batches the core accepts and joins what changed", async () => {
    const numbers = Array.from({ length: 229 }, (_, i) => i + 1);
    const changed = await setReleaseMembership("acc", "o/r", numbers, true);
    const calls = invoke.mock.calls as [string, { numbers: number[]; include: boolean }][];
    expect(calls.every(([cmd, args]) => cmd === "release_membership" && args.include)).toBe(true);
    const sizes = calls.map(([, args]) => args.numbers.length);
    expect(sizes).toEqual([100, 100, 29]);
    expect(Math.max(...sizes)).toBeLessThanOrEqual(RELEASE_MEMBERSHIP_BATCH);
    expect(changed).toEqual(numbers);
  });

  it("sends a small selection in one call and stops at the first failure", async () => {
    await setReleaseMembership("acc", "o/r", [3, 4], false);
    expect(invoke.mock.calls).toEqual([
      ["release_membership", { account: "acc", repo: "o/r", numbers: [3, 4], include: false }],
    ]);
    invoke.mockReset();
    invoke.mockRejectedValue(new Error("forge"));
    await expect(
      setReleaseMembership(
        "acc",
        "o/r",
        Array.from({ length: 150 }, (_, i) => i),
        true,
      ),
    ).rejects.toThrow("forge");
    // The failure is also logged through `invoke`; only one batch was sent.
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "release_membership")).toHaveLength(1);
  });
});

// "Issues hinzufügen" into a later release (#1683): the same limit holds for `release_assign`.
describe("assignRelease", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockImplementation((_cmd: string, args: { numbers: number[] }) =>
      Promise.resolve(args.numbers),
    );
  });

  it("sends a large selection in batches to the same release and joins what changed", async () => {
    const numbers = Array.from({ length: 205 }, (_, i) => i + 1);
    const to = { kind: "release", id: 7 } as const;
    const changed = await assignRelease("acc", "o/r", numbers, to);
    const calls = invoke.mock.calls as [string, { numbers: number[]; to: unknown }][];
    expect(calls.every(([cmd, args]) => cmd === "release_assign" && args.to === to)).toBe(true);
    expect(calls.map(([, args]) => args.numbers.length)).toEqual([100, 100, 5]);
    expect(changed).toEqual(numbers);
  });

  it("sends one issue in one call", async () => {
    await assignRelease("acc", "o/r", [3], { kind: "none" });
    expect(invoke.mock.calls).toEqual([
      ["release_assign", { account: "acc", repo: "o/r", numbers: [3], to: { kind: "none" } }],
    ]);
  });
});
