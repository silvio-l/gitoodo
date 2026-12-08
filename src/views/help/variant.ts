// Build variant (store or direct, macOS or not), asked from the core once for all places.

import { buildVariant } from "../../core/api";

export interface Variant {
  readonly store: boolean;
  readonly mac: boolean;
}

/** Platform guess from the web view, until the core answers. */
export const guessMac = navigator.userAgent.includes("Mac");

// Until the core answers: no updater entry (the safe store default) and the key of this OS.
export const GUESS: Variant = { store: true, mac: guessMac };

let variant: Promise<Variant> | null = null;

/** The build variant, asked once for all places. */
export function loadVariant(): Promise<Variant> {
  variant ??= buildVariant().then(
    (info) => ({ store: info.store, mac: info.os === "macos" }),
    () => GUESS,
  );
  return variant;
}
