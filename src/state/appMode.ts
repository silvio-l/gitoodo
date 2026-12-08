// The app mode the shell shows (header stop, chat tab): one copy for the whole window. It is read
// from the settings on every view change and taken over at once from every save (#1371), so a
// mode switched in the settings shows while they are still open.

import { useEffect, useSyncExternalStore } from "react";
import { getSettings, onSettingsSaved } from "../core/api";
import type { Settings } from "../core/types";

/** `null` until the settings were first read. */
let orchestrator: boolean | null = null;
/** Counts saves; a read started before the latest save is stale and ignored. */
let saves = 0;
const listeners = new Set<() => void>();

function set(next: boolean): void {
  if (next === orchestrator) return;
  orchestrator = next;
  for (const listener of listeners) listener();
}

function isOrchestrator(settings: Settings): boolean {
  return settings.app_mode === "orchestrator";
}

onSettingsSaved((saved) => {
  saves += 1;
  set(isOrchestrator(saved));
});

/** Reads the mode from the settings again; a failed first read counts as direct mode. */
export function refreshAppMode(): Promise<void> {
  const started = saves;
  return getSettings().then(
    (settings) => {
      if (started === saves) set(isOrchestrator(settings));
    },
    () => {
      if (orchestrator === null) set(false);
    },
  );
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): boolean | null {
  return orchestrator;
}

/**
 * Whether the app runs in orchestrator mode; `null` until the settings are read. Read again on
 * every view change and followed at once on every save of the settings.
 */
export function useOrchestratorMode(view: string): boolean | null {
  const mode = useSyncExternalStore(subscribe, snapshot, snapshot);
  useEffect(() => {
    void refreshAppMode();
  }, [view]);
  return mode;
}
