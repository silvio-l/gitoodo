// Seen state of list items, as the core keeps it (crates/core/src/store/viewed.rs). The core owns
// the rule; the webview only reports which items were visible and draws the dots.
//
// An item marked seen in this window session keeps its dot until the window loses focus, so a
// dot never vanishes under the user's eyes: the list says "new" for as long as it is looked at.

import type { Unseen } from "../core/types";

/** Seen-mark key of a question, as `question_key` in crates/core/src/sync/counts.rs. */
export function questionKey(repo: string, number: number): string {
  return `q:${repo}#${String(number)}`;
}

/** Account and key in one string, for sets of items across accounts. */
export function itemId(account: string, key: string): string {
  return `${account}\u0000${key}`;
}

/** Items marked seen in this window session, per `itemId`. */
export type Held = ReadonlySet<string>;

/** The hold without one item, for an explicit mark-read that must show at once. */
export function release(held: Held, id: string): Held {
  if (!held.has(id)) return held;
  const next = new Set(held);
  next.delete(id);
  return next;
}

/** Whether the core still counts the item as unseen. */
export function isUnseen(unseen: Unseen, account: string, key: string): boolean {
  return unseen[account]?.includes(key) ?? false;
}

/** The unseen list without one item (the core has it as seen after an explicit mark-read). */
export function withoutUnseen(unseen: Unseen, account: string, key: string): Unseen {
  const keys = unseen[account];
  if (!keys?.includes(key)) return unseen;
  return { ...unseen, [account]: keys.filter((k) => k !== key) };
}

/** Whether the list shows a dot: unseen in the core, or seen only in this window session. */
export function showsDot(unseen: Unseen, held: Held, account: string, key: string): boolean {
  return isUnseen(unseen, account, key) || held.has(itemId(account, key));
}

/** Visible items grouped per account, without those already sent; keeps the input order. */
export function batchByAccount(
  visible: Iterable<{ readonly account: string; readonly key: string }>,
  sent: ReadonlySet<string>,
): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const { account, key } of visible) {
    if (sent.has(itemId(account, key))) continue;
    const keys = out.get(account) ?? [];
    if (!keys.includes(key)) keys.push(key);
    out.set(account, keys);
  }
  return out;
}

/**
 * Whether the window is in front, so what it shows counts as seen. `opened` is set by the shell's
 * `window-opened` event and covers a webview that does not report focus right after being shown;
 * a hidden document never counts.
 */
export function isWindowActive(
  visibility: DocumentVisibilityState,
  hasFocus: boolean,
  opened: boolean,
): boolean {
  return visibility === "visible" && (opened || hasFocus);
}
