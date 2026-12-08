// The quit choice (#737): "Quit" in the tray or Cmd+Q while background services run asks whether
// they keep working or stop as well, says what each means, and can remember the answer. Quitting
// with an unsaved settings draft (#1386) asks whether to discard it first.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  quitApp,
  quitHold,
  quitSaved,
  quitStay,
  subscribe,
  type QuitChoice,
  type QuitRequest,
} from "../../core/api";
import { discardDrafts, unsavedDrafts } from "../../state/drafts";
import { t } from "../../i18n";
import { saveBeforeQuit } from "../../state/unsaved";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  choiceLabel,
  errorMessage,
  keepText,
  registered,
  serviceText,
  stateText,
  stateTone,
} from "./model";
import "./QuitDialog.css";

/**
 * Listens for quit requests from the tray and the app menu and shows the choice. Right before the
 * app quits, saves what is typed in the settings and tells the core when it is done (#1346); with
 * unsaved drafts it holds the quit and asks whether to discard them (#1386).
 */
export function QuitHost() {
  const [request, setRequest] = useState<QuitRequest | null>(null);
  const [drafts, setDrafts] = useState<readonly string[] | null>(null);
  useEffect(() => subscribe("quit-requested", setRequest), []);
  useEffect(
    () =>
      subscribe("save-before-quit", () => {
        const unsaved = unsavedDrafts();
        if (unsaved.length === 0) {
          saveAndQuit();
          return;
        }
        quitHold().catch(() => undefined);
        // The quit choice is answered already; a second modal would also drop the page from
        // WebKit's accessibility tree.
        setRequest(null);
        setDrafts(unsaved);
      }),
    [],
  );
  return (
    <>
      {request !== null && (
        <QuitDialog
          request={request}
          onCancel={() => {
            setRequest(null);
          }}
        />
      )}
      {drafts !== null && (
        <DraftsDialog
          drafts={drafts}
          onDiscard={() => {
            discardDrafts();
            setDrafts(null);
            saveAndQuit();
          }}
          onKeep={() => {
            setDrafts(null);
            // A quit choice answered before this question waits for nothing any more.
            setRequest(null);
            quitStay().catch(() => undefined);
          }}
        />
      )}
    </>
  );
}

function saveAndQuit(): void {
  void saveBeforeQuit()
    .then(quitSaved)
    .catch(() => undefined);
}

/** "Discard unsaved changes?" with the drafts it would discard (#1386). */
function DraftsDialog({
  drafts,
  onDiscard,
  onKeep,
}: {
  readonly drafts: readonly string[];
  readonly onDiscard: () => void;
  readonly onKeep: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const close = showModalWithOpener(node);
    // The safe answer has the focus: Enter or Space keeps the drafts.
    node.querySelector<HTMLElement>('[data-testid="quit-drafts-keep"]')?.focus();
    return close;
  }, []);
  return (
    <dialog
      ref={dialog}
      className="quit-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        onKeep();
      }}
      onCancel={(event) => {
        event.preventDefault();
        onKeep();
      }}
      data-testid="quit-drafts"
    >
      <h2 className="quit-dialog__title" id={`${ids}-title`}>
        {t("quit.draftsTitle")}
      </h2>
      <p className="quit-dialog__intro" id={`${ids}-intro`}>
        {t("quit.draftsIntro")}
      </p>
      <ul className="quit-dialog__drafts" data-testid="quit-drafts-list">
        {drafts.map((name) => (
          <li key={name}>{name}</li>
        ))}
      </ul>
      <div className="quit-dialog__actions">
        <Button variant="secondary" onClick={onDiscard} data-testid="quit-drafts-discard">
          {t("quit.draftsDiscard")}
        </Button>
        <Button variant="primary" onClick={onKeep} data-testid="quit-drafts-keep">
          {t("quit.draftsKeep")}
        </Button>
      </div>
    </dialog>
  );
}

function QuitDialog({
  request,
  onCancel,
}: {
  readonly request: QuitRequest;
  readonly onCancel: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [remember, setRemember] = useState(false);
  const [busy, setBusy] = useState<Exclude<QuitChoice, "ask"> | null>(null);
  const [error, setError] = useState<string | null>(request.error);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const choose = (choice: Exclude<QuitChoice, "ask">) => {
    // The choices stay focusable while the quit runs (`aria-disabled`, #1599): a failure hands the
    // keyboard back where it was instead of on the page.
    if (busy !== null) return;
    setBusy(choice);
    setError(null);
    // On success the app quits; only a failure comes back.
    quitApp(choice, remember).catch((err: unknown) => {
      setBusy(null);
      setError(errorMessage(err));
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (busy === null) onCancel();
  };

  const services = registered(request.services);
  return (
    <dialog
      ref={dialog}
      className="quit-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      aria-busy={busy !== null}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        if (busy === null) onCancel();
      }}
      data-testid="quit-dialog"
    >
      <h2 className="quit-dialog__title" id={`${ids}-title`}>
        {t("quit.title")}
      </h2>
      <p className="quit-dialog__intro" id={`${ids}-intro`}>
        {t("quit.intro")}
      </p>
      <ul className="quit-dialog__services" data-testid="quit-services">
        {services.map((s) => (
          <li key={s.service} className="quit-dialog__service">
            <span>{t(serviceText(s.service))}</span>
            <Chip tone={stateTone(s.state)} data-testid={`quit-service-${s.service}`}>
              {t(stateText(s.state))}
            </Chip>
          </li>
        ))}
      </ul>
      <div className="quit-dialog__choices">
        <button
          type="button"
          className="quit-dialog__choice"
          aria-disabled={busy !== null}
          aria-describedby={`${ids}-keep`}
          onClick={() => {
            choose("keep_running");
          }}
          data-testid="quit-keep"
        >
          <span className="quit-dialog__choice-title">{t(choiceLabel("keep_running"))}</span>
          <span className="quit-dialog__choice-text" id={`${ids}-keep`}>
            {t(keepText(request))}
          </span>
        </button>
        <button
          type="button"
          className="quit-dialog__choice"
          aria-disabled={busy !== null}
          aria-describedby={`${ids}-stop`}
          onClick={() => {
            choose("stop_all");
          }}
          data-testid="quit-stop"
        >
          <span className="quit-dialog__choice-title">{t(choiceLabel("stop_all"))}</span>
          <span className="quit-dialog__choice-text" id={`${ids}-stop`}>
            {t("quit.stopText")}
          </span>
        </button>
      </div>
      {error !== null && (
        <ErrorBar message={t("quit.stopFailed", { message: error })} log testId="quit-error" />
      )}
      <label className="quit-dialog__remember">
        <input
          type="checkbox"
          checked={remember}
          disabled={busy !== null}
          aria-describedby={`${ids}-remember`}
          onChange={(event) => {
            setRemember(event.target.checked);
          }}
          data-testid="quit-remember"
        />
        <span className="quit-dialog__remember-text">
          <span>{t("quit.remember")}</span>
          <span className="quit-dialog__hint" id={`${ids}-remember`}>
            {t("quit.rememberHint")}
          </span>
        </span>
      </label>
      <div className="quit-dialog__actions">
        {busy !== null && (
          <span className="quit-dialog__hint" role="status" data-testid="quit-busy">
            {t("quit.quitting")}
          </span>
        )}
        <Button
          variant="secondary"
          busy={busy !== null}
          onClick={onCancel}
          data-testid="quit-cancel"
        >
          {t("quit.cancel")}
        </Button>
      </div>
    </dialog>
  );
}
