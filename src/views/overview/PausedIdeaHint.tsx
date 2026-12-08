// The way back into a paused idea interview from the repository (#2062): a small note under the
// repository's head while an interview waits there; it opens the new-task dialog straight into
// the interview at the point where it was left.

import { formatAge, t } from "../../i18n";
import { useNow } from "../../state/sync";
import { Icon } from "../../ui/Icon";
import { usePausedInterview } from "./usePausedInterview";

export function PausedIdeaHint({
  account,
  repo,
  onOpen,
}: {
  readonly account: string;
  readonly repo: string;
  readonly onOpen: () => void;
}) {
  const paused = usePausedInterview(account, repo);
  const now = useNow();
  if (paused === null) return null;
  return (
    <p className="repo-view__paused">
      <button
        type="button"
        className="repo-view__paused-chip"
        title={t("interview.chipHint", { ago: formatAge(Math.max(0, now - paused.pausedAt)) })}
        onClick={onOpen}
        data-testid="repo-interview-resume"
      >
        <Icon name="chat" />
        {t("interview.chip")}
      </button>
    </p>
  );
}
