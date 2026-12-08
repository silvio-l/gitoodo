import { useCallback, useEffect, useState } from "react";
import { hygieneStatus } from "../../core/api";
import type { HygieneStatus } from "../../core/types";

/** The dispatcher writes `hygiene.json` after every cleanup round, at most every few minutes. */
const POLL_MS = 30_000;

/**
 * The dispatcher's last cleanup round (#771), read while the board shows; `null` while unknown.
 * `refresh` reads again at once (after a decision the dispatcher worked off).
 */
export function useHygiene(): {
  readonly status: HygieneStatus | null;
  readonly refresh: () => void;
} {
  const [status, setStatus] = useState<HygieneStatus | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    const read = () => {
      hygieneStatus().then(
        (next) => {
          if (live) setStatus(next);
        },
        () => {
          if (live) setStatus(null);
        },
      );
    };
    read();
    const timer = window.setInterval(read, POLL_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [tick]);
  const refresh = useCallback(() => {
    setTick((n) => n + 1);
  }, []);
  return { status, refresh };
}
