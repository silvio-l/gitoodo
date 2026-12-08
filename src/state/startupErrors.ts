// Start-up errors reach the window twice at most: as the `startup-error` event and in the answer
// of `get_startup_errors` for a window that loaded after the event (#1218). Each shows once.

import type { CmdError } from "../core/types";

/** `shown` with the errors of `more` it does not hold yet, in their order. */
export function withStartupErrors(
  shown: readonly CmdError[],
  more: readonly CmdError[],
): readonly CmdError[] {
  const keys = new Set(shown.map((err) => JSON.stringify(err)));
  const added = more.filter((err) => {
    const key = JSON.stringify(err);
    if (keys.has(key)) return false;
    keys.add(key);
    return true;
  });
  return added.length === 0 ? shown : [...shown, ...added];
}

/** Kinds of the start-up errors that concern the global shortcut (#1380). */
export const SHORTCUT_KINDS: readonly string[] = ["invalid_shortcut", "shortcut_conflict"];

/** `shown` without the shortcut's errors, once a new shortcut (or none) is in place (#1380). */
export function withoutShortcutErrors(shown: readonly CmdError[]): readonly CmdError[] {
  return shown.some((err) => SHORTCUT_KINDS.includes(err.kind))
    ? shown.filter((err) => !SHORTCUT_KINDS.includes(err.kind))
    : shown;
}
