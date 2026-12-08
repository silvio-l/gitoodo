// Status and labels from the Leitstand (#201): the status select sets the status label (the
// account's mapping first) and drops the previous one; the checkboxes add and remove the other
// labels of the repo. The core reads the issue fresh before it changes anything.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  changeIssueLabels,
  getIssueLabels,
  setIssueStatus,
  type IssueLabels,
  type IssueTarget,
} from "../../core/api";
import type { CmdError, IssueState } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { STATUS_TEXT } from "./GroupedList";
import { labelDiff, pickable } from "./labels";
import { Button } from "../../ui/Button";
import "./LabelDialog.css";

export interface LabelTarget {
  readonly issue: IssueTarget;
  readonly label: string;
  readonly status: IssueState;
}

const STATUSES: readonly IssueState[] = [
  "open",
  "in_progress",
  "in_review",
  "blocked",
  "needs_user",
];

const ERROR_KEYS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "detail.errorTokenRejected",
  token_forbidden: "dashboard.labelsForbidden",
  forge_unreachable: "detail.errorUnreachable",
  tls: "detail.errorTls",
  rate_limited: "detail.errorRateLimited",
  unknown_account: "detail.errorAccount",
};

function errorKind(error: unknown): string | undefined {
  return typeof error === "object" && error !== null && "kind" in error
    ? (error as CmdError).kind
    : undefined;
}

/** Translated cause of a failed save only; the raw core text could carry server details. */
function errorText(error: unknown): string {
  const kind = errorKind(error);
  return t((kind !== undefined ? ERROR_KEYS[kind] : undefined) ?? "dashboard.labelsSaveFailed");
}

/** A failed load says so: the dialog has nothing to send yet (#337). */
function loadErrorText(error: unknown): string {
  return errorKind(error) === "token_forbidden"
    ? t("dashboard.labelsForbidden")
    : t("dashboard.labelsLoadFailed");
}

/** Saves once; the result note goes to `onDone`, which also closes the dialog. */
export function LabelDialog({
  target,
  onDone,
  onClose,
}: {
  readonly target: LabelTarget;
  readonly onDone: (note: string) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [labels, setLabels] = useState<IssueLabels | null>(null);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set());
  const [status, setStatus] = useState<IssueState>(target.status);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** Bumped by "Load again" after a failed load. */
  const [attempt, setAttempt] = useState(0);
  const [loadFailed, setLoadFailed] = useState(false);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    return closeModal;
  }, []);

  useEffect(() => {
    let active = true;
    getIssueLabels(target.issue).then(
      (result) => {
        if (!active) return;
        setLoadFailed(false);
        setError(null);
        setLabels(result);
        const current = new Set(result.current.map((n) => n.toLowerCase()));
        setChosen(
          new Set(
            pickable(result.available)
              .filter((l) => current.has(l.name.toLowerCase()))
              .map((l) => l.name),
          ),
        );
      },
      (err: unknown) => {
        if (!active) return;
        setLoadFailed(true);
        setError(loadErrorText(err));
      },
    );
    return () => {
      active = false;
    };
  }, [target.issue, attempt]);

  // The message and its button stay until a load succeeds, so focus is not lost on a retry.
  const reload = () => {
    setAttempt((n) => n + 1);
  };

  const change = labels === null ? null : labelDiff(labels.current, chosen, labels.available);
  const statusChanged = status !== target.status;
  const dirty =
    statusChanged || (change !== null && (change.add.length > 0 || change.remove.length > 0));

  const save = () => {
    if (busy || !dirty || change === null) return;
    setBusy(true);
    setError(null);
    const labelsChanged = change.add.length > 0 || change.remove.length > 0;
    const steps = async () => {
      if (statusChanged) await setIssueStatus(target.issue, status);
      if (labelsChanged) await changeIssueLabels(target.issue, change);
    };
    steps().then(
      () => {
        onDone(
          statusChanged
            ? t("dashboard.labelsStatusSet", { status: t(STATUS_TEXT[status]) })
            : t("dashboard.labelsSaved"),
        );
      },
      (err: unknown) => {
        setBusy(false);
        setError(errorText(err));
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    // Handled here, so the shell does not also leave the view.
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  const options = labels === null ? [] : pickable(labels.available);

  return (
    <dialog
      ref={dialog}
      className="label-dialog"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy || (labels === null && error === null)}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid="dashboard-labels-dialog"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("dashboard.labelsTitle", { issue: target.label })}
      </h2>
      <label className="label-dialog__run">
        <span>{t("dashboard.labelsStatus")}</span>
        <select
          className="input"
          value={status}
          disabled={busy || labels === null}
          onChange={(event) => {
            setStatus(event.target.value as IssueState);
          }}
          data-testid="dashboard-labels-status"
        >
          {STATUSES.map((s) => (
            <option key={s} value={s}>
              {t(STATUS_TEXT[s])}
            </option>
          ))}
        </select>
      </label>
      {labels === null && error === null && (
        <p className="label-dialog__text" role="status" data-testid="dashboard-labels-loading">
          {t("dashboard.labelsLoading")}
        </p>
      )}
      {labels !== null && (
        <fieldset className="label-dialog__labels" data-testid="dashboard-labels-list">
          <legend className="label-dialog__hint">{t("dashboard.labelsOther")}</legend>
          {options.length === 0 && (
            <p className="label-dialog__hint">{t("dashboard.labelsNone")}</p>
          )}
          {options.map((label) => (
            <label key={label.name} className="label-dialog__label">
              <input
                type="checkbox"
                checked={chosen.has(label.name)}
                disabled={busy}
                onChange={(event) => {
                  const next = new Set(chosen);
                  if (event.target.checked) next.add(label.name);
                  else next.delete(label.name);
                  setChosen(next);
                }}
                data-testid={`dashboard-labels-label-${label.name}`}
              />
              <span
                className="label-dialog__swatch"
                style={{ backgroundColor: `#${label.color}` }}
                aria-hidden="true"
              />
              <span>{label.name}</span>
            </label>
          ))}
        </fieldset>
      )}
      <p className="label-dialog__hint">{t("dashboard.labelsHint")}</p>
      {error !== null && (
        <ErrorBar
          message={error}
          testId="dashboard-labels-error"
          {...(loadFailed ? { actionLabel: t("dashboard.labelsRetry"), onAction: reload } : {})}
        />
      )}
      <p className="visually-hidden" role="status">
        {busy ? t("dashboard.labelsBusy") : ""}
      </p>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onClose}
          data-testid="dashboard-labels-cancel"
        >
          {t("dashboard.labelsCancel")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          disabled={!dirty}
          onClick={save}
          data-testid="dashboard-labels-save"
        >
          {busy ? t("dashboard.labelsBusy") : t("dashboard.labelsSave")}
        </Button>
      </div>
    </dialog>
  );
}
