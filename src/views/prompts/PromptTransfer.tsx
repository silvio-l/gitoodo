// Import and export of the prompt library (#1820). The import shows what the picked files hold
// before anything is added (and which files gave nothing, and why); prompts the library holds
// already stay out. The export asks for the format and, while a search narrows the list, whether
// all prompts or only the shown ones go out.

import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  promptAddAll,
  type Added,
  type ExportFormat,
  type FileProblem,
  type ImportPreview,
} from "../../core/promptsApi";
import { t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { setPrompts } from "./promptStore";
import "../dashboard/LabelDialog.css";
import "./Prompts.css";

const PROBLEMS: Readonly<Record<FileProblem, MessageKey>> = {
  too_large: "prompts.problemTooLarge",
  not_text: "prompts.problemNotText",
  broken: "prompts.problemBroken",
  no_prompts: "prompts.problemNoPrompts",
  unreadable: "prompts.problemUnreadable",
};

/** Titles the import preview lists before "and N more". */
const SHOWN_TITLES = 30;

function Sheet({
  testId,
  title,
  busy,
  onClose,
  children,
}: {
  readonly testId: string;
  readonly title: string;
  readonly busy: boolean;
  readonly onClose: () => void;
  readonly children: (ids: string) => ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };
  return (
    <dialog
      ref={dialog}
      className="label-dialog prompt-picker"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={testId}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {title}
      </h2>
      {children(ids)}
    </dialog>
  );
}

/** What the picked files hold; "Add" adds the new ones. */
export function ImportDialog({
  preview,
  onDone,
  onClose,
}: {
  readonly preview: ImportPreview;
  readonly onDone: (added: Added) => void;
  readonly onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fresh = Math.max(0, preview.prompts.length - preview.known);
  const failed = preview.files.filter((f) => f.problem !== null);
  const add = () => {
    setBusy(true);
    setError(null);
    promptAddAll(preview.prompts).then(
      (reply) => {
        setPrompts(reply.prompts);
        onDone(reply.added);
      },
      () => {
        setBusy(false);
        setError(t("prompts.saveFailed"));
      },
    );
  };
  // Keys from the content; the same prompt twice (in two files) gets its occurrence added.
  const seen = new Map<string, number>();
  const titles = preview.prompts.slice(0, SHOWN_TITLES).map((draft) => {
    const base = `${draft.title}\u0000${draft.text}`;
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    return { draft, key: `${base}\u0000${String(n)}` };
  });
  const more = preview.prompts.length - titles.length;
  return (
    <Sheet testId="prompt-import" title={t("prompts.importTitle")} busy={busy} onClose={onClose}>
      {() => (
        <>
          <p className="label-dialog__text" data-testid="prompt-import-summary">
            {preview.prompts.length === 0
              ? t("prompts.importNothing")
              : tp("prompts.importFound", preview.prompts.length)}
            {preview.known > 0 && ` ${tp("prompts.importKnown", preview.known)}`}
          </p>
          {titles.length > 0 && (
            <ul className="prompt-import__titles" data-testid="prompt-import-titles">
              {titles.map(({ draft, key }) => (
                <li key={key}>{draft.title === "" ? draft.text.slice(0, 60) : draft.title}</li>
              ))}
              {more > 0 && <li>{tp("prompts.importMore", more)}</li>}
            </ul>
          )}
          {failed.length > 0 && (
            <>
              <p className="label-dialog__hint">{t("prompts.importSkippedFiles")}</p>
              <ul className="prompt-import__files" data-testid="prompt-import-problems">
                {failed.map((file) => (
                  <li key={file.name}>
                    <span dir="auto">{file.name}</span>:{" "}
                    <span className="prompt-import__problem">
                      {file.problem === null ? "" : t(PROBLEMS[file.problem])}
                    </span>
                  </li>
                ))}
              </ul>
            </>
          )}
          {error !== null && <ErrorBar message={error} testId="prompt-import-error" />}
          <div className="label-dialog__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={onClose}
              data-testid="prompt-import-cancel"
            >
              {t("prompts.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              disabled={fresh === 0}
              onClick={add}
              autoFocus
              data-testid="prompt-import-add"
            >
              {fresh === 0 ? t("prompts.importNone") : tp("prompts.importAdd", fresh)}
            </Button>
          </div>
        </>
      )}
    </Sheet>
  );
}

const FORMATS: readonly {
  readonly value: ExportFormat;
  readonly label: MessageKey;
  readonly hint: MessageKey;
}[] = [
  { value: "json", label: "prompts.formatJson", hint: "prompts.formatJsonHint" },
  { value: "markdown", label: "prompts.formatMarkdown", hint: "prompts.formatMarkdownHint" },
  { value: "csv", label: "prompts.formatCsv", hint: "prompts.formatCsvHint" },
];

/** Format and scope of an export; `onExport` opens the save dialog. */
export function ExportDialog({
  total,
  shown,
  onExport,
  onClose,
}: {
  readonly total: number;
  /** Prompts the search shows; `null` without a search. */
  readonly shown: number | null;
  readonly onExport: (format: ExportFormat, onlyShown: boolean) => Promise<void>;
  readonly onClose: () => void;
}) {
  const [format, setFormat] = useState<ExportFormat>("json");
  const [onlyShown, setOnlyShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const go = () => {
    setBusy(true);
    setError(null);
    onExport(format, onlyShown).catch(() => {
      setBusy(false);
      setError(t("prompts.exportFailed"));
    });
  };
  return (
    <Sheet testId="prompt-export" title={t("prompts.exportTitle")} busy={busy} onClose={onClose}>
      {(ids) => (
        <>
          <fieldset className="prompt-export__choices" disabled={busy}>
            <legend className="prompt-export__legend">{t("prompts.exportFormat")}</legend>
            {FORMATS.map((choice) => (
              <label
                key={choice.value}
                className="prompt-export__choice"
                data-testid={`prompt-export-${choice.value}`}
              >
                <input
                  type="radio"
                  name={`${ids}-format`}
                  data-testid={`prompt-export-${choice.value}-radio`}
                  checked={format === choice.value}
                  onChange={() => {
                    setFormat(choice.value);
                  }}
                />
                <span>
                  <span className="prompt-export__label">{t(choice.label)}</span>
                  <span className="prompt-export__hint">{t(choice.hint)}</span>
                </span>
              </label>
            ))}
          </fieldset>
          {shown !== null && shown !== total && (
            <fieldset className="prompt-export__choices" disabled={busy}>
              <legend className="prompt-export__legend">{t("prompts.exportWhich")}</legend>
              <label className="prompt-export__choice" data-testid="prompt-export-all">
                <input
                  type="radio"
                  name={`${ids}-scope`}
                  data-testid="prompt-export-all-radio"
                  checked={!onlyShown}
                  onChange={() => {
                    setOnlyShown(false);
                  }}
                />
                <span className="prompt-export__label">{tp("prompts.exportAll", total)}</span>
              </label>
              <label className="prompt-export__choice" data-testid="prompt-export-shown">
                <input
                  type="radio"
                  name={`${ids}-scope`}
                  data-testid="prompt-export-shown-radio"
                  checked={onlyShown}
                  onChange={() => {
                    setOnlyShown(true);
                  }}
                />
                <span className="prompt-export__label">{tp("prompts.exportShown", shown)}</span>
              </label>
            </fieldset>
          )}
          {error !== null && <ErrorBar message={error} testId="prompt-export-error" />}
          <div className="label-dialog__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={onClose}
              data-testid="prompt-export-cancel"
            >
              {t("prompts.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={go}
              autoFocus
              data-testid="prompt-export-save"
            >
              {t("prompts.exportSave")}
            </Button>
          </div>
        </>
      )}
    </Sheet>
  );
}
