// Comment on, answer or close an issue straight from the "Leitstand" (#200). Closing takes a second
// click inside the dialog as confirmation; the view then offers an undo (reopen).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { closeIssue, postComment, type IssueTarget } from "../../core/api";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { MarkdownEditor } from "../../ui/MarkdownEditor";
import { showModalWithOpener } from "../../ui/modalDialog";
import { CLOSE_ERROR_KEYS, errorText } from "../detail/errors";
import { Button } from "../../ui/Button";
import "./LabelDialog.css";
import "./IssueDialog.css";

export interface IssueDialogTarget {
  readonly issue: IssueTarget;
  /** "repo #12", for the title and notes. */
  readonly label: string;
  readonly title: string;
  /** The issue carries an open question card: answering goes through the answer flow. */
  readonly question: boolean;
}

export type IssueDialogResult =
  { readonly kind: "commented"; readonly note: string } | { readonly kind: "closed" };

/** One write per opening; the result goes to `onDone`, which also closes the dialog. */
export function IssueDialog({
  target,
  onAnswer,
  onDone,
  onClose,
}: {
  readonly target: IssueDialogTarget;
  readonly onAnswer: () => void;
  readonly onDone: (result: IssueDialogResult) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [body, setBody] = useState("");
  const [confirmClose, setConfirmClose] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    return closeModal;
  }, []);

  const empty = body.trim() === "";

  const send = () => {
    if (busy || empty) return;
    setBusy(true);
    setError(null);
    postComment(target.issue, body.trim()).then(
      () => {
        onDone({ kind: "commented", note: t("dashboard.issueCommented") });
      },
      (err: unknown) => {
        setBusy(false);
        setError(errorText(err));
      },
    );
  };

  const close = () => {
    if (busy) return;
    if (!confirmClose) {
      setConfirmClose(true);
      return;
    }
    setBusy(true);
    setError(null);
    closeIssue(target.issue, empty ? null : body.trim()).then(
      () => {
        onDone({ kind: "closed" });
      },
      (err: unknown) => {
        setBusy(false);
        setError(errorText(err, CLOSE_ERROR_KEYS));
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

  return (
    <dialog
      ref={dialog}
      className="label-dialog"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid="dashboard-issue-dialog"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("dashboard.issueDialogTitle", { issue: target.label })}
      </h2>
      <p className="label-dialog__text issue-dialog__subject">{target.title}</p>
      {target.question && (
        <div className="issue-dialog__question">
          <p className="label-dialog__hint">{t("dashboard.issueQuestionHint")}</p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={onAnswer}
            data-testid="dashboard-issue-dialog-answer"
          >
            {t("dashboard.issueAnswer")}
          </Button>
        </div>
      )}
      <label className="issue-dialog__field" id={`${ids}-label`} htmlFor={`${ids}-body`}>
        {t("dashboard.issueComment")}
      </label>
      <div className="issue-dialog__body">
        <MarkdownEditor
          id={`${ids}-body`}
          labelledBy={`${ids}-label`}
          value={body}
          disabled={busy}
          compact
          onChange={setBody}
          onSubmit={send}
          testId="dashboard-issue-dialog-comment"
        />
      </div>
      {confirmClose && (
        <p className="label-dialog__hint" role="alert" data-testid="dashboard-issue-dialog-confirm">
          {empty ? t("dashboard.issueCloseConfirm") : t("dashboard.issueCloseConfirmReason")}
        </p>
      )}
      {error !== null && <ErrorBar message={error} testId="dashboard-issue-dialog-error" />}
      <p className="visually-hidden" role="status">
        {busy ? t("dashboard.issueBusy") : ""}
      </p>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onClose}
          data-testid="dashboard-issue-dialog-cancel"
        >
          {t("dashboard.labelsCancel")}
        </Button>
        <Button
          variant="secondary"
          busy={busy}
          onClick={close}
          data-testid={
            confirmClose ? "dashboard-issue-dialog-close-confirm" : "dashboard-issue-dialog-close"
          }
        >
          {confirmClose ? t("dashboard.issueCloseYes") : t("dashboard.issueClose")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          disabled={empty}
          onClick={send}
          data-testid="dashboard-issue-dialog-send"
        >
          {busy ? t("dashboard.issueBusy") : t("dashboard.issueSend")}
        </Button>
      </div>
    </dialog>
  );
}
