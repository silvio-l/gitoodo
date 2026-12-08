// Pull to refresh (#1839), shared by the list and the status page (#2115).

import { useEffect, useState } from "react";
import type { Platform } from "./platform";

/** How far the list is pulled down before letting go refreshes it. */
const PULL_PX = 72;

/**
 * Pull to refresh: dragging the list down from its top shows a growing hint and, past
 * `PULL_PX`, refreshes on release (with a tap in the hand). Returns the pull's distance.
 */
export function usePullToRefresh(onRefresh: () => void, platform: Pick<Platform, "feel">): number {
  const [pull, setPull] = useState(0);
  useEffect(() => {
    let start: number | null = null;
    let distance = 0;
    let armed = false;
    const onStart = (event: TouchEvent) => {
      const touch = event.touches[0];
      start = window.scrollY <= 0 && touch !== undefined ? touch.clientY : null;
      distance = 0;
      armed = false;
    };
    const onMove = (event: TouchEvent) => {
      const touch = event.touches[0];
      if (start === null || touch === undefined) return;
      // Resistance: the list follows at half the finger's way.
      distance = Math.max(0, (touch.clientY - start) / 2);
      if (distance >= PULL_PX && !armed) {
        armed = true;
        platform.feel("tap");
      } else if (distance < PULL_PX) armed = false;
      setPull(distance);
    };
    const onEnd = () => {
      if (start !== null && armed) onRefresh();
      start = null;
      armed = false;
      setPull(0);
    };
    document.addEventListener("touchstart", onStart, { passive: true });
    document.addEventListener("touchmove", onMove, { passive: true });
    document.addEventListener("touchend", onEnd);
    document.addEventListener("touchcancel", onEnd);
    return () => {
      document.removeEventListener("touchstart", onStart);
      document.removeEventListener("touchmove", onMove);
      document.removeEventListener("touchend", onEnd);
      document.removeEventListener("touchcancel", onEnd);
    };
  }, [platform, onRefresh]);
  return pull;
}

/** The space that opens above the title while pulling: an arrow turns, then the spinner runs. */
export function PullHint({ pull, loading }: { readonly pull: number; readonly loading: boolean }) {
  if (pull <= 0 && !loading) return null;
  return (
    <div
      className="m-pull"
      style={{ height: loading ? PULL_PX / 2 : Math.min(pull, PULL_PX * 1.4) }}
      aria-hidden="true"
    >
      <span
        className={loading ? "m-spinner m-spinner-small" : "m-pull-arrow"}
        style={
          loading
            ? undefined
            : { transform: `rotate(${String(Math.min(pull / PULL_PX, 1) * 180)}deg)` }
        }
      />
    </div>
  );
}
