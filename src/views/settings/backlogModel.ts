// Texts of the adoption preview (#598), kept pure so they are table-tested.
import type { AdoptionPreview, Backlog } from "../../core/api";
import { t } from "../../i18n";

/**
 * The choice that writes nothing first. The default everywhere is "ask" (#1115): open
 * contributions are never trusted on their own, the intake asks for an approval.
 */
export const BACKLOG_DEFAULT: Backlog = "ask";

export const BACKLOG_CHOICES: readonly Backlog[] = ["new", "ready", "ask"];

export const BACKLOG_LABEL = {
  new: "setup.backlogNew",
  ready: "setup.backlogReady",
  ask: "setup.backlogAsk",
} as const;

/** One line per choice: what it would write, from the preview's counts. */
export function backlogEffect(choice: Backlog, preview: AdoptionPreview): string {
  switch (choice) {
    case "new":
      return t("setup.backlogNewEffect");
    case "ready":
      return t("setup.backlogReadyEffect", { count: preview.open_issues - preview.classified });
    case "ask":
      return t("setup.backlogAskEffect", {
        ready: preview.ready,
        questions: preview.approval_questions + preview.clarification_questions,
        who: preview.addressee,
        perRun: preview.per_run,
      });
  }
}
