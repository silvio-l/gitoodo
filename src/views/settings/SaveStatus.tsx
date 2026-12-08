// Instant save (#935): the hooks a settings panel saves with and the quiet line that confirms it.
// A failure keeps the input as typed and offers "Try again" in the error bar at the panel.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { t } from "../../i18n";
import { holdSaves, holdTyped } from "../../state/unsaved";
import { ErrorBar } from "../../ui/ErrorBar";
import { SAVED_SHOWN_MS, SaveQueue, TEXT_SAVE_DELAY_MS, type SaveState } from "./autoSave";

export interface InstantSave {
  readonly state: SaveState;
  /** Queues one save; `key` names the field, so a newer value of it replaces a waiting one. */
  readonly run: (key: string, task: () => Promise<unknown>) => void;
  readonly retry: () => void;
  /** Resolves once the panel's saves are done, with how they ended (see `SaveQueue.settled`). */
  readonly settled: () => Promise<SaveState>;
}

/** One save queue per panel, with its state for the status line. */
export function useInstantSave(): InstantSave {
  const [state, setState] = useState<SaveState>("idle");
  const queue = useRef<SaveQueue | null>(null);
  queue.current ??= new SaveQueue(setState);
  // "Saved" is a moment's confirmation, not a lasting state.
  useEffect(() => {
    if (state !== "saved") return undefined;
    const timer = window.setTimeout(() => {
      setState((now) => (now === "saved" ? "idle" : now));
    }, SAVED_SHOWN_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [state]);
  const run = useCallback((key: string, task: () => Promise<unknown>) => {
    queue.current?.run(key, task);
  }, []);
  const retry = useCallback(() => {
    queue.current?.retry();
  }, []);
  const settled = useCallback(
    () => queue.current?.settled() ?? Promise.resolve<SaveState>("idle"),
    [],
  );
  // Quitting or restarting the app waits for these saves (#1346).
  useEffect(() => holdSaves(settled), [settled]);
  return { state, run, retry, settled };
}

/**
 * The quiet "Saved" after a change, or the error bar with "Try again" when a save failed. Takes
 * no room of its own while idle beyond one line, so the page does not jump.
 */
export function SaveStatus({
  state,
  onRetry,
  testId,
  message,
  note,
}: {
  readonly state: SaveState;
  readonly onRetry: () => void;
  readonly testId: string;
  /** What could not be saved; the general text by default. */
  readonly message?: string;
  /** When a saved change takes effect, said after "Saved". */
  readonly note?: string | undefined;
}) {
  if (state === "failed") {
    return (
      <ErrorBar
        message={message ?? t("settings.saveFailed")}
        actionLabel={t("settings.retry")}
        onAction={onRetry}
        testId={`${testId}-error`}
      />
    );
  }
  return (
    <p className="settings-saved" role="status" aria-live="polite" data-testid={`${testId}-saved`}>
      {state === "saved" && t("repoSettings.saved")}
      {state === "saved" && note !== undefined && ` ${note}`}
    </p>
  );
}

/** What a text field's save did with the typed text. */
export type Commit = "saved" | "unchanged" | "refused";

/**
 * A text or number field that saves by itself (#935): after a short pause in typing, on leaving
 * the field and on Return (single-line fields). `onCommit` gets the typed text: a refused value
 * stays in the field so the user can fix it, an unchanged one shows the stored value again. Once
 * the stored value changes (saved here or elsewhere) the field shows it, unless the user is typing.
 * Text still waiting for its pause saves when the field goes (leaving the view, whichever way) and
 * before the app quits or restarts (#1346); only `reset` drops it.
 */
export function useTextCommit({
  stored,
  onCommit,
  delay = TEXT_SAVE_DELAY_MS,
  multiline = false,
}: {
  readonly stored: string;
  readonly onCommit: (text: string) => Commit;
  /** The pause before a typed text saves; `null` saves only on leaving the field or on Return. */
  readonly delay?: number | null;
  readonly multiline?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [typing, setTyping] = useState(false);
  const [shown, setShown] = useState(stored);
  const timer = useRef<number | null>(null);
  // The typed text not handed to `onCommit` yet.
  const pending = useRef<string | null>(null);
  const latest = useRef(onCommit);
  useEffect(() => {
    latest.current = onCommit;
  }, [onCommit]);
  if (shown !== stored) {
    setShown(stored);
    if (!typing) setDraft(null);
  }
  const clear = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
  };
  const flush = (value: string) => {
    clear();
    pending.current = null;
    setTyping(false);
    if (latest.current(value) === "unchanged") setDraft(null);
  };
  useEffect(() => {
    const now = () => {
      const value = pending.current;
      if (value === null) return;
      if (timer.current !== null) window.clearTimeout(timer.current);
      timer.current = null;
      pending.current = null;
      setTyping(false);
      if (latest.current(value) === "unchanged") setDraft(null);
    };
    const off = holdTyped(now);
    return () => {
      off();
      // The field goes (the view was left): what was typed still saves.
      now();
    };
  }, []);
  const text = draft ?? stored;
  return {
    value: text,
    /** Whether the field holds text that is not saved (typing, or refused). */
    edited: draft !== null,
    onChange: (value: string) => {
      pending.current = value;
      setTyping(true);
      setDraft(value);
      clear();
      if (delay !== null) {
        timer.current = window.setTimeout(() => {
          flush(value);
        }, delay);
      }
    },
    onBlur: () => {
      if (typing) flush(text);
    },
    onKeyDown: (event: KeyboardEvent) => {
      if (!multiline && event.key === "Enter") {
        event.preventDefault();
        flush(text);
      }
    },
    /** Drops the typed text, e.g. after the value was reset elsewhere. */
    reset: () => {
      clear();
      pending.current = null;
      setTyping(false);
      setDraft(null);
    },
  };
}
