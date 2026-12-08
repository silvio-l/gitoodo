import type { PrWait } from "../../core/types";
import { t } from "../../i18n";

/**
 * What the dispatcher's merge of a pull request waits for right now, for the board row: a review
 * slot, the running review, the update turn behind another pull request, the branch's machine,
 * an approval, its checks or its conflicts. `null` while nothing holds it.
 */
export function prWaitText(wait: PrWait | undefined): string | null {
  if (wait === undefined) return null;
  switch (wait.reason) {
    case "review_slot":
      return t("control.prWaitReviewSlot");
    case "review_running":
      return t("control.prWaitReviewRunning");
    case "update_turn":
      return wait.behind === undefined
        ? t("control.prWaitUpdate")
        : t("control.prWaitUpdateTurn", { number: String(wait.behind) });
    case "host":
      return t("control.prWaitHost");
    case "approval":
      return t("control.prWaitApproval");
    case "checks":
      return t("control.prWaitChecks");
    case "conflicts":
      return t("control.prWaitConflicts");
  }
}
