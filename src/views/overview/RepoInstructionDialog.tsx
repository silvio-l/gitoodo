// "Send instruction" to a repo's sessions. Text not delivered to every chosen session stays as
// the repo's draft when the dialog closes (#1113), so Escape or "Close" never loses it.

import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { DispatcherWorker, RepoModel } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { dashboardTiles } from "../dashboard/workerGrid";
import {
  clearInstructionDraft,
  loadInstructionDraft,
  saveInstructionDraft,
} from "./instructionDraft";
import { loadRecipients, sendInstructions, type InstructionReceipt } from "./repoInstructions";
import "../dashboard/LabelDialog.css";
import "./RepoInstructionDialog.css";

export function RepoInstructionDialog({
  account,
  repo,
  repos,
  onClose,
}: {
  readonly account: string;
  readonly repo: string;
  readonly repos: readonly RepoModel[];
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const sending = useRef(false);
  const closeButton = useRef<HTMLButtonElement>(null);
  const id = useId();
  const [workers, setWorkers] = useState<readonly DispatcherWorker[] | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [restored] = useState(() => loadInstructionDraft(account, repo));
  const [text, setText] = useState(restored ?? "");
  const [showRestored, setShowRestored] = useState(restored !== null);
  const textArea = useRef<HTMLTextAreaElement>(null);
  // The newest text and whether it reached every chosen session, for the close handler.
  const current = useRef(text);
  useLayoutEffect(() => {
    current.current = text;
  }, [text]);
  const delivered = useRef(false);
  // Whatever is left unsent when the dialog goes is the draft.
  useEffect(
    () => () => {
      if (delivered.current) clearInstructionDraft(account, repo);
      else saveInstructionDraft(account, repo, current.current);
    },
    [account, repo],
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [offline, setOffline] = useState(false);
  const [receipts, setReceipts] = useState<readonly InstructionReceipt[] | null>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const restore = showModalWithOpener(node);
    // A kept draft goes on where it stopped, never with the focus on "Discard draft".
    const area = textArea.current;
    if (restored !== null && area !== null) {
      area.focus();
      area.setSelectionRange(area.value.length, area.value.length);
    }
    return restore;
  }, [restored]);
  useEffect(() => {
    let active = true;
    void loadRecipients(account, repo).then((loaded) => {
      if (!active) return;
      setOffline(loaded.offline);
      setWorkers(loaded.workers);
      // "To all sessions": every open session is chosen; unticking leaves one out.
      setSelected(new Set(loaded.workers.map((worker) => worker.issue)));
    });
    return () => {
      active = false;
    };
  }, [account, repo]);
  const noSessions = workers !== null && workers.length === 0;
  // Nothing to type into: focus moves to "Close" so it never falls out of the dialog.
  useEffect(() => {
    if (noSessions) closeButton.current?.focus();
  }, [noSessions]);
  const tiles = dashboardTiles(workers ?? [], repos);
  const locked = busy || receipts !== null;
  const valid = text.trim() !== "" && selected.size > 0;
  const send = async () => {
    if (sending.current || !valid || workers === null || receipts !== null) return;
    sending.current = true;
    setBusy(true);
    setError(false);
    setShowRestored(false);
    try {
      const sent = await sendInstructions(
        workers.filter((worker) => selected.has(worker.issue)),
        text,
      );
      // Delivered everywhere: nothing to keep. A failed or half-typed one keeps the text.
      delivered.current = sent.length > 0 && sent.every((receipt) => receipt.delivered);
      if (delivered.current) clearInstructionDraft(account, repo);
      setReceipts(sent);
    } catch {
      setError(true);
      setReceipts([]);
    } finally {
      setBusy(false);
      sending.current = false;
    }
  };
  return (
    <dialog
      ref={dialog}
      className="label-dialog repo-instruction"
      aria-labelledby={`${id}-title`}
      aria-busy={busy}
      data-testid="repo-instruct-dialog"
      onCancel={(event) => {
        event.preventDefault();
        if (!sending.current) onClose();
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (!sending.current) onClose();
        }
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        <h2 className="label-dialog__title" id={`${id}-title`}>
          {t("workers.repoInstructTitle", { repo })}
        </h2>
        {showRestored && !noSessions && (
          <p className="repo-instruction__restored" data-testid="repo-instruct-restored">
            <span>{t("newTask.draftRestored")}</span>
            <button
              type="button"
              className="repo-instruction__link"
              disabled={locked}
              onClick={() => {
                setText("");
                clearInstructionDraft(account, repo);
                setShowRestored(false);
                textArea.current?.focus();
              }}
              data-testid="repo-instruct-discard"
            >
              {t("newTask.draftDiscard")}
            </button>
          </p>
        )}
        {workers === null && (
          <p className="label-dialog__text" role="status">
            {t("workers.repoLoading")}
          </p>
        )}
        {offline && (
          <p className="label-dialog__text" role="status" data-testid="repo-instruct-offline">
            {t("workers.repoNoDispatcher")}
          </p>
        )}
        {workers?.length === 0 && !offline && !error && (
          <p className="label-dialog__text">{t("workers.repoNoSessions")}</p>
        )}
        {tiles.length > 0 && (
          <fieldset className="label-dialog__labels" disabled={locked}>
            <legend>{t("workers.repoRecipients")}</legend>
            <label className="label-dialog__label">
              <input
                type="checkbox"
                checked={selected.size === tiles.length}
                onChange={(event) => {
                  setSelected(new Set(event.target.checked ? tiles.map((tile) => tile.key) : []));
                }}
                data-testid="repo-instruct-all"
              />
              {t("workers.repoSelectAll")}
            </label>
            {tiles.map((tile) => (
              <label key={tile.key} className="label-dialog__label">
                <input
                  type="checkbox"
                  data-testid={`repo-instruct-session-${tile.key}`}
                  checked={selected.has(tile.key)}
                  onChange={(event) => {
                    const next = new Set(selected);
                    if (event.target.checked) next.add(tile.key);
                    else next.delete(tile.key);
                    setSelected(next);
                  }}
                />
                <span>
                  #{tile.number}
                  {tile.title === "" ? "" : ` · ${tile.title}`}
                </span>
              </label>
            ))}
          </fieldset>
        )}
        {!noSessions && (
          <>
            <label className="label-dialog__field" htmlFor={`${id}-text`}>
              {t("workers.repoInstruction")}
            </label>
            <textarea
              ref={textArea}
              id={`${id}-text`}
              className="input label-dialog__body"
              rows={5}
              maxLength={4000}
              value={text}
              disabled={locked}
              onChange={(event) => {
                setText(event.target.value);
              }}
              data-testid="repo-instruct-text"
            />
          </>
        )}
        {error && (
          <ErrorBar message={t("workers.repoDeliveryFailed")} testId="repo-instruct-error" />
        )}
        <div role="status" data-testid="repo-instruct-results">
          {busy && <p>{t("workers.repoSending")}</p>}
          {receipts?.map((receipt) => (
            <p key={receipt.key}>
              #{receipt.key.split("#").at(-1)}:{" "}
              {t(
                receipt.delivered
                  ? "workers.repoDelivered"
                  : receipt.halfTyped
                    ? "workers.instructHalfTyped"
                    : "workers.repoDeliveryFailed",
              )}
            </p>
          ))}
        </div>
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            ref={closeButton}
            busy={busy}
            onClick={onClose}
            data-testid="repo-instruct-close"
          >
            {t("workers.repoClose")}
          </Button>
          {receipts === null && !noSessions && (
            <Button
              variant="primary"
              type="submit"
              busy={busy}
              disabled={!valid}
              data-testid="repo-instruct-send"
            >
              {t("workers.repoSend")}
            </Button>
          )}
        </div>
      </form>
    </dialog>
  );
}
