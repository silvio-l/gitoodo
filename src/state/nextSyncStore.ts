// Keeps the classifier's poll clock (`nextSync.ts`) current for the status bar: asked every
// 10 s, every 2 s while a change of the user waits for the classifier, and at once after such a
// change. A classifier that does not answer gives `null`: no countdown, nothing pending.

import { useSyncExternalStore } from "react";
import { lastChange, subscribeChanges } from "../core/changes";
import { classifierPollTimes } from "../core/api";
import type { PollTimes } from "../core/types";
import { changeState } from "./nextSync";

const CALM_MS = 10_000;
const PENDING_MS = 2_000;

interface Clock {
  /** `undefined` until the classifier first answered. */
  readonly times: PollTimes | null | undefined;
  /** Epoch ms the clock was read; the countdown runs from there. */
  readonly readAt: number;
  readonly changeAt: number | null;
}

let current: Clock = { times: undefined, readAt: 0, changeAt: null };
const listeners = new Set<() => void>();
let timer: number | null = null;
let asking = false;
let unsubscribeChanges: (() => void) | null = null;

function set(next: Clock) {
  current = next;
  for (const listener of listeners) listener();
}

function schedule() {
  if (listeners.size === 0) return;
  const pending = changeState(current.times, current.changeAt, Date.now()).kind === "pending";
  timer = window.setTimeout(
    () => {
      timer = null;
      void ask();
    },
    pending ? PENDING_MS : CALM_MS,
  );
}

async function ask() {
  if (asking) return;
  asking = true;
  try {
    const times = await classifierPollTimes().catch(() => null);
    set({ times, readAt: Date.now(), changeAt: lastChange() });
  } finally {
    asking = false;
    if (timer === null) schedule();
  }
}

function onChange() {
  set({ ...current, changeAt: lastChange() });
  if (timer !== null) {
    window.clearTimeout(timer);
    timer = null;
  }
  void ask();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1) {
    unsubscribeChanges = subscribeChanges(onChange);
    if (timer === null) void ask();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    unsubscribeChanges?.();
    unsubscribeChanges = null;
    if (timer !== null) {
      window.clearTimeout(timer);
      timer = null;
    }
  };
}

/** Asks the clock again now (after "Sync now"). */
export function refreshNextSync(): void {
  if (listeners.size === 0) return;
  if (timer !== null) {
    window.clearTimeout(timer);
    timer = null;
  }
  void ask();
}

const idle = () => () => undefined;
const none: Clock = { times: null, readAt: 0, changeAt: null };

/** The classifier's poll clock and the user's last change; `times` `null` with `enabled` off. */
export function useNextSync(enabled = true): Clock {
  return useSyncExternalStore(
    enabled ? subscribe : idle,
    () => (enabled ? current : none),
    () => none,
  );
}
