// The release flag of an issue on the board (spec 10, rule 6): one per issue in the row and in
// the sheet. It opens the release choice: the next release, any other open release or none.
// Urgent issues (priority:p0) are in the next release by rule; their flag says so and stays.

import type { ReleaseReason } from "../../core/types";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { fixedReason } from "./releaseEdit";
import { RELEASE_REASON_LABEL } from "./ReleaseView";
import "./ReleaseView.css";

/** What the board knows about an issue's release and how to change it. */
export interface BoardRelease {
  /** Why the issue is in the next release, after the user's own changes; `undefined` if not. */
  readonly reasonOf: (account: string, repo: string, number: number) => ReleaseReason | undefined;
  /** Planning is on for the repo. */
  readonly enabled: (account: string, repo: string) => boolean;
  /** The version of the issue's release; `undefined` outside one or while it is unnamed. */
  readonly titleOf: (account: string, repo: string, number: number) => string | undefined;
  /** Opens the release choice for the issue. */
  readonly choose: (account: string, repo: string, number: number) => void;
}

export function ReleaseToggle({
  reason,
  item,
  testId,
  onChoose,
}: {
  readonly reason: ReleaseReason | undefined;
  /** "owner/repo #n", for the accessible name. */
  readonly item: string;
  readonly testId: string;
  readonly onChoose: () => void;
}) {
  const fixed = fixedReason(reason);
  const text = fixed
    ? `${t("releasePlan.boardIn")} (${t(RELEASE_REASON_LABEL[reason ?? "priority"])})`
    : t("releasePlan.move");
  const label = fixed ? `${item}: ${text}` : t("releasePlan.moveFor", { item });
  return (
    <button
      type="button"
      className="board-icon-button release-toggle"
      aria-haspopup={fixed ? undefined : "dialog"}
      aria-disabled={fixed}
      aria-label={label}
      title={text}
      data-in={reason ?? "none"}
      data-testid={testId}
      onClick={() => {
        if (!fixed) onChoose();
      }}
    >
      <Icon name="flag" />
    </button>
  );
}
