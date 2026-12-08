import type { WindowMode } from "../../core/api";
import type { MessageKey } from "../../i18n";

/**
 * Outcome of "Standardgröße" (#1326). It lives outside the settings tree: shrinking an enlarged
 * window crosses the split-view breakpoint, the settings page remounts with its rows, and a state
 * kept in the row would fall back to the hint before anyone could read the confirmation.
 */
export interface WindowSizeReset {
  readonly outcome: "idle" | "done" | "failed";
  /** Mode of the window that was reset; picks the size the confirmation names. */
  readonly mode: WindowMode | null;
  /** When the outcome arrived (`Date.now()`), so only a fresh reset pulls the focus back. */
  readonly at: number;
}

const IDLE: WindowSizeReset = { outcome: "idle", mode: null, at: 0 };

let current: WindowSizeReset = IDLE;
const listeners = new Set<() => void>();

export function windowSizeReset(): WindowSizeReset {
  return current;
}

export function setWindowSizeReset(next: WindowSizeReset): void {
  current = next;
  for (const listener of listeners) listener();
}

/** Forgets the outcome; settings call it when they close, so reopening shows the hint again. */
export function clearWindowSizeReset(): void {
  if (current !== IDLE) setWindowSizeReset(IDLE);
}

export function subscribeWindowSizeReset(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Default sizes in logical points: `store/window.rs` (docked) and `store/detached.rs` (window). */
export const DOCKED_DEFAULT = { width: 400, height: 680 } as const;
export const WINDOW_DEFAULT = { width: 900, height: 700 } as const;

function sizeText(size: { readonly width: number; readonly height: number }): string {
  return `${String(size.width)} × ${String(size.height)}`;
}

/** Status line of the row: the confirmation with the new size, else what the button resets. */
export function windowSizeStatus(
  reset: WindowSizeReset,
  mode: WindowMode | null,
): { readonly key: MessageKey; readonly vars?: Readonly<Record<string, string>> } {
  if (reset.outcome === "done") {
    const size = reset.mode === "detached" ? WINDOW_DEFAULT : DOCKED_DEFAULT;
    return { key: "settings.windowSizeResetDone", vars: { size: sizeText(size) } };
  }
  if (mode === "popover") {
    return { key: "settings.windowSizeHintDocked", vars: { size: sizeText(DOCKED_DEFAULT) } };
  }
  if (mode === "detached") {
    return {
      key: "settings.windowSizeHintWindow",
      vars: { size: sizeText(WINDOW_DEFAULT), docked: sizeText(DOCKED_DEFAULT) },
    };
  }
  return { key: "settings.windowSizeHint" };
}

/** How long after a reset the row keeps its focused button in view while the window settles. */
export const SETTLE_MS = 1500;

/** Whether a reset is fresh enough that a remounted row should take the focus back. */
export function freshReset(reset: WindowSizeReset, now: number): boolean {
  return reset.outcome === "done" && now - reset.at < SETTLE_MS;
}
