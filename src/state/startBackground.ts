// The start in the background (#1421, docs/startup.md): once the user closed the start dialog
// while the start still loads, the status bar shows a small chip with how far it is; a click on
// the chip opens the dialog again. Nothing of it is stored: the next cold start decides anew.
// The same store says whether the start runs at all (#1692): while it does, a failure that the
// sync or the services still retry shows as loading, not as an error (see `startRetry.ts`).

import { useSyncExternalStore } from "react";

export interface StartBackground {
  /** The dialog is closed and the start still runs. */
  readonly loading: boolean;
  /** The whole start's progress, 0 to 1 (as the dialog's bar). */
  readonly fraction: number;
}

const IDLE: StartBackground = { loading: false, fraction: 0 };

let current = IDLE;
// Until the dialog says otherwise, a window counts as starting: it has just loaded.
let starting = true;
const listeners = new Set<() => void>();
const reopeners = new Set<() => void>();

/** The dialog tells where the start stands. */
export function publishStartBackground(next: StartBackground): void {
  const fraction = next.loading ? next.fraction : 0;
  if (next.loading === current.loading && fraction === current.fraction) return;
  current = { loading: next.loading, fraction };
  for (const listener of listeners) listener();
}

/** The dialog tells whether the start still runs (its steps are not through). */
export function publishStarting(next: boolean): void {
  if (next === starting) return;
  starting = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const snapshot = (): StartBackground => current;

/** For the status bar's chip. */
export function useStartBackground(): StartBackground {
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

const startingSnapshot = (): boolean => starting;

/** Whether the start still runs, for views that hold back a retried failure meanwhile. */
export function useStarting(): boolean {
  return useSyncExternalStore(subscribe, startingSnapshot, startingSnapshot);
}

/** The chip asks the dialog to open again. */
export function reopenStartDialog(): void {
  for (const reopen of reopeners) reopen();
}

/** The dialog listens for the chip; returns the way to stop listening. */
export function onReopenStartDialog(reopen: () => void): () => void {
  reopeners.add(reopen);
  return () => {
    reopeners.delete(reopen);
  };
}
