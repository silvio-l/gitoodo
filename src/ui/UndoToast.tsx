// A confirmation with "Undo" (#2236): Remove on the memory page and on the "Remember?" cards.
// It stays while the pointer or the focus is on it (WCAG 2.2.1) and goes after a few seconds.

import { useEffect, useRef } from "react";
import "./Toast.css";

/** How long the note stays without the pointer or the focus on it. */
const UNDO_TOAST_MS = 10_000;

export interface UndoNote {
  /** A new key shows a new note, even with the same text. */
  readonly key: number;
  readonly text: string;
  /** Undoes the change; `null` for a note without Undo. */
  readonly undo: (() => void) | null;
  /** The button's words when it does something else than undo ("Optimise now"). */
  readonly label?: string;
}

export function UndoToast({
  note,
  undoLabel,
  onClose,
  testId,
}: {
  readonly note: UndoNote | null;
  readonly undoLabel: string;
  readonly onClose: () => void;
  readonly testId: string;
}) {
  const timer = useRef<number | undefined>(undefined);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  const hideLater = () => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      close.current();
    }, UNDO_TOAST_MS);
  };
  const key = note?.key;
  useEffect(() => {
    if (key === undefined) return undefined;
    timer.current = window.setTimeout(() => {
      close.current();
    }, UNDO_TOAST_MS);
    return () => {
      window.clearTimeout(timer.current);
    };
  }, [key]);

  return (
    <>
      {/* While a note shows, the end of the content can scroll clear of it. */}
      {note !== null && <div className="toast-spacer" aria-hidden="true" />}
      <div className="toast-region" role="status" aria-live="polite">
        {note !== null && (
          <div
            className={`toast${note.undo === null ? "" : " toast--action"}`}
            key={note.key}
            data-testid={testId}
            onPointerEnter={() => {
              window.clearTimeout(timer.current);
            }}
            onPointerLeave={hideLater}
            onFocus={() => {
              window.clearTimeout(timer.current);
            }}
            onBlur={hideLater}
          >
            <span className="toast__text">{note.text}</span>
            {note.undo !== null && (
              <button
                type="button"
                className="toast__action"
                onClick={() => {
                  const undo = note.undo;
                  window.clearTimeout(timer.current);
                  close.current();
                  undo?.();
                }}
                data-testid={`${testId}-undo`}
              >
                {note.label ?? undoLabel}
              </button>
            )}
          </div>
        )}
      </div>
    </>
  );
}
