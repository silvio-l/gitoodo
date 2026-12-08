// Opens the removal dialog from anywhere (sidebar menu, Settings › Repos) and tells views that
// keep their own copy of the settings when a removal or its undo changed them.

import type { ForgeKind } from "../../core/types";

/** A repo to remove; `forge` lets the dialog name the forge's trash before the rights check. */
export interface RemoveRequest {
  readonly account: string;
  readonly repo: string;
  readonly forge?: ForgeKind;
}

type Opener = (targets: readonly RemoveRequest[]) => void;

let opener: Opener | null = null;
const listeners = new Set<() => void>();

/** Opens "Aus Gitoodo entfernen …" for one or several repos (a multi-selection). */
export function openRepoRemove(targets: readonly RemoveRequest[]): void {
  if (targets.length > 0) opener?.(targets);
}

/** Called by the mounted dialog host; returns the unregister function. */
export function registerRemoveOpener(open: Opener): () => void {
  opener = open;
  return () => {
    if (opener === open) opener = null;
  };
}

/** Runs `listener` after a removal or its undo changed settings and orchestration. */
export function onRepoRemovalChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function notifyRepoRemovalChange(): void {
  for (const listener of listeners) listener();
}
