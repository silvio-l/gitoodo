// The optional note ("Anmerkung (optional)") that every answer can carry: a question card, a task
// and an approval (docs/question-format.md, "Notes"). Multiline; Cmd/Ctrl+Enter submits, with
// Shift the alternative action where there is one. The core trims, escapes and caps the text.

import { useId, type KeyboardEvent, type ReactNode } from "react";
import { t } from "../i18n";
import "./blocks.css";
import "./NoteField.css";

/** Longest note in characters, as `MAX_CHARS` in crates/core/src/note.rs. */
export const NOTE_MAX = 4000;

/** What a key press in the note field asks for. */
export type NoteKey = "submit" | "alt" | null;

/** Cmd/Ctrl+Enter submits, Cmd/Ctrl+Shift+Enter the alternative; anything else types. */
export function noteKey(event: {
  readonly key: string;
  readonly metaKey: boolean;
  readonly ctrlKey: boolean;
  readonly shiftKey: boolean;
  readonly altKey: boolean;
  readonly isComposing?: boolean;
}): NoteKey {
  if (event.key !== "Enter" || event.isComposing === true || event.altKey) return null;
  if (!event.metaKey && !event.ctrlKey) return null;
  return event.shiftKey ? "alt" : "submit";
}

/** The note as sent: trimmed, `null` when empty. */
export function noteText(note: string): string | null {
  const text = note.trim();
  return text === "" ? null : text;
}

/** The submit chord as the platform writes it. */
export function submitKeys(shift = false): string {
  const mac = typeof navigator !== "undefined" && navigator.platform.toLowerCase().includes("mac");
  if (mac) return shift ? "⇧⌘↩" : "⌘↩";
  return shift ? "Ctrl+Shift+↩" : "Ctrl+↩";
}

export function NoteField({
  value,
  onChange,
  onSubmit,
  onSubmitAlt,
  disabled = false,
  placeholder,
  hint,
  rows = 2,
  testId,
  children,
}: {
  readonly value: string;
  readonly onChange: (value: string) => void;
  /** Cmd/Ctrl+Enter. */
  readonly onSubmit: () => void;
  /** Cmd/Ctrl+Shift+Enter; without it the chord submits as well. */
  readonly onSubmitAlt?: () => void;
  readonly disabled?: boolean;
  readonly placeholder?: string;
  /** Short line below the field, e.g. the shortcuts; read with the field. */
  readonly hint?: string;
  readonly rows?: number;
  readonly testId: string;
  readonly children?: ReactNode;
}) {
  const id = useId();
  const hintId = `${id}-hint`;
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const key = noteKey({ ...event, isComposing: event.nativeEvent.isComposing });
    if (key === null) return;
    // Handled here: the view's own Cmd/Ctrl+Enter handler skips a prevented event.
    event.preventDefault();
    event.stopPropagation();
    if (disabled) return;
    if (key === "alt" && onSubmitAlt !== undefined) onSubmitAlt();
    else onSubmit();
  };
  return (
    <div className="note-field" data-testid={`${testId}-field`}>
      <label className="note-field__label" htmlFor={id}>
        {t("detail.extra")}
      </label>
      <textarea
        id={id}
        className="input note-field__input"
        rows={rows}
        maxLength={NOTE_MAX}
        placeholder={placeholder}
        value={value}
        disabled={disabled}
        aria-describedby={hint === undefined ? undefined : hintId}
        aria-keyshortcuts={
          onSubmitAlt === undefined
            ? "Meta+Enter Control+Enter"
            : "Meta+Enter Control+Enter Meta+Shift+Enter Control+Shift+Enter"
        }
        onChange={(event) => {
          onChange(event.target.value);
        }}
        onKeyDown={onKeyDown}
        data-testid={testId}
      />
      {hint !== undefined && (
        <p className="note-field__hint" id={hintId}>
          {hint}
        </p>
      )}
      {children}
    </div>
  );
}
