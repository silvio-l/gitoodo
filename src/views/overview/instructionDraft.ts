// The draft of "Send instruction" (#1113): the text the dialog held when it closed without
// delivering it to every chosen session, per repo. Escape or "Close" keeps it; reopening the
// dialog brings it back until it is sent or discarded. It also survives a restart.

import type { DraftStorage } from "./taskDraft";

const memory = new Map<string, string>();

function storageKey(account: string, repo: string): string {
  return `gitoodo.instructionDraft.${account}/${repo}`;
}

function browserStorage(): DraftStorage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** The kept text, or `null` when there is none. */
export function loadInstructionDraft(
  account: string,
  repo: string,
  storage: DraftStorage | null = browserStorage(),
): string | null {
  const key = storageKey(account, repo);
  const held = memory.get(key);
  if (held !== undefined) return held;
  let raw: string | null;
  try {
    raw = storage?.getItem(key) ?? null;
  } catch {
    return null;
  }
  return raw === null || raw.trim() === "" ? null : raw;
}

/** Keeps `text`; a blank one clears the draft. */
export function saveInstructionDraft(
  account: string,
  repo: string,
  text: string,
  storage: DraftStorage | null = browserStorage(),
): void {
  if (text.trim() === "") {
    clearInstructionDraft(account, repo, storage);
    return;
  }
  const key = storageKey(account, repo);
  memory.set(key, text);
  try {
    storage?.setItem(key, text);
  } catch {
    // Full or blocked storage: the draft still lives until the app quits.
  }
}

export function clearInstructionDraft(
  account: string,
  repo: string,
  storage: DraftStorage | null = browserStorage(),
): void {
  const key = storageKey(account, repo);
  memory.delete(key);
  try {
    storage?.removeItem(key);
  } catch {
    // Nothing to do.
  }
}
