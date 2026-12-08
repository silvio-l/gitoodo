// "Hilfe & Feedback" for every place that shows it (#212): the "?" menu, the native macOS Help
// menu and the settings section take their entries and actions from here, never from a copy.

import { useCallback, useEffect, useState } from "react";
import { openUrl, restartApp } from "../../core/api";
import { helpConfig } from "../../core/buildConfig";
import { track } from "../../core/usage";
import { useRouter } from "../../state/router";
import { saveBeforeQuit } from "../../state/unsaved";
import { useFeedback } from "../feedback/FeedbackDialog";
import { useRestartOnboarding } from "../onboarding/OnboardingGate";
import { requestUpdateCheck } from "../settings/about";
import { useShortcutSheet } from "../shortcuts/ShortcutSheet";
import { useTour } from "../tour/Tour";
import { useHelpCenter } from "./HelpCenter";
import { helpMenu, SLICES, type HelpEntry, type HelpGroup } from "./model";
import { GUESS, loadVariant, type Variant } from "./variant";

export interface Help {
  /** Visible groups for this build, the same for every place. */
  readonly groups: HelpGroup[];
  /** Whether the app runs on macOS (Cmd-? instead of F1, native Help menu). */
  readonly mac: boolean;
  /** Runs an entry; resolves `false` when a link could not be opened. */
  readonly activate: (entry: HelpEntry) => Promise<boolean>;
}

export function useHelp(): Help {
  const [current, setCurrent] = useState<Variant>(GUESS);
  const restartOnboarding = useRestartOnboarding();
  const feedback = useFeedback();
  const sheet = useShortcutSheet();
  const center = useHelpCenter();
  const tour = useTour();
  const { openAbout } = useRouter();

  useEffect(() => {
    let live = true;
    void loadVariant().then((loaded) => {
      if (live) setCurrent(loaded);
    });
    return () => {
      live = false;
    };
  }, []);

  const groups = helpMenu({
    store: current.store,
    config: helpConfig,
    slices: { ...SLICES, feedback: SLICES.feedback && feedback.available },
  });

  const activate = useCallback(
    async (entry: HelpEntry): Promise<boolean> => {
      // Usage statistics: the entry id only (snake case), never the link target.
      track({
        type: "help_opened",
        entry: entry.id.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`),
      });
      if (entry.kind === "link") {
        return openUrl(entry.url).then(
          () => true,
          () => false,
        );
      }
      if (entry.id === "onboarding") restartOnboarding();
      // Typed settings save first (#1346); the restart never waits long for them.
      else if (entry.id === "restart") void saveBeforeQuit().then(restartApp);
      else if (entry.id === "feedback") feedback.open();
      else if (entry.id === "shortcuts") sheet.open();
      else if (entry.id === "center") center.open();
      else if (entry.id === "tour") tour.start();
      else if (entry.id === "about") openAbout();
      else {
        // "updates": the check runs on the About page, which shows its result (#202).
        requestUpdateCheck();
        openAbout();
      }
      return true;
    },
    [restartOnboarding, feedback, sheet, center, tour, openAbout],
  );

  return { groups, mac: current.mac, activate };
}
