// Keeps the classifier's pass (`classifierPass.ts`) current for every place that waits for it:
// the status bar, the queue and the start dialog read one shared state, polled once while any
// of them shows. Often while the pass runs, rarely after it, so a restarted classifier (after an
// update) is noticed. A classifier that does not answer (direct mode, store build, not set up)
// gives `null`: nothing waits for it.

import { useSyncExternalStore } from "react";
import { classifierPassProgress, orchestratorReadModel } from "../core/api";
import type { ReadModel } from "../core/types";
import { classifierPass, type ClassifierPass } from "./classifierPass";

const RUNNING_MS = 2_000;
const SETTLED_MS = 20_000;
const TIMEOUT_MS = 8_000;
/** A classifier that restarts (after an update) does not answer for a moment: only after this
 * many failed asks in a row does the window go on without it. */
const GIVE_UP_AFTER = 3;

/** `undefined` until the classifier first answered. */
let current: ClassifierPass | null | undefined = undefined;
const listeners = new Set<() => void>();
let timer: number | null = null;
let asking = false;
let failures = 0;

function set(next: ClassifierPass | null) {
  current = next;
  for (const listener of listeners) listener();
}

/** A read model fetched elsewhere (the board) keeps the shared state current as well. */
export function noteReadModel(model: ReadModel) {
  set(classifierPass(model));
}

function schedule() {
  if (listeners.size === 0) return;
  const settled = current === null ? failures >= GIVE_UP_AFTER : current?.complete === true;
  const wait = settled ? SETTLED_MS : RUNNING_MS;
  timer = window.setTimeout(() => {
    timer = null;
    void ask();
  }, wait);
}

async function ask() {
  if (asking) return;
  asking = true;
  try {
    const model = await Promise.race([
      orchestratorReadModel(),
      new Promise<never>((_, reject) => {
        window.setTimeout(() => {
          reject(new Error("timeout"));
        }, TIMEOUT_MS);
      }),
    ]);
    failures = 0;
    // The pass's plan from a classifier that tells it; an older one gives none.
    const progress =
      model.polled_at === undefined || model.polled_at === null
        ? await classifierPassProgress().catch(() => null)
        : null;
    set(classifierPass(model, progress));
  } catch {
    failures += 1;
    if (failures >= GIVE_UP_AFTER) set(null);
  } finally {
    asking = false;
    if (timer === null) schedule();
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1 && timer === null) void ask();
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      window.clearTimeout(timer);
      timer = null;
    }
  };
}

const idle = () => () => undefined;

/**
 * The classifier's pass; `undefined` until it first answered, `null` without a classifier or with
 * `enabled` off (direct mode: there is no classifier to ask).
 */
export function useClassifierPass(enabled = true): ClassifierPass | null | undefined {
  return useSyncExternalStore(
    enabled ? subscribe : idle,
    () => (enabled ? current : null),
    // Server rendering (tests) has no classifier.
    () => null,
  );
}
