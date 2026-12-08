// The hook side of `startRetry.ts` (#1692): which failing keys are still being retried during the
// start, so their view keeps saying "loading …" instead of an error. With `retry`, the view's own
// read is retried every few seconds meanwhile; the sync and the services retry on their own.

import { useEffect, useRef, useState } from "react";
import { failingSince } from "./startDialog";
import { stillRetrying } from "./startRetry";
import { useStarting } from "./startBackground";

/** How often a view's own read is tried again while it is held back. */
const RETRY_EVERY_MS = 3_000;

const NONE: ReadonlySet<string> = new Set();

/**
 * The keys of `failing` that still count as retried at `now`: while the start runs, a key seen
 * failing for less than the grace, or not seen yet (it failed just now). Pure.
 */
export function retriedKeys(
  failing: readonly string[],
  since: ReadonlyMap<string, number>,
  now: number,
  starting: boolean,
): ReadonlySet<string> {
  if (!starting) return NONE;
  const out = failing.filter((key) => stillRetrying(since.get(key) ?? now, now, starting));
  return out.length === 0 ? NONE : new Set(out);
}

/** How often the clock is read while something fails during the start. */
const TICK_MS = 1_000;

/** The `failing` keys that still count as retried; empty once the start is through. */
export function useRetryGrace(failing: readonly string[], retry?: () => void): ReadonlySet<string> {
  const starting = useStarting();
  const current = useRef(failing);
  useEffect(() => {
    current.current = failing;
  });
  // Since when each key fails, and when the clock was read last; a key not noted yet failed
  // just now.
  const [clock, setClock] = useState<{
    readonly since: ReadonlyMap<string, number>;
    readonly now: number;
  }>(() => ({ since: new Map(), now: 0 }));

  // The clock runs while something fails during the start, so a grace that ends shows its error.
  // Each run starts afresh: a key that failed in an earlier run gets a new grace.
  const watching = starting && failing.length > 0;
  useEffect(() => {
    if (!watching) return undefined;
    let fresh = true;
    const look = () => {
      const now = Date.now();
      const before = fresh ? new Map<string, number>() : null;
      fresh = false;
      setClock((c) => ({ since: failingSince(before ?? c.since, current.current, now), now }));
    };
    const first = window.setTimeout(look, 0);
    const id = window.setInterval(look, TICK_MS);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(id);
    };
  }, [watching]);

  const retrying = retriedKeys(failing, clock.since, clock.now, starting);

  const again = useRef(retry);
  useEffect(() => {
    again.current = retry;
  });
  const active = retrying.size > 0 && retry !== undefined;
  useEffect(() => {
    if (!active) return undefined;
    const id = window.setInterval(() => {
      again.current?.();
    }, RETRY_EVERY_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [active]);

  return retrying;
}
