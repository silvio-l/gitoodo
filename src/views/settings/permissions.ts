// Pure mapping from a system state to the behaviour of the UI; see docs/permissions.md.

import type { BuildInfo, NotificationPermission } from "../../core/api";

/**
 * How the skill actions reach `~/.claude`: the direct build writes it itself, the sandboxed
 * store build explains first and then asks for the folder in the system's open panel.
 */
export function skillAccess(build: BuildInfo | null): "direct" | "pick-folder" {
  return build?.store === true ? "pick-folder" : "direct";
}

/** How long a forge check runs before a local forge gets the note about the macOS prompt (#1207). */
export const LOCAL_NETWORK_WAIT_MS = 3000;

/**
 * The note about the macOS "Local Network" permission for a forge check (#1207): `waiting` while
 * a check of a local forge has run for a few seconds (the system prompt may sit behind the
 * window), `blocked` after it failed as unreachable (the permission was declined or the server is
 * down). `applies` is the backend's verdict: macOS and a local host. Otherwise no note.
 */
export function localNetworkNote(state: {
  readonly busy: boolean;
  readonly waitedLong: boolean;
  readonly errorKind: string | null;
  readonly applies: boolean;
}): "waiting" | "blocked" | null {
  if (!state.applies) return null;
  if (state.busy) return state.waitedLong ? "waiting" : null;
  return state.errorKind === "forge_unreachable" ? "blocked" : null;
}

/**
 * Which note the notifications page shows: a clear one when the system reports them turned off,
 * the "Allow notifications" button while not asked yet (#1215), otherwise the general hint (also
 * while the state is still loading or cannot be read).
 */
export function notifyHint(
  permission: NotificationPermission | null,
): "denied" | "undecided" | "general" {
  if (permission === "denied") return "denied";
  return permission === "undecided" ? "undecided" : "general";
}
