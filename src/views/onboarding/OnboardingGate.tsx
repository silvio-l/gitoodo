import { createContext, use, useEffect, useMemo, useState, type ReactNode } from "react";
import type { SettingsPage } from "../../state/router";
import {
  finishOnboardingWindow,
  getSettings,
  getWindowMode,
  onboardingWindow,
  subscribe,
} from "../../core/api";
import type { OnboardingState } from "../../core/types";
import { RESTART, shouldShow } from "./model";
import { OnboardingView } from "./OnboardingView";
import { restoreFocus, returnTargets } from "./returnFocus";

/** How long the mounted app may take to show the control focus returns to. */
const FOCUS_WAIT_MS = 2000;
/** No focus to return: the first run hands over to the tour, which places focus itself. */
const NONE: readonly string[] = [];

type Gate =
  | { readonly kind: "loading" }
  | {
      readonly kind: "app";
      readonly start: SettingsPage | null;
      /** After a replay: the controls (test ids) focus returns to once the app shows (#1095). */
      readonly focus: readonly string[];
    }
  | {
      readonly kind: "onboarding";
      readonly state: OnboardingState | null | undefined;
      readonly run: number;
      readonly focus: readonly string[];
    };

const RestartContext = createContext<(() => void) | null>(null);

/** Starts the onboarding again, for example from the settings. */
export function useRestartOnboarding(): () => void {
  const restart = use(RestartContext);
  if (restart === null) throw new Error("useRestartOnboarding outside OnboardingGate");
  return restart;
}

/**
 * Decides once per start whether the onboarding replaces the app; a failed load shows the app.
 * After the run, or when it is restarted from the settings, it switches without a reload; a run
 * that chose orchestrator mode opens the setup assistant (#569).
 */
export function OnboardingGate({
  children,
}: {
  /** The app; `start` is the settings page the finished run hands over to, if any. */
  readonly children: (start: SettingsPage | null) => ReactNode;
}) {
  const [gate, setGate] = useState<Gate>({ kind: "loading" });

  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (!live) return;
        setGate(
          shouldShow(settings.onboarding, settings.accounts.length)
            ? { kind: "onboarding", state: settings.onboarding, run: 0, focus: NONE }
            : { kind: "app", start: null, focus: NONE },
        );
      },
      () => {
        if (live) setGate({ kind: "app", start: null, focus: NONE });
      },
    );
    return () => {
      live = false;
    };
  }, []);

  const restart = useMemo(
    () => () => {
      // Read before the app unmounts: the "?" menu has just put focus back on its button.
      const focus = returnTargets(document.activeElement);
      setGate((current) => ({
        kind: "onboarding",
        state: RESTART,
        run: current.kind === "onboarding" ? current.run + 1 : 1,
        focus: current.kind === "onboarding" ? current.focus : focus,
      }));
    },
    [],
  );

  // The onboarding has its own centred window (#617), also on first launch without a tray click.
  // Closing it pauses the run; opening Gitoodo from the tray resumes it in that window again.
  const guided = gate.kind === "onboarding";
  useEffect(() => {
    if (!guided) return;
    const open = () => {
      onboardingWindow().catch(() => undefined);
    };
    open();
    return subscribe("window-opened", () => {
      getWindowMode().then(
        (mode) => {
          if (mode === "popover") open();
        },
        () => undefined,
      );
    });
  }, [guided]);

  // A replay hands focus back to where it started, as the tour does, instead of leaving it on the
  // page body; the app may need a few frames before its footer shows.
  const focusAfter = gate.kind === "app" ? gate.focus : NONE;
  useEffect(() => {
    if (focusAfter.length === 0) return;
    const until = performance.now() + FOCUS_WAIT_MS;
    let frame = 0;
    const attempt = () => {
      if (restoreFocus(document, focusAfter) || performance.now() > until) return;
      frame = requestAnimationFrame(attempt);
    };
    attempt();
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [focusAfter]);

  if (gate.kind === "loading") return null;
  if (gate.kind === "onboarding") {
    return (
      <OnboardingView
        key={gate.run}
        initial={gate.state}
        replay={gate.run > 0}
        onFinish={(start) => {
          setGate({ kind: "app", start, focus: gate.focus });
          // The onboarding window becomes the regular app window: the overview (and its tour) or
          // the setup assistant follows in it; closing it returns to the tray as usual.
          finishOnboardingWindow().catch(() => undefined);
        }}
      />
    );
  }
  return <RestartContext value={restart}>{children(gate.start)}</RestartContext>;
}
