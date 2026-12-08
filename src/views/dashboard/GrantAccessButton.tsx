// The way out of a repo the separate worker account cannot reach (a repository created on the
// forge after the worker account was set up): one click gives it write access from the user's
// own account and reads the repo again. The outcome shows in the repo toast.

import { useState } from "react";
import { t } from "../../i18n";
import { grantRepoAccess, type WorkerAccessProblem } from "../../state/repoWork";

export function GrantAccessButton({
  problem,
  repo,
  testId,
}: {
  readonly problem: WorkerAccessProblem;
  readonly repo: string;
  readonly testId: string;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className="board-repo__retry"
      aria-label={t("overview.accessGrantFor", { login: problem.login, repo })}
      title={t("overview.accessGrantHint")}
      aria-busy={busy}
      // Stays focusable while the grant runs (`aria-disabled`, #1599).
      aria-disabled={busy}
      data-testid={testId}
      onClick={() => {
        if (busy) return;
        setBusy(true);
        void grantRepoAccess(problem, repo).finally(() => {
          setBusy(false);
        });
      }}
    >
      {t("overview.accessGrant")}
    </button>
  );
}
