// Which week the overview's activity should open on (#1388): the weekly review card links to the
// week it showed, so its figures can be found again after the card is closed. A request waits
// until the activity panel has that week and takes it; one request at a time, for the session.

import { useSyncExternalStore } from "react";

let requested: number | null = null;
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) listener();
}

/** Asks the overview's activity to show the week starting at `start` (a local week start). */
export function focusWeek(start: Date): void {
  requested = start.getTime();
  emit();
}

/** The panel showed the requested week; a later visit opens on the running week again. */
export function takeWeekFocus(): void {
  if (requested === null) return;
  requested = null;
  emit();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The requested week start (epoch ms), `null` without a request. */
export function useWeekFocus(): number | null {
  return useSyncExternalStore(
    subscribe,
    () => requested,
    () => requested,
  );
}
