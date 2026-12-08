import { describe, expect, it } from "vitest";
import type { DispatcherStatusReply } from "../../core/types";
import { idleWorkers } from "./useIdleWorkers";

const running = (workers: number, max: number) =>
  ({
    state: "running",
    status: { workers, max_workers: max, queued: 0 },
  }) as unknown as DispatcherStatusReply;

describe("idleWorkers (#337)", () => {
  it("names the free slots on this machine instead of an empty list", () => {
    expect(idleWorkers(running(0, 2), "macstudio")).toEqual({ free: 2, host: "macstudio" });
    expect(idleWorkers(running(3, 2), "mac")).toEqual({ free: 0, host: "mac" });
  });
  it("keeps the plain sentence without a dispatcher or a name", () => {
    expect(idleWorkers(null, "mac")).toBeNull();
    expect(idleWorkers({ state: "offline" } as unknown as DispatcherStatusReply, "mac")).toBeNull();
    expect(idleWorkers(running(0, 2), null)).toBeNull();
    expect(idleWorkers(running(0, 2), " ")).toBeNull();
  });
});
