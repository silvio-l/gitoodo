// One copy of the "Remember?" cards (#2236) for the whole window: the cards on "Asked of me" and
// the "needs you" number of the header, the badge and the tray read the same list, so they never
// disagree (#919). One poll runs while anything reads it; a decision hands back the new list, and
// one on a paired phone arrives as the event `memory-decided`.

import { useSyncExternalStore } from "react";
import { subscribe as subscribeEvent } from "../../core/api";
import { memoryInbox, type MemoryCard, type MemoryInboxReply } from "../../core/memoryApi";
import type { MemoryScope } from "../../core/memoryApi";

/** How often the list is read again while anything shows it. */
const POLL_MS = 30_000;

let cards: readonly MemoryCard[] = [];
/** The repositories Change scope offers, from the last reply. */
let repos: readonly MemoryScope[] = [];
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;
let stopEvent: (() => void) | null = null;

/** Takes a fresh reply (a poll, or the reply to a decision) and tells every reader. */
export function setMemoryCards(reply: Pick<MemoryInboxReply, "cards" | "repos">): void {
  cards = reply.cards;
  repos = reply.repos;
  for (const listener of listeners) listener();
}

/** Reads the list now; a failure keeps the last one (logged by the api layer). */
function loadMemoryCards(): void {
  memoryInbox({ action: "list" }).then(
    (reply) => {
      // A memory file that cannot be read shows no cards and says so on the memory page.
      setMemoryCards(reply);
    },
    () => undefined,
  );
}

/** Reads the list again now, after the memory changed elsewhere (the memory page). */
export function refreshMemoryCards(): void {
  if (listeners.size > 0) loadMemoryCards();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === null) {
    loadMemoryCards();
    timer = setInterval(loadMemoryCards, POLL_MS);
    // A decision on a paired phone shows here at once.
    stopEvent = subscribeEvent("memory-decided", loadMemoryCards);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
      stopEvent?.();
      stopEvent = null;
    }
  };
}

/** The waiting "Remember?" cards, oldest first. */
export function useMemoryCards(): readonly MemoryCard[] {
  return useSyncExternalStore(subscribe, () => cards);
}

/** The repositories Change scope offers on the cards. */
export function useMemoryRepos(): readonly MemoryScope[] {
  return useSyncExternalStore(subscribe, () => repos);
}

/** How many "Remember?" cards wait, for the "needs you" number: one per worker run. */
export function useWaitingMemory(): number {
  return useMemoryCards().length;
}
