// "Trust this author" on an approval card (#916). Pure logic plus a small store for the app
// session; IntakeBundle.tsx renders it. The login goes into Settings → Dispatcher → Trusted
// authors right away (`trust_author`); the classifier lets the author's waiting contributions
// through on its next pass, so their rows leave the bundle at once. One undo takes the login off
// the list again while the notice shows.

import { isSystemLogin } from "./forwardModel";
import type { IntakeItem } from "./intake";

/** How long the notice with its undo stays after trusting someone. */
export const TRUST_UNDO_MS = 10_000;

/** How long a notice without undo (already trusted, failed, undone) stays. */
export const TRUST_NOTICE_MS = 6_000;

/**
 * Whether the bundle offers "Trust this author" for `author`: a known login of a person, never a
 * deleted account or another forge system account (`Ghost`, actions bots, `[bot]` apps, access
 * token users). The core refuses those as well.
 */
export function mayTrust(author: string): boolean {
  const login = author.trim();
  return login !== "" && !isSystemLogin(login);
}

export type TrustOutcome = "trusted" | "already" | "failed" | "undone" | "undoFailed";

export interface TrustNotice {
  readonly login: string;
  readonly outcome: TrustOutcome;
  /** Epoch ms of the outcome; the notice and its undo end after their window. */
  readonly at: number;
}

export interface TrustState {
  /** Logins trusted in this session (lower case); their rows leave the bundle. */
  readonly hidden: readonly string[];
  /** A request runs for this login; its button does nothing meanwhile. */
  readonly busy: string | null;
  readonly notice: TrustNotice | null;
}

export const EMPTY_TRUST: TrustState = { hidden: [], busy: null, notice: null };

const key = (login: string) => login.trim().toLowerCase();

/** A request for `login` started; refused (unchanged) while another one runs. */
export function started(state: TrustState, login: string): TrustState {
  return state.busy === null ? { ...state, busy: key(login) } : state;
}

/**
 * The core answered: `added` when the login is now listed, `false` when it was trusted already.
 * Either way the author's rows leave the bundle; the classifier clears them on its next pass.
 */
export function trusted(state: TrustState, login: string, added: boolean, at: number): TrustState {
  const value = key(login);
  return {
    hidden: state.hidden.includes(value) ? state.hidden : [...state.hidden, value],
    busy: null,
    notice: { login, outcome: added ? "trusted" : "already", at },
  };
}

/** Saving failed: nothing changed, the rows stay. */
export function failed(state: TrustState, login: string, at: number): TrustState {
  return { ...state, busy: null, notice: { login, outcome: "failed", at } };
}

/** The undo ran: `ok` when the login is off the list again, so its rows come back. */
export function undone(state: TrustState, login: string, ok: boolean, at: number): TrustState {
  const value = key(login);
  return {
    hidden: ok ? state.hidden.filter((l) => l !== value) : state.hidden,
    busy: null,
    notice: { login, outcome: ok ? "undone" : "undoFailed", at },
  };
}

/** The notice to show at `now`, if its window has not passed. */
export function shownNotice(state: TrustState, now: number): TrustNotice | null {
  const notice = state.notice;
  if (notice === null) return null;
  const window = notice.outcome === "trusted" ? TRUST_UNDO_MS : TRUST_NOTICE_MS;
  return now - notice.at < window ? notice : null;
}

/** Whether the shown notice offers its undo: only right after this session added the login. */
export function canUndo(state: TrustState, now: number): boolean {
  return shownNotice(state, now)?.outcome === "trusted" && state.busy === null;
}

/** The items whose author was not trusted in this session. */
export function withoutTrusted(
  items: readonly IntakeItem[],
  hidden: readonly string[],
): readonly IntakeItem[] {
  if (hidden.length === 0) return items;
  return items.filter((item) => !hidden.includes(key(item.author)));
}

export interface TrustStore {
  get: () => TrustState;
  subscribe: (listener: () => void) => () => void;
  change: (update: (state: TrustState) => TrustState) => void;
}

/** Holds the state outside the view, so a reply that lands after the view closed still counts. */
export function createTrustStore(): TrustStore {
  let state = EMPTY_TRUST;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    change: (update) => {
      const next = update(state);
      if (next === state) return;
      state = next;
      listeners.forEach((listener) => {
        listener();
      });
    },
  };
}
