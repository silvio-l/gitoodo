// Calm busy indicator: shows only after a short delay, then stays a minimum time, so very short
// syncs do not flicker and a started indicator does not blink off right away.

import { useEffect, useRef, useState } from "react";

/** Busy must last this long before the indicator appears. */
const CALM_DELAY_MS = 300;
/** Once shown, the indicator stays at least this long. */
const CALM_MIN_MS = 600;

export interface CalmFlag {
  /** Reports the current busy state; repeated calls with the same value are harmless. */
  set: (busy: boolean) => void;
  dispose: () => void;
}

/**
 * Debounces a busy flag for display. `onChange` fires with `true` after `delayMs` of continuous
 * busy, and with `false` once busy ended and the indicator was visible at least `minMs`.
 */
export function createCalmFlag(
  onChange: (visible: boolean) => void,
  delayMs = CALM_DELAY_MS,
  minMs = CALM_MIN_MS,
): CalmFlag {
  let visible = false;
  let shownAt = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const clear = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  };

  return {
    set(busy) {
      if (busy) {
        if (visible) {
          clear(); // a pending hide is cancelled: busy again
        } else {
          // Repeated busy reports keep the first pending show.
          timer ??= setTimeout(() => {
            timer = undefined;
            visible = true;
            shownAt = Date.now();
            onChange(true);
          }, delayMs);
        }
        return;
      }
      if (!visible) {
        clear(); // ended before the delay: never shown
        return;
      }
      if (timer !== undefined) return; // hide already scheduled
      const hide = () => {
        timer = undefined;
        visible = false;
        onChange(false);
      };
      const remaining = minMs - (Date.now() - shownAt);
      if (remaining <= 0) hide();
      else timer = setTimeout(hide, remaining);
    },
    dispose: clear,
  };
}

/** React binding of `createCalmFlag`: the displayed state of `busy`. */
export function useCalmFlag(busy: boolean): boolean {
  const [visible, setVisible] = useState(false);
  const flag = useRef<CalmFlag | null>(null);
  useEffect(() => {
    const calm = createCalmFlag(setVisible);
    flag.current = calm;
    return () => {
      calm.dispose();
      flag.current = null;
    };
  }, []);
  useEffect(() => {
    flag.current?.set(busy);
  }, [busy]);
  return visible;
}
