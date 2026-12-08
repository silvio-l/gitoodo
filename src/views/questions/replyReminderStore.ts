// One copy of the reminders to reply (#2066) for the whole window. The core looks at a watched
// issue on the forge at most every half hour and not while the read model lists it as open, so
// reading the list often costs no forge requests.

import { useSyncExternalStore } from "react";
import { replyReminders, type ReplyReminder } from "../../core/replyApi";

/** How often the list is read again while anything shows it. */
const POLL_MS = 5 * 60_000;

let entries: readonly ReplyReminder[] = [];
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;

function publish(list: readonly ReplyReminder[]): void {
  entries = list;
  for (const listener of listeners) listener();
}

/** Reads the list now; a failure keeps the last one (logged by the api layer). */
export function loadReplyReminders(): void {
  replyReminders().then(publish, () => undefined);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === null) {
    loadReplyReminders();
    timer = setInterval(loadReplyReminders, POLL_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}

/** The done issues whose reporter waits for a reply, oldest first. */
export function useReplyReminders(): readonly ReplyReminder[] {
  return useSyncExternalStore(subscribe, () => entries);
}
