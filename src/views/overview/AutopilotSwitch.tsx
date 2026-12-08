// The repository's one switch on its own page (#1075): autopilot on or paused, as in its sidebar
// row (#901). In the compact layouts the page shows without the sidebar, so the page's head is the
// only place that says whether the autopilot works here and lets the user change it.

import { useState } from "react";
import { t } from "../../i18n";
import type { RepoState } from "../../core/repoGroups";
import { switchRepoWork, workAction } from "../../state/repoWork";

export interface AutopilotSwitchProps {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  /** The repo's state; a repo without one (not read, hidden) shows no switch. */
  readonly state: RepoState | undefined;
}

export function AutopilotSwitch({ account, repo, state }: AutopilotSwitchProps) {
  // While the switch is on its way the button waits; a failure is said beside it.
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const action = workAction(state);
  if (action === null) return null;
  const on = state === "active";
  return (
    <div className="repo-view__autopilot" data-testid="repo-autopilot">
      <button
        type="button"
        role="switch"
        className="repo-view__autopilot-switch"
        aria-checked={on}
        aria-disabled={busy || undefined}
        // The visible "Autopilot" is part of the name (WCAG 2.5.3), the repo says which one.
        aria-label={t("overview.workToggle", { name: repo })}
        title={t(action === "pause" ? "overview.workPauseHint" : "overview.workActivateHint")}
        onClick={() => {
          if (busy) return;
          setBusy(true);
          setFailed(false);
          switchRepoWork(account, repo, state).then(
            () => {
              setBusy(false);
            },
            () => {
              setBusy(false);
              setFailed(true);
            },
          );
        }}
        data-testid="repo-autopilot-switch"
      >
        <span className="repo-view__autopilot-track" aria-hidden="true">
          <span className="repo-view__autopilot-thumb" />
        </span>
        <span aria-hidden="true">{t("overview.workSwitch")}</span>
      </button>
      {/* The state in words, not only the switch's position; the switch itself tells it to a
          screen reader. */}
      <span
        className={`repo-view__autopilot-state${on ? "" : " repo-view__autopilot-state--paused"}`}
        aria-hidden="true"
        data-testid="repo-autopilot-state"
      >
        {t(on ? "overview.workStateOn" : "overview.statePaused")}
      </span>
      <span className="repo-view__autopilot-error" role="status" data-testid="repo-autopilot-error">
        {failed ? t("overview.workFailed", { name: repo }) : ""}
      </span>
    </div>
  );
}
