import { useCallback, useEffect, useState } from "react";
import { installUpdate, selfUpdateState, type SelfUpdateState } from "../core/api";
import { phaseBusy } from "../views/update/model";

/** How often the window looks while an update runs, and otherwise. */
const BUSY_MS = 1500;
const CALM_MS = 60_000;

/**
 * The in-app update of the direct macOS build (#1569): its state, looked at again while it runs,
 * and "Update now" / "Restart now". `null` while unknown and in builds without it (store builds
 * have no such command, so the call fails and nothing shows).
 */
export function useSelfUpdate(): {
  readonly state: SelfUpdateState | null;
  readonly install: () => void;
} {
  const [state, setState] = useState<SelfUpdateState | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    selfUpdateState().then(
      (next) => {
        if (live) setState(next);
      },
      () => {
        if (live) setState(null);
      },
    );
    return () => {
      live = false;
    };
  }, [tick]);
  const busy = state !== null && phaseBusy(state.phase);
  useEffect(() => {
    const timer = window.setTimeout(
      () => {
        setTick((n) => n + 1);
      },
      busy ? BUSY_MS : CALM_MS,
    );
    return () => {
      window.clearTimeout(timer);
    };
  }, [busy, tick]);
  const install = useCallback(() => {
    setState((prev) =>
      prev === null ? prev : { ...prev, phase: { kind: "preparing", version: "" } },
    );
    // Resolves only when the app did not restart: then with the phase that says why.
    installUpdate().then(
      (phase) => {
        setState((prev) => (prev === null ? prev : { ...prev, phase }));
      },
      () => {
        setState((prev) =>
          prev === null ? prev : { ...prev, phase: { kind: "failed", reason: "install" } },
        );
      },
    );
  }, []);
  return { state, install };
}
