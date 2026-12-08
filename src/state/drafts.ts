// Drafts of settings forms that only their own "Save" stores (#1386): an automation being edited,
// this machine's new name. Most settings save by themselves (#935, #1346); these forms keep what
// is typed here instead of in their component, so leaving the page and coming back finds the
// form open as it was. A draft goes when it is saved or cancelled. Quitting with a draft that
// holds changes asks whether to discard them (`QuitHost`).

import { useCallback, useSyncExternalStore } from "react";

interface Entry {
  readonly value: unknown;
  /** What the quit question names for this draft, `null` while it changes nothing. */
  readonly unsaved: () => string | null;
}

const drafts = new Map<string, Entry>();
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The value kept under `key`, `null` without a draft. */
export function draftOf(key: string): unknown {
  return drafts.get(key)?.value ?? null;
}

/**
 * Keeps `value` under `key` (`null` drops the draft). `unsaved` names the draft for the quit
 * question while it holds changes, and returns `null` while it does not.
 */
export function keepDraft<T>(
  key: string,
  value: T | null,
  unsaved: (value: T) => string | null,
): void {
  if (value === null) {
    if (!drafts.delete(key)) return;
  } else {
    drafts.set(key, {
      value,
      unsaved: () => unsaved(value),
    });
  }
  notify();
}

/** The names of the drafts with changes that only their form's "Save" would store. */
export function unsavedDrafts(): string[] {
  const names: string[] = [];
  for (const entry of drafts.values()) {
    try {
      const name = entry.unsaved();
      if (name !== null) names.push(name);
    } catch {
      // A draft that cannot name itself does not hold the quit.
    }
  }
  return names;
}

/** Drops every draft: the user discarded them. */
export function discardDrafts(): void {
  if (drafts.size === 0) return;
  drafts.clear();
  notify();
}

/**
 * A form's draft under `key` and its setter. The setter takes the next value (or a function of
 * the current one); `null` drops the draft.
 */
export function useDraft<T>(
  key: string,
  unsaved: (value: T) => string | null,
): readonly [T | null, (next: T | null | ((current: T | null) => T | null)) => void] {
  const read = () => draftOf(key) as T | null;
  const value = useSyncExternalStore(subscribe, read, read);
  const set = useCallback(
    (next: T | null | ((current: T | null) => T | null)) => {
      const resolved =
        typeof next === "function"
          ? (next as (current: T | null) => T | null)(draftOf(key) as T | null)
          : next;
      keepDraft(key, resolved, unsaved);
    },
    [key, unsaved],
  );
  return [value, set] as const;
}
