// Voluntary support ask: the stored counters (Rust core, `support.json`) and whether the inline
// card is showing. The rules are in `views/support/logic.ts`; this only applies and saves them.
// Saving is fire-and-forget: a failed write must never get in the way of answering.
//
// At most one prompt per session, 14 days between asks (#707, #712): the inline ask, the weekly
// review and the store rating request share one cap, kept by the Rust core (`asks.rs`). Whichever
// claims it first is the only prompt until the app restarts. Answers never reach that cap.

import { createContext, use, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { claimReview, claimSupportAsk, getSupportState, saveSupportState } from "../core/api";
import {
  INITIAL_SUPPORT,
  askAllowed,
  askLater,
  declineAsks,
  offerReview,
  paymentLinkOpened,
  readSupportState,
  recordSuccess,
  type SupportState,
} from "../views/support/logic";

interface Support {
  /** The inline ask is showing (this session only; showing already counted as an ask). */
  readonly askVisible: boolean;
  /** A successful answer was posted. */
  readonly recordSuccess: () => void;
  /**
   * The weekly review wants to show. Resolves `null` when this session already prompted (then
   * the review waits for a later session), else claims the session's prompt and tells whether
   * the review carries the ask; a carried ask is recorded right away.
   */
  readonly offerReview: () => Promise<{ readonly ask: boolean } | null>;
  /** "Später": hide the card, no ask for 90 days. */
  readonly later: () => void;
  /** "Nicht mehr fragen": hide the card, no ask ever again. */
  readonly never: () => void;
  /** A payment link was opened: no ask for 270 days. */
  readonly linkOpened: () => void;
  /** Hides the card without a choice (its main action was used). */
  readonly dismiss: () => void;
}

const SupportContext = createContext<Support | null>(null);

export function SupportProvider({ children }: { readonly children: ReactNode }) {
  // The latest state lives in a ref: events change it in order, renders do not depend on it.
  const state = useRef<SupportState>(INITIAL_SUPPORT);
  const loaded = useRef<Promise<void> | null>(null);
  // Changes run one after the other, also across the awaits of the shared cap (#712).
  const queue = useRef<Promise<void>>(Promise.resolve());
  const [askVisible, setAskVisible] = useState(false);

  useEffect(() => {
    loaded.current = getSupportState().then(
      (raw) => {
        state.current = readSupportState(raw);
      },
      () => {
        // Without stored counters nothing is asked in this session (successes still count).
      },
    );
  }, []);

  const support = useMemo<Support>(() => {
    const enqueue = <T,>(step: () => T | Promise<T>): Promise<T> => {
      const run = queue.current.then(() => loaded.current ?? undefined).then(step);
      queue.current = run.then(
        () => undefined,
        () => undefined,
      );
      return run;
    };
    const store = (next: SupportState) => {
      state.current = next;
      saveSupportState(next).catch(() => {
        // Kept in memory; the next change tries again.
      });
    };
    const update = (change: (current: SupportState) => SupportState) => {
      void enqueue(() => {
        store(change(state.current));
      }).catch(() => undefined);
    };
    return {
      askVisible,
      recordSuccess: () => {
        void enqueue(async () => {
          // The shared cap is asked only when the card's own rules would show it, so a claim
          // always means the card shows.
          const now = Date.now();
          const capOpen = askAllowed(state.current, now)
            ? await claimSupportAsk().catch(() => false)
            : false;
          const result = recordSuccess(state.current, now, !capOpen);
          store(result.state);
          if (result.ask) setAskVisible(true);
        }).catch(() => undefined);
      },
      offerReview: () =>
        enqueue(async () => {
          const result = await offerReview(state.current, Date.now(), claimReview);
          if (result.state !== state.current) store(result.state);
          return result.offer;
        }),
      later: () => {
        setAskVisible(false);
        update((current) => askLater(current, Date.now()));
      },
      never: () => {
        setAskVisible(false);
        update(declineAsks);
      },
      linkOpened: () => {
        setAskVisible(false);
        update((current) => paymentLinkOpened(current, Date.now()));
      },
      dismiss: () => {
        setAskVisible(false);
      },
    };
  }, [askVisible]);

  return <SupportContext value={support}>{children}</SupportContext>;
}

export function useSupport(): Support {
  const support = use(SupportContext);
  if (support === null) throw new Error("useSupport outside SupportProvider");
  return support;
}
