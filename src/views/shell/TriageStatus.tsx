// Triage where the user sees it (#1471): a calm system row above the sessions while it has work
// (older issues with a thin progress bar, a new issue, or a wait with its reason), and a short
// entry in the status bar in the same words. Triage takes no worker slot, so it shows as a line of
// its own, not as a session tile; idle, it shows nothing.

import { triageLine } from "../../core/triage";
import { t } from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { WorkKindMark } from "../../ui/WorkKindMark";
import {
  triageCanRaise,
  triageFooter,
  triageProgress,
  triageText,
  triageTitle,
} from "./triageText";
import { useTriageStatus } from "./useTriageStatus";

/** The system row of one repository's sessions, or with `null` of all of them. */
export function TriageRow({
  scope,
  now,
}: {
  readonly scope: { readonly account: string; readonly repo: string } | null;
  readonly now: number;
}) {
  const { openTriage } = useRouter();
  const line = triageLine(useTriageStatus(), scope);
  if (line === null) return null;
  const title = triageTitle(line);
  const progress = triageProgress(line);
  return (
    <p
      className="triage-row kind-tint"
      data-kind="triage"
      data-state={line.kind}
      data-testid="repo-triage"
    >
      <WorkKindMark kind="triage" title={title} testId="repo-triage-kind" />
      <span className="triage-row__text" title={title}>
        {triageText(line, scope === null, now)}
      </span>
      {triageCanRaise(line) && (
        <button
          type="button"
          className="triage-row__action"
          onClick={openTriage}
          data-testid="repo-triage-limit"
        >
          {t("triage.changeLimit")}
        </button>
      )}
      {progress !== null && (
        <span className="triage-row__bar" aria-hidden="true" data-testid="repo-triage-bar">
          <span style={{ inlineSize: `${String(Math.round(progress * 1000) / 10)}%` }} />
        </span>
      )}
    </p>
  );
}

/** The status bar entry; a used-up cap opens the limit, the other states only say what runs. */
export function TriageStatus() {
  const { openTriage } = useRouter();
  const now = useNow();
  const line = triageLine(useTriageStatus(), null);
  const text = triageFooter(line);
  if (line === null || text === null) return null;
  const detail = `${triageText(line, true, now)}\n${triageTitle(line)}`;
  if (!triageCanRaise(line)) {
    return (
      <span className="shell__triage" title={detail} data-testid="shell-triage">
        {text}
      </span>
    );
  }
  return (
    <button
      type="button"
      className="shell__triage shell__triage--action"
      title={`${detail}\n${t("triage.changeLimit")}`}
      onClick={openTriage}
      data-testid="shell-triage"
    >
      {text}
    </button>
  );
}
