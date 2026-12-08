import { describe, expect, it } from "vitest";
import { leaseElsewhere, leaseHolds, leaseMachine } from "./lease";

const NOW = Date.parse("2026-11-16T11:00:00Z");
const lease = { worker: "gitoodo-1", host: "pc840", expires_at: "2026-11-16T12:00:00Z" };

describe("lease rule", () => {
  it("holds only what the core counts and what has not expired since", () => {
    expect(leaseHolds({ ...lease, active: true }, NOW)).toBe(true);
    // Expiry is exclusive, as `Lease::expired` (`now >= expires_at`).
    expect(leaseHolds({ ...lease, active: true }, Date.parse(lease.expires_at))).toBe(false);
    expect(leaseHolds({ ...lease, active: false }, NOW)).toBe(false);
    expect(leaseHolds(lease, NOW)).toBe(false);
    expect(leaseHolds({ ...lease, active: true, expires_at: "garbage" }, NOW)).toBe(false);
    expect(leaseHolds(null, NOW)).toBe(false);
    expect(leaseHolds(undefined, NOW)).toBe(false);
  });

  it("names a machine only when the lease names one", () => {
    expect(leaseMachine(lease)).toBe("pc840");
    expect(leaseMachine({ ...lease, host: "local" })).toBeNull();
    expect(leaseMachine({ ...lease, host: " " })).toBeNull();
  });

  it("places a lease elsewhere only on a known other machine (#337)", () => {
    const held = { ...lease, active: true };
    expect(leaseElsewhere(held, NOW)).toBe("pc840");
    // Another install's own `local`, named by its origin.
    expect(leaseElsewhere({ ...held, host: "local", origin: "laptop" }, NOW)).toBe("laptop");
    // This machine's own: counts only while its dispatcher lists the worker.
    expect(
      leaseElsewhere({ ...held, host: "local", origin: "studio", ours: true }, NOW),
    ).toBeNull();
    // A `local` lease of unknown origin proves no worker anywhere.
    expect(leaseElsewhere({ ...held, host: "local" }, NOW)).toBeNull();
    expect(leaseElsewhere({ ...held, expires_at: "2026-11-16T10:00:00Z" }, NOW)).toBeNull();
    expect(leaseElsewhere(null, NOW)).toBeNull();
  });
});
