// Agent session per repository (#433): who asked to open which repo's session. The buttons call
// `openAgentSession`; the host mounted once in the shell shows the dialog. Pages that show a single
// repo register it with `useSessionContext`, so the shortcut knows the repo without focus.

import { useEffect, useSyncExternalStore } from "react";

export interface SessionTarget {
  readonly account: string;
  readonly repo: string;
  /** The issue the session is opened for (#518); the primer and the title name it. */
  readonly issue?: number;
}

let pending: SessionTarget | null = null;
const contexts: SessionTarget[] = [];
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Asks the host to show the session dialog for `target`. */
export function openAgentSession(target: SessionTarget): void {
  pending = target;
  emit();
}

export function closeAgentSession(): void {
  pending = null;
  emit();
}

/** The repo whose dialog is open, or null. */
export function usePendingSession(): SessionTarget | null {
  return useSyncExternalStore(subscribe, () => pending);
}

/** The repo of the page shown last that registered one, for the shortcut. */
function currentSessionContext(): SessionTarget | null {
  return contexts.at(-1) ?? null;
}

/** Registers the repo a page shows while it is mounted; null registers nothing. */
export function useSessionContext(target: SessionTarget | null): void {
  const account = target?.account;
  const repo = target?.repo;
  useEffect(() => {
    if (account === undefined || repo === undefined) return;
    const entry: SessionTarget = { account, repo };
    contexts.push(entry);
    return () => {
      const index = contexts.indexOf(entry);
      if (index >= 0) contexts.splice(index, 1);
    };
  }, [account, repo]);
}

/** The repo of the focused element, else of the page. */
export function focusedSessionTarget(active: Element | null): SessionTarget | null {
  const holder = active?.closest("[data-session-account][data-session-repo]");
  const account = holder?.getAttribute("data-session-account");
  const repo = holder?.getAttribute("data-session-repo");
  if (account && repo) return { account, repo };
  return currentSessionContext();
}
