import { describe, expect, it } from "vitest";
import { MIN_BUSY_MS, refreshState } from "./refresh";

describe("refreshState (#1360)", () => {
  it("is idle until the button is pressed", () => {
    expect(refreshState(null, 1_000, 5_000)).toBe("idle");
    expect(refreshState(null, null, 5_000)).toBe("idle");
  });

  it("is busy while only a read from before the press is shown", () => {
    expect(refreshState(10_000, 9_000, 20_000)).toBe("busy");
    expect(refreshState(10_000, null, 20_000)).toBe("busy");
  });

  it("stays busy for the shortest visible time when the read answers at once", () => {
    expect(refreshState(10_000, 10_000, 10_000 + MIN_BUSY_MS - 1)).toBe("busy");
    expect(refreshState(10_000, 10_000, 10_000 + MIN_BUSY_MS)).toBe("done");
  });

  it("is done once a read started at or after the press is shown", () => {
    expect(refreshState(10_000, 10_050, 12_000)).toBe("done");
  });
});
