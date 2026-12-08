// Feeds the seen state of a list view: unseen items from the core (`get_unseen`, then the
// `unseen` event) and reports rows that were visible while the window was in front.
//
// A row takes part through `seenAttrs` while the core counts it as unseen. As soon as
// it is rendered while the window is in front (opened, or items arriving while it is open), it is
// sent to `mark_seen`; the core refuses it while the window is hidden. Its dot stays until the
// window loses focus (see `seen.ts`).

import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { getUnseen, markSeen, subscribe } from "../core/api";
import type { Unseen } from "../core/types";
import {
  batchByAccount,
  isUnseen,
  isWindowActive,
  itemId,
  release,
  showsDot,
  withoutUnseen,
  type Held,
} from "./seen";

// The branch is erased from normal builds; the hook is fixed for this bundle's lifetime.
const testPerformance =
  import.meta.env["VITE_TEST_ACCESS"] === "1" && import.meta.env.VITE_TEST_PERFORMANCE === "1"
    ? await import("../core/testPerformance")
    : undefined;
const useQuestionTransition = testPerformance?.useQuestionTransition ?? (() => undefined);

/** Pause that lets a rendering burst finish before the shown rows are reported. */
const SETTLE_MS = 150;
const ROW_SELECTOR = "[data-seen-key]";

function windowActive(opened: boolean): boolean {
  return isWindowActive(document.visibilityState, document.hasFocus(), opened);
}

export interface Seen {
  /** Whether the row of this item shows the unseen dot. */
  readonly dot: (account: string, key: string) => boolean;
  /**
   * Explicit mark-read: the dot goes at once instead of being held until the window loses focus.
   * Call after the core recorded it; its next `unseen` event no longer lists the item.
   */
  readonly release: (account: string, key: string) => void;
  /** Attributes for the row element, so the observer can find it while it is unseen. */
  readonly seenAttrs: (
    account: string,
    key: string,
  ) => { readonly "data-seen-account"?: string; readonly "data-seen-key"?: string };
}

export function useSeen(rootRef: RefObject<HTMLElement | null>): Seen {
  const [unseen, setUnseen] = useState<Unseen>({});
  const [held, setHeld] = useState<Held>(() => new Set());
  useQuestionTransition(rootRef, unseen, held.size);
  /** Items reported in the current state of `unseen`; reset when the core answers. */
  const sent = useRef(new Set<string>());
  /** The shell showed the window and it has not lost focus since. */
  const opened = useRef(false);
  const schedule = useRef<() => void>(() => undefined);

  useEffect(() => {
    let active = true;
    let evented = false;
    testPerformance?.traceSeenRequest(rootRef);
    getUnseen().then(
      (value) => {
        testPerformance?.traceSeenSource(rootRef, "get-unseen", value, active && !evented);
        if (active && !evented) setUnseen(value);
      },
      () => {
        // No dots then; the tray still shows the state.
      },
    );
    const off = subscribe("unseen", (value) => {
      testPerformance?.traceSeenSource(rootRef, "unseen-event", value, true);
      evented = true;
      sent.current.clear();
      setUnseen(value);
      schedule.current();
    });
    const offOpened = subscribe("window-opened", () => {
      opened.current = true;
      sent.current.clear();
      schedule.current();
    });
    const release = () => {
      if (windowActive(false)) return;
      opened.current = false;
      sent.current.clear();
      setHeld((h) => (h.size === 0 ? h : new Set()));
    };
    window.addEventListener("blur", release);
    document.addEventListener("visibilitychange", release);
    return () => {
      active = false;
      off();
      offOpened();
      window.removeEventListener("blur", release);
      document.removeEventListener("visibilitychange", release);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- Diagnostic rootRef capture must not change the existing mount-only subscription lifecycle.
  }, []);

  useEffect(() => {
    const root = rootRef.current;
    if (root === null) return;
    let timer: number | undefined;

    // Everything the opened view shows and the core still counts as unseen (rows carry the
    // attributes only while unseen). Nothing is sent while the window is hidden.
    const flush = () => {
      if (!windowActive(opened.current)) return;
      const items = [...root.querySelectorAll<HTMLElement>(ROW_SELECTOR)].flatMap((el) => {
        const { seenAccount: account, seenKey: key } = el.dataset;
        return account !== undefined && key !== undefined ? [{ account, key }] : [];
      });
      const batches = batchByAccount(items, sent.current);
      if (batches.size === 0) return;
      const ids: string[] = [];
      for (const [account, keys] of batches) {
        const batch = keys.map((key) => itemId(account, key));
        for (const id of batch) sent.current.add(id);
        ids.push(...batch);
        markSeen(account, keys).catch(() => {
          // Not recorded: let the next look try again.
          for (const id of batch) sent.current.delete(id);
        });
      }
      setHeld((h) => new Set([...h, ...ids]));
    };
    schedule.current = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(flush, SETTLE_MS);
    };
    const run = schedule.current;

    // Rows appear when the view renders or new items arrive while the window is open.
    const mo = new MutationObserver(run);
    mo.observe(root, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["data-seen-key"],
    });
    run();
    window.addEventListener("focus", run);
    document.addEventListener("visibilitychange", run);
    return () => {
      window.clearTimeout(timer);
      schedule.current = () => undefined;
      mo.disconnect();
      window.removeEventListener("focus", run);
      document.removeEventListener("visibilitychange", run);
    };
  }, [rootRef]);

  const dot = useCallback(
    (account: string, key: string) => showsDot(unseen, held, account, key),
    [unseen, held],
  );
  const seenAttrs = useCallback(
    (account: string, key: string) =>
      isUnseen(unseen, account, key) ? { "data-seen-account": account, "data-seen-key": key } : {},
    [unseen],
  );
  const releaseItem = useCallback((account: string, key: string) => {
    sent.current.add(itemId(account, key));
    setHeld((h) => release(h, itemId(account, key)));
    setUnseen((u) => withoutUnseen(u, account, key));
  }, []);
  return { dot, seenAttrs, release: releaseItem };
}
