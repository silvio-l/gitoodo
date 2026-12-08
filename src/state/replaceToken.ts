// Opens "Token ersetzen …" from anywhere (account list, rights check, scope hint, status
// page, removal dialog) and tells open views when an account's token was replaced, so their rights
// checks and token warnings run again at once.

import type { AccountConfig, RightsMode } from "../core/types";

export interface ReplaceRequest {
  /** The account, or its id among the synced accounts. */
  readonly account: AccountConfig | string;
  /** The rights the permission list names; the app's operating mode unless said otherwise. */
  readonly mode?: "questions" | RightsMode;
  /** The own account's admin scope is what the worker account setup waits for (#764). */
  readonly adminScope?: boolean;
}

type Opener = (request: ReplaceRequest) => void;

let opener: Opener | null = null;
const listeners = new Set<(account: string) => void>();

export function openReplaceToken(request: ReplaceRequest): void {
  opener?.(request);
}

/** Called by the mounted dialog host; returns the unregister function. */
export function registerReplaceOpener(open: Opener): () => void {
  opener = open;
  return () => {
    if (opener === open) opener = null;
  };
}

/** Runs `listener` with the account id after its new token was stored. */
export function onTokenReplaced(listener: (account: string) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function notifyTokenReplaced(account: string): void {
  for (const listener of listeners) listener(account);
}
