import { useState } from "react";
import { applyFinding } from "../../core/api";
import type { Finding, FindingSubject, RepoModel } from "../../core/types";
import { t, tp } from "../../i18n";
import {
  dismissalKey,
  keptTitle,
  loadDismissed,
  repairFailure,
  repairOptions,
  saveDismissed,
  visibleFindings,
  type RepairFailure,
} from "./findings";
import { Button } from "../../ui/Button";
import "./FindingCards.css";

type Phase =
  | { readonly kind: "idle" }
  | { readonly kind: "confirm"; readonly option: string }
  | { readonly kind: "pending" }
  | { readonly kind: "done"; readonly closed: number }
  | { readonly kind: "failed"; readonly failure: RepairFailure };

function subjectText(subject: FindingSubject): string {
  return subject.due ? `${subject.title} (${subject.due})` : subject.title;
}

function FindingCard({
  repo,
  finding,
  testId,
  onDismiss,
  onChanged,
  onDone,
}: {
  readonly repo: RepoModel;
  readonly finding: Finding;
  readonly testId: string;
  readonly onDismiss: () => void;
  readonly onChanged: () => void;
  /** The repair went through and closed `closed` releases. */
  readonly onDone: (closed: number) => void;
}) {
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const options = repairOptions(finding);

  function apply(option: string) {
    setPhase({ kind: "pending" });
    applyFinding(repo.account_id, repo.full_name, finding.kind, finding.fingerprint, option).then(
      (closed) => {
        setPhase({ kind: "done", closed });
        onDone(closed);
        onChanged();
      },
      (err: unknown) => {
        setPhase({ kind: "failed", failure: repairFailure(err) });
        onChanged();
      },
    );
  }

  const chosen = phase.kind === "confirm" ? options.find((o) => o.id === phase.option) : undefined;
  return (
    <div
      className="orch-finding"
      role="group"
      aria-label={t("dashboard.findingMilestonesTitle")}
      data-testid={testId}
    >
      <p className="orch-finding__title">{t("dashboard.findingMilestonesTitle")}</p>
      <p className="orch-finding__text">
        {t("dashboard.findingMilestonesText", {
          count: String(finding.subjects.length),
          list: finding.subjects.map(subjectText).join(", "),
        })}
      </p>
      {(phase.kind === "idle" || phase.kind === "failed") && (
        <div className="orch-finding__options">
          {options.map((option) => (
            <Button
              key={option.id}
              variant={option.recommended ? "primary" : "secondary"}
              onClick={() => {
                setPhase({ kind: "confirm", option: option.id });
              }}
              data-testid={`${testId}-option-${option.id.replace(/[^a-z0-9]+/gi, "-")}`}
            >
              {t("dashboard.findingKeep", { title: keptTitle(finding, option) })}
              {option.recommended ? ` (${t("dashboard.findingRecommended")})` : ""}
            </Button>
          ))}
          <Button variant="secondary" onClick={onDismiss} data-testid={`${testId}-leave`}>
            {t("dashboard.findingLeave")}
          </Button>
        </div>
      )}
      {chosen !== undefined && (
        <div className="orch-finding__confirm" role="group" data-testid={`${testId}-confirm-box`}>
          <p className="orch-finding__text">
            {tp("dashboard.findingConfirm", finding.subjects.length - 1, {
              title: keptTitle(finding, chosen),
            })}
          </p>
          <Button
            variant="primary"
            onClick={() => {
              apply(chosen.id);
            }}
            data-testid={`${testId}-confirm`}
          >
            {t("dashboard.findingApply")}
          </Button>
          <Button
            variant="secondary"
            onClick={() => {
              setPhase({ kind: "idle" });
            }}
            data-testid={`${testId}-cancel`}
          >
            {t("dashboard.steerCancel")}
          </Button>
        </div>
      )}
      <p className="orch-finding__status" role="status" data-testid={`${testId}-status`}>
        {phase.kind === "pending" && t("dashboard.findingBusy")}
        {phase.kind === "done" && tp("dashboard.findingDone", phase.closed)}
        {phase.kind === "failed" &&
          (phase.failure.reason === "stale"
            ? t("dashboard.findingStale")
            : phase.failure.detail === null
              ? t("dashboard.findingFailed")
              : t("dashboard.findingForgeError", { detail: phase.failure.detail }))}
      </p>
    </div>
  );
}

/** The findings of one repository as cards at the repository; a dismissal holds until the state changes. */
export function FindingCards({
  repo,
  idPart,
  onChanged,
}: {
  readonly repo: RepoModel;
  readonly idPart: string;
  readonly onChanged: () => void;
}) {
  const [dismissed, setDismissed] = useState(loadDismissed);
  // The last repair that went through: its card leaves with the next state, the result stays
  // readable here (#1218).
  const [done, setDone] = useState<{ readonly key: string; readonly closed: number } | null>(null);
  const shown = visibleFindings(repo, dismissed);
  const keyOf = (finding: Finding) => `${finding.kind}:${finding.fingerprint}`;
  const doneGone = done !== null && !shown.some((finding) => keyOf(finding) === done.key);
  if (shown.length === 0 && !doneGone) return null;
  return (
    <div className="orch-findings">
      {doneGone && (
        <p
          className="orch-finding__status"
          role="status"
          data-testid={`dashboard-orchestrator-finding-${idPart}-done`}
        >
          {tp("dashboard.findingDone", done.closed)}
        </p>
      )}
      {shown.map((finding) => (
        <FindingCard
          key={keyOf(finding)}
          repo={repo}
          finding={finding}
          testId={`dashboard-orchestrator-finding-${idPart}-${finding.kind}`}
          onChanged={onChanged}
          onDone={(closed) => {
            setDone({ key: keyOf(finding), closed });
          }}
          onDismiss={() => {
            const next = new Set(dismissed).add(dismissalKey(repo, finding));
            saveDismissed(next);
            setDismissed(next);
          }}
        />
      ))}
    </div>
  );
}
