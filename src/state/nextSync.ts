// When the next sync comes and when a change the user just made takes effect (docs/startup.md,
// "Next sync"). The classifier reads the forges in polls; the dispatcher's push round places from
// the model of the last finished poll every few seconds. A change on the forge therefore reaches
// the autopilot with the end of the first poll that started after it, plus at most one push
// round. The core asks the classifier to poll at once after each change from the app, so that
// poll is either the one running now (when it started after the change), the one right after the
// running one, or one that starts now. Pure; `nextSyncStore.ts` keeps the clock current.

import type { PollTimes } from "../core/types";

/** `PUSH_ROUND_SECS` in crates/core/src/service_rpc.rs. */
export const PUSH_ROUND_MS = 5_000;

/** After this long a change no longer counts as pending, whatever the clock says. */
export const PENDING_AT_MOST_MS = 15 * 60_000;

const at = (text: string | null | undefined): number | null => {
  if (text === undefined || text === null) return null;
  const ms = Date.parse(text);
  return Number.isNaN(ms) ? null : ms;
};

/** Milliseconds until the next poll starts by itself; `null` while one runs or unknown. */
/**
 * When the shown picture was last read: the app's own sync or the classifier's last poll,
 * whichever is newer (the classifier polls every minute, the app's own sync less often).
 */
export function lastSyncAt(appSync: number, times: PollTimes | null | undefined): number {
  return Math.max(appSync, at(times?.polled_at) ?? 0);
}

export function nextSyncIn(times: PollTimes | null | undefined, now: number): number | null {
  if (times === undefined || times === null) return null;
  if (at(times.running_since) !== null) return null;
  const next = at(times.next_at);
  return next === null ? null : Math.max(0, next - now);
}

export type ChangeState =
  /** Nothing pending: no change, or the autopilot works with it already. */
  | { readonly kind: "none" }
  /** The change takes effect in about `inMs`; `null` when no poll duration is known yet. */
  | { readonly kind: "pending"; readonly inMs: number | null };

/**
 * Whether the user's change at `changeAt` (epoch ms) still waits for the classifier, and for how
 * long about. The estimate is the last poll's duration: it never goes below one push round, and
 * a poll that takes longer than the last one leaves it at that round instead of counting past zero.
 */
export function changeState(
  times: PollTimes | null | undefined,
  changeAt: number | null,
  now: number,
): ChangeState {
  if (changeAt === null || times === undefined || times === null) return { kind: "none" };
  // A classifier that stopped polling is the status page's matter, not a change still pending.
  if (now - changeAt > PENDING_AT_MOST_MS) return { kind: "none" };
  const polled = at(times.polled_at);
  const running = at(times.running_since);
  const took = times.last_took_ms ?? null;
  // The first poll that started after the change is through; one push round later the
  // dispatcher has placed with it.
  if (polled !== null && took !== null && polled - took >= changeAt) {
    return now - polled >= PUSH_ROUND_MS
      ? { kind: "none" }
      : { kind: "pending", inMs: Math.max(0, polled + PUSH_ROUND_MS - now) };
  }
  if (took === null) return { kind: "pending", inMs: null };
  let end: number;
  // The poll running now started after the change; one that started before it is followed by
  // the poll the core asked for; between two polls that one starts now.
  if (running !== null && running >= changeAt) end = running + took;
  else if (running !== null) end = running + 2 * took;
  else end = Math.max(now, at(times.next_at) ?? now) + took;
  return { kind: "pending", inMs: Math.max(PUSH_ROUND_MS, end + PUSH_ROUND_MS - now) };
}

/** "0:42", "12:05": minutes and seconds of a countdown. */
export function clock(ms: number): string {
  const total = Math.ceil(ms / 1000);
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

/** Rounded up to tens of seconds below two minutes, to whole minutes above: "~40 s" stays calm. */
export function roughSeconds(ms: number): number {
  const s = Math.ceil(ms / 1000);
  if (s <= 10) return Math.max(5, Math.ceil(s / 5) * 5);
  if (s < 120) return Math.ceil(s / 10) * 10;
  return Math.ceil(s / 60) * 60;
}
