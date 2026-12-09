// The window's one Full Disk Access hint (#2790); see fullDiskHint.ts.

import { useEffect, useSyncExternalStore } from "react";
import { fullDiskAccessStatus, notificationStatus, notifyAttention } from "../../core/api";
import { t } from "../../i18n";
import { createFullDiskHint } from "./fullDiskHintState";

/** Folders and services change rarely; a return to the window checks at once anyway. */
const RECHECK_MS = 10 * 60_000;

export const fullDiskHint = createFullDiskHint({
  storage: () => window.localStorage,
  status: fullDiskAccessStatus,
  permission: notificationStatus,
  notify: () =>
    notifyAttention(t("permissions.diskHintTitle"), t("permissions.diskHintText"), {
      kind: "permissions",
    }),
});

/** Checks at start, on return to the window and now and then, also while it is hidden. */
export function useFullDiskHintWatch(): void {
  useEffect(() => {
    const check = () => {
      void fullDiskHint.refresh();
    };
    check();
    window.addEventListener("focus", check);
    const timer = setInterval(check, RECHECK_MS);
    return () => {
      window.removeEventListener("focus", check);
      clearInterval(timer);
    };
  }, []);
}

export function useFullDiskHintShown(): boolean {
  return useSyncExternalStore(fullDiskHint.subscribe, fullDiskHint.shown, () => false);
}
