// The setting "Single-key shortcuts" (#1045) for components: hints such as `aria-keyshortcuts`
// only name a plain key while it acts.
import { useSyncExternalStore } from "react";
import { singleKeyShortcuts, subscribeSingleKeyShortcuts } from "./shortcuts";

export function useSingleKeys(): boolean {
  return useSyncExternalStore(subscribeSingleKeyShortcuts, singleKeyShortcuts, singleKeyShortcuts);
}
