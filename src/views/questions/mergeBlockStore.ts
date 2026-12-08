// One copy of the refused merges (#942) for the whole window: the cards on "Asked of me" and the
// "needs you" number of the header and the badge read the same list, so they never disagree
// (#919). One poll runs while anything reads it.

import { useSyncExternalStore } from "react";
import { mergeBlocks, type MergeBlockEntry } from "../../core/api";
import { waitingBlocks } from "./mergeBlockModel";

/** How often the list is read again while anything shows it. */
const POLL_MS = 30_000;

let entries: readonly MergeBlockEntry[] = [];
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;

/** Takes a fresh list (a poll, or the answer of "Allow the merge account") and tells every reader. */
export function setMergeBlocks(list: readonly MergeBlockEntry[]): void {
  entries = list;
  for (const listener of listeners) listener();
}

/** Reads the list now; a failure keeps the last one (logged by the api layer). */
function loadMergeBlocks(): void {
  mergeBlocks().then(setMergeBlocks, () => undefined);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === null) {
    loadMergeBlocks();
    timer = setInterval(loadMergeBlocks, POLL_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** The refused merges as the dispatcher last wrote them. */
export function useMergeBlockEntries(): readonly MergeBlockEntry[] {
  return useSyncExternalStore(subscribe, () => entries);
}

/** How many refused merges still wait for the user (`waitingBlocks`), for the "needs you" number. */
export function useWaitingBlocks(): number {
  return waitingBlocks(useMergeBlockEntries()).length;
}
