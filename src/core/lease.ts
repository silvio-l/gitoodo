// When a lease on an issue counts as work in progress. The core decides at each poll with the
// dispatcher's own rule (`Lease::holds` in crates/core/src/orchestration/mod.rs: not completed,
// not expired, the issue still in progress or in review) and sends it as `active`. Between polls
// the same expiry (`Lease::expired`: `now >= expires_at`) keeps applying, so a lease that runs
// out does not stay "in progress" until the next poll. Nothing here invents a rule of its own.

import type { LeaseHolder } from "./types";

/** The dispatcher's name for the machine it runs on (`LOCAL_ID` in dispatch/host.rs). */
export const LOCAL_HOST = "local";

/** Whether `lease` holds its issue at `now` (epoch ms); `false` for none. */
export function leaseHolds(lease: LeaseHolder | null | undefined, now: number): boolean {
  if (lease?.active !== true) return false;
  const expires = Date.parse(lease.expires_at);
  return Number.isFinite(expires) && now < expires;
}

/**
 * The machine a lease names, or `null` when it names none: `local` is the dispatcher's own
 * machine as that dispatcher wrote it, which for a lease held elsewhere is not this one.
 */
export function leaseMachine(lease: LeaseHolder): string | null {
  const host = lease.host.trim();
  return host === "" || host === LOCAL_HOST ? null : host;
}

/**
 * The machine another dispatcher's lease in force says its worker runs on, or `null` when the
 * lease does not count as work there (#337): none, not in force, taken by this machine's own
 * dispatcher (it counts only while that dispatcher lists the worker), or a `local` lease of
 * unknown origin, which proves no worker anywhere. Only a known other machine is "elsewhere".
 */
export function leaseElsewhere(lease: LeaseHolder | null | undefined, now: number): string | null {
  if (lease === null || lease === undefined || !leaseHolds(lease, now)) return null;
  if (lease.ours === true) return null;
  const machine = leaseMachine(lease);
  if (machine !== null) return machine;
  const origin = lease.origin?.trim() ?? "";
  return origin === "" ? null : origin;
}
