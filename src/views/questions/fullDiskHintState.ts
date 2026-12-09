// The calm hint about Full Disk Access (#2790): shown only while the access is missing and the
// need rule of the core says it is worth asking for, announced by one system notification ever,
// and gone for good after "Don't ask again". See docs/permissions.md.

import type { FullDiskStatus, NotificationPermission } from "../../core/api";

const DISMISSED_KEY = "gitoodo.fullDiskHint.dismissed";
const NOTIFIED_KEY = "gitoodo.fullDiskHint.notified";

/** `supported` is false off macOS and in the App Store build. */
export function fullDiskHintDue(status: FullDiskStatus): boolean {
  return (
    status.supported &&
    status.needed &&
    [status.app, status.classifier, status.dispatcher].includes("missing")
  );
}

export interface FullDiskHintDeps {
  readonly storage: () => Pick<Storage, "getItem" | "setItem">;
  readonly status: () => Promise<FullDiskStatus>;
  readonly permission: () => Promise<NotificationPermission>;
  readonly notify: () => Promise<void>;
}

export function createFullDiskHint(deps: FullDiskHintDeps) {
  // Mirrors the storage, so a blocked storage still keeps both answers for this session.
  const set = new Set<string>();
  const has = (key: string): boolean => {
    try {
      return set.has(key) || deps.storage().getItem(key) !== null;
    } catch {
      return set.has(key);
    }
  };
  const keep = (key: string): void => {
    set.add(key);
    try {
      deps.storage().setItem(key, "1");
    } catch {
      // Kept for this session only.
    }
  };

  let shown = false;
  const listeners = new Set<() => void>();
  const show = (next: boolean): void => {
    if (next === shown) return;
    shown = next;
    for (const listener of listeners) listener();
  };

  const check = async (): Promise<void> => {
    if (has(DISMISSED_KEY)) return;
    const status = await deps.status();
    const due = fullDiskHintDue(status) && !has(DISMISSED_KEY);
    show(due);
    if (!due || has(NOTIFIED_KEY)) return;
    // Without permission nothing would arrive: the one notification waits for it.
    if ((await deps.permission()) !== "granted" || has(NOTIFIED_KEY)) return;
    keep(NOTIFIED_KEY);
    await deps.notify();
  };

  return {
    /** A failed check changes nothing; the next one tries again. */
    refresh: (): Promise<void> => check().catch(() => undefined),
    dismiss: (): void => {
      keep(DISMISSED_KEY);
      show(false);
    },
    shown: (): boolean => shown,
    subscribe: (listener: () => void): (() => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
