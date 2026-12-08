// Escape in a text field of a sheet leaves the field first; the next Escape closes the sheet.
// Leaving it with `blur()` dropped the focus on the page (#1598): a screen reader lost its place
// and the keyboard had no control to go on from. The control before the field takes it instead,
// as Shift+Tab would: the "none of these" choice before its text, the toggle before its note.

import { tabbable } from "./modalDialog";

/**
 * Where focus goes when it leaves `field`: the entry before it in Tab order, else the one after
 * it, else null (the field keeps the focus).
 */
export function leaveTarget<T>(list: readonly T[], field: T): T | null {
  const at = list.indexOf(field);
  if (at < 0) return null;
  return list[at - 1] ?? list[at + 1] ?? null;
}

/** Moves the focus out of `field` to its neighbour in Tab order, never to the page. */
export function leaveField(field: HTMLElement): void {
  const list = tabbable(document.body).filter(
    (el) => el === field || el.closest("[inert]") === null,
  );
  leaveTarget(list, field)?.focus();
}
