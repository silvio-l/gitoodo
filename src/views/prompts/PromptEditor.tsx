// Adds or changes one prompt of the library (#1820): title, text and tags in a small sheet. The
// title may stay empty, the core names the prompt by its first line then.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  promptSave,
  type Prompt,
  type PromptDraft,
  type PromptRefusal,
} from "../../core/promptsApi";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { showModalWithOpener } from "../../ui/modalDialog";
import { parseTags } from "./promptModel";
import { setPrompts } from "./promptStore";
import "../dashboard/LabelDialog.css";
import "./Prompts.css";

const REFUSALS: Readonly<Record<PromptRefusal, MessageKey>> = {
  text_empty: "prompts.refusedTextEmpty",
  too_long: "prompts.refusedTooLong",
  full: "prompts.refusedFull",
  unknown: "prompts.refusedUnknown",
};

const ID = "prompt-editor";

export function PromptEditor({
  id,
  initial,
  onSaved,
  onClose,
}: {
  /** The prompt changed; `null` adds one. */
  readonly id: string | null;
  readonly initial: PromptDraft;
  readonly onSaved: (prompts: readonly Prompt[], id: string) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [title, setTitle] = useState(initial.title);
  const [text, setText] = useState(initial.text);
  const [tags, setTags] = useState(initial.tags.join(", "));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const save = () => {
    if (busy) return;
    if (text.trim() === "") {
      setError(t("prompts.refusedTextEmpty"));
      return;
    }
    setBusy(true);
    setError(null);
    promptSave(id, { title, text, tags: parseTags(tags) }).then(
      (reply) => {
        setBusy(false);
        if (reply.outcome === "refused") {
          setError(t(REFUSALS[reply.reason]));
          return;
        }
        setPrompts(reply.prompts);
        onSaved(reply.prompts, reply.id);
      },
      () => {
        setBusy(false);
        setError(t("prompts.saveFailed"));
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      save();
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  return (
    <dialog
      ref={dialog}
      className="label-dialog prompt-editor"
      aria-labelledby={`${ids}-title`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={ID}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t(id === null ? "prompts.editorNew" : "prompts.editorEdit")}
      </h2>
      <label className="label-dialog__field" htmlFor={`${ids}-name`}>
        {t("prompts.fieldTitle")}
      </label>
      <Input
        id={`${ids}-name`}
        value={title}
        maxLength={120}
        placeholder={t("prompts.fieldTitleHint")}
        disabled={busy}
        onChange={(event) => {
          setTitle(event.target.value);
        }}
        data-testid={`${ID}-title`}
      />
      <label className="label-dialog__field" htmlFor={`${ids}-text`}>
        {t("prompts.fieldText")}
      </label>
      <textarea
        id={`${ids}-text`}
        className="input label-dialog__body prompt-editor__text"
        value={text}
        rows={8}
        disabled={busy}
        // A new prompt starts in its text; a title is optional.
        autoFocus={initial.text === ""}
        onChange={(event) => {
          setText(event.target.value);
        }}
        aria-describedby={`${ids}-text-hint`}
        data-testid={`${ID}-text`}
      />
      <p className="label-dialog__hint prompt-editor__hint" id={`${ids}-text-hint`}>
        {t("prompts.fieldTextHint")}
      </p>
      <label className="label-dialog__field" htmlFor={`${ids}-tags`}>
        {t("prompts.fieldTags")}
      </label>
      <Input
        id={`${ids}-tags`}
        value={tags}
        placeholder={t("prompts.fieldTagsHint")}
        disabled={busy}
        onChange={(event) => {
          setTags(event.target.value);
        }}
        data-testid={`${ID}-tags`}
      />
      {error !== null && <ErrorBar message={error} testId={`${ID}-error`} />}
      <div className="label-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid={`${ID}-cancel`}>
          {t("prompts.cancel")}
        </Button>
        <Button variant="primary" busy={busy} onClick={save} data-testid={`${ID}-save`}>
          {busy ? t("prompts.saving") : t("prompts.save")}
        </Button>
      </div>
    </dialog>
  );
}
