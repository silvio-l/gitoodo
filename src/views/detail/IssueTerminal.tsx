// "Open terminal" on a question (#1645): the person's own shell in the issue's worktree, on its
// branch, as one of their sessions; the repository's work area then opens it large. When the
// options name commands in backticks, a short dialog offers one of them to stand in the prompt;
// the core types it without Enter, so nothing runs before the person sends it. Only in the
// direct build: the store builds run no session host (internal-notes).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { agentSessionOptions, issueTerminalStart, type OwnSession } from "../../core/agentSession";
import type { QuestionEntry } from "../../core/types";
import { t } from "../../i18n";
import type { QuestionBlock } from "../../question/types";
import { useRouter, type ItemRef } from "../../state/router";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { terminalErrorText } from "../agentSession/AgentSessionDialog";
import { announceStarted } from "../agentSession/ownSessionModel";
import { optionCommands } from "./terminalCommands";
import "../dashboard/LabelDialog.css";
import "../agentSession/AgentSession.css";

const ID = "detail-terminal";

/** Whether this build runs the person's sessions in the app; read once per page. */
let inApp: Promise<boolean> | null = null;
function runsInApp(): Promise<boolean> {
  inApp ??= agentSessionOptions().then(
    (options) => options.in_app,
    () => false,
  );
  return inApp;
}

/** Opens the issue's terminal; `started` gets the session once its shell runs. */
function useOpen(item: ItemRef) {
  const { openRepo } = useRouter();
  return (command: string | undefined): Promise<OwnSession> =>
    issueTerminalStart(item.account, item.repo, item.number, command).then((session) => {
      announceStarted(session);
      openRepo(`${session.account}/${session.repo}`);
      return session;
    });
}

function CommandDialog({
  item,
  commands,
  onClose,
}: {
  readonly item: ItemRef;
  readonly commands: readonly string[];
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const open = useOpen(item);
  // `null`: no command; nothing is chosen for the person.
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const start = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    open(chosen ?? undefined).then(onClose, (err: unknown) => {
      setBusy(false);
      setError(terminalErrorText(err));
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  const choices: readonly (string | null)[] = [null, ...commands];
  return (
    <dialog
      ref={dialog}
      className="label-dialog agent-session-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={`${ID}-dialog`}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("ownSession.issueTerminalTitle", { repo: item.repo, number: String(item.number) })}
      </h2>
      <p className="label-dialog__hint" id={`${ids}-intro`}>
        {t("ownSession.issueTerminalIntro")}
      </p>
      <fieldset className="agent-session-dialog__choices" disabled={busy}>
        <legend className="agent-session-dialog__legend">{t("ownSession.commandLegend")}</legend>
        {choices.map((command, at) => (
          <label
            key={command ?? ""}
            className="agent-session-dialog__choice"
            data-testid={`${ID}-command-${String(at)}`}
          >
            <input
              type="radio"
              name={`${ids}-command`}
              checked={chosen === command}
              onChange={() => {
                setChosen(command);
              }}
              data-testid={`${ID}-command-${String(at)}-input`}
            />
            <span className="agent-session-dialog__choice-text">
              <span className="agent-session-dialog__choice-label">
                {command === null ? t("ownSession.noCommand") : <code dir="ltr">{command}</code>}
              </span>
            </span>
          </label>
        ))}
      </fieldset>
      {error !== null && <ErrorBar message={error} testId={`${ID}-error`} />}
      <p className="visually-hidden" role="status">
        {busy ? t("ownSession.openingTerminal") : ""}
      </p>
      <div className="label-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid={`${ID}-cancel`}>
          {t("ownSession.cancel")}
        </Button>
        <Button variant="primary" busy={busy} onClick={start} autoFocus data-testid={`${ID}-start`}>
          {busy ? t("ownSession.openingTerminal") : t("ownSession.openTerminalStart")}
        </Button>
      </div>
    </dialog>
  );
}

/**
 * The toolbar button of a question on an issue. Without commands in the options it opens the
 * terminal at once; with some it asks first which one stands in the prompt.
 */
export function IssueTerminalButton({
  item,
  entry,
  block,
}: {
  readonly item: ItemRef;
  readonly entry: QuestionEntry;
  readonly block: QuestionBlock | undefined;
}) {
  const [shown, setShown] = useState(false);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const open = useOpen(item);
  const commands = optionCommands(block);

  useEffect(() => {
    let live = true;
    void runsInApp().then((yes) => {
      if (live) setShown(yes);
    });
    return () => {
      live = false;
    };
  }, []);

  if (!shown || entry.kind !== "issue") return null;
  const click = () => {
    setError(null);
    if (commands.length > 0) {
      setAsking(true);
      return;
    }
    setBusy(true);
    open(undefined).then(
      () => {
        setBusy(false);
      },
      (err: unknown) => {
        setBusy(false);
        setError(terminalErrorText(err));
      },
    );
  };
  return (
    <>
      <Button
        variant="secondary"
        onClick={click}
        busy={busy}
        title={t("ownSession.openTerminalHint")}
        aria-haspopup={commands.length > 0 ? "dialog" : undefined}
        data-testid={`${ID}-open`}
      >
        <Icon name="terminal" />
        {busy ? t("ownSession.openingTerminal") : t("ownSession.openTerminal")}
      </Button>
      {error !== null && <ErrorBar message={error} testId={`${ID}-open-error`} />}
      {asking && (
        <CommandDialog
          item={item}
          commands={commands}
          onClose={() => {
            setAsking(false);
          }}
        />
      )}
    </>
  );
}
