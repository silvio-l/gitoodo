// Issues closed from the app (#1818): they leave the lists that offer open issues at once and
// stay out until the read model no longer lists them, at most `CLOSING_MS`. A refused close takes
// the issue back; the caller names the reason.

import { useSyncExternalStore } from "react";
import { closeIssue, type IssueTarget } from "../core/api";
import { priorityKey } from "./priority";
import { announceRepoPoll } from "./repoWork";

/** How long a closed issue stays hidden before the read model alone counts again. */
export const CLOSING_MS = 10 * 60_000;
/** Reads of the read model after a close: once the core answered, then after the next poll. */
const REREAD_MS = [0, 4_000, 15_000] as const;

/** Epoch ms of the close, by `account/owner/repo#n`. */
let closing: ReadonlyMap<string, number> = new Map();
const listeners = new Set<() => void>();

function publish(next: ReadonlyMap<string, number>): void {
  closing = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The issues closed from the app, by key, following every change. */
export function useClosing(): ReadonlyMap<string, number> {
  return useSyncExternalStore(subscribe, () => closing);
}

/**
 * Closes `target` on the forge without a comment: hidden at once, taken back when the forge
 * refuses (rejects with its error).
 */
export async function closeFromApp(target: IssueTarget): Promise<void> {
  const key = priorityKey(target.account, target.repo, target.number);
  publish(new Map(closing).set(key, Date.now()));
  try {
    await closeIssue(target, null);
  } catch (err) {
    const back = new Map(closing);
    back.delete(key);
    publish(back);
    throw err;
  }
  for (const delay of REREAD_MS) window.setTimeout(announceRepoPoll, delay);
}

/** Whether the issue `key` counts as closed from the app at `now`. */
export function isClosing(key: string, all: ReadonlyMap<string, number>, now: number): boolean {
  const at = all.get(key);
  return at !== undefined && now - at <= CLOSING_MS;
}

/** Resets the store (tests). */
export function resetClosing(): void {
  publish(new Map());
}
