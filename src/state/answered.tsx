// Questions answered from the tray in this session. The list shows them teal until the next sync
// shows the new comment; a later question in the same issue (newer `waiting_since`) makes it
// open again. The counters apply the same rule in the core (`get_counts`), never here. Also shows
// the short "sent" toast, the "closed" toast after closing an issue from a card, and notes with
// one action such as "Zurückgestellt bis 16:05 – Rückgängig" (#1065). The marks also follow the
// core's (`answered` event, #1873): an answer from a paired phone or another window hides the
// question here at once, and a failed post brings it back.

import {
  createContext,
  use,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { getAnswerMarks, subscribe } from "../core/api";
import type { AnsweredBy, QuestionEntry } from "../core/types";
import { t } from "../i18n";
import { alreadyAnsweredText, answerNotice, applyAnswerEvent, markKey } from "./answerMarks";
import "../ui/Toast.css";
import type { ItemRef } from "./router";

type ToastText =
  | "detail.sent"
  | "detail.sendFailed"
  | "detail.closedToast"
  | "detail.allAnswered"
  | "tasks.doneToast"
  | "tasks.handedBackToast";

const TOAST_MS = 3_000;
/** A note with an action stays longer, so there is time to reach its button (#1065). */
const ACTION_TOAST_MS = 10_000;

/** The one button of a note, e.g. "Rückgängig". */
export interface ToastAction {
  readonly label: string;
  /** Accessible name when `label` alone is too short to say what it does. */
  readonly ariaLabel?: string;
  readonly run: () => void;
  readonly testId: string;
}

interface ToastState {
  readonly text: string;
  readonly action?: ToastAction;
}

interface Answered {
  isAnswered: (account: string, entry: QuestionEntry) => boolean;
  /**
   * `at` is the RFC 3339 time of the posted comment. `allDone`: the last open question was
   * answered in a row (#245); the toast says so instead of the plain "sent".
   */
  markAnswered: (item: ItemRef, at: string, allDone?: boolean) => void;
  /**
   * Hides the question the moment its answer is sent (#941), before the forge confirmed it.
   * Returns the undo for a failed post: the question shows again with the "not sent" toast.
   */
  markSending: (item: ItemRef) => () => void;
  /**
   * Another client answered first (#1873): the question stays hidden and the note says where it
   * was answered instead of "not sent".
   */
  markAlreadyAnswered: (item: ItemRef, by: AnsweredBy) => void;
  /**
   * The core already dropped the closed issue (or the finished task) from the snapshot; this only
   * confirms it, by default with "Issue geschlossen".
   */
  markClosed: (text?: "detail.closedToast" | "tasks.doneToast" | "tasks.handedBackToast") => void;
  /** Shows an already translated note in the shared status region, optionally with one action. */
  notify: (text: string, action?: ToastAction) => void;
}

const AnsweredContext = createContext<Answered | null>(null);

const keyOf = markKey;

export function AnsweredProvider({ children }: { readonly children: ReactNode }) {
  const [answered, setAnswered] = useState<ReadonlyMap<string, number>>(() => new Map());
  const [toast, setToast] = useState(0);
  const [toastState, setToastState] = useState<ToastState>({ text: "" });
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef(answered);
  useEffect(() => {
    latest.current = answered;
  }, [answered]);

  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );

  const hideLater = useCallback((ms: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setToast(0);
    }, ms);
  }, []);

  const notify = useCallback(
    (text: string, action?: ToastAction) => {
      setToastState(action === undefined ? { text } : { text, action });
      setToast((n) => n + 1);
      hideLater(action === undefined ? TOAST_MS : ACTION_TOAST_MS);
    },
    [hideLater],
  );

  const showToast = useCallback(
    (text: ToastText) => {
      notify(t(text));
    },
    [notify],
  );

  const markAnswered = useCallback(
    (item: ItemRef, at: string, allDone = false) => {
      const parsed = Date.parse(at);
      const when = Number.isNaN(parsed) ? Date.now() : parsed;
      setAnswered((map) => new Map(map).set(keyOf(item.account, item.repo, item.number), when));
      showToast(allDone ? "detail.allAnswered" : "detail.sent");
    },
    [showToast],
  );

  const markSending = useCallback(
    (item: ItemRef) => {
      const key = keyOf(item.account, item.repo, item.number);
      const previous = latest.current.get(key);
      setAnswered((map) => new Map(map).set(key, Date.now()));
      return () => {
        setAnswered((map) => {
          const next = new Map(map);
          if (previous === undefined) next.delete(key);
          else next.set(key, previous);
          return next;
        });
        showToast("detail.sendFailed");
      };
    },
    [showToast],
  );

  const markAlreadyAnswered = useCallback(
    (item: ItemRef, by: AnsweredBy) => {
      const key = keyOf(item.account, item.repo, item.number);
      setAnswered((map) => (map.has(key) ? map : new Map(map).set(key, Date.now())));
      notify(alreadyAnsweredText(by));
    },
    [notify],
  );

  // Answers from every client (#1873): the marks the core holds when the window opens, then each
  // change as it happens.
  useEffect(() => {
    let gone = false;
    getAnswerMarks().then(
      (marks) => {
        if (!gone) setAnswered((map) => marks.reduce(applyAnswerEvent, map));
      },
      () => {
        // An older core without the command: the events alone.
      },
    );
    const stop = subscribe("answered", (event) => {
      setAnswered((map) => applyAnswerEvent(map, event));
      const notice = answerNotice(event);
      if (notice !== null) notify(notice);
    });
    return () => {
      gone = true;
      stop();
    };
  }, [notify]);

  const markClosed = useCallback(
    (text: ToastText = "detail.closedToast") => {
      showToast(text);
    },
    [showToast],
  );

  const value = useMemo<Answered>(() => {
    const isAnswered = (account: string, entry: QuestionEntry) => {
      const at = answered.get(keyOf(account, entry.repo, entry.number));
      if (at === undefined) return false;
      const since = Date.parse(entry.waiting_since);
      return Number.isNaN(since) || since <= at;
    };
    return { isAnswered, markAnswered, markSending, markAlreadyAnswered, markClosed, notify };
  }, [answered, markAnswered, markSending, markAlreadyAnswered, markClosed, notify]);

  return (
    <AnsweredContext value={value}>
      {children}
      <div className="toast-region" role="status" aria-live="polite">
        {toast > 0 && (
          <div
            className={`toast${toastState.action ? " toast--action" : ""}`}
            key={toast}
            data-testid="answered-toast"
            // While the pointer or the focus is on the note it stays (WCAG 2.2.1).
            onPointerEnter={() => {
              window.clearTimeout(timer.current);
            }}
            onPointerLeave={() => {
              hideLater(ACTION_TOAST_MS);
            }}
            onFocus={() => {
              window.clearTimeout(timer.current);
            }}
            onBlur={() => {
              hideLater(ACTION_TOAST_MS);
            }}
          >
            <span className="toast__text">{toastState.text}</span>
            {toastState.action && (
              <button
                type="button"
                className="toast__action"
                aria-label={toastState.action.ariaLabel}
                onClick={() => {
                  const action = toastState.action;
                  window.clearTimeout(timer.current);
                  setToast(0);
                  action?.run();
                }}
                data-testid={toastState.action.testId}
              >
                {toastState.action.label}
              </button>
            )}
          </div>
        )}
      </div>
    </AnsweredContext>
  );
}

export function useAnswered(): Answered {
  const answered = use(AnsweredContext);
  if (answered === null) throw new Error("useAnswered outside AnsweredProvider");
  return answered;
}
