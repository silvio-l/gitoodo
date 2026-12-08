// Triage's status (#1471), polled once for the status bar and the system row of the sessions:
// every reader shares one poll, which runs while at least one of them is on screen.

import { useSyncExternalStore } from "react";
import { triageStatus } from "../../core/api";
import type { StepStatus } from "../../core/types";

/** A call takes seconds; the row does not need to be faster. */
const POLL_MS = 10_000;

let last: StepStatus | null = null;
const readers = new Set<() => void>();
let timer: ReturnType<typeof setTimeout> | undefined;
/** A read is under way: a reader that comes meanwhile waits for it instead of starting another. */
let reading = false;

function poll(): void {
  timer = undefined;
  reading = true;
  triageStatus()
    .then((status) => {
      last = status;
      for (const tell of readers) tell();
    })
    .catch(() => {
      // An older core without the command: nothing shows.
    })
    .finally(() => {
      reading = false;
      if (readers.size > 0) timer = setTimeout(poll, POLL_MS);
    });
}

function subscribe(tell: () => void): () => void {
  readers.add(tell);
  if (!reading && timer === undefined) poll();
  return () => {
    readers.delete(tell);
    if (readers.size === 0) {
      clearTimeout(timer);
      timer = undefined;
    }
  };
}

/** Triage's last status; `null` until it answered. */
export function useTriageStatus(): StepStatus | null {
  return useSyncExternalStore(subscribe, () => last);
}
