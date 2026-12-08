// The status window's worker list and opener for views inside the shell (#736): the overview's
// worker tile reads the same list the status window shows and opens that window on a click.

import { createContext, use } from "react";
import type { DispatcherWorkers } from "../../core/types";
import type { Health } from "./model";

export interface StatusAccess {
  /** The status window's worker list; `null` until it answered. */
  readonly workers: DispatcherWorkers | null;
  /** Opens the status window. */
  readonly open: () => void;
  /** The health the status window shows; the hints at the repos read it too (#885). */
  readonly health: Health;
  /** Reads the health again, after a fix. */
  readonly refresh: () => void;
}

export const StatusAccessContext = createContext<StatusAccess | null>(null);

/** `null` outside the shell (tests, onboarding). */
export function useStatusAccess(): StatusAccess | null {
  return use(StatusAccessContext);
}
