// Picks a prompt from the library (#1820) where the person talks to an agent: a session's
// terminal, the orchestrator chat, a new task. Typing searches title, tags and text, the arrow
// keys move, Enter inserts; recently used prompts come first. The prompt is only put in place,
// never sent: the person reads it, changes it if needed and sends it. An empty library offers
// the examples and a first prompt of one's own; "Manage library" opens the settings page.

import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { promptUsed, type Prompt } from "../../core/promptsApi";
import { t, tp, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { searchInputProps } from "../../ui/searchInput";
import { addExamples } from "./examples";
import { PromptEditor } from "./PromptEditor";
import { excerpt, pickerOrder, searchPrompts } from "./promptModel";
import { loadPrompts, setPrompts, usePromptLibrary } from "./promptStore";
import "../dashboard/LabelDialog.css";
import "./Prompts.css";

/** Where the picked prompt goes; the intro says what happens there. */
export type PromptTarget = "terminal" | "chat" | "task";

const INTRO: Readonly<Record<PromptTarget, MessageKey>> = {
  terminal: "prompts.pickerIntroTerminal",
  chat: "prompts.pickerIntroChat",
  task: "prompts.pickerIntroTask",
};

const ID = "prompt-picker";

export function PromptPicker({
  target,
  saveText,
  onPick,
  onClose,
}: {
  readonly target: PromptTarget;
  /** Text already typed there, offered to be kept as a new prompt. */
  readonly saveText?: string | undefined;
  readonly onPick: (text: string) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const ids = useId();
  const { openPrompts } = useRouter();
  const library = usePromptLibrary();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const all = useMemo(() => (library.state === "ready" ? library.prompts : []), [library]);
  const shown = useMemo(() => searchPrompts(pickerOrder(all), query), [all, query]);
  const at = Math.min(active, Math.max(0, shown.length - 1));
  const chosen: Prompt | undefined = shown[at];

  useEffect(() => {
    document.getElementById(`${ids}-opt-${String(at)}`)?.scrollIntoView({ block: "nearest" });
  }, [at, ids]);

  const pick = (prompt: Prompt) => {
    const now = Date.now();
    setPrompts(all.map((p) => (p.id === prompt.id ? { ...p, used_ms: now } : p)));
    void promptUsed(prompt.id).catch(() => undefined);
    onPick(prompt.text);
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (shown.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((at + step + shown.length) % shown.length);
      return;
    }
    if (event.key === "Enter" && chosen !== undefined) {
      event.preventDefault();
      pick(chosen);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape" || editing !== null) return;
    event.preventDefault();
    event.stopPropagation();
    // Escape clears the search first, then closes.
    if (query !== "" && event.target === search.current) {
      setQuery("");
      setActive(0);
      return;
    }
    onClose();
  };

  const examples = () => {
    setBusy(true);
    setError(null);
    addExamples().then(
      () => {
        setBusy(false);
        search.current?.focus();
      },
      () => {
        setBusy(false);
        setError(t("prompts.saveFailed"));
      },
    );
  };

  const empty = library.state === "ready" && all.length === 0;
  const offerSave = saveText !== undefined && saveText.trim() !== "";

  return (
    <dialog
      ref={dialog}
      className="label-dialog prompt-picker"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      onCancel={(event) => {
        event.preventDefault();
        if (editing === null) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={ID}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("prompts.pickerTitle")}
      </h2>
      <p className="label-dialog__hint" id={`${ids}-intro`}>
        {t(INTRO[target])}
      </p>
      {library.state === "loading" && (
        <EmptyState role="status" data-testid={`${ID}-loading`}>
          {t("prompts.loading")}
        </EmptyState>
      )}
      {library.state === "failed" && (
        <ErrorBar
          message={t("prompts.loadFailed")}
          actionLabel={t("prompts.retry")}
          onAction={() => {
            void loadPrompts(true);
          }}
          testId={`${ID}-load-error`}
        />
      )}
      {empty && (
        <div className="prompt-picker__empty" data-testid={`${ID}-empty`}>
          <EmptyState>{t("prompts.pickerEmpty")}</EmptyState>
          <div className="prompt-picker__empty-actions">
            <Button variant="primary" busy={busy} onClick={examples} data-testid={`${ID}-examples`}>
              {t("prompts.addExamples")}
            </Button>
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                setEditing("");
              }}
              data-testid={`${ID}-new`}
            >
              {t("prompts.newPrompt")}
            </Button>
          </div>
        </div>
      )}
      {library.state === "ready" && all.length > 0 && (
        <>
          <input
            ref={search}
            type="search"
            {...searchInputProps}
            className="input prompt-picker__search"
            value={query}
            placeholder={t("prompts.searchPlaceholder")}
            aria-label={t("prompts.search")}
            role="combobox"
            aria-expanded
            aria-controls={`${ids}-list`}
            aria-activedescendant={chosen === undefined ? undefined : `${ids}-opt-${String(at)}`}
            // The search takes the keys at once: typing narrows the list.
            autoFocus
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={onSearchKey}
            data-testid={`${ID}-search`}
          />
          <div
            className="prompt-picker__list"
            id={`${ids}-list`}
            role="listbox"
            aria-label={t("prompts.pickerTitle")}
            data-testid={`${ID}-list`}
          >
            {shown.map((prompt, index) => (
              <div
                key={prompt.id}
                id={`${ids}-opt-${String(index)}`}
                role="option"
                aria-selected={index === at}
                className={`prompt-picker__option${index === at ? " prompt-picker__option--active" : ""}`}
                // The search keeps the focus; a click only picks.
                onMouseDown={(event) => {
                  event.preventDefault();
                }}
                onMouseMove={() => {
                  if (index !== at) setActive(index);
                }}
                onClick={() => {
                  pick(prompt);
                }}
                data-testid={`${ID}-option-${prompt.id}`}
              >
                <span className="prompt-picker__name">
                  {prompt.title}
                  {prompt.tags.map((tag) => (
                    <span key={tag} className="prompt-tag">
                      #{tag}
                    </span>
                  ))}
                </span>
                <span className="prompt-picker__excerpt">{excerpt(prompt.text)}</span>
              </div>
            ))}
          </div>
          {shown.length === 0 && (
            <EmptyState data-testid={`${ID}-no-match`}>
              {t("prompts.noMatch", { query: query.trim() })}
            </EmptyState>
          )}
          <p className="visually-hidden" role="status">
            {query === "" ? "" : tp("prompts.count", shown.length)}
          </p>
          <p className="prompt-picker__keys" aria-hidden="true">
            {t("prompts.pickerKeys")}
          </p>
        </>
      )}
      {error !== null && <ErrorBar message={error} testId={`${ID}-error`} />}
      <div className="label-dialog__actions prompt-picker__actions">
        <span className="prompt-picker__more">
          <button
            type="button"
            className="prompt-link"
            onClick={() => {
              onClose();
              openPrompts();
            }}
            data-testid={`${ID}-manage`}
          >
            {t("prompts.manage")}
          </button>
          {offerSave && (
            <button
              type="button"
              className="prompt-link"
              onClick={() => {
                setEditing(saveText);
              }}
              data-testid={`${ID}-save-text`}
            >
              {t("prompts.saveText")}
            </button>
          )}
          {!empty && library.state === "ready" && (
            <button
              type="button"
              className="prompt-link"
              onClick={() => {
                setEditing("");
              }}
              data-testid={`${ID}-new-link`}
            >
              {t("prompts.newPrompt")}
            </button>
          )}
        </span>
        <Button variant="secondary" onClick={onClose} data-testid={`${ID}-cancel`}>
          {t("prompts.cancel")}
        </Button>
        <Button
          variant="primary"
          disabled={chosen === undefined}
          onClick={() => {
            if (chosen !== undefined) pick(chosen);
          }}
          data-testid={`${ID}-insert`}
        >
          {t("prompts.insert")}
        </Button>
      </div>
      {editing !== null && (
        <PromptEditor
          id={null}
          initial={{ title: "", text: editing, tags: [] }}
          onSaved={(saved, id) => {
            setEditing(null);
            setQuery("");
            const index = pickerOrder(saved).findIndex((p) => p.id === id);
            setActive(Math.max(0, index));
            search.current?.focus();
          }}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}
    </dialog>
  );
}
