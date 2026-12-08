// Texts of the board (#518) that rows, groups and the item sheet share.

import type { Readiness } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import type { SessionAvailability } from "./boardModel";

export const READINESS_LABEL: Readonly<Record<Readiness, MessageKey>> = {
  ready: "dashboard.orchReady",
  blocked: "dashboard.orchBlocked",
  "needs-clarification": "dashboard.orchNeedsClarification",
  "needs-approval": "dashboard.orchNeedsApproval",
  "needs-human": "dashboard.orchNeedsHuman",
  "in-progress": "dashboard.orchInProgress",
  "in-review": "dashboard.orchInReview",
  stalled: "dashboard.orchStalled",
  held: "dashboard.orchHeld",
};

/** Why an agent session cannot start, or null when it can. */
export function sessionBlockText(availability: SessionAvailability, agent: string): string | null {
  if (availability.ok) return null;
  switch (availability.reason) {
    case "store_build":
      return t("board.sessionStore");
    case "not_installed":
      return t("board.sessionNotInstalled", { agent });
    default:
      return t("board.sessionNotLoggedIn", { agent });
  }
}
