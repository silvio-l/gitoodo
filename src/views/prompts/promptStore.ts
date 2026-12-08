// The prompt library as the views see it (#1820): read once, shared by the settings page and every
// picker, and replaced by the list each change returns, so all of them show the same prompts.

import { useEffect, useSyncExternalStore } from "react";
import { promptLibrary, type Prompt } from "../../core/promptsApi";

export type LibraryState =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly prompts: readonly Prompt[] };

let current: LibraryState = { state: "loading" };
let pending: Promise<void> | null = null;
const listeners = new Set<() => void>();

function emit(next: LibraryState): void {
  current = next;
  for (const listener of listeners) listener();
}

/** Puts the list a change returned in place. */
export function setPrompts(prompts: readonly Prompt[]): void {
  emit({ state: "ready", prompts });
}

/** Reads the library from the core; `force` reads again although it is loaded. */
export function loadPrompts(force = false): Promise<void> {
  if (!force && current.state === "ready") return Promise.resolve();
  if (pending !== null) return pending;
  if (current.state === "failed") emit({ state: "loading" });
  pending = promptLibrary()
    .then(setPrompts, () => {
      emit({ state: "failed" });
    })
    .finally(() => {
      pending = null;
    });
  return pending;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): LibraryState {
  return current;
}

/** The library; reading it starts the first load. */
export function usePromptLibrary(): LibraryState {
  useEffect(() => {
    void loadPrompts();
  }, []);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
